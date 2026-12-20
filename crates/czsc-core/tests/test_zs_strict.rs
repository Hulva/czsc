//! R1 —— 严格中枢序列（get_zs_seq_strict）回归测试。
//!
//! 根因（#8 实测）：`get_zs_seq` 合并条件是「与 [zd, zg] 有交集」，从区间内
//! 起步、终点创出新高/新低的离开笔会被并入成员——真实日线 77% 中枢找不到
//! "中枢后一笔"。strict 版裁掉尾部创出剩余集合新极值的成员：
//! 1. 尾部离开笔被裁；zg/zd（前三笔定义集）不变；gg/dd 随裁剪收缩；
//! 2. 内部震荡成员（未创出新极值的尾笔）不裁；
//! 3. 定义集保护：成员 ≤3 条时永不裁；
//! 4. 连续多笔离开腿可逐笔裁；
//! 5. 完全脱离区间的笔（原版开种子）两边一致——本来就不在成员里。

use std::sync::Arc;

use chrono::{TimeZone, Utc};
use czsc_core::analyze::utils::{get_zs_seq, get_zs_seq_strict};
use czsc_core::objects::bar::{NewBar, NewBarBuilder};
use czsc_core::objects::bi::{BI, BIBuilder};
use czsc_core::objects::direction::Direction;
use czsc_core::objects::freq::Freq;
use czsc_core::objects::fx::{FX, FXBuilder};
use czsc_core::objects::mark::Mark;

fn nb(ts: i64, high: f64, low: f64) -> NewBar {
    NewBarBuilder::default()
        .symbol(Arc::<str>::from("000001"))
        .dt(Utc.timestamp_opt(ts, 0).unwrap())
        .freq(Freq::F30)
        .id(0)
        .open((high + low) / 2.0)
        .close((high + low) / 2.0)
        .high(high)
        .low(low)
        .vol(100.0)
        .amount(100.0 * (high + low) / 2.0)
        .elements(Vec::new())
        .build()
        .unwrap()
}

fn fx(ts: i64, mark: Mark, level: f64) -> FX {
    let k1 = nb(ts - 1800, level - 0.5, level - 1.5);
    let k2 = nb(ts, level + 0.5, level - 0.5);
    let k3 = nb(ts + 1800, level - 0.2, level - 1.0);
    let mark_clone = mark.clone();
    FXBuilder::default()
        .symbol(Arc::<str>::from("000001"))
        .dt(Utc.timestamp_opt(ts, 0).unwrap())
        .mark(mark_clone)
        .high(k2.high)
        .low(k2.low)
        .fx(if matches!(mark, Mark::G) {
            k2.high
        } else {
            k2.low
        })
        .elements(vec![k1, k2, k3])
        .build()
        .unwrap()
}

fn make_bi(
    ts_a: i64,
    mark_a: Mark,
    level_a: f64,
    ts_b: i64,
    mark_b: Mark,
    level_b: f64,
    direction: Direction,
) -> BI {
    let fx_a = fx(ts_a, mark_a, level_a);
    let fx_b = fx(ts_b, mark_b, level_b);
    let bars = vec![
        nb(ts_a, level_a + 0.5, level_a - 0.5),
        nb(
            (ts_a + ts_b) / 2,
            (level_a + level_b) / 2.0 + 0.5,
            (level_a + level_b) / 2.0 - 0.5,
        ),
        nb(ts_b, level_b + 0.5, level_b - 0.5),
    ];
    BIBuilder::default()
        .symbol(Arc::<str>::from("000001"))
        .fx_a(fx_a)
        .fx_b(fx_b.clone())
        .fxs(vec![fx_b])
        .direction(direction)
        .bars(bars)
        .build()
        .unwrap()
}

/// 前三笔成中枢（fx 包络 ±0.5：zg=9.5, zd=5.5, gg=10.5, dd=4.5），
/// 第四笔向上：起点 D@6.5（fx=6.0 > zd 有交集 → 原版并入），终点 G@11.5
/// （fx=12.0 > 前缀 gg=10.5 → 严格版判定为离开笔裁掉）。
fn bis_with_merged_departure() -> Vec<BI> {
    vec![
        make_bi(100, Mark::G, 10.0, 200, Mark::D, 5.0, Direction::Down),
        make_bi(200, Mark::D, 5.0, 300, Mark::G, 9.0, Direction::Up),
        make_bi(300, Mark::G, 9.0, 400, Mark::D, 6.0, Direction::Down),
        make_bi(400, Mark::D, 6.5, 500, Mark::G, 11.5, Direction::Up),
    ]
}

#[test]
fn strict_trims_trailing_departure() {
    let bis = bis_with_merged_departure();
    let raw = get_zs_seq(&bis);
    let strict = get_zs_seq_strict(&bis);

    // 原版：离开笔被吞（成员 4 条）
    let raw_zs = raw.iter().find(|z| z.bis.len() >= 3).expect("应有三笔中枢");
    assert_eq!(raw_zs.bis.len(), 4, "原版应吞入离开笔（4 成员）");
    assert_eq!(raw_zs.zg, 9.5);
    assert_eq!(raw_zs.zd, 5.5);

    // 严格版：裁掉离开笔（成员 3 条），zg/zd 不变，gg/dd 收缩
    let strict_zs = strict.iter().find(|z| z.bis.len() >= 3).expect("应有三笔中枢");
    assert_eq!(strict_zs.bis.len(), 3, "严格版应裁掉尾部离开笔");
    assert_eq!(strict_zs.zg, raw_zs.zg, "zg（前三笔定义集）不得被裁剪改变");
    assert_eq!(strict_zs.zd, raw_zs.zd, "zd（前三笔定义集）不得被裁剪改变");
    assert!(
        strict_zs.gg < raw_zs.gg,
        "gg 应随裁剪收缩（离开笔创新高被移除）"
    );
    assert_eq!(strict_zs.dd, raw_zs.dd, "dd 未被离开笔触及，应不变");
    assert!(
        strict_zs.edt < raw_zs.edt,
        "edt 应随裁剪前移到定义集末笔"
    );
}

#[test]
fn strict_keeps_non_extreme_trailing_member() {
    // 第四笔向下：D@8→G@9（fx 9.5→8.5？—— D@8 fx=7.5, G@9 fx=9.5）
    // low=7.5 > zd=5.5、high=9.5 <= 前缀 gg=10.5：不创新极值 → 不裁
    let mut bis = bis_with_merged_departure();
    bis[3] = make_bi(400, Mark::D, 8.0, 500, Mark::G, 9.0, Direction::Up);
    let strict = get_zs_seq_strict(&bis);
    let zs = strict.iter().find(|z| z.bis.len() >= 3).unwrap();
    assert_eq!(zs.bis.len(), 4, "未创新极值的尾笔必须保留");
}

#[test]
fn strict_never_trims_defining_three() {
    // 只有 3 笔（定义集）：即便第三笔恰好创出 dd，也不得裁
    let bis = vec![
        make_bi(100, Mark::G, 10.0, 200, Mark::D, 5.0, Direction::Down),
        make_bi(200, Mark::D, 5.0, 300, Mark::G, 9.0, Direction::Up),
        make_bi(300, Mark::G, 9.0, 400, Mark::D, 6.0, Direction::Down),
    ];
    let strict = get_zs_seq_strict(&bis);
    let zs = strict.iter().find(|z| z.bis.len() >= 3).unwrap();
    assert_eq!(zs.bis.len(), 3, "定义集（前三笔）永不裁");
}

#[test]
fn strict_trims_consecutive_departure_leg() {
    // 第四笔向上离开（D@7→G@12: low=6.5 有交集并入, high=12.5 创运行新高 →
    // 离开段起点）、第五笔向下回抽（G@10→D@9: 不创新低, 属离开走势的回抽）。
    // 语义：成员集止于最后一个创出运行极值的成员之前——离开笔与其后回抽
    // 一并出成员（#8 口径: 出段=创出 GG/DD 的极值笔, 其后属离开走势）。
    let mut bis = bis_with_merged_departure();
    bis[3] = make_bi(400, Mark::D, 7.0, 500, Mark::G, 12.0, Direction::Up);
    bis.push(make_bi(500, Mark::G, 10.0, 600, Mark::D, 9.0, Direction::Down));
    let strict = get_zs_seq_strict(&bis);
    let zs = strict.iter().find(|z| z.bis.len() >= 3).unwrap();
    assert_eq!(zs.bis.len(), 3, "离开笔与其后回抽一并出成员");
    assert_eq!(zs.zg, 9.5, "zg 不变");
    assert_eq!(zs.gg, 10.5, "gg 回到定义集极值");
}
