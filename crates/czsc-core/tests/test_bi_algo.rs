//! 优化 #7 —— 笔口径参数化（BiAlgo）回归测试。
//!
//! 老笔（Classic）= 新笔条件之上追加「两端分型不共用K线且极值K之间
//! 至少 1 根独立K线」，可计算判定 `idx(fx_b.e0) - idx(fx_a.e2) >= 2`
//! （间隔 0=共用、1=相邻无独立K、>=2=有独立K）。
//!
//! 形态构造（去包含后 NewBar 序列，dt 以 1800s 步进）：
//! - 底分型 [K0,K1,K2]（K1 低点极值）、顶分型 [K2',K3,K4] 或 [K3,K4,K5]

use std::sync::Arc;

use chrono::{TimeZone, Utc};
use czsc_core::analyze::BiAlgo;
use czsc_core::analyze::utils::check_bi;
use czsc_core::objects::bar::{NewBar, NewBarBuilder};
use czsc_core::objects::freq::Freq;
use czsc_core::objects::mark::Mark;

fn nb(i: usize, high: f64, low: f64) -> NewBar {
    NewBarBuilder::default()
        .symbol(Arc::<str>::from("000001"))
        .dt(Utc
            .timestamp_opt(1_704_067_200 + (i as i64) * 1800, 0)
            .unwrap())
        .freq(Freq::F30)
        .id(i as i32)
        .open((high + low) / 2.0)
        .close((high + low) / 2.0)
        .high(high)
        .low(low)
        .vol(100.0)
        .amount((high + low) / 2.0 * 100.0)
        .elements(Vec::new())
        .build()
        .unwrap()
}

/// 底分型[0,1,2] + 顶分型[2,3,4]：K2 被两端分型共用（同一根 NewBar）。
/// 全序列互不包含（分型识别前提）：K0(10/9.5) K1(9.8/8.0 底极值)
/// K2(11/10 共用) K3(13/10.2 顶极值) K4(11.5/10.4)
fn shared_k_line_bars() -> Vec<NewBar> {
    vec![
        nb(0, 10.0, 9.5),
        nb(1, 9.8, 8.0),
        nb(2, 11.0, 10.0),
        nb(3, 13.0, 10.2),
        nb(4, 11.5, 10.0),
    ]
}

/// 底分型[0,1,2] + 顶分型[4,5,6]：K3 为独立K（不属于任一分型）。
/// 全序列互不包含。
fn independent_gap_bars() -> Vec<NewBar> {
    vec![
        nb(0, 10.0, 9.5),
        nb(1, 9.8, 8.0),
        nb(2, 11.0, 10.0),
        nb(3, 11.2, 10.1), // 独立K
        nb(4, 11.4, 10.4),
        nb(5, 13.0, 10.6),
        nb(6, 11.5, 10.2),
    ]
}

#[test]
fn new_algo_accepts_shared_k_line_bi() {
    // 现行为（默认）：分型共用K线照样成笔
    let bars = shared_k_line_bars();
    let (bi, _) = check_bi(&bars, 5, BiAlgo::New);
    let bi = bi.expect("New 口径应允许共用K线成笔");
    assert_eq!(bi.fx_a.mark, Mark::D);
    assert_eq!(bi.fx_b.mark, Mark::G);
    assert!((bi.fx_a.fx - 8.0).abs() < 1e-9, "起点应为底分型低点 8.0");
    assert!((bi.fx_b.fx - 13.0).abs() < 1e-9, "终点应为顶分型高点 13.0");
}

#[test]
fn classic_algo_rejects_shared_k_line_bi() {
    // 老笔：共用K线（间隔 0）不成笔
    let bars = shared_k_line_bars();
    let (bi, _) = check_bi(&bars, 5, BiAlgo::Classic);
    assert!(bi.is_none(), "Classic 口径必须拒绝共用K线的笔");
}

#[test]
fn classic_algo_rejects_adjacent_no_gap() {
    // 相邻不共用（间隔 1：中间 0 根独立K）同样拒绝
    // [底(0,1,2)][顶(3,4,5)]：K3 顶首根紧跟 K2（互不包含：整体高于 K2）
    let bars = vec![
        nb(0, 10.0, 9.5),
        nb(1, 9.8, 8.0),
        nb(2, 11.0, 10.0),
        nb(3, 13.0, 10.2),
        nb(4, 14.0, 10.8),
        nb(5, 12.5, 10.9),
    ];
    let (bi, _) = check_bi(&bars, 5, BiAlgo::Classic);
    assert!(bi.is_none(), "Classic 口径必须拒绝相邻无独立K的笔");
}

#[test]
fn classic_algo_accepts_independent_gap() {
    // 间隔 >=2（K3 为独立K）：Classic 成笔
    let bars = independent_gap_bars();
    let (bi, _) = check_bi(&bars, 5, BiAlgo::Classic);
    let bi = bi.expect("Classic 口径在有独立K时应成笔");
    assert_eq!(bi.fx_a.mark, Mark::D);
    assert_eq!(bi.fx_b.mark, Mark::G);
}

#[test]
fn default_algo_is_new_and_explicit_beats_env() {
    // resolve_bi_algo：显式参数最优先（env 分支不在此测——并行测试进程中
    // set_var 有竞态风险，env 逻辑为 3 行 match）
    use czsc_core::analyze::resolve_bi_algo;
    assert_eq!(resolve_bi_algo(None), BiAlgo::New);
    assert_eq!(resolve_bi_algo(Some(BiAlgo::Classic)), BiAlgo::Classic);
}
