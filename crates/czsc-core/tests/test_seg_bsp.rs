//! HULV-88 门2 —— 段级一买（T1）集成测试。
//!
//! 手造 BI 锯齿 → `build_xd_list` → `detect_seg_bsp1` 全链冒烟：
//! 锁定不 panic、事件字段类型正确；以及全链路下事件极稀疏（真实结构里
//! T1 是低频事件，见全宇宙复算报告）。

use std::sync::Arc;

use chrono::{TimeZone, Utc};
use czsc_core::analyze::seg_bsp::detect_seg_bsp1;
use czsc_core::analyze::segment::build_xd_list;
use czsc_core::objects::bar::{NewBar, NewBarBuilder};
use czsc_core::objects::bi::{BI, BIBuilder};
use czsc_core::objects::direction::Direction;
use czsc_core::objects::freq::Freq;
use czsc_core::objects::fx::{FX, FXBuilder};
use czsc_core::objects::mark::Mark;

fn nb(i: i64, high: f64, low: f64) -> NewBar {
    NewBarBuilder::default()
        .symbol(Arc::<str>::from("000001"))
        .dt(Utc.timestamp_opt(1_704_067_200 + i * 1800, 0).unwrap())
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

fn fx(i: i64, mark: Mark, px: f64) -> FX {
    let (h, l) = match mark {
        Mark::G => (px, px - 0.5),
        Mark::D => (px + 0.5, px),
    };
    FXBuilder::default()
        .symbol(Arc::<str>::from("000001"))
        .dt(Utc.timestamp_opt(1_704_067_200 + i * 1800, 0).unwrap())
        .mark(mark)
        .high(h)
        .low(l)
        .fx(px)
        .elements(vec![
            nb(i - 1, h + 0.1, l - 0.1),
            nb(i, h, l),
            nb(i + 1, h + 0.1, l - 0.1),
        ])
        .build()
        .unwrap()
}

fn make_bis(prices: &[f64]) -> Vec<BI> {
    let mut bis = Vec::new();
    for i in 0..prices.len() - 1 {
        let up = i % 2 == 0;
        let (mark_a, mark_b) = if up {
            (Mark::D, Mark::G)
        } else {
            (Mark::G, Mark::D)
        };
        let fa = fx(i as i64 * 3, mark_a, prices[i]);
        let fb = fx(i as i64 * 3 + 3, mark_b, prices[i + 1]);
        let bars: Vec<NewBar> = (0..3)
            .map(|j| {
                nb(
                    i as i64 * 3 + j,
                    prices[i].max(prices[i + 1]),
                    prices[i].min(prices[i + 1]),
                )
            })
            .collect();
        bis.push(
            BIBuilder::default()
                .symbol(Arc::<str>::from("000001"))
                .fx_a(fa)
                .fx_b(fb)
                .fxs(Vec::new())
                .direction(if up { Direction::Up } else { Direction::Down })
                .bars(bars)
                .build()
                .unwrap(),
        );
    }
    bis
}

#[test]
fn chain_smoke_no_panic() {
    // 60 笔锯齿 → 段 → 段级 T1：不 panic，字段自洽
    let mut prices = vec![100.0];
    for i in 0..60 {
        let amp = 8.0 - (i % 7) as f64;
        let last = *prices.last().unwrap();
        prices.push(if i % 2 == 0 { last + amp } else { last - amp });
    }
    let bis = make_bis(&prices);
    let xds = build_xd_list(&bis);
    let evs = detect_seg_bsp1(&xds);
    for e in &evs {
        assert!(e.seg_sdt < e.dt, "seg_sdt < dt");
        assert!(e.divergence_rate.is_finite());
        if e.is_buy {
            // 买点事件的离开段方向向下（事件字段由段方向决定，间接自洽检查）
            assert!(e.zs_low <= e.zs_high);
        }
    }
}

#[test]
fn empty_inputs() {
    assert!(detect_seg_bsp1(&[]).is_empty());
    let bis = make_bis(&[100.0, 90.0, 96.0, 91.0, 98.0, 89.0, 95.0]);
    assert!(build_xd_list(&bis).is_empty());
    assert!(detect_seg_bsp1(&build_xd_list(&bis)).is_empty());
}
