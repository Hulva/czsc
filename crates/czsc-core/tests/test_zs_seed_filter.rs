//! 优化 #1 —— zs_list 假中枢（种子）过滤回归测试。
//!
//! 根因：`get_zs_seq` 给每个离开笔开一个 1 笔种子中枢，`ZS::is_valid` 只校验
//! 区间接触、不校验笔数，导致 1~2 笔的"中枢"对象直接从 `CZSC::zs_list`
//! 泄漏给 API 消费者（真实 A 股日线实测：太保 601318 的 zs_list 第 8 个
//! 对象为 2 笔假中枢且 is_valid=true）。
//!
//! 修复：zs_list getter 改走 `get_valid_zs_seq`（bis.len() >= 3）；
//! `get_zs_seq` 原始序列语义不变（cxt 信号等内部消费者依赖种子生长）。

use std::sync::Arc;

use chrono::{TimeZone, Utc};
use czsc_core::analyze::CZSC;
use czsc_core::analyze::utils::{get_valid_zs_seq, get_zs_seq};
use czsc_core::objects::bar::{NewBar, NewBarBuilder, RawBar, RawBarBuilder};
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
    // bars 跨度 —— 端点决定 high/low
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

fn rb(ts: i64, open: f64, close: f64, high: f64, low: f64) -> RawBar {
    RawBarBuilder::default()
        .symbol(Arc::<str>::from("000001"))
        .dt(Utc.timestamp_opt(ts, 0).unwrap())
        .freq(Freq::F30)
        .id(0)
        .open(open)
        .close(close)
        .high(high)
        .low(low)
        .vol(1000.0_f64)
        .amount(1_000_000.0_f64)
        .build()
        .unwrap()
}

fn synthetic_zigzag(n: usize) -> Vec<RawBar> {
    (0..n)
        .map(|i| {
            let phase = (i as f64) * 0.7;
            let mid = 100.0 + 5.0 * phase.sin();
            let half = 1.0 + 0.5 * phase.cos().abs();
            rb(
                1_700_000_000 + (i as i64) * 1800,
                mid - 0.2,
                mid + 0.2,
                mid + half,
                mid - half,
            )
        })
        .collect()
}

/// 构造一段"三笔重叠 + 一笔向上完全脱离"的笔序列：
/// 前三笔成中枢（实际 zg=9.5, zd=5.5——fx 值含 nb ±0.5 包络：
/// G@L → fx=L+0.5, D@L → fx=L−0.5），第四笔向上 high=4.9 < zd=5.5，
/// 整笔落在中枢下方不重叠 → `get_zs_seq` 开新 1 笔种子。
fn bis_with_trailing_seed() -> Vec<BI> {
    vec![
        // 顶10 → 底5 → 顶9 → 底6：三笔重叠成中枢 [5.5, 9.5]
        make_bi(100, Mark::G, 10.0, 200, Mark::D, 5.0, Direction::Down),
        make_bi(200, Mark::D, 5.0, 300, Mark::G, 9.0, Direction::Up),
        make_bi(300, Mark::G, 9.0, 400, Mark::D, 6.0, Direction::Down),
        // 向上笔高点 4.9 < 前中枢 zd=5.5：整笔在中枢下方，无重叠 → 离开开种子
        make_bi(400, Mark::D, 3.5, 500, Mark::G, 4.4, Direction::Up),
    ]
}

#[test]
fn raw_seq_keeps_seed_semantics() {
    // 原始序列不过滤：末尾必然带 1 笔种子（内部算法依赖，语义不可变）
    let bis = bis_with_trailing_seed();
    let raw = get_zs_seq(&bis);
    assert!(
        raw.iter().any(|z| z.bis.len() < 3),
        "原始序列应包含 <3 笔的种子对象，实际 {:?}",
        raw.iter().map(|z| z.bis.len()).collect::<Vec<_>>()
    );
}

#[test]
fn valid_seq_drops_sub_three_bis_zs() {
    let bis = bis_with_trailing_seed();
    let raw = get_zs_seq(&bis);
    let valid = get_valid_zs_seq(&bis);

    // 全部 >=3 笔
    assert!(
        valid.iter().all(|z| z.bis.len() >= 3),
        "过滤后仍存在 <3 笔对象：{:?}",
        valid.iter().map(|z| z.bis.len()).collect::<Vec<_>>()
    );
    // >=3 笔的中枢一个不丢（只删种子，不删真中枢）
    let raw_kept: Vec<usize> = raw
        .iter()
        .filter(|z| z.bis.len() >= 3)
        .map(|z| z.bis.len())
        .collect();
    let valid_lens: Vec<usize> = valid.iter().map(|z| z.bis.len()).collect();
    assert_eq!(raw_kept, valid_lens, "过滤只应删除种子，不应删真中枢");
}

#[test]
fn valid_seq_empty_input_and_all_seeds() {
    assert!(get_valid_zs_seq(&[]).is_empty());
    // 单笔/两笔输入：全是种子，过滤后为空
    let one = vec![make_bi(
        100,
        Mark::G,
        10.0,
        200,
        Mark::D,
        5.0,
        Direction::Down,
    )];
    assert!(get_valid_zs_seq(&one).is_empty());
    let two = vec![
        make_bi(100, Mark::G, 10.0, 200, Mark::D, 5.0, Direction::Down),
        make_bi(200, Mark::D, 5.0, 300, Mark::G, 9.0, Direction::Up),
    ];
    // 两笔若不重叠区间判定离开会得到两个 1 笔种子；若并入则是一个 2 笔对象
    let valid = get_valid_zs_seq(&two);
    assert!(
        valid.iter().all(|z| z.bis.len() >= 3),
        "两笔输入过滤后不应有任何中枢：{:?}",
        valid.iter().map(|z| z.bis.len()).collect::<Vec<_>>()
    );
}

#[test]
fn engine_zs_list_excludes_seeds() {
    // 引擎级回归：getter 同源函数在真实 zigzag 上产出的中枢全部 >=3 笔
    // （zs_list getter 本体在 cfg(python)+pymethods 块内，Python 侧由
    //  engine_python_zs_list_getter_filters_seeds 直接走 getattr 验证）
    let bars = synthetic_zigzag(300);
    let c = CZSC::new(bars, 200, 6).unwrap();
    let zs = get_valid_zs_seq(&c.get_finished_bis());
    assert!(
        zs.iter().all(|z| z.bis.len() >= 3),
        "中枢序列泄漏 <3 笔对象：{:?}",
        zs.iter().map(|z| z.bis.len()).collect::<Vec<_>>()
    );
    // 结构充足的 zigzag 至少应产出一个真中枢（若退化需先修 fixture 而不是删断言）
    let finished = c.get_finished_bis();
    if finished.len() >= 6 {
        assert!(
            !zs.is_empty(),
            "笔数 {} 足够时中枢序列不应为空（过滤过猛？原始 {:?}）",
            finished.len(),
            get_zs_seq(&finished)
                .iter()
                .map(|z| z.bis.len())
                .collect::<Vec<_>>()
        );
    }
}

#[cfg(feature = "python")]
#[test]
fn engine_python_zs_list_getter_filters_seeds() {
    // Python API 面回归：c.zs_list 经 getattr 返回的对象全部 >=3 笔
    use czsc_core::objects::zs::ZS;
    use pyo3::prelude::*;

    Python::initialize();
    Python::attach(|py| {
        let bars = synthetic_zigzag(300);
        let c = CZSC::new(bars, 200, 6).unwrap();
        let obj = Py::new(py, c).expect("wrap CZSC");
        let zs_any = obj
            .bind(py)
            .as_any()
            .getattr("zs_list")
            .expect("getattr zs_list");
        let zs_list = zs_any
            .cast::<pyo3::types::PyList>()
            .expect("zs_list as PyList");
        let n = zs_list.len();
        assert!(n > 0, "zigzag 300 根的 zs_list 不应为空");
        for (i, item) in zs_list.iter().enumerate() {
            let z: ZS = item
                .extract::<ZS>()
                .unwrap_or_else(|e| panic!("extract ZS #{i}: {e}"));
            assert!(
                z.bis.len() >= 3,
                "Python zs_list[{i}] 仅 {} 笔（种子泄漏）",
                z.bis.len()
            );
        }
    });
}
