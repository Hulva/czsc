use czsc_core::objects::position::Position;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventCondition {
    pub key_id: u32,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventClause {
    pub all: Vec<EventCondition>,
    pub any: Vec<EventCondition>,
    pub not: Vec<EventCondition>,
}

#[derive(Debug, Clone, Default)]
pub struct CompiledEventPlan {
    pub key_ids: BTreeMap<String, u32>,
    pub by_position: BTreeMap<String, Vec<EventClause>>,
}

fn parse_condition(sig: &str, key_ids: &mut BTreeMap<String, u32>) -> Option<EventCondition> {
    let mut parts = sig.split('_');
    let k1 = parts.next()?;
    let k2 = parts.next()?;
    let k3 = parts.next()?;
    let v1 = parts.next().unwrap_or("其他");
    let key = format!("{k1}_{k2}_{k3}");
    let key_id = if let Some(x) = key_ids.get(key.as_str()) {
        *x
    } else {
        let x = key_ids.len() as u32;
        key_ids.insert(key.clone(), x);
        x
    };
    Some(EventCondition {
        key_id,
        value: v1.to_string(),
    })
}

pub fn compile_events(positions: &[Position]) -> CompiledEventPlan {
    compile_events_with(positions, czsc_signals::strict::strict_mode_enabled())
}

/// 带显式 strict 开关的事件编译（优化 #9）：strict=true 时旧迁移键
/// （解析合法但永远不匹配新输出）与格式坏键直接 panic（fail-loud），
/// 由 `compile_events` 按 CZSC_STRICT_SIGNAL_KEYS 环境变量启用。
pub fn compile_events_with(positions: &[Position], strict: bool) -> CompiledEventPlan {
    let mut key_ids = BTreeMap::new();
    let mut by_position = BTreeMap::new();

    for p in positions {
        let mut clauses = Vec::new();
        for e in p.opens.iter().chain(p.exits.iter()) {
            let all_keys: Vec<String> = e
                .signals_all
                .iter()
                .chain(e.signals_any.iter())
                .chain(e.signals_not.iter())
                .map(|x| x.to_string())
                .collect();
            if strict {
                for k in &all_keys {
                    if parse_condition(k.as_str(), &mut key_ids.clone()).is_none() {
                        panic!(
                            "[CZSC_STRICT_SIGNAL_KEYS] 位置 {} 的事件条件键格式无法解析：{k}",
                            p.name
                        );
                    }
                }
                let issues = czsc_signals::strict::validate_signal_keys(&all_keys);
                if !issues.is_empty() {
                    panic!(
                        "[CZSC_STRICT_SIGNAL_KEYS] 位置 {} 的信号键存在迁移/失配问题：\n{}",
                        p.name,
                        issues
                            .iter()
                            .map(|i| format!("  {} <- {}", i.suggestion, i.key))
                            .collect::<Vec<_>>()
                            .join("\n")
                    );
                }
            }
            let all = e
                .signals_all
                .iter()
                .filter_map(|x| parse_condition(x.to_string().as_str(), &mut key_ids))
                .collect();
            let any = e
                .signals_any
                .iter()
                .filter_map(|x| parse_condition(x.to_string().as_str(), &mut key_ids))
                .collect();
            let not = e
                .signals_not
                .iter()
                .filter_map(|x| parse_condition(x.to_string().as_str(), &mut key_ids))
                .collect();
            clauses.push(EventClause { all, any, not });
        }
        by_position.insert(p.name.clone(), clauses);
    }

    CompiledEventPlan {
        key_ids,
        by_position,
    }
}

#[cfg(test)]
mod tests {
    use super::compile_events;
    use czsc_core::objects::position::Position;

    #[test]
    fn compile_events_extracts_key_ids() {
        let p: Position = serde_json::from_value(serde_json::json!({
            "name": "P",
            "symbol": "000001.SZ",
            "opens": [{
                "name": "开多",
                "operate": "开多",
                "signals_all": ["30分钟_D1_表里关系V230101_向上_任意_任意_0"],
                "signals_any": [],
                "signals_not": []
            }],
            "exits": [],
            "interval": 0,
            "timeout": 10,
            "stop_loss": 100.0,
            "T0": false
        }))
        .expect("position from value");
        let plan = compile_events(&[p]);
        assert!(!plan.key_ids.is_empty());
        assert!(plan.by_position.contains_key("P"));
    }
}

#[cfg(test)]
mod strict_tests {
    use super::compile_events_with;
    use czsc_core::objects::position::Position;
    use std::panic;

    fn pos_with_keys(keys: &[&str]) -> Position {
        serde_json::from_value(serde_json::json!({
            "name": "P",
            "symbol": "000001.SZ",
            "opens": [{
                "name": "开多",
                "operate": "开多",
                "signals_all": keys,
                "signals_any": [],
                "signals_not": []
            }],
            "exits": [],
            "interval": 0,
            "timeout": 10,
            "stop_loss": 100.0,
            "T0": false
        }))
        .expect("position from value")
    }

    #[test]
    fn strict_mode_panics_on_old_key() {
        let pos = pos_with_keys(&["30分钟_D1B_BUY1_任意_任意_任意_0"]);
        let r = panic::catch_unwind(|| compile_events_with(std::slice::from_ref(&pos), true));
        assert!(
            r.is_err(),
            "strict 模式下旧键 BUY1（应迁移为 BUY1V221126）必须报错"
        );
    }

    #[test]
    fn strict_mode_passes_on_healthy_key() {
        let pos = pos_with_keys(&["30分钟_D1B_BUY1V221126_任意_任意_任意_0"]);
        let plan = compile_events_with(std::slice::from_ref(&pos), true);
        assert!(!plan.by_position.is_empty());
    }

    #[test]
    fn default_mode_tolerates_old_key_silently() {
        // 默认（非 strict）行为保持向后兼容：旧键不炸（但也不匹配——
        // 这正是 #9 文档化的静默失配现状，strict 是自愿开启的升级路径）
        let pos = pos_with_keys(&["30分钟_D1B_BUY1_任意_任意_任意_0"]);
        let plan = compile_events_with(std::slice::from_ref(&pos), false);
        assert!(!plan.by_position.is_empty());
    }
}
