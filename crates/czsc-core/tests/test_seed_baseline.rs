//! 优化 #4 —— 随机回归地基（二）：多 seed 结构指纹金丝雀基线。
//!
//! 与（一）互补：（一）断言"任何实现都必须成立的性质"，（二）锁定"当前
//! 实现的具体输出"。16 seed × 3 regime（趋势上/震荡/趋势下）× 400 根 →
//! 全量结构指纹（笔数/分型数/中枢数/逐笔端点/逐中枢区间）落盘
//! `fixtures/seed_baseline.json`。
//!
//! #5 等高盲区、#6 线段层、#7 触碰 remove_include / 笔算法时，输出漂移会
//! 让本测试变红——这是**有牙的防线**：有意变更必须
//! `UPDATE_BASELINE=1 cargo test -p czsc-core --test test_seed_baseline`
//! 重新生成、并在 commit/PR 中 review 指纹 diff；无意漂移（回归）直接拦截。
//!
//! 基线实弹验证：曾临时破坏 remove_include（Up 合并取低高）确认本测试变红
//! 后还原——防线不是恒绿摆设。

mod common;

use std::fmt::Write as _;
use std::path::PathBuf;

use common::gen_bars;
use czsc_core::analyze::CZSC;
use czsc_core::analyze::utils::get_valid_zs_seq;
use czsc_core::objects::direction::Direction;

/// 固定 seed 集：覆盖 16 个独立随机源 × 3 个 regime。
const SEEDS: [u64; 16] = [
    20261107,
    42,
    7,
    1234567,
    999983,
    2718281828,
    31415926,
    14142135,
    17320508,
    22360679,
    2999999,
    55555,
    80808080,
    123123123,
    6300000000,
    18446744073709551615,
];
/// (regime 名, drift)：趋势上 / 震荡 / 趋势下
const REGIMES: [(&str, f64); 3] = [("up", 0.25), ("flat", 0.0), ("down", -0.25)];
const N_BARS: usize = 400;
const VOL: f64 = 1.2;

fn fingerprint(c: &CZSC) -> String {
    let mut out = String::new();
    let bis = &c.bi_list;
    let fxs = c.get_fx_list();
    let zs = get_valid_zs_seq(&c.get_finished_bis());
    let xds = czsc_core::analyze::segment::build_xd_list(&c.get_finished_bis());
    let _ = writeln!(
        out,
        "bi={} fx={} zs={} xd={}",
        bis.len(),
        fxs.len(),
        zs.len(),
        xds.len()
    );
    for bi in bis {
        let dir = if matches!(bi.direction, Direction::Up) {
            "U"
        } else {
            "D"
        };
        let _ = writeln!(
            out,
            "  {dir} {}..{} {:.4}/{:.4}",
            bi.start_dt().timestamp(),
            bi.end_dt().timestamp(),
            bi.get_high(),
            bi.get_low(),
        );
    }
    for z in &zs {
        let _ = writeln!(
            out,
            "  Z {}..{} zg={:.4} zd={:.4} n={}",
            z.sdt.timestamp(),
            z.edt.timestamp(),
            z.zg,
            z.zd,
            z.bis.len(),
        );
    }
    for x in &xds {
        let _ = writeln!(
            out,
            "  X {}..{} h={:.4} l={:.4} n={}",
            x.sdt.timestamp(),
            x.edt.timestamp(),
            x.high,
            x.low,
            x.bis.len(),
        );
    }
    out
}

fn baseline_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/seed_baseline.json")
}

fn build_all() -> serde_json::Map<String, serde_json::Value> {
    let mut fps = serde_json::Map::new();
    for (regime, drift) in REGIMES {
        for &seed in &SEEDS {
            let bars = gen_bars(seed, N_BARS, VOL, drift);
            let c = CZSC::new(bars, 50, 6).expect("合法随机序列构造失败");
            fps.insert(format!("{regime}/{seed}"), fingerprint(&c).into());
        }
    }
    fps
}

#[test]
fn seed_baseline_matches() {
    let actual = serde_json::Value::Object(build_all());
    let path = baseline_path();

    if std::env::var("UPDATE_BASELINE").ok().as_deref() == Some("1") {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, serde_json::to_string_pretty(&actual).unwrap()).unwrap();
        panic!(
            "✅ 基线已重生成 → {}（请在 commit diff 中逐条 review 指纹变更后再提交）",
            path.display()
        );
    }

    let expected: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("读取基线失败({e})：首次生成请 UPDATE_BASELINE=1 重跑")),
    )
    .expect("基线文件必须是合法 JSON");

    assert_eq!(
        expected, actual,
        "多 seed 结构指纹漂移：算法输出与基线不一致。\n\
         若为有意变更（#5/#6/#7 等），先 review 指纹 diff，再：\n\
         UPDATE_BASELINE=1 cargo test -p czsc-core --test test_seed_baseline\n\
         并把新生成的 fixtures/seed_baseline.json 随变更一起提交；\n\
         若非有意变更，这就是一次回归——请先修回归再动基线。"
    );
}
