//! 段级一买（T1）信号——HULV-88 门2，A 路线（chan.py seg-bsp1 规则移植）。
//!
//! ## 口径（chan.py `BuySellPoint/BSPointList.py` 段版默认配置移植）
//!
//! 1. **结构层级**：输入 = #6 `build_xd_list` 的段序列（XD）；在 XD 上以与 #6
//!    同构的特征序列法再做一层分段（段段），尾部未确认不输出（与 #6 哲学一致，
//!    最少 7 段成段段）；
//! 2. **段中枢**（XdZs，镜像 chan.py `ZSList` normal 算法，one_bi_zs=False）：
//!    段段内**反向段**中，相邻两条区间重叠（`min(高)>max(低)`）即成中枢种子
//!    （种子首段索引必须 > 0，禁止首段就是中枢起点）；种子区间固定，后续反向段
//!    与中枢区间有重叠即并入（`try_add_to_end`，仅在中枢刚形成后 free 清空时
//!    尝试）；相邻中枢区间重叠即合并（`zs_combine_mode="zs"`，取区间并集）；
//!    同向段跳过；每段段首条反向段直接进 free（`add_zs_from_bi_range` 首笔规则）；
//! 3. **T1 条件**（默认配置 `divergence_rate=0.9 / min_zs_cnt=1 / bs1_peak=true /
//!    macd_algo="slope"`，`treat_bsp1` 路径）：
//!    - 段段的最后段中枢非一线中枢（构造保证 ≥2 成员）；
//!    - 尾部关系：中枢出段存在且索引 ≥ 段段末段索引，或中枢末成员索引 ≥ 末段索引；
//!    - 跨度：末段索引 − 进段索引 > 2；
//!    - **峰值门**（bs1_peak，对 `zs.bi_out` = 末成员后一线）：出段存在，且是
//!      中枢内（索引 ≤ 末段）所有成员的极值（买：出段向下且无成员低点更低）；
//!    - **背驰**（slope，对 `seg.end_bi` = 段末线）：末段破中枢区间（向下段
//!      low < 中枢 low），且出段 slope ≤ 0.9 × 进段 slope；进段 = 中枢首成员的
//!      前一段；
//!    - 事件 = 离开段（段段末段）；买点 = 末段方向向下；T1P（盘整背驰）路径不在本实现范围；
//! 4. **虚段段评估**（密度主来源）：镜像 `cal_seg_bs1point` 对
//!     `seg_list[last_sure_seg_idx:]` 含虚段的迭代——最后确认段段之后的尾部
//!     按虚段段评估（方向 = 尾部首线，离开线 = 尾部最后一条同向线）。首次出现
//!     事件大多产自未确认结构、后续随结构演化消失，与 chan.py 96-97% 的信号
//!     消失率同构，属口径而非缺陷；
//! 5. **slope 度量**：`(段高−段低)/段高/段跨度`——chan.py `CSeg.Cal_MACD_slope`
//!    端点等价式（向上除以终点高、向下除以起点高，两者皆 = 段高）。
//!
//! ## 文档化偏差（A 路线接受，验收 = 质量对等而非事件对账）
//!
//! - 分段算法：本 fork #6 最小特征序列（无缺口二次确认、无破段起点快速路径，
//!   接受早期确认）vs chan.py `SegListChan`（虚段状态机）——端点重合实测 ~32%，
//!   事件级对账不可达 ≥95%（预检 2026-12-04，10 股）；虚段段的相位同样错位，
//!   事件日期与 chan.py 系统性不同，密度可比；
//! - 中枢构造按段段隔离（fresh start），chan.py 的 `ZSList` 全局状态允许跨段
//!   吸收成员（update/try_add_to_end 流入下一段）——本实现成员更保守；
//! - slope 跨度用**原始K线数**（末笔末K id − 首笔首K id + 1），chan.py 用合并K线
//!   索引——单位不同导致背驰率数值有偏，同侧可比；
//! - 评估粒度为笔级（bi 变化触发重算），chan.py 为 K 线级——笔内破位/背驰
//!   条件本实现晚 1-3 日确认（fdate 保守偏晚）；
//! - 区间重叠判定取闭区间（≥/≤）。

use crate::objects::direction::Direction;
use crate::objects::seg_bsp::SegBSP;
use crate::objects::xd::XD;

/// 段级背驰率阈值（chan.py 默认 divergence_rate=0.9）
const DIVERGENCE_RATE: f64 = 0.9;
/// 跨度门（chan.py: end_bi.idx - bi_in.idx > 2）
const MIN_SPAN_LINES: i64 = 2;

/// 段中枢（内部结构；区间 = 成员段区间交集的种子值，峰 = 成员极值）
#[derive(Debug, Clone)]
struct XdZs {
    /// 成员段索引（全局 XD 索引，递增）
    members: Vec<usize>,
    /// 中枢区间下沿 = max(种子成员低)（种子后固定，合并时取并集）
    low: f64,
    /// 中枢区间上沿 = min(种子成员高)
    high: f64,
    peak_low: f64,
    peak_high: f64,
}

impl XdZs {
    fn new(a: usize, b: usize, xa: &XD, xb: &XD) -> Self {
        XdZs {
            members: vec![a, b],
            low: xa.low.max(xb.low),
            high: xa.high.min(xb.high),
            peak_low: xa.low.min(xb.low),
            peak_high: xa.high.max(xb.high),
        }
    }

    /// 反向段并入中枢（in_range = 区间重叠即并入；镜像 try_add_to_end）。
    fn try_add(&mut self, k: usize, x: &XD) -> bool {
        if !(x.high >= self.low && x.low <= self.high) {
            return false;
        }
        self.members.push(k);
        self.peak_low = self.peak_low.min(x.low);
        self.peak_high = self.peak_high.max(x.high);
        true
    }

    /// 相邻中枢合并（zs_combine_mode="zs"：区间重叠 → 并集；同段段内才可能相邻）。
    fn combine_from(&mut self, other: &XdZs) -> bool {
        if !(self.low <= other.high && other.low <= self.high) {
            return false;
        }
        self.low = self.low.min(other.low);
        self.high = self.high.max(other.high);
        self.peak_low = self.peak_low.min(other.peak_low);
        self.peak_high = self.peak_high.max(other.peak_high);
        self.members.extend_from_slice(&other.members);
        true
    }
}

/// 在段序列上做特征序列分段，返回各段段的 (起始段索引, 结束段索引)。
/// 与 `analyze::segment::build_xd_list` 同构（算法复制以避免改动 #6 已验证代码）；
/// 元素区间 = [段低, 段高]。
fn build_segseg_ranges(xds: &[XD]) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    if xds.len() < 7 {
        return ranges;
    }
    let mut i = 0usize;
    while i + 6 < xds.len() {
        let dir = xds[i].direction;
        let end = match find_segseg_end(xds, i, dir) {
            Some(e) => e,
            None => break, // 尾部无确认分型，候选段段不输出
        };
        ranges.push((i, end));
        i = end + 1;
    }
    ranges
}

/// 在 xds[i..] 中寻找段段（方向 dir）的结束段索引（同 `find_xd_end` 的 XD 版）。
fn find_segseg_end(xds: &[XD], i: usize, dir: Direction) -> Option<usize> {
    let mut merged: Vec<(f64, f64, usize)> = Vec::new();
    let mut k = i + 1;
    while k < xds.len() {
        if xds[k].direction != dir {
            let e = (xds[k].high, xds[k].low, k);
            match merged.last_mut() {
                Some(last) => {
                    let (lh, ll, anchor) = *last;
                    let include = (lh >= e.0 && ll <= e.1) || (lh <= e.0 && ll >= e.1);
                    if include {
                        let (h, l) = match dir {
                            Direction::Up => (lh.max(e.0), ll.max(e.1)),
                            Direction::Down => (lh.min(e.0), ll.min(e.1)),
                        };
                        *last = (h, l, anchor);
                    } else {
                        merged.push(e);
                    }
                }
                None => merged.push(e),
            }
        }
        k += 1;
    }

    for w in merged.windows(3) {
        let (h1, _l1, _a1) = w[0];
        let (h2, l2, a2) = w[1];
        let (h3, l3, _a3) = w[2];
        let hit = match dir {
            Direction::Up => h2 > h1 && h2 > h3,
            Direction::Down => l2 < w[0].1 && l2 < l3,
        };
        if hit {
            let end = a2.saturating_sub(1);
            if end >= i + 2 {
                return Some(end);
            }
        }
    }
    None
}

/// 段段内构造段中枢序列（镜像 chan.py `ZSList.cal_bi_zs` normal 路径）。
fn build_xd_zs(xds: &[XD], start: usize, end: usize, seg_dir: Direction) -> Vec<XdZs> {
    let mut zs_list: Vec<XdZs> = Vec::new();
    let mut free: Vec<usize> = Vec::new();
    for k in start..=end {
        if xds[k].direction == seg_dir {
            continue; // 同向段跳过（add_zs_from_bi_range）
        }
        // 仅 free 为空（中枢刚形成后）时尝试并入上一中枢（update() 语义）
        if free.is_empty()
            && let Some(zs) = zs_list.last_mut()
            && zs.try_add(k, &xds[k])
        {
            try_combine(&mut zs_list);
            continue;
        }
        free.push(k);
        // try_construct_zs（normal + one_bi_zs=False）：相邻两条 free 反向段重叠即成中枢
        if free.len() >= 2 {
            let a = free[free.len() - 2];
            let b = *free.last().unwrap();
            if a > 0 {
                // 禁止首段就是中枢起点（begin_bi.idx > 0）
                let hh = xds[a].high.min(xds[b].high);
                let ll = xds[a].low.max(xds[b].low);
                if hh > ll {
                    zs_list.push(XdZs::new(a, b, &xds[a], &xds[b]));
                    free.clear();
                    try_combine(&mut zs_list);
                }
            }
        }
    }
    zs_list
}

/// 相邻中枢区间重叠即合并（while 级联，镜像 try_combine）。
fn try_combine(zs_list: &mut Vec<XdZs>) {
    while zs_list.len() >= 2 {
        let n = zs_list.len();
        let (prev, last) = zs_list.split_at_mut(n - 1);
        if prev.last_mut().unwrap().combine_from(&last[0]) {
            zs_list.pop();
        } else {
            break;
        }
    }
}

/// 段 slope = (段高−段低)/段高/段跨度（chan.py CSeg.Cal_MACD_slope 端点等价式）。
/// 跨度 = 原始K线数；无K线信息（测试夹具）时退化为笔数。
fn xd_slope(x: &XD) -> f64 {
    let span = match (
        x.bis.first().and_then(|b| b.bars.first()).map(|b| b.id),
        x.bis.last().and_then(|b| b.bars.last()).map(|b| b.id),
    ) {
        (Some(a), Some(b)) if b >= a => (b - a + 1) as f64,
        _ => x.bis.len().max(1) as f64,
    };
    (x.high - x.low) / x.high / span
}

/// 单个段段（或虚段段）的 T1 评估：镜像 `cal_single_bs1point` + `treat_bsp1`。
/// `end` = 离开线（当前极值线）索引；返回 None = 任一门失败。
fn eval_segseg_t1(xds: &[XD], start: usize, end: usize) -> Option<SegBSP> {
    let seg_dir = xds[start].direction;
    let zs_list = build_xd_zs(xds, start, end, seg_dir);
    let last_zs = zs_list.last()?; // cal_single_bs1point: len(zs_lst) > 0
    let members_last = *last_zs.members.last().unwrap();
    let bi_in_idx = last_zs.members[0].checked_sub(1)?; // 构造保证 members[0] >= 1
    // 尾部关系：出段 ≥ 末段 或 中枢末成员 ≥ 末段
    let bi_out_idx = members_last + 1;
    let bi_out = xds.get(bi_out_idx);
    let tail_ok = (bi_out.is_some() && bi_out_idx >= end) || members_last >= end;
    if !tail_ok {
        return None;
    }
    // 跨度门：end - bi_in_idx > 2
    if (end as i64 - bi_in_idx as i64) <= MIN_SPAN_LINES {
        return None;
    }
    // 峰值门（bs1_peak）：出段存在，且是中枢内（idx ≤ end）成员的极值
    let out_line = bi_out?; // out_bi_is_peak: bi_out is None → False
    let out_down = out_line.direction == Direction::Down;
    for &m in &last_zs.members {
        if m > end {
            break;
        }
        if out_down && xds[m].low < out_line.low {
            return None;
        }
        if !out_down && xds[m].high > out_line.high {
            return None;
        }
    }
    // 背驰：末段破中枢区间（end_bi_break，按末段方向）
    let end_line = &xds[end];
    let end_break = match end_line.direction {
        Direction::Down => end_line.low < last_zs.low,
        Direction::Up => end_line.high > last_zs.high,
    };
    if !end_break {
        return None;
    }
    let in_metric = xd_slope(&xds[bi_in_idx]);
    let out_metric = xd_slope(end_line);
    if out_metric > DIVERGENCE_RATE * in_metric {
        return None;
    }
    Some(SegBSP {
        dt: end_line.edt,
        seg_sdt: end_line.sdt,
        is_buy: end_line.direction == Direction::Down,
        divergence_rate: out_metric / (in_metric + 1e-7),
        zs_low: last_zs.low,
        zs_high: last_zs.high,
    })
}

/// 段级一买（T1）检测：确认段段逐个评估 + 尾部**虚段段**评估。
///
/// 虚段段 = 最后确认段段之后的尾部 [tail_start..N)：方向取尾部首线，
/// 离开线 = 尾部最后一条同向线（当前极值线）。镜像 chan.py
/// `cal_seg_bs1point` 对 `seg_list[last_sure_seg_idx:]`（含虚段）的评估——
/// 这是事件密度的主体来源（首次出现事件大多产自未确认结构，后续随结构
/// 演化消失，属正常现象而非信号缺陷）。
///
/// 事件身份键 = (离开段 sdt, 离开段 edt)；重放侧用差集检测首次出现。
/// 离开线延伸（极值刷新）会更新 edt → 以新键重发，与 chan.py 按笔末端
/// kdate 漂移重发的语义同构。
pub fn detect_seg_bsp1(xds: &[XD]) -> Vec<SegBSP> {
    let ranges = build_segseg_ranges(xds);
    let mut out = Vec::new();
    for &(start, end) in &ranges {
        if let Some(e) = eval_segseg_t1(xds, start, end) {
            out.push(e);
        }
    }
    // 虚段段评估（密度主来源）
    let tail_start = ranges.last().map(|r| r.1 + 1).unwrap_or(0);
    if tail_start < xds.len() {
        let dir = xds[tail_start].direction;
        // 离开线 = 尾部最后一条同向线（当前极值线；chan.py 虚段 end_bi）
        if let Some(end) = (tail_start..xds.len())
            .rev()
            .find(|&j| xds[j].direction == dir)
        {
            if let Some(e) = eval_segseg_t1(xds, tail_start, end) {
                out.push(e);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::objects::xd::XDBuilder;
    use chrono::{TimeZone, Utc};

    fn ts(day: i64) -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_704_067_200 + day * 86_400, 0).unwrap()
    }

    /// 手造 XD（bis 为空 → slope 退化为 (高−低)/高）。turning = 共享转折点价格序列。
    fn xds_from_turning(turning: &[f64]) -> Vec<XD> {
        let mut out = Vec::new();
        for i in 0..turning.len() - 1 {
            let a = turning[i];
            let b = turning[i + 1];
            let dir = if b >= a {
                Direction::Up
            } else {
                Direction::Down
            };
            out.push(
                XDBuilder::default()
                    .symbol("000001".to_string())
                    .bis(Vec::new())
                    .sdt(ts(i as i64 * 10))
                    .edt(ts(i as i64 * 10 + 10))
                    .direction(dir)
                    .high(a.max(b))
                    .low(a.min(b))
                    .build()
                    .unwrap(),
            );
        }
        out
    }

    /// T1 正例骨架：下跌段段，中枢 {1,3,5}，末段 [95,87] 破中枢且 slope 背驰。
    /// 转折点：100 90 96 91 98 89 95 87 93 88 94
    const T1_POS: &[f64] = &[
        100.0, 90.0, 96.0, 91.0, 98.0, 89.0, 95.0, 87.0, 93.0, 88.0, 94.0,
    ];

    #[test]
    fn segseg_ranges_zigzag() {
        // 10 段锯齿 → 段段 [0..6] 确认（特征底分型锚定第 7 段），尾部 [7..] 未确认不输出
        let xds = xds_from_turning(T1_POS);
        let ranges = build_segseg_ranges(&xds);
        assert_eq!(ranges, vec![(0usize, 6usize)]);
        assert_eq!(xds[ranges[0].0].direction, Direction::Down);
    }

    #[test]
    fn segseg_too_short() {
        assert!(
            build_segseg_ranges(&xds_from_turning(&[
                100.0, 90.0, 96.0, 91.0, 98.0, 89.0, 95.0
            ]))
            .is_empty()
        );
    }

    #[test]
    fn xd_zs_construction() {
        let xds = xds_from_turning(T1_POS);
        // 段段 [0..6]（Down）：反向段 = Up 段 1/3/5；1∩3 成种，5 并入
        let zs = build_xd_zs(&xds, 0, 6, Direction::Down);
        assert_eq!(zs.len(), 1);
        assert_eq!(zs[0].members, vec![1usize, 3usize, 5usize]);
        assert!((zs[0].low - 91.0).abs() < 1e-9, "low={}", zs[0].low);
        assert!((zs[0].high - 96.0).abs() < 1e-9, "high={}", zs[0].high);
        assert!((zs[0].peak_low - 89.0).abs() < 1e-9);
    }

    #[test]
    fn t1_buy_positive() {
        let xds = xds_from_turning(T1_POS);
        let evs = detect_seg_bsp1(&xds);
        assert_eq!(evs.len(), 1, "events={:?}", evs);
        let e = &evs[0];
        assert!(e.is_buy);
        // 末段 slope=(95-87)/95=0.0842 ≤ 0.9×进段 slope=(100-90)/100=0.1 → 背驰
        assert!(e.divergence_rate < 0.9, "rate={}", e.divergence_rate);
        assert!((e.zs_low - 91.0).abs() < 1e-9);
        assert_eq!(e.dt, ts(6 * 10 + 10));
    }

    #[test]
    fn t1_divergence_fail_no_event() {
        // 末段 [95,83]：破中枢且为峰值，但 slope=12/95=0.126 > 0.9×0.1 → 不背驰
        let mut turning = T1_POS.to_vec();
        turning[7] = 83.0; // p7: 87 → 83（末段更深、不背驰）
        let xds = xds_from_turning(&turning);
        assert!(detect_seg_bsp1(&xds).is_empty());
    }

    #[test]
    fn t1_no_zs_no_event() {
        // 反向段两两不重叠 → 无中枢 → 无事件
        let xds = xds_from_turning(&[
            100.0, 90.0, 96.0, 70.0, 98.0, 65.0, 95.0, 87.0, 93.0, 88.0, 94.0,
        ]);
        assert!(detect_seg_bsp1(&xds).is_empty());
    }

    #[test]
    fn t1_virtual_segseg_positive() {
        // 截断到离开线为止：无确认段段（特征序列不足无分型），
        // 但尾部虚段段满足全部门 → 事件在离开线 xd6 [95,87] 上触发
        let xds = xds_from_turning(&[100.0, 90.0, 96.0, 91.0, 98.0, 89.0, 95.0, 87.0]);
        assert!(build_segseg_ranges(&xds).is_empty());
        let evs = detect_seg_bsp1(&xds);
        assert_eq!(evs.len(), 1, "events={:?}", evs);
        let e = &evs[0];
        assert!(e.is_buy);
        assert_eq!(e.dt, ts(6 * 10 + 10));
        assert!(e.divergence_rate < 0.9, "rate={}", e.divergence_rate);
        assert!((e.zs_low - 91.0).abs() < 1e-9);
    }

    #[test]
    fn t1_virtual_no_break_no_event() {
        // 尾部离开线 [95,92] 未破中枢下沿 91 → 无事件
        let xds = xds_from_turning(&[100.0, 90.0, 96.0, 91.0, 98.0, 89.0, 95.0, 92.0]);
        assert!(detect_seg_bsp1(&xds).is_empty());
    }
}
