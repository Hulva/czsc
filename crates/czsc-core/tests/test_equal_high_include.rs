//! 优化 #5 —— 等高盲区回归测试。
//!
//! 盲区（继承自 Python 版，utils.rs remove_include）：`k1.high == k2.high`
//! 时直接跳过包含处理——平顶/平底处 k2/k3 即使有包含关系也不合并，包含
//! 关系泄漏进分型判定，假分型假笔由此漏入。等高位置恰是 A 股最情绪化处
//! （平顶试盘/一字板附近），规则失灵后果严重。
//!
//! 修复口径（最小侵入）：
//! - 等高且 k1.low < k2.low → Up（平顶但低点抬升，向上趋势中）
//! - 等高且 k1.low > k2.low → Down（平顶且低点下降，向下趋势中）
//! - 完全等价（high、low 全等）→ 保持跳过（k2 无新极值，无趋势信息；
//!   残留边界在实现注释中明确）
//!
//! 非等高路径（k1.high < / > k2.high）行为零变化。

use std::sync::Arc;

use chrono::{TimeZone, Utc};
use czsc_core::analyze::utils::remove_include;
use czsc_core::objects::bar::{NewBar, NewBarBuilder, RawBar, RawBarBuilder};
use czsc_core::objects::freq::Freq;

fn nb(ts: i64, high: f64, low: f64) -> NewBar {
    NewBarBuilder::default()
        .symbol(Arc::<str>::from("000001"))
        .dt(Utc.timestamp_opt(ts * 1800, 0).unwrap())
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

fn rb(ts: i64, high: f64, low: f64) -> RawBar {
    RawBarBuilder::default()
        .symbol(Arc::<str>::from("000001"))
        .dt(Utc.timestamp_opt(ts * 1800, 0).unwrap())
        .freq(Freq::F30)
        .id(ts as i32)
        .open((high + low) / 2.0)
        .close((high + low) / 2.0)
        .high(high)
        .low(low)
        .vol(100.0)
        .amount(100.0 * (high + low) / 2.0)
        .build()
        .unwrap()
}

#[test]
fn equal_high_rising_low_merges_as_up() {
    // 平顶 + 低点抬升 = 向上趋势中的包含（k2 被 k3 外包）
    let k1 = nb(1, 12.0, 8.0);
    let k2 = nb(2, 12.0, 9.0); // 等高、低点抬升 → 期望 Up
    let k3 = rb(3, 12.5, 8.5); // k2 ⊂ k3 → 有包含关系
    let (merged, k4) = remove_include(&k1, &k2, k3).unwrap();
    assert!(
        merged,
        "平顶等高+低点抬升的包含关系必须被处理（此前等高直接跳过=盲区）"
    );
    // Up 合并：取高高、低低
    assert!((k4.high - 12.5).abs() < 1e-9, "Up 合并高点应取 max=12.5");
    assert!((k4.low - 9.0).abs() < 1e-9, "Up 合并低点应取 max=9.0");
}

#[test]
fn equal_high_falling_low_merges_as_down() {
    // 平顶 + 低点下降 = 向下趋势中的包含
    let k1 = nb(1, 12.0, 9.0);
    let k2 = nb(2, 12.0, 8.0); // 等高、低点下降 → 期望 Down
    let k3 = rb(3, 12.5, 7.5); // k2 ⊂ k3
    let (merged, k4) = remove_include(&k1, &k2, k3).unwrap();
    assert!(merged, "平顶等高+低点下降的包含关系必须被处理");
    // Down 合并：取低高、低低
    assert!((k4.high - 12.0).abs() < 1e-9, "Down 合并高点应取 min=12.0");
    assert!((k4.low - 7.5).abs() < 1e-9, "Down 合并低点应取 min=7.5");
}

#[test]
fn identical_high_low_still_skips() {
    // 完全等价K线（high、low 全等）：无趋势信息、k2 无新极值——保持原有
    // 跳过行为（文档化残留边界，非本次修复范围）
    let k1 = nb(1, 12.0, 8.0);
    let k2 = nb(2, 12.0, 8.0);
    let k3 = rb(3, 12.0, 8.0);
    let (merged, _) = remove_include(&k1, &k2, k3).unwrap();
    assert!(!merged, "完全等价K线保持跳过（残留边界）");
}

#[test]
fn non_equal_high_behavior_unchanged() {
    // 非等高路径（原有行为锁定）：k1.high < k2.high → Up
    let k1 = nb(1, 11.0, 8.0);
    let k2 = nb(2, 12.0, 9.0);
    let k3 = rb(3, 12.5, 8.5);
    let (merged, k4) = remove_include(&k1, &k2, k3).unwrap();
    assert!(merged, "常规 Up 包含仍应合并");
    assert!((k4.high - 12.5).abs() < 1e-9);
    assert!((k4.low - 9.0).abs() < 1e-9);

    // k1.high > k2.high → Down
    let k1 = nb(1, 12.5, 8.0);
    let k2 = nb(2, 12.0, 8.5);
    let k3 = rb(3, 12.3, 8.2); // k3 ⊂ k2
    let (merged, k4) = remove_include(&k1, &k2, k3).unwrap();
    assert!(merged, "常规 Down 包含仍应合并");
    assert!((k4.high - 12.0).abs() < 1e-9, "Down 高点取 min");
    assert!((k4.low - 8.2).abs() < 1e-9, "Down 低点取 min");
}

#[test]
fn equal_high_without_inclusion_still_no_merge() {
    // 等高但 k2/k3 无包含关系 → 不合并（合并判定独立于方向判定）
    let k1 = nb(1, 12.0, 8.0);
    let k2 = nb(2, 12.0, 9.0);
    let k3 = rb(3, 13.0, 11.0); // k2 与 k3 无包含（低点高于 k2.low，高点高于 k2.high）
    let (merged, _) = remove_include(&k1, &k2, k3).unwrap();
    assert!(!merged, "无包含关系时不得合并");
}
