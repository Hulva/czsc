//! 优化 #3 —— 构造器输入 fail-loud 校验回归测试。
//!
//! 背景（2026-11-05 评审实测）：`CZSC::new` 不校验输入——空序列在
//! `bars_raw[0]` 处以晦涩的 index-out-of-bounds panic 崩溃；**倒序 800 根
//! K线被静默吞掉**（bis=0、zs=0、0.8ms"分析完毕"，不报错不警告）。
//!
//! 修复：`CZSC::new -> anyhow::Result<Self>`，入口 `validate_bars` 单遍扫描：
//! 非空 / dt 非降序 / symbol·freq 全序列一致 / OHLC 有限且 high>=low。
//! 相邻等 dt（时间延伸/amend 语义）刻意放行。

use std::sync::Arc;

use chrono::{TimeZone, Utc};
use czsc_core::analyze::CZSC;
use czsc_core::objects::bar::{RawBar, RawBarBuilder};
use czsc_core::objects::freq::Freq;

fn rb(seq: i64, symbol: &str, high: f64, low: f64) -> RawBar {
    RawBarBuilder::default()
        .symbol(Arc::<str>::from(symbol))
        .dt(Utc.timestamp_opt(seq * 3600, 0).unwrap())
        .freq(Freq::F60)
        .id(seq as i32)
        .open((high + low) / 2.0)
        .close((high + low) / 2.0)
        .high(high)
        .low(low)
        .vol(100.0)
        .amount(100.0)
        .build()
        .unwrap()
}

/// 简单锯齿序列：high/low 随序号起伏，保证结构可算。
fn valid_bars(n: usize) -> Vec<RawBar> {
    (0..n)
        .map(|i| {
            rb(
                i as i64,
                "000001",
                20.0 + (i % 7) as f64,
                10.0 + (i % 5) as f64,
            )
        })
        .collect()
}

#[test]
fn empty_input_rejected() {
    let err = CZSC::new(vec![], 50, 6).unwrap_err();
    let msg = format!("{err}");
    assert!(msg.contains("为空"), "错误信息应说明空输入：{msg}");
}

#[test]
fn descending_input_rejected_not_silently_swallowed() {
    // Boundary 评审的原始场景：800 根倒序K线此前静默返回 bis=0
    let desc: Vec<RawBar> = {
        let mut b = valid_bars(800);
        b.reverse();
        b
    };
    let err = CZSC::new(desc, 50, 6).unwrap_err();
    let msg = format!("{err}");
    assert!(
        msg.contains("升序") || msg.contains("早于"),
        "错误信息应指出乱序：{msg}"
    );
}

#[test]
fn mixed_symbol_rejected() {
    let mut bars = valid_bars(10);
    bars.push(rb(10, "600000", 30.0, 15.0));
    let err = CZSC::new(bars, 50, 6).unwrap_err();
    assert!(
        format!("{err}").contains("单一标的"),
        "应拒绝拼接多标的：{err}"
    );
}

#[test]
fn mixed_freq_rejected() {
    let mut bars = valid_bars(10);
    let mut b = rb(10, "000001", 30.0, 15.0);
    b.freq = Freq::F30;
    bars.push(b);
    let err = CZSC::new(bars, 50, 6).unwrap_err();
    assert!(
        format!("{err}").contains("单一周期"),
        "应拒绝混周期输入：{err}"
    );
}

#[test]
fn nan_price_rejected() {
    let mut bars = valid_bars(10);
    bars.push(rb(10, "000001", f64::NAN, 15.0));
    let err = CZSC::new(bars, 50, 6).unwrap_err();
    let msg = format!("{err}");
    assert!(
        msg.contains("有限") || msg.contains("NaN"),
        "应拒绝 NaN：{msg}"
    );
}

#[test]
fn inverted_high_low_rejected() {
    let mut bars = valid_bars(10);
    bars.push(rb(10, "000001", 5.0, 25.0)); // high < low
    let err = CZSC::new(bars, 50, 6).unwrap_err();
    assert!(format!("{err}").contains("倒挂"), "应拒绝高低价倒挂：{err}");
}

#[test]
fn equal_dt_amend_still_allowed() {
    // 相邻等 dt = 时间延伸/amend 语义（update_bar 文档），必须继续放行
    let mut bars = valid_bars(30);
    let last_dt = bars.last().unwrap().dt;
    let mut amend = rb(31, "000001", 33.0, 21.0);
    amend.dt = last_dt; // 同一根K线的修正
    bars.push(amend);
    let c = CZSC::new(bars, 50, 6).unwrap_or_else(|e| panic!("等 dt 修正应放行：{e}"));
    assert_eq!(c.symbol.as_ref(), "000001");
}

#[test]
fn valid_input_behavior_unchanged() {
    let c = CZSC::new(valid_bars(120), 50, 6).unwrap_or_else(|e| panic!("合法输入不应被误拦：{e}"));
    assert_eq!(c.bars_raw.len(), 120);
    assert_eq!(c.freq, Freq::F60);
}

#[test]
fn single_bar_still_constructible() {
    // 引擎/测试存在单根起步用法（test_bar_operate_span 等），不能误伤
    let c = CZSC::new(vec![rb(0, "000001", 20.0, 10.0)], 50, 6).unwrap();
    assert_eq!(c.bars_raw.len(), 1);
}

#[cfg(feature = "python")]
#[test]
fn python_constructor_raises_value_error() {
    // Python API 面端到端：CZSC(bars) 对空/倒序输入抛 ValueError（而非
    // Rust panic 或静默空结构），错误信息带定位（第几根、什么字段）
    use pyo3::prelude::*;

    Python::initialize();
    Python::attach(|py| {
        let czsc_type = py.get_type::<CZSC>();

        // 1) 空列表
        let empty = pyo3::types::PyList::empty(py);
        let err = czsc_type.call((empty,), None).expect_err("空列表必须报错");
        assert!(
            err.is_instance_of::<pyo3::exceptions::PyValueError>(py),
            "应为 ValueError，实际 {err}"
        );
        assert!(
            err.to_string().contains("为空"),
            "错误信息应说明空输入：{err}"
        );

        // 2) 倒序列表（经真实 #[new] 绑定入口）
        let mut desc = valid_bars(50);
        desc.reverse();
        let list = desc.into_pyobject(py).expect("Vec<RawBar> -> PyList");
        let err = czsc_type.call((list,), None).expect_err("倒序输入必须报错");
        assert!(
            err.is_instance_of::<pyo3::exceptions::PyValueError>(py),
            "应为 ValueError，实际 {err}"
        );
        assert!(
            err.to_string().contains("升序") || err.to_string().contains("早于"),
            "错误信息应指出乱序：{err}"
        );

        // 3) 合法输入不受影响
        let ok = czsc_type
            .call(
                (pyo3::types::PyList::new(py, valid_bars(30)).unwrap(),),
                None,
            )
            .expect("合法输入应构造成功");
        let _ = ok;
    });
}
