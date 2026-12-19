//! Python 面 getter 成本基准（优化 #2 getter 缓存前后对照）。
//!
//! 触发：
//!   PYO3_PYTHON=/usr/bin/python3 cargo bench -p czsc-core --features python \
//!     --bench getter_cache_bench
//!
//! 场景：3000 根 30m K线。端到端 getattr 读 Python 面 getter（含 Rust 深拷贝
//! 与 pyo3 物化），对照纯 Rust 组件成本（bi_list.to_vec / get_finished_bis /
//! 中枢现算）与单根 update_bar，量化「读一次结构 = 白算几根K线」。

use std::hint::black_box;
use std::sync::Arc;

use chrono::{TimeZone, Utc};
use criterion::{Criterion, criterion_group, criterion_main};
use czsc_core::analyze::CZSC;
use czsc_core::analyze::utils::get_valid_zs_seq;
use czsc_core::objects::bar::{RawBar, RawBarBuilder};
use czsc_core::objects::freq::Freq;
use pyo3::prelude::*;

/// 与 czsc_analyze_bench 同源的正弦+游走造数：振幅足以触发分型与笔。
fn generate_bars(count: usize) -> Vec<RawBar> {
    let symbol: Arc<str> = Arc::from("000001.SH");
    let base_ts = 1704067200i64;

    (0..count)
        .map(|i| {
            let slow = (i as f64 * 0.001).sin() * 30.0;
            let fast = (i as f64 * 0.07).sin() * 4.0;
            let drift = i as f64 * 0.0002;
            let close = 100.0 + slow + fast + drift;
            let open = close - fast * 0.5;
            let high = close.max(open) + 0.6;
            let low = close.min(open) - 0.6;
            let dt = Utc.timestamp_opt(base_ts + i as i64 * 1800, 0).unwrap();

            RawBarBuilder::default()
                .symbol(symbol.clone())
                .id(i as i32)
                .dt(dt)
                .freq(Freq::F30)
                .open(open)
                .close(close)
                .high(high)
                .low(low)
                .vol(1_000_000.0)
                .amount(close * 1_000_000.0)
                .build()
                .expect("RawBar 构造失败")
        })
        .collect()
}

const N: usize = 3000;

fn bench_getters(c: &mut Criterion) {
    pyo3::Python::initialize();
    pyo3::Python::attach(|py| {
        let czsc_rust = CZSC::new(generate_bars(N), 50, 6).unwrap();
        let obj = pyo3::Py::new(py, czsc_rust.clone()).unwrap();
        let bound = obj.bind(py);

        let mut g = c.benchmark_group("getter_cache");
        g.sample_size(50);

        // ── 端到端（Python 属性访问全链路）──────────────────────────
        g.bench_function("e2e_getattr_bi_list", |b| {
            b.iter(|| {
                let v = bound.as_any().getattr("bi_list").unwrap();
                black_box(v);
            })
        });
        g.bench_function("e2e_getattr_finished_bis", |b| {
            b.iter(|| {
                let v = bound.as_any().getattr("finished_bis").unwrap();
                black_box(v);
            })
        });
        g.bench_function("e2e_getattr_zs_list", |b| {
            b.iter(|| {
                let v = bound.as_any().getattr("zs_list").unwrap();
                black_box(v);
            })
        });
        g.bench_function("e2e_getattr_fx_list", |b| {
            b.iter(|| {
                let v = bound.as_any().getattr("fx_list").unwrap();
                black_box(v);
            })
        });

        // ── 组件级（纯 Rust，定位成本大头）─────────────────────────
        g.bench_function("rust_bi_list_to_vec", |b| {
            b.iter(|| black_box(czsc_rust.bi_list.to_vec()))
        });
        g.bench_function("rust_get_finished_bis", |b| {
            b.iter(|| black_box(czsc_rust.get_finished_bis()))
        });
        g.bench_function("rust_zs_compute", |b| {
            b.iter(|| black_box(get_valid_zs_seq(&czsc_rust.get_finished_bis())))
        });

        // ── update_bar 参照（读结构的机会成本标尺）──────────────────
        let mut cz_up = CZSC::new(generate_bars(N), 50, 6).unwrap();
        let feed = generate_bars(N + 200)[N..].to_vec();
        let mut idx = 0usize;
        g.bench_function("update_bar", |b| {
            b.iter(|| {
                cz_up.update_bar(black_box(feed[idx % feed.len()].clone()));
                idx += 1;
            })
        });

        g.finish();
    });
}

criterion_group!(benches, bench_getters);
criterion_main!(benches);
