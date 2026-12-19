//! 优化 #4 —— 随机回归地基（一）：结构不变量性质测试（proptest）。
//!
//! 评审债（2026-11-05 Grumbal 指控）：约 5.8 万行 Rust，笔算法的算法级
//! 直接单测只有 1 条，黄金基线是单 seed=42 的 mock 快照——守门依赖一份
//! 随机数快照，测试覆盖极弱。
//!
//! 本文件在随机K线（确定性 LCG，参数四元组可复现）上断言**结构性不变量**：
//! 与具体数值无关、无论算法实现怎么改都必须成立的性质。#5 等高盲区、
//! #6 线段层、#7 触碰 remove_include / 笔算法时，这里是第一道防线
//! （第二道是 test_seed_baseline 的多 seed 指纹金丝雀）。

mod common;

use common::gen_bars;
use czsc_core::analyze::CZSC;
use czsc_core::analyze::utils::get_valid_zs_seq;
use czsc_core::objects::direction::Direction;
use czsc_core::objects::mark::Mark;
use proptest::prelude::*;

proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(120))]

    /// 主性质：随机合法K线上的 CZSC 结构不变量全成立。
    /// n 覆盖 40~600（短窗结构稀疏是合法态）、vol/drift 覆盖震荡与趋势。
    #[test]
    fn structure_invariants_hold_on_random_bars(
        seed in any::<u64>(),
        n in 40usize..600,
        vol in 0.3f64..6.0,
        drift in -0.4f64..0.4,
    ) {
        let bars = gen_bars(seed, n, vol, drift);
        let n_actual = bars.len();
        let c = CZSC::new(bars, 50, 6)
            .expect("生成器产出的合法K线不应被 validate_bars 拒绝");
        check_invariants(&c, n_actual)?;
    }
}

fn check_invariants(c: &CZSC, n_fed: usize) -> proptest::test_runner::TestCaseResult {
    // ── 不变量 1：笔方向严格交替 ────────────────────────────────
    for w in c.bi_list.windows(2) {
        prop_assert_ne!(w[0].direction, w[1].direction, "相邻笔方向必须交替");
    }

    // ── 不变量 2：相邻笔共用端分型（时间上无缝衔接）────────────
    for w in c.bi_list.windows(2) {
        prop_assert_eq!(
            w[0].fx_b.dt,
            w[1].fx_a.dt,
            "相邻笔必须共享端分型：bi[i].fx_b.dt == bi[i+1].fx_a.dt"
        );
        prop_assert_eq!(w[0].fx_b.fx, w[1].fx_a.fx, "相邻笔端分型价格必须一致");
    }

    // ── 不变量 3：笔自身一致性（方向↔端点、时间、高低）────────
    for bi in &c.bi_list {
        prop_assert!(bi.fx_a.dt < bi.fx_b.dt, "笔起止时间必须递增");
        prop_assert!(bi.get_high() >= bi.get_low(), "笔 high >= low");
        match bi.direction {
            Direction::Up => prop_assert!(
                bi.fx_a.fx <= bi.fx_b.fx,
                "向上笔起点分型价应不高于终点分型价"
            ),
            Direction::Down => prop_assert!(
                bi.fx_a.fx >= bi.fx_b.fx,
                "向下笔起点分型价应不低于终点分型价"
            ),
        }
    }
    for w in c.bi_list.windows(2) {
        prop_assert!(w[0].start_dt() <= w[1].start_dt(), "笔序列时间必须单调不减");
    }

    // ── 不变量 4：笔数量受 max_bi_num 约束 ─────────────────────
    prop_assert!(
        c.bi_list.len() <= c.max_bi_num,
        "bi_list({}) 超出 max_bi_num({})",
        c.bi_list.len(),
        c.max_bi_num
    );

    // ── 不变量 5：去包含K线序列 dt 严格递增且高低合法 ──────────
    for w in c.bars_ubi.windows(2) {
        prop_assert!(w[0].dt < w[1].dt, "bars_ubi 时间必须严格递增");
    }
    for nb in &c.bars_ubi {
        prop_assert!(nb.high >= nb.low, "去包含K线 high >= low");
    }

    // ── 不变量 6：分型序列时间严格递增、顶底交替 ───────────────
    let fxs = c.get_fx_list();
    for w in fxs.windows(2) {
        prop_assert!(w[0].dt < w[1].dt, "fx_list 时间必须严格递增");
        prop_assert!(
            !matches!(
                (&w[0].mark, &w[1].mark),
                (Mark::G, Mark::G) | (Mark::D, Mark::D)
            ),
            "分型必须顶底交替（Mark G/D 相邻不同）"
        );
    }
    // 顶分型 fx 取高点、底分型取低点
    for fx in &fxs {
        match fx.mark {
            Mark::G => prop_assert!((fx.fx - fx.high).abs() < 1e-9, "顶分型 fx 应等于高点"),
            _ => prop_assert!((fx.fx - fx.low).abs() < 1e-9, "底分型 fx 应等于低点"),
        }
    }

    // ── 不变量 7：中枢（#1 过滤后）结构性合法 ──────────────────
    let zs = get_valid_zs_seq(&c.get_finished_bis());
    for z in &zs {
        prop_assert!(z.bis.len() >= 3, "过滤后中枢必须 >=3 笔（#1 不变量）");
        prop_assert!(z.zg >= z.zd, "中枢 ZG >= ZD");
        prop_assert!(z.gg >= z.zg, "中枢 GG >= ZG");
        prop_assert!(z.zd >= z.dd, "中枢 ZD >= DD");
        prop_assert!(z.sdt <= z.edt, "中枢起止时间合法");
    }
    for w in zs.windows(2) {
        prop_assert!(w[0].edt <= w[1].sdt, "相邻中枢时间不得重叠");
    }
    // 无笔则无中枢（结构为空是合法态）
    if c.bi_list.is_empty() {
        prop_assert!(zs.is_empty(), "零笔时中枢序列必须为空");
    }

    // ── 不变量 8：重放收敛到不动点（守卫 __reduce__ 的收敛假设）─
    // bars_raw 是滚动裁剪窗口（见不变量 9），从窗口重放首轮结构可能
    // 与原构造不同（proptest 实测：3 笔 → 重放 1 笔）；__reduce__ 文档
    // 记载"多跑一次 CZSC::new 让其收敛"。可守卫的不变量是：迭代重放
    // 必须在 <=5 轮内到达不动点（replay_k 与 replay_{k+1} 结构全等）。
    fn sig(c: &CZSC) -> Vec<(i64, i64, u8, f64, f64)> {
        c.bi_list
            .iter()
            .map(|b| {
                (
                    b.start_dt().timestamp(),
                    b.end_dt().timestamp(),
                    if matches!(b.direction, Direction::Up) {
                        1
                    } else {
                        0
                    },
                    b.get_high(),
                    b.get_low(),
                )
            })
            .collect()
    }
    let mut cur =
        CZSC::new(c.bars_raw.clone(), c.max_bi_num, c.min_bi_len).expect("重放必须可构造");
    let mut stabilized = false;
    for _ in 0..5 {
        let next = CZSC::new(cur.bars_raw.clone(), cur.max_bi_num, cur.min_bi_len)
            .expect("重放必须可构造");
        let same = sig(&cur) == sig(&next);
        cur = next;
        if same {
            stabilized = true;
            break;
        }
    }
    prop_assert!(
        stabilized,
        "重放应在 <=5 轮内收敛到不动点（__reduce__ 依赖此假设）"
    );

    // ── 不变量 9：version == 喂入K线数（#2 缓存失效链根基）────
    // 注意 bars_raw ≠ 全量输入：update_bar 的 bars_raw.drain 会丢弃首笔
    // 起点之前的旧K（滚动裁剪窗口，__reduce__ 文档记载的既有行为，
    // proptest 首跑即抓到——bars_raw 是窗口不是历史）。
    prop_assert_eq!(
        c.version,
        n_fed as u64,
        "构造器 version 应逐根递增等于喂入数"
    );
    prop_assert!(
        c.bars_raw.len() <= n_fed,
        "bars_raw({}) 不得超过喂入数({})",
        c.bars_raw.len(),
        n_fed
    );

    // ── 不变量 10：线段（#6 特征序列法）结构自洽 ────────────────
    let xds = czsc_core::analyze::segment::build_xd_list(&c.get_finished_bis());
    for xd in &xds {
        prop_assert!(xd.len() >= 3, "确认段至少 3 笔");
        prop_assert!(xd.sdt < xd.edt, "段时间递增");
        prop_assert_eq!(xd.sdt, xd.bis[0].fx_a.dt, "段 sdt=首笔起点");
        prop_assert_eq!(xd.edt, xd.bis.last().unwrap().fx_b.dt, "段 edt=末笔终点");
        let h = xd.bis.iter().map(|b| b.get_high()).fold(f64::MIN, f64::max);
        let l = xd.bis.iter().map(|b| b.get_low()).fold(f64::MAX, f64::min);
        prop_assert!((xd.high - h).abs() < 1e-9, "段高点=成员笔极值");
        prop_assert!((xd.low - l).abs() < 1e-9, "段低点=成员笔极值");
    }
    for w in xds.windows(2) {
        prop_assert_ne!(w[0].direction, w[1].direction, "相邻段方向交替");
        prop_assert_eq!(
            w[0].bis.last().unwrap().fx_b.dt,
            w[1].bis[0].fx_a.dt,
            "相邻段共享转折点（前段末笔终点=后段首笔起点）"
        );
    }
    Ok(())
}
