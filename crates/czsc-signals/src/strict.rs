//! 旧信号键 strict 校验器（优化 #9）。
//!
//! 背景：PR #368 的 34 项 k3 破坏性迁移（见 docs/signal_contracts.md）不提供
//! 旧键别名——旧策略条件（signals_all/any/not）解析合法但**永远不再匹配**
//! 新输出，策略照常运行而无人察觉（"做了还骗人"的静默失败）。本模块把
//! 失配变成显式可诊断：规则化对照注册表（无需硬编码迁移表——迁移模式
//! 统一为「旧 k3 缺版本后缀」或「k3 版本与注册版本不一致」）。
//!
//! 用法：
//! - 主动诊断：`validate_signal_keys(&["...旧键..."])` 返回问题清单与建议新键；
//! - 严格门禁：**默认开启**（HULV-110，2026-12-20 华滤定案）——event 编译
//!   遇到问题键直接报错（fail-loud）；显式设置 `CZSC_STRICT_SIGNAL_KEYS=0`
//!   可整体关闭（兼容逃生门）。

use crate::registry::{SIGNAL_REGISTRY, TRADER_SIGNAL_REGISTRY};
use czsc_core::objects::signal::Signal;
use std::collections::HashSet;

/// 键问题类型
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum KeyIssueKind {
    /// 键格式无法解析（k1_k2_k3_v1_v2_v3_score 七段）
    FormatError,
    /// k3 版本与注册模板不一致（含无版本旧键）——迁移导致永远失配
    OldKeyVersion,
    /// 与任何注册信号的模板都对不上（可能是笔误或未注册信号）
    UnknownSignal,
}

/// 单个键的诊断结果
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct KeyIssue {
    pub key: String,
    pub kind: KeyIssueKind,
    /// 可推出的修正建议（新键或候选信号名）
    pub suggestion: String,
}

/// strict 门禁是否开启：**默认开启**（HULV-110，2026-12-20 定案），仅显式
/// 设置 `CZSC_STRICT_SIGNAL_KEYS=0` 时关闭（兼容逃生门）。
pub fn strict_mode_enabled() -> bool {
    std::env::var("CZSC_STRICT_SIGNAL_KEYS")
        .map(|v| v != "0")
        .unwrap_or(true)
}

/// 提取尾部版本数字串（`BS辅助V230422` -> Some("230422")，`BUY1` -> None）。
/// 版本惯例为 V+6/8 位日期串；短数字（如 BUY1 的 1 是名字的一部分）不算
/// 版本——阈值 >=6 位。
fn trailing_digits(s: &str) -> Option<&str> {
    let b = s.as_bytes();
    let mut i = b.len();
    while i > 0 && b[i - 1].is_ascii_digit() {
        i -= 1;
    }
    if b.len() - i >= 6 {
        Some(&s[i..])
    } else {
        None
    }
}

/// template 段（k2/k3）字面匹配：`{...}` 占位符匹配任意非空子串，
/// 字面子串必须按序出现（子序列匹配）。`D{di}T{th}MACD面积背驰`
/// 匹配 `D1T50MACD面积背驰`；`BUY1V221126` 匹配 `BUY1{v}` 类模板。
fn template_matches(template: &str, value: &str) -> bool {
    let mut vi = 0usize;
    let mut lit = template;
    while let Some(start) = lit.find('{') {
        let before = &lit[..start];
        if before.is_empty() {
            // 相邻占位符
        } else if let Some(pos) = value[vi..].find(before) {
            vi += pos + before.len();
        } else {
            return false;
        }
        let Some(end_rel) = lit[start..].find('}') else {
            return false; // 模板本身非法
        };
        lit = &lit[start + end_rel + 1..];
    }
    if lit.is_empty() {
        // 结尾是占位符：剩余 value 非空即可
        vi < value.len()
    } else {
        value[vi..].ends_with(lit)
    }
}

/// 模板第三段尾部版本（`BS辅助V230422` / `V230228` -> "230422"/"230228"）。
fn template_k3_version(t3: &str) -> Option<&str> {
    trailing_digits(t3)
}

/// 模板分段：按 '_' 切分，但 `{...}` 占位符视为整体不切（参数名可含下划线，
/// 如 zdy_macd24_bc_V261220 的 `{peak_ratio}`、pos 族的 `{pos_name}` 与
/// 均线系的 `{ma_type}`——朴素 `split('_')` 会把占位符切断，致健康键误报
/// unknown_signal，HULV-125）。
fn split_template_segments(template: &str) -> Vec<&str> {
    let mut segs = Vec::new();
    let mut start = 0usize;
    let mut depth = 0usize;
    for (i, ch) in template.char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            '_' if depth == 0 => {
                segs.push(&template[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    segs.push(&template[start..]);
    segs
}

/// 校验单个信号键。返回 None 表示键健康（能对上注册模板且版本一致）。
pub fn validate_signal_key(key: &str) -> Option<KeyIssue> {
    if let Err(e) = key.parse::<Signal>() {
        return Some(KeyIssue {
            key: key.to_string(),
            kind: KeyIssueKind::FormatError,
            suggestion: format!("格式应为 k1_k2_k3_v1_v2_v3_score：{e}"),
        });
    }
    // 字段私有（SignalRef 封装）：格式已由 from_str 校验，此处自行分段
    let parts: Vec<&str> = key.split('_').collect();
    let k2 = parts[1].to_string();
    let k3 = parts[2].to_string();
    let key_ver = trailing_digits(&k3).map(|s| s.to_string());

    // 在两个注册表中找模板命中（k2 + k3 前缀双匹配）
    let mut best: Option<(&'static str, &'static str, String)> = None; // (name, t3, 新k3版本)
    let mut near: Vec<&'static str> = Vec::new();
    for (name, meta) in SIGNAL_REGISTRY.iter() {
        let segs: Vec<&str> = split_template_segments(meta.param_template);
        if segs.len() < 3 {
            continue;
        }
        let (t2, t3) = (segs[1], segs[2]);
        if template_matches(t2, &k2) {
            let t3_ver = template_k3_version(t3).unwrap_or("").to_string();
            // k3 前缀匹配：去掉尾部版本后的字面前缀须模板匹配
            let k3_no_ver = k3_no_ver_hint(&k3, &key_ver);
            let t3_no_ver = match template_k3_version(t3) {
                Some(v) => t3
                    .strip_suffix(v)
                    .unwrap_or(t3)
                    .strip_suffix('V')
                    .unwrap_or(t3.strip_suffix(v).unwrap_or(t3)),
                None => t3,
            };
            if template_matches(t3_no_ver, k3_no_ver.as_str()) || template_matches(t3, k3.as_str())
            {
                if key_ver.as_deref() == Some(t3_ver.as_str()) {
                    return None; // 版本一致：健康
                }
                best = Some((name, t3, t3_ver));
            }
        } else if template_matches(segs.get(2).copied().unwrap_or(""), &k3) {
            near.push(name);
        }
    }
    // trader 注册表：k2 与 k3 都必须匹配（trader 模板的 k2 常为双频占位符
    // 如 {freq1}_{freq2}_...，纯 k2 匹配会全通配抢答）
    for (name, meta) in TRADER_SIGNAL_REGISTRY.iter() {
        let segs: Vec<&str> = split_template_segments(meta.param_template);
        if segs.len() < 3 {
            continue;
        }
        let t3 = segs[2];
        if !template_matches(segs[1], &k2) {
            continue;
        }
        let k3_no_ver2 = k3_no_ver_hint(&k3, &key_ver);
        let t3_no_ver2 = match template_k3_version(t3) {
            Some(v) => t3
                .strip_suffix(v)
                .unwrap_or(t3)
                .strip_suffix('V')
                .unwrap_or(t3),
            None => t3,
        };
        if template_matches(t3_no_ver2, &k3_no_ver2) || template_matches(t3, &k3) {
            let t3_ver = template_k3_version(t3).unwrap_or("").to_string();
            if key_ver.as_deref() == Some(t3_ver.as_str()) {
                return None;
            }
            best = Some((name, t3, t3_ver));
        }
    }

    if let Some((name, _t3, t3_ver)) = best {
        // 版本不一致（含旧键无版本）：给出替换建议
        let prefix = k3_no_ver_hint(&k3, &key_ver);
        let new_k3 = if t3_ver.is_empty() {
            k3.clone()
        } else {
            format!("{prefix}V{t3_ver}")
        };
        return Some(KeyIssue {
            key: key.to_string(),
            kind: KeyIssueKind::OldKeyVersion,
            suggestion: format!(
                "信号 {name} 的注册 k3 版本为 V{t3_ver}；建议改键为 {}（原键将永远失配，见 docs/signal_contracts.md）",
                key.replacen(k3.as_str(), new_k3.as_str(), 1)
            ),
        });
    }
    let hint = if near.is_empty() {
        "无近似候选，请检查信号名拼写".to_string()
    } else {
        format!(
            "近似候选：{}",
            near.iter().take(3).copied().collect::<Vec<_>>().join(", ")
        )
    };
    Some(KeyIssue {
        key: key.to_string(),
        kind: KeyIssueKind::UnknownSignal,
        suggestion: hint,
    })
}

fn k3_no_ver_hint(k3: &str, key_ver: &Option<String>) -> String {
    match key_ver {
        Some(v) => {
            let stripped = k3.strip_suffix(v.as_str()).unwrap_or(k3);
            // 去版本后同时去紧邻的版本分隔 V（BUY1V221126 -> BUY1 而非 BUY1V）
            stripped.strip_suffix('V').unwrap_or(stripped).to_string()
        }
        None => k3.to_string(),
    }
}

/// 批量校验：返回全部问题键（空切片 = 全部健康）。
pub fn validate_signal_keys(keys: &[String]) -> Vec<KeyIssue> {
    let mut seen = HashSet::new();
    keys.iter()
        .filter(|k| seen.insert(k.as_str()))
        .filter_map(|k| validate_signal_key(k))
        .collect()
}
