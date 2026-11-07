//! 优化 #9 —— 旧信号键 strict 校验器回归测试。
//!
//! 用 docs/signal_contracts.md 迁移表中的真实旧键形态验证：缺版本旧键、
//! 错版本旧键（通道V230507）、健康新键、格式错、未知信号。

use czsc_signals::strict::{KeyIssueKind, validate_signal_key, validate_signal_keys};

#[test]
fn old_key_without_version_flagged_with_suggestion() {
    // PR #368 迁移：BUY1 -> BUY1V221126（cxt_first_buy_V221126）
    let issue =
        validate_signal_key("30分钟_D1B_BUY1_任意_任意_任意_0").expect("旧无版本键必须被识别");
    assert_eq!(issue.kind, KeyIssueKind::OldKeyVersion);
    assert!(
        issue.suggestion.contains("BUY1V221126"),
        "建议应含新键 BUY1V221126：{}",
        issue.suggestion
    );
    assert!(
        issue
            .suggestion
            .contains("30分钟_D1B_BUY1V221126_任意_任意_任意_0"),
        "建议应给出完整替换键：{}",
        issue.suggestion
    );
}

#[test]
fn old_version_key_flagged() {
    // 通道V230507 -> 通道V230508（bar_channel）
    let issue = validate_signal_key("30分钟_D1M10_通道V230507_任意_任意_任意_0")
        .expect("旧版本键必须被识别");
    assert_eq!(issue.kind, KeyIssueKind::OldKeyVersion);
    assert!(
        issue.suggestion.contains("通道V230508"),
        "建议应含新版本 通道V230508：{}",
        issue.suggestion
    );
}

#[test]
fn healthy_new_key_passes() {
    assert!(
        validate_signal_key("30分钟_D1F_分型强弱V221107_强_任意_任意_0").is_none(),
        "版本一致的健康键不应报问题"
    );
    assert!(
        validate_signal_key("30分钟_T0#10_时间区间V221111_任意_任意_任意_0").is_none(),
        "占位符渲染键（含 #）应健康"
    );
}

#[test]
fn format_error_and_unknown() {
    let issue = validate_signal_key("不是信号键").expect("格式错必须报");
    assert_eq!(issue.kind, KeyIssueKind::FormatError);

    let issue =
        validate_signal_key("30分钟_D1Z_不存在的信号XYZ_任意_任意_任意_0").expect("未知信号必须报");
    assert_eq!(issue.kind, KeyIssueKind::UnknownSignal);
}

#[test]
fn batch_dedup_and_aggregation() {
    let keys: Vec<String> = vec![
        "30分钟_D1B_BUY1_任意_任意_任意_0".to_string(),
        "30分钟_D1B_BUY1_任意_任意_任意_0".to_string(), // 重复应去重
        "30分钟_D1F_分型强弱V221107_强_任意_任意_0".to_string(), // 健康
        "30分钟_D1M10_通道V230507_任意_任意_任意_0".to_string(),
    ];
    let issues = validate_signal_keys(&keys);
    assert_eq!(issues.len(), 2, "4 键（去重后 3）应报 2 个问题：{issues:?}");
    assert!(issues.iter().all(|i| i.kind == KeyIssueKind::OldKeyVersion));
}
