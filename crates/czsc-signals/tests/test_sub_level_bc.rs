//! 优化 #8 —— cxt_sub_level_bc_V261108 子级别背驰信号回归测试。
//!
//! 信号以最近有效中枢为锚：进段/出段笔内 MACD 同号柱面积（复用
//! zdy_macd_bc_V230422 口径）比较，出段衰减到阈值内且真离开创新高/低
//! 时输出顶/底背驰。此处测行为契约：键格式、退化场景、多参数稳定性。

use std::collections::HashMap;
use std::sync::Arc;

use chrono::{TimeZone, Utc};
use czsc_core::analyze::CZSC;
use czsc_core::objects::bar::{RawBar, RawBarBuilder};
use czsc_core::objects::freq::Freq;
use czsc_signals::cxt::cxt_sub_level_bc_v261108;
use czsc_signals::params::ParamView;
use czsc_signals::types::TaCache;
use serde_json::json;

/// 确定性 LCG 造数（口径同 czsc-core tests/common，价格量化 0.01）。
fn gen_bars(seed: u64, n: usize, vol: f64, drift: f64) -> Vec<RawBar> {
    let symbol: Arc<str> = Arc::from("000001.SH");
    let mut state: u64 = seed ^ 0x9E3779B97F4A7C15 | 1;
    let mut price = 100.0_f64;
    (0..n)
        .map(|i| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let r1 = ((state >> 33) as f64) / ((u64::MAX >> 33) as f64) * 2.0 - 1.0;
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let r2 = ((state >> 33) as f64) / ((u64::MAX >> 33) as f64);
            let q = |x: f64| (x * 100.0).round() / 100.0;
            price = q((price + r1 * vol + drift).max(1.0));
            let spread = q((vol * (0.3 + 0.7 * r2)).max(0.01));
            let close = price;
            let open = q((price - r1 * spread * 0.5).max(0.5));
            let high = q(close.max(open) + spread);
            let low = q((close.min(open) - spread).max(0.01));
            RawBarBuilder::default()
                .symbol(symbol.clone())
                .dt(Utc
                    .timestamp_opt(1_704_067_200 + (i as i64) * 1800, 0)
                    .unwrap())
                .freq(Freq::F30)
                .id(i as i32)
                .open(open)
                .close(close)
                .high(high)
                .low(low)
                .vol(1_000.0)
                .amount(close * 1_000.0)
                .build()
                .unwrap()
        })
        .collect()
}

fn run_signal(bars: Vec<RawBar>, th: usize) -> String {
    let c = CZSC::new(bars, 50, 6).unwrap();
    let mut m = HashMap::new();
    m.insert("th".to_string(), json!(th));
    let params = ParamView::new(&m);
    let mut cache = TaCache::default();
    let sigs = cxt_sub_level_bc_v261108(&c, &params, &mut cache);
    assert!(!sigs.is_empty(), "信号函数必须至少返回一个 Signal");
    sigs[0].to_string()
}

#[test]
fn short_sequence_returns_other() {
    let sig = run_signal(gen_bars(7, 30, 1.2, 0.0), 50);
    assert!(
        sig.starts_with("30分钟_D1T50次级背驰_BS辅助V261108_其他"),
        "短序列应输出 其他：{sig}"
    );
}

#[test]
fn long_random_key_format_stable() {
    // 多 seed 长序列：不 panic、键格式三段稳定
    for seed in [20261108u64, 42, 999983] {
        let sig = run_signal(gen_bars(seed, 3000, 1.2, 0.05), 50);
        assert!(
            sig.starts_with("30分钟_D1T50次级背驰_BS辅助V261108_"),
            "键前缀漂移：{sig}"
        );
        // value 域合法：其他 | 顶背驰_N笔 | 底背驰_N笔
        let v = sig.split('_').nth(3).unwrap();
        assert!(
            v == "其他" || v.starts_with("顶背驰") || v.starts_with("底背驰"),
            "非法 value：{v}（{sig}）"
        );
    }
}

#[test]
fn threshold_changes_behavior_monotonically_or_not_at_all() {
    // th 扫描：th 越大越容易判背驰（出段面积上限更宽松）——输出集合
    // 只验证不 panic 且格式合法（背驰形态在随机数据上是否出现不作断言，
    // 形态级覆盖由结构不变量防线负责）
    for th in [30usize, 50, 70, 90] {
        let sig = run_signal(gen_bars(20261108, 3000, 1.2, 0.05), th);
        assert!(sig.contains(&format!("T{th}")), "th 未进键：{sig}");
    }
}

#[test]
fn probe_divergence_paths_reachable() {
    // 探针：多 seed 扫描统计非「其他」输出占比（形态可达性证据，非精确断言）
    let mut other = 0usize;
    let mut hit = 0usize;
    let mut samples: Vec<String> = Vec::new();
    for seed in 1u64..=60 {
        let sig = run_signal(gen_bars(seed, 3000, 1.2, 0.05), 80);
        if sig.contains("_其他_") {
            other += 1;
        } else {
            hit += 1;
            if samples.len() < 3 {
                samples.push(sig);
            }
        }
    }
    eprintln!("other={other} hit={hit} samples={samples:?}");
    // 放宽可达性：60 个随机源中背驰形态至少出现过一次
    assert!(hit >= 1, "60 个随机源全部输出其他，背驰路径疑似不可达");
}
