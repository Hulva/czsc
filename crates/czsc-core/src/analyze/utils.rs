use super::errors::AnalyzeErorr;
use crate::objects::bar::RawBarBuilder;
use crate::objects::{
    bar::{NewBar, NewBarBuilder, RawBar},
    bi::{BI, BIBuilder},
    direction::Direction,
    freq::Freq,
    fx::{FX, FXBuilder},
    mark::Mark,
    zs::ZS,
};
use anyhow::Context;
use chrono::DateTime;
use chrono::Utc;
use polars::frame::DataFrame;
use polars::prelude::TimeUnit;

/// K 线缺口信息。
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct GapInfo {
    pub kind: String,
    pub cover: String,
    pub sdt: DateTime<Utc>,
    pub edt: DateTime<Utc>,
    pub high: f64,
    pub low: f64,
    pub delta: f64,
}

/// 将连续笔划分为中枢序列。
pub fn get_zs_seq(bis: &[BI]) -> Vec<ZS> {
    let mut zs_list = Vec::new();
    for bi in bis.iter().cloned() {
        let Some(last_zs) = zs_list.pop() else {
            zs_list.push(ZS::new(vec![bi]));
            continue;
        };

        if (bi.direction == Direction::Up && bi.get_high() < last_zs.zd)
            || (bi.direction == Direction::Down && bi.get_low() > last_zs.zg)
        {
            zs_list.push(last_zs);
            zs_list.push(ZS::new(vec![bi]));
        } else {
            let mut new_bis = last_zs.bis;
            new_bis.push(bi);
            zs_list.push(ZS::new(new_bis));
        }
    }
    zs_list
}

/// 过滤后的中枢序列：只保留由至少 3 笔构成的中枢。
///
/// `get_zs_seq` 为让中枢能随后续笔"生长"，会给每个离开笔开一个 1 笔种子；
/// 种子不满足缠论中枢"至少三段次级别走势重叠"的定义（ZS::is_valid 只校验
/// 区间接触、不校验笔数，实测 2 笔对象也可能 is_valid=true）。对外 API
/// （CZSC::zs_list）必须用本函数过滤；内部算法（如 cxt 信号）仍可直接
/// 使用原始 `get_zs_seq`。
pub fn get_valid_zs_seq(bis: &[BI]) -> Vec<ZS> {
    get_zs_seq(bis)
        .into_iter()
        .filter(|z| z.bis.len() >= 3)
        .collect()
}

/// 严格中枢序列（R1）：在 [`get_zs_seq`] 基础上裁掉每条中枢尾部被吞入的
/// 「离开笔」。
///
/// 背景（#8 实测）：合并条件是「与 [zd, zg] 有交集」，因此从区间内起步、
/// 终点创出新高/新低的离开笔会被并入成员——77% 的中枢找不到"中枢后一笔"，
/// 下游想要离开段只能在成员内取极值笔（暗坑）。本函数把尾部「创出剩余
/// 成员集合新极值」的成员裁掉（可连续裁），前三笔定义的 zg/zd 不受影响；
/// gg/dd/edt 随裁剪重算。成员少于 4 条时不动（前三笔是定义集，永不裁）。
///
/// 原始 `get_zs_seq` 语义不变；本函数只供明确需要"离开笔已分离"语义的
/// 下游（如段级/买卖点扫描）使用。
pub fn get_zs_seq_strict(bis: &[BI]) -> Vec<ZS> {
    get_zs_seq(bis)
        .into_iter()
        .map(|z| {
            let mut members = z.bis;
            // 成员集止于「最后一个创出运行极值的成员」之前（含该成员即离开段
            // 起点语义, #8: 出段=成员中创出 GG/DD 的同向极值笔; 其后的回抽/
            // 延续属于离开走势, 不属中枢）。定义集保护: 扫描从第 4 笔起。
            let mut cut = members.len();
            for i in 3..members.len() {
                let prefix = &members[..i];
                let prefix_gg = prefix.iter().map(BI::get_high).fold(f64::NEG_INFINITY, f64::max);
                let prefix_dd = prefix.iter().map(BI::get_low).fold(f64::INFINITY, f64::min);
                let b = &members[i];
                let breaks = (b.direction == Direction::Up && b.get_high() > prefix_gg)
                    || (b.direction == Direction::Down && b.get_low() < prefix_dd);
                if breaks {
                    cut = i;
                }
            }
            members.truncate(cut);
            // 未裁剪时 ZS::new(members) 与原对象语义逐位等价（zg/zd 恒取前三
            // 笔、gg/dd 全成员、sdt/edt/sdir/edir 首末笔）——统一重建最简
            ZS::new(members)
        })
        .collect()
}

/// 判断一组连续笔是否构成对称中枢。
pub fn is_symmetry_zs(bis: &[BI], threshold: f64) -> bool {
    if bis.len() < 3 || bis.len().is_multiple_of(2) || !threshold.is_finite() || threshold < 0.0 {
        return false;
    }

    let zs = ZS::new(bis.to_vec());
    let max_low = bis
        .iter()
        .map(BI::get_low)
        .fold(f64::NEG_INFINITY, f64::max);
    let min_high = bis.iter().map(BI::get_high).fold(f64::INFINITY, f64::min);
    if zs.zd > zs.zg || max_low > min_high {
        return false;
    }

    let powers: Vec<f64> = bis.iter().map(BI::get_power_price).collect();
    let mean = powers.iter().sum::<f64>() / powers.len() as f64;
    if !mean.is_finite() || mean == 0.0 {
        return false;
    }
    let variance = powers.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / powers.len() as f64;
    let std = variance.sqrt();
    std.is_finite() && std / mean.abs() <= threshold
}

fn bis_are_chronological(bis: &[BI]) -> bool {
    bis.windows(2).all(|w| w[0].end_dt() < w[1].end_dt())
}

/// 判断连续奇数笔是否构成向上结构。
pub fn is_bis_up(bis: &[BI]) -> bool {
    if bis.len() < 3 || bis.len().is_multiple_of(2) || !bis_are_chronological(bis) {
        return false;
    }
    let first = &bis[0];
    let last = &bis[bis.len() - 1];
    last.direction == Direction::Up
        && last.get_high()
            == bis
                .iter()
                .map(BI::get_high)
                .fold(f64::NEG_INFINITY, f64::max)
        && first.get_low() == bis.iter().map(BI::get_low).fold(f64::INFINITY, f64::min)
}

/// 判断连续奇数笔是否构成向下结构。
pub fn is_bis_down(bis: &[BI]) -> bool {
    if bis.len() < 3 || bis.len().is_multiple_of(2) || !bis_are_chronological(bis) {
        return false;
    }
    let first = &bis[0];
    let last = &bis[bis.len() - 1];
    last.direction == Direction::Down
        && first.get_high()
            == bis
                .iter()
                .map(BI::get_high)
                .fold(f64::NEG_INFINITY, f64::max)
        && last.get_low() == bis.iter().map(BI::get_low).fold(f64::INFINITY, f64::min)
}

/// 检查 K 线序列中的跳空缺口及其后续回补状态。
pub fn check_gap_info(bars: &[RawBar]) -> Vec<GapInfo> {
    let mut gaps = Vec::new();
    for i in 1..bars.len() {
        let bar1 = &bars[i - 1];
        let bar2 = &bars[i];
        let right = &bars[i..];

        let gap = if bar1.high < bar2.low {
            Some(GapInfo {
                kind: "向上缺口".to_string(),
                cover: if right.iter().any(|x| x.low < bar1.high) {
                    "已补".to_string()
                } else {
                    "未补".to_string()
                },
                sdt: bar1.dt,
                edt: bar2.dt,
                high: bar2.low,
                low: bar1.high,
                delta: ((bar2.low / bar1.high - 1.0) * 10_000.0).round() / 10_000.0,
            })
        } else if bar1.low > bar2.high {
            Some(GapInfo {
                kind: "向下缺口".to_string(),
                cover: if right.iter().any(|x| x.high > bar1.low) {
                    "已补".to_string()
                } else {
                    "未补".to_string()
                },
                sdt: bar1.dt,
                edt: bar2.dt,
                high: bar1.low,
                low: bar2.high,
                delta: ((bar1.low / bar2.high - 1.0) * 10_000.0).round() / 10_000.0,
            })
        } else {
            None
        };

        if let Some(gap) = gap {
            gaps.push(gap);
        }
    }
    gaps
}

/// 去除包含关系：输入三根k线，其中k1和k2为没有包含关系的K线，k3为原始K线
/// 处理逻辑如下：
///
/// 1. 首先，通过比较k1和k2的高点(high)的大小关系来确定direction的值。如果k1的高点小于k2的高点，
///    则设定direction为Up；如果k1的高点大于k2的高点，则设定direction为Down；如果k1和k2的高点相等，
///    则创建一个新的K线k4，与k3具有相同的属性，并返回False和k4。
///
/// 2. 接下来，判断k2和k3之间是否存在包含关系。如果存在，则根据direction的值进行处理。
///     - 如果direction为Up，则选择k2和k3中的较大高点作为新K线k4的高点，较大低点作为低点，较大高点所在的时间戳(dt)作为k4的时间戳。
///     - 如果direction为Down，则选择k2和k3中的较小高点作为新K线k4的高点，较小低点作为低点，较小低点所在的时间戳(dt)作为k4的时间戳。
///
/// 3. 根据上述处理得到的高点、低点、开盘价(open_)、收盘价(close)，计算新K线k4的成交量(vol)和成交金额(amount)，
///    并将k2中除了与k3时间戳相同的元素之外的其他元素与k3一起作为k4的元素列表(elements)。
///
/// 4. 返回一个布尔值和新的K线k4。如果k2和k3之间存在包含关系，则返回True和k4；否则返回False和k4，其中k4与k3具有相同的属性。
pub fn remove_include(
    k1: &NewBar,
    k2: &NewBar,
    k3: RawBar,
) -> Result<(bool, NewBar), AnalyzeErorr> {
    // 根据k1和k2的high确定direction；等高时退化用low判定（优化 #5：
    // 此前 k1.high==k2.high 直接跳过包含处理——平顶/平底处包含关系泄漏
    // 进分型判定，假分型假笔由此漏入，而等高位置恰是 A 股最情绪化处）。
    // 完全等价（high、low 全等）保持跳过：k2 无新极值、无趋势信息。
    let direction = if k1.high < k2.high {
        Direction::Up
    } else if k1.high > k2.high {
        Direction::Down
    } else if k1.low < k2.low {
        // 平顶 + 低点抬升 → 向上趋势
        Direction::Up
    } else if k1.low > k2.low {
        // 平顶 + 低点下降 → 向下趋势
        Direction::Down
    } else {
        return Ok((false, NewBar::new_from_raw(&k3)));
    };

    // 检查k2和k3是否存在包含关系
    let has_inclusion =
        (k2.high <= k3.high && k2.low >= k3.low) || (k2.high >= k3.high && k2.low <= k3.low);

    if !has_inclusion {
        return Ok((false, NewBar::new_from_raw(&k3)));
    }

    // 处理包含关系
    let (high, low, dt) = match direction {
        Direction::Up => {
            let high = k2.high.max(k3.high);
            let low = k2.low.max(k3.low);
            let dt = if k2.high > k3.high { k2.dt } else { k3.dt };
            (high, low, dt)
        }
        Direction::Down => {
            let high = k2.high.min(k3.high);
            let low = k2.low.min(k3.low);
            let dt = if k2.low < k3.low { k2.dt } else { k3.dt };
            (high, low, dt)
        }
    };

    let (open_, close) = if k3.open > k3.close {
        (high, low)
    } else {
        (low, high)
    };

    let k4 = {
        let k3_dt = k3.dt;
        NewBarBuilder::default()
            .symbol(k2.symbol.clone())
            .id(k2.id)
            .freq(k2.freq)
            .dt(dt)
            .open(open_)
            .close(close)
            .high(high)
            .low(low)
            .vol(k2.vol + k3.vol)
            .amount(k2.amount + k3.amount)
            .elements(
                k2.elements
                    .iter()
                    .take(100)
                    .filter(|x| x.dt != k3_dt)
                    .cloned()
                    .chain(std::iter::once(k3))
                    .collect::<Vec<RawBar>>(),
            )
            .build()
            .context("Failed to new NewBar")?
    };

    Ok((true, k4))
}

///    输入一串无包含关系K线，查找其中所有分型
///
///    函数的主要步骤：
///
///    1. 创建一个空列表`fxs`用于存储找到的分型。
///    2. 遍历`bars`列表中的每个元素（除了第一个和最后一个），并对每三个连续的`NewBar`对象调用`check_fx`函数。
///    3. 如果`check_fx`函数返回一个`FX`对象，检查它的标记是否与`fxs`列表中最后一个`FX`对象的标记相同。如果相同，记录一个错误日志。
///       如果不同，将这个`FX`对象添加到`fxs`列表中。
///    4. 最后返回`fxs`列表，它包含了`bars`列表中所有找到的分型。
///
///    这个函数的主要目的是找出`bars`列表中所有的顶分型和底分型，并确保它们是交替出现的。如果发现连续的两个分型标记相同，它会记录一个错误日志。
///
///    :param bars: 无包含关系K线列表
///    :return: 分型列表
pub fn check_fxs<B: AsRef<NewBar>>(bars: &[B]) -> Vec<FX> {
    let mut fxs: Vec<FX> = Vec::new();
    for window in bars[0..bars.len()].windows(3) {
        if let [k1, k2, k3] = window
            && let Some(fx1) = check_fx(k1.as_ref(), k2.as_ref(), k3.as_ref())
        {
            // 与Python版本保持一致：过滤重复的相同标记分型
            // 默认情况下，fxs本身是顶底交替的，但是对于一些特殊情况下不是这样; 临时强制要求fxs序列顶底交替
            if !fxs.is_empty() && fx1.mark == fxs.last().unwrap().mark {
                eprintln!(
                    "check_fxs错误: {}，{:?}，{:?}",
                    k2.as_ref().dt,
                    fx1.mark,
                    fxs.last().unwrap().mark
                );
            } else {
                fxs.push(fx1);
            }
        }
    }
    fxs
}

///    查找分型
///
///    函数计算逻辑：
///
///    1. 如果第二个`NewBar`对象的最高价和最低价都高于第一个和第三个`NewBar`对象的对应价格，那么它被认为是顶分型（G）。
///       在这种情况下，函数会创建一个新的`FX`对象，其标记为`Mark.G`，并将其赋值给`fx`。
///
///    2. 如果第二个`NewBar`对象的最高价和最低价都低于第一个和第三个`NewBar`对象的对应价格，那么它被认为是底分型（D）。
///       在这种情况下，函数会创建一个新的`FX`对象，其标记为`Mark.D`，并将其赋值给`fx`。
///
///    3. 函数最后返回`fx`，如果没有找到分型，`fx`将为`None`。
///
///    :param k1: 第一个`NewBar`对象
///    :param k2: 第二个`NewBar`对象
///    :param k3: 第三个`NewBar`对象
///    :return: `FX`对象或`None`
pub fn check_fx(k1: &NewBar, k2: &NewBar, k3: &NewBar) -> Option<FX> {
    // 顶分型判断
    if k1.high < k2.high && k2.high > k3.high && k1.low < k2.low && k2.low > k3.low {
        return Some(
            FXBuilder::default()
                .symbol(k1.symbol.clone())
                .dt(k2.dt)
                .mark(Mark::G)
                .high(k2.high)
                .low(k2.low)
                .fx(k2.high)
                .elements(vec![k1.clone(), k2.clone(), k3.clone()])
                .build()
                .unwrap(),
        );
    }

    // 底分型判断
    if k1.low > k2.low && k2.low < k3.low && k1.high > k2.high && k2.high < k3.high {
        return Some(
            FXBuilder::default()
                .symbol(k1.symbol.clone())
                .dt(k2.dt)
                .mark(Mark::D)
                .high(k2.high)
                .low(k2.low)
                .fx(k2.low)
                .elements(vec![k1.clone(), k2.clone(), k3.clone()])
                .build()
                .unwrap(),
        );
    }

    None
}

///    输入一串无包含关系K线，查找其中的一笔
///
///    :param bars: 无包含关系K线列表
///    :return:
pub fn check_bi<B>(
    bars: &[B],
    min_bi_len: usize,
    bi_algo: crate::analyze::BiAlgo,
) -> (Option<BI>, &[B])
where
    B: AsRef<NewBar>,
{
    let fxs = check_fxs(bars);
    if fxs.len() < 2 {
        return (None, bars);
    }

    let fx_a = &fxs[0];
    let (direction, fx_b) = match fx_a.mark {
        Mark::D => {
            // 对齐 Python max(..., key=fx.high):
            // 仅当更高时替换；并列时保留首次出现的候选。
            let mut fx_b: Option<&FX> = None;
            for x in fxs
                .iter()
                .filter(|x| x.mark == Mark::G && x.dt > fx_a.dt && x.fx > fx_a.fx)
            {
                match fx_b {
                    None => fx_b = Some(x),
                    Some(best) if x.high > best.high => fx_b = Some(x),
                    _ => {}
                }
            }
            let fx_b = fx_b.cloned();
            (Direction::Up, fx_b)
        }
        Mark::G => {
            // 对齐 Python min(..., key=fx.low):
            // 仅当更低时替换；并列时保留首次出现的候选。
            let mut fx_b: Option<&FX> = None;
            for x in fxs
                .iter()
                .filter(|x| x.mark == Mark::D && x.dt > fx_a.dt && x.fx < fx_a.fx)
            {
                match fx_b {
                    None => fx_b = Some(x),
                    Some(best) if x.low < best.low => fx_b = Some(x),
                    _ => {}
                }
            }
            let fx_b = fx_b.cloned();
            (Direction::Down, fx_b)
        }
    };

    let fx_b = match fx_b {
        Some(fx) => fx,
        None => return (None, bars),
    };

    // 确定bars_a的起始和结束索引
    let start_dt = fx_a.elements[0].dt;
    let end_dt = fx_b.elements[2].dt;

    let start_idx = bars.partition_point(|bar| bar.as_ref().dt < start_dt);
    let end_idx = bars.partition_point(|bar| bar.as_ref().dt <= end_dt);
    if start_idx >= end_idx {
        return (None, bars);
    }

    let bars_a = &bars[start_idx..end_idx];

    // 确定剩余bars_b的起始索引（基于fx_b.elements[0].dt）
    let new_start_dt = fx_b.elements[0].dt;
    let new_start_idx = bars.partition_point(|bar| bar.as_ref().dt < new_start_dt);
    let bars_b = &bars[new_start_idx..];

    // 判断包含关系
    let ab_include = (fx_a.high > fx_b.high && fx_a.low < fx_b.low)
        || (fx_a.high < fx_b.high && fx_a.low > fx_b.low);

    // 老笔口径（BiAlgo::Classic）：两端分型不共用K线且极值K之间至少
    // 1 根独立K线——可计算判定为 fx_b 首根与 fx_a 末根的序列间隔 >= 2
    // （间隔 0=共用、1=相邻无独立K、>=2=至少 1 根独立K）。
    let classic_gap_ok = match bi_algo {
        crate::analyze::BiAlgo::New => true,
        crate::analyze::BiAlgo::Classic => {
            let tail_dt = fx_a.elements[2].dt;
            let head_dt = fx_b.elements[0].dt;
            let i_tail = bars.partition_point(|b| b.as_ref().dt <= tail_dt); // idx(e2)+1
            let i_head = bars.partition_point(|b| b.as_ref().dt < head_dt); // idx(e0)
            // 间隔槽位 = i_head - i_tail：0=共用、1=相邻无独立K、>=2=至少 1 根独立K
            i_head > i_tail
        }
    };

    // 检查成笔条件
    if !ab_include && bars_a.len() >= min_bi_len && classic_gap_ok {
        let fxs_filtered: Vec<_> = fxs
            .iter()
            .filter(|x| x.dt >= start_dt && x.dt <= end_dt)
            .cloned()
            .collect();

        let bi = BIBuilder::default()
            .symbol(fx_a.symbol.clone())
            .fx_a(fx_a.clone())
            .fx_b(fx_b.clone())
            .fxs(fxs_filtered)
            .direction(direction)
            .bars(
                bars_a
                    .iter()
                    .map(|b| b.as_ref().to_owned())
                    .collect::<Vec<NewBar>>(),
            )
            .build()
            .unwrap();

        (Some(bi), bars_b)
    } else {
        (None, bars)
    }
}

/// # 格式化标准K线数据为 CZSC 标准数据结构 RawBar 列表
///
/// ## 参数
///
/// * `df` - 标准K线数据，DataFrame结构。每一行包含以下字段：
///     - `dt`: 时间
///     - `symbol`: 股票代码
///     - `open`: 开盘价
///     - `close`: 收盘价
///     - `high`: 最高价
///     - `low`: 最低价
///     - `vol`: 成交量
///     - `amount`: 成交金额
///
/// * `freq` - K线级别
///
/// ## 返回值
/// 返回一个 `RawBar` 列表，表示格式化后的K线数据。
///
/// ## 示例
/// ```ignore
/// let df = // 创建 DataFrame 示例数据;
/// let freq = Freq::D;  // K线级别
/// let result = format_standard_kline(df, freq);
/// ```
///
pub fn format_standard_kline(df: DataFrame, freq: Freq) -> Result<Vec<RawBar>, AnalyzeErorr> {
    // 获取各列的 Series 引用
    let symbol_col = df.column("symbol")?.str()?;
    let dt_col = df.column("dt")?.datetime()?;
    let open_col = df.column("open")?.f64()?;
    let close_col = df.column("close")?.f64()?;
    let high_col = df.column("high")?.f64()?;
    let low_col = df.column("low")?.f64()?;
    let vol_col = df.column("vol")?.f64()?;
    let amount_col = df.column("amount")?.f64()?;

    // 获取时间单位信息
    let time_unit = dt_col.time_unit();

    let len = df.height();
    let mut bars = Vec::with_capacity(len);
    for i in 0..len {
        // 时间戳数值
        let ts = dt_col.phys.get(i).unwrap();
        // 根据时间单位转换为纳秒
        let ns = match time_unit {
            TimeUnit::Milliseconds => ts * 1_000_000,
            TimeUnit::Microseconds => ts * 1_000,
            TimeUnit::Nanoseconds => ts,
        };
        let dt_utc = DateTime::<Utc>::from_timestamp_nanos(ns);

        // TODO 是否检查df有没有Nan?
        let bar = RawBarBuilder::default()
            .symbol(symbol_col.get(i).unwrap_or(""))
            .id(i as i32)
            .dt(dt_utc)
            .freq(freq)
            .open(open_col.get(i).unwrap())
            .close(close_col.get(i).unwrap())
            .high(high_col.get(i).unwrap())
            .low(low_col.get(i).unwrap())
            .vol(vol_col.get(i).unwrap())
            .amount(amount_col.get(i).unwrap())
            .build()
            .context("Failed to create raw bar")?;

        bars.push(bar);
    }

    Ok(bars)
}
