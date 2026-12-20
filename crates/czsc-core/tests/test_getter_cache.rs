#![cfg(feature = "python")]
//! 优化 #2 —— Python 面 getter 缓存回归测试。
//!
//! 缓存必须是透明层：
//! 1. 命中与全量重算内容逐位一致；
//! 2. `update_bar` 整体失效，更新后的读数与「同 bars 全新构造」一致；
//! 3. 每次调用返回新列表对象（czsc 1.0.x 兼容面：改返回列表不污染缓存）；
//! 4. version 每次 update_bar 递增。

use std::sync::Arc;

use chrono::{TimeZone, Utc};
use czsc_core::analyze::CZSC;
use czsc_core::objects::bar::{RawBar, RawBarBuilder};
use czsc_core::objects::freq::Freq;
use pyo3::prelude::*;

fn rb(seq: i64, high: f64, low: f64) -> RawBar {
    RawBarBuilder::default()
        .symbol(Arc::<str>::from("000001.SH"))
        .dt(Utc.timestamp_opt(1704067200 + seq * 1800, 0).unwrap())
        .freq(Freq::F30)
        .id(seq as i32)
        .open((high + low) / 2.0)
        .close((high + low) / 2.0)
        .high(high)
        .low(low)
        .vol(100.0)
        .amount((high + low) / 2.0 * 100.0)
        .build()
        .unwrap()
}

/// 锯齿序列：围绕 20 波动，保证分型/笔/中枢可算。
fn zigzag(n: usize) -> Vec<RawBar> {
    (0..n)
        .map(|i| {
            let wave = ((i as f64 * 0.11).sin() * 9.0 + (i as f64 * 0.031).sin() * 4.0) as i64;
            let high = 24 + wave;
            let low = 16 + wave;
            rb(i as i64, high as f64, low as f64)
        })
        .collect()
}

#[test]
fn getter_cache_hit_and_invalidate() {
    Python::initialize();
    Python::attach(|py| {
        // 带一根未来K线：先建 300 根，读缓存，再 update 第 301 根
        let mut all = zigzag(301);
        let extra = all.pop().unwrap();
        let c = CZSC::new(all, 200, 6).unwrap();
        let obj = Py::new(py, c).unwrap();
        let bound = obj.bind(py).as_any();

        // ① 命中一致性：首读（物化）与二读（缓存命中）内容逐位一致
        let l1 = bound.getattr("bi_list").unwrap();
        let l2 = bound.getattr("bi_list").unwrap();
        assert_eq!(l1.len().unwrap(), l2.len().unwrap(), "缓存命中长度漂移");
        assert_eq!(
            l1.to_string(),
            l2.to_string(),
            "缓存命中内容与全量物化不一致"
        );

        // ② update_bar 失效：更新后读数必须与全新构造逐位一致
        let before = obj.borrow_mut(py).version;
        obj.borrow_mut(py).update_bar(extra);
        assert_eq!(
            obj.borrow_mut(py).version,
            before + 1,
            "update_bar 未递增 version"
        );
        let l3 = bound.getattr("bi_list").unwrap();

        let fresh_c = CZSC::new(zigzag(301), 200, 6).unwrap();
        let fresh_obj = Py::new(py, fresh_c).unwrap();
        let l_fresh = fresh_obj.bind(py).as_any().getattr("bi_list").unwrap();
        assert_eq!(
            l3.len().unwrap(),
            l_fresh.len().unwrap(),
            "update 后缓存读数与全新重算长度不一致"
        );
        assert_eq!(
            l3.to_string(),
            l_fresh.to_string(),
            "update 后缓存读数与全新重算内容不一致"
        );

        // ③ zs_list 走同一失效链（#1 的 ≥3 笔过滤必须在缓存路径上同样成立）
        let z1 = bound.getattr("zs_list").unwrap();
        let z2 = bound.getattr("zs_list").unwrap();
        assert_eq!(z1.len().unwrap(), z2.len().unwrap(), "zs_list 缓存命中漂移");
        assert_eq!(
            zs_signature(&z1),
            zs_signature(&z2),
            "zs_list 缓存命中内容漂移"
        );
    });
}

/// ZS 结构签名：跨构造对比用（repr 是默认对象地址、sdt/edt 需 pandas，都不可用）。
fn zs_signature(zs_list: &Bound<'_, PyAny>) -> String {
    let mut parts = Vec::new();
    for item in zs_list.try_iter().unwrap() {
        let item = item.unwrap();
        let sdir: String = item.getattr("sdir").unwrap().str().unwrap().to_string();
        let edir: String = item.getattr("edir").unwrap().str().unwrap().to_string();
        let zg: f64 = item.getattr("zg").unwrap().extract().unwrap();
        let zd: f64 = item.getattr("zd").unwrap().extract().unwrap();
        let n_bis: usize = item.getattr("bis").unwrap().len().unwrap();
        parts.push(format!("{sdir}{edir}@{zg}/{zd}x{n_bis}"));
    }
    parts.join("|")
}

/// XD 结构签名（R4 缓存回归用）：方向+高低点（pyclass 面无 bis 属性），跨构造可比。
fn xd_signature(xd_list: &Bound<'_, PyAny>) -> String {
    let mut parts = Vec::new();
    for item in xd_list.try_iter().unwrap() {
        let item = item.unwrap();
        let direction: String = item.getattr("direction").unwrap().str().unwrap().to_string();
        let high: f64 = item.getattr("high").unwrap().extract().unwrap();
        let low: f64 = item.getattr("low").unwrap().extract().unwrap();
        parts.push(format!("{direction}@{high}/{low}"));
    }
    parts.join("|")
}

#[test]
fn derived_getter_cache_xd_and_seg_bsp1() {
    Python::initialize();
    Python::attach(|py| {
        // R4：xd_list / seg_bsp1_list 改走 GetterCache 后，命中/失效语义与基本 getter 一致
        let mut all = zigzag(301);
        let extra = all.pop().unwrap();
        let c = CZSC::new(all, 200, 6).unwrap();
        let obj = Py::new(py, c).unwrap();
        let bound = obj.bind(py).as_any();

        // ① 命中一致性（物化 vs 缓存）
        let x1 = bound.getattr("xd_list").unwrap();
        let x2 = bound.getattr("xd_list").unwrap();
        assert_eq!(x1.len().unwrap(), x2.len().unwrap(), "xd_list 缓存命中长度漂移");
        assert_eq!(
            xd_signature(&x1),
            xd_signature(&x2),
            "xd_list 缓存命中内容漂移"
        );

        // ② update_bar 失效 → 与全新构造逐位一致
        obj.borrow_mut(py).update_bar(extra);
        let x3 = bound.getattr("xd_list").unwrap();
        let fresh_c = CZSC::new(zigzag(301), 200, 6).unwrap();
        let x_fresh = Py::new(py, fresh_c)
            .unwrap()
            .bind(py)
            .as_any()
            .getattr("xd_list")
            .unwrap();
        assert_eq!(
            x3.len().unwrap(),
            x_fresh.len().unwrap(),
            "update 后 xd_list 与全新重算长度不一致"
        );
        assert_eq!(
            xd_signature(&x3),
            xd_signature(&x_fresh),
            "update 后 xd_list 与全新重算内容不一致"
        );

        // ③ seg_bsp1_list 缓存命中（链式派生 xd→seg_bsp1 共享同一失效版本）
        let s1 = bound.getattr("seg_bsp1_list").unwrap();
        let s2 = bound.getattr("seg_bsp1_list").unwrap();
        assert_eq!(
            s1.len().unwrap(),
            s2.len().unwrap(),
            "seg_bsp1_list 缓存命中长度漂移"
        );
    });
}


#[test]
fn getter_returns_fresh_list_object() {
    Python::initialize();
    Python::attach(|py| {
        let c = CZSC::new(zigzag(300), 200, 6).unwrap();
        let obj = Py::new(py, c).unwrap();
        let bound = obj.bind(py).as_any();

        let l1 = bound.getattr("fx_list").unwrap();
        let n = l1.len().unwrap();
        assert!(n > 0, "fixture 应产出分型");

        // 对返回列表做 append（用户侧变异），缓存主列表不得被污染
        l1.call_method1("append", (py.None(),)).unwrap();
        let l2 = bound.getattr("fx_list").unwrap();
        assert_eq!(
            l2.len().unwrap(),
            n,
            "返回的是缓存主列表本体——用户 append 污染了缓存（应浅拷贝）"
        );

        // 旧语义兼容：两次调用返回不同列表对象（c.fx_list is not c.fx_list）
        let l3 = bound.getattr("fx_list").unwrap();
        assert!(
            !l2.is(l3),
            "两次 getter 返回了同一列表对象（违背每次新列表语义）"
        );
    });
}

#[test]
fn update_bar_chain_invalidation() {
    Python::initialize();
    Python::attach(|py| {
        // 连续 update 多根后，缓存读数必须始终与全量重算对齐（防"半失效"）
        let mut all = zigzag(320);
        let tail = all.split_off(300);
        let c = CZSC::new(all, 200, 6).unwrap();
        let obj = Py::new(py, c).unwrap();
        let bound = obj.bind(py).as_any();

        let _ = bound.getattr("zs_list").unwrap(); // 物化 v0

        for bar in tail {
            obj.borrow_mut(py).update_bar(bar);
            let zs = bound.getattr("zs_list").unwrap();
            let bis = bound.getattr("bi_list").unwrap();
            assert!(
                zs.len().unwrap() <= bis.len().unwrap(),
                "连续 update 后中枢/笔数关系异常"
            );
        }

        // 终态对拍：与全新构造逐位一致
        let fresh_c = CZSC::new(zigzag(320), 200, 6).unwrap();
        let fresh_obj = Py::new(py, fresh_c).unwrap();
        let zs_cached = bound.getattr("zs_list").unwrap();
        let zs_fresh = fresh_obj.bind(py).as_any().getattr("zs_list").unwrap();
        assert_eq!(
            zs_signature(&zs_cached),
            zs_signature(&zs_fresh),
            "连续 update 后 zs_list 与全新重算不一致（缓存失效链断裂）"
        );
    });
}
