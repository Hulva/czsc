//! 优化 #4 共享造数器：确定性 LCG 参数化随机K线。
//!
//! 同 `(seed, n, vol, drift)` 四元组输出逐位一致——proptest 失败可收缩到
//! 参数四元组直接复现；多 seed 基线（test_seed_baseline）可离线重放。
//! 产出恒满足 `validate_bars`（dt 严格递增、high>=max(o,c)、low<=min(o,c)、
//! 价格有限），坏输入路径由 test_input_validation 单独覆盖。

use std::sync::Arc;

use chrono::{TimeZone, Utc};
use czsc_core::objects::bar::{RawBar, RawBarBuilder};
use czsc_core::objects::freq::Freq;

pub fn gen_bars(seed: u64, n: usize, vol: f64, drift: f64) -> Vec<RawBar> {
    let symbol: Arc<str> = Arc::from("000001.SH");
    let mut state: u64 = seed ^ 0x9E3779B97F4A7C15 | 1;
    let mut price = 100.0_f64;
    let base_ts = 1_704_067_200i64; // 2024-01-01 UTC

    (0..n)
        .map(|i| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let r1 = ((state >> 33) as f64) / ((u64::MAX >> 33) as f64) * 2.0 - 1.0; // [-1,1)
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let r2 = ((state >> 33) as f64) / ((u64::MAX >> 33) as f64); // [0,1)

            // 价格量化到 0.01（A 股最小变动价位）：离散档位下平顶/平底/
            // 一字板是常态而非零概率事件——#5 等高盲区正是离散价格形态，
            // 连续浮点造数永远模拟不出来（#5 修复时基线全绿暴露的缺口）
            let q = |x: f64| (x * 100.0).round() / 100.0;
            price = q((price + r1 * vol + drift).max(1.0));
            let spread = q((vol * (0.3 + 0.7 * r2)).max(0.01));
            let close = price;
            let open = q((price - r1 * spread * 0.5).max(0.5));
            let high = q(close.max(open) + spread);
            let low = q((close.min(open) - spread).max(0.01));

            RawBarBuilder::default()
                .symbol(symbol.clone())
                .dt(Utc.timestamp_opt(base_ts + (i as i64) * 1800, 0).unwrap())
                .freq(Freq::F30)
                .id(i as i32)
                .open(open)
                .close(close)
                .high(high)
                .low(low)
                .vol(1_000.0)
                .amount(close * 1_000.0)
                .build()
                .expect("生成器产出必须恒合法")
        })
        .collect()
}
