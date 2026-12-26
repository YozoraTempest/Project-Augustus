// SPDX-License-Identifier: GPL-3.0-only

//! 只接收当前席位裁剪过的查询结果。原版与 UiSpec 共用同一个投影。

use augustus_core::{
    query::{
        great_powers::Field,
        revolution::{ProvinceRevolution, RevolutionOverview, RevolutionQuote},
    },
    revolution_types::{
        CountryInstance, EffectiveAuthority, MilliPoints, Progress, RevolutionPhase,
    },
};
use godot::prelude::*;
use std::collections::BTreeMap;

fn known<T>(field: &Field<T>) -> Option<&T> {
    match field {
        Field::Known(value) => Some(value),
        Field::Unknown | Field::Hidden => None,
    }
}

fn points(value: MilliPoints) -> f64 {
    f64::from(value.0) / 1000.0
}

pub struct ProvinceView {
    pub state: &'static str,
    pub progress: Option<f64>,
    pub source: Option<String>,
    pub remaining_days: Option<u32>,
}

/// 不从可见分页推算中心正在传播的省数。名称回调只接收已授权的源省。
pub fn project_province(
    row: &ProvinceRevolution,
    name_of: impl FnOnce(u32) -> String,
) -> ProvinceView {
    let progress = known(&row.progress).copied();
    let source = known(&row.source).copied().flatten();
    let days = known(&row.remaining_days).copied().flatten();
    let state = match (row.center, progress) {
        (Field::Known(true), _) => "center",
        (_, Some(Progress::COMPLETE)) => "spread",
        (_, Some(p)) if p != Progress::ZERO || source.is_some() || days.is_some() => "spreading",
        _ if source.is_some() || days.is_some() => "spreading",
        _ => "unknown",
    };
    ProvinceView {
        state,
        progress: progress.map(|p| points(p.points())),
        source: source.filter(|_| state == "spreading").map(name_of),
        remaining_days: days,
    }
}

pub fn province_dictionary(
    row: &ProvinceRevolution,
    name_of: impl FnOnce(u32) -> String,
) -> VarDictionary {
    let view = project_province(row, name_of);
    let mut result = vdict! { "province" => row.province, "state" => view.state };
    if let Some(progress) = view.progress {
        result.set("progress", progress);
    }
    if let Some(source) = view.source {
        result.set("source", source.as_str());
    }
    if let Some(days) = view.remaining_days {
        result.set("remaining_days", days);
    }
    result
}

/// 专制来自同一席位的政府查询，革命概览本身没有专制读数。
pub fn overview_dictionary(
    row: &RevolutionOverview,
    actor: &CountryInstance,
    absolutism: Field<MilliPoints>,
    maximum_absolutism: Field<MilliPoints>,
) -> VarDictionary {
    let mut view = VarDictionary::new();
    if let Field::Known(phase) = row.phase {
        view.set(
            "phase",
            match phase {
                RevolutionPhase::Dormant => "dormant",
                RevolutionPhase::Active => "active",
                RevolutionPhase::Extinguished => "extinguished",
                RevolutionPhase::Ended => "ended",
            },
        );
    }
    if let Field::Known(target) = &row.target {
        view.set("is_target", target.as_ref() == Some(actor));
        if let Some(country) = target {
            view.set("target", country.tag.as_str());
        }
    }
    let meter = match row.authority {
        Field::Known(EffectiveAuthority::Absolutism) => {
            Some(("absolutism", absolutism, maximum_absolutism))
        }
        Field::Known(EffectiveAuthority::Zeal) => {
            Some(("revolutionary_zeal", row.zeal, row.maximum_zeal))
        }
        _ => None,
    };
    if let Some((kind, value, maximum)) = meter {
        view.set("authority", kind);
        if let Field::Known(n) = value {
            view.set("value", points(n));
        }
        if let Field::Known(n) = maximum {
            view.set("maximum", points(n));
        }
    }
    if let Field::Known(progress) = row.coverage {
        view.set("coverage", points(progress.points()));
    }
    let sources: Array<VarDictionary> = row
        .sources
        .iter()
        .map(|source| {
            let mut line = vdict! {
                "rule_key" => source.rule_key.as_str(), "scope" => source.scope.as_str(),
                "unit" => source.unit.as_str(),
            };
            if let Field::Known(delta) = source.delta {
                line.set("delta", points(delta));
            }
            if let Field::Known(Some(date)) = source.expires_on {
                line.set("expires_on", date.to_string().as_str());
            }
            if let Field::Known(Some(reason)) = source.blocked_by {
                line.set("reason", reason.to_string().as_str());
            }
            line
        })
        .collect();
    view.set("sources", &sources);
    view
}

/// u64 在 Variant 中不能全部表示为有符号整数，按十进制原样回送。
pub fn confirmation(
    action: &str,
    visible_version: u64,
    quote: &RevolutionQuote,
) -> Option<BTreeMap<&'static str, String>> {
    if !matches!(action, "embrace" | "claim")
        || !quote.executable
        || !matches!(quote.blocked_by, Field::Known(None))
    {
        return None;
    }
    let e = quote.expected.as_ref()?;
    Some(BTreeMap::from([
        ("action", action.to_owned()),
        ("actor", e.actor.tag.clone()),
        ("generation", e.actor.generation.to_string()),
        ("seat_generation", e.seat_generation.to_string()),
        ("date", e.date.to_string()),
        ("scenario_version", e.scenario_version.to_string()),
        ("action_sequence", e.action_sequence.to_string()),
        ("quote_token", e.quote_token.to_string()),
        ("visible_version", visible_version.to_string()),
    ]))
}

/// 参数直接取自核心报价的 project，禁止根据可执行性在两种操作之间自动回退。
pub fn quote_dictionary((action, version, quote): (&str, u64, RevolutionQuote)) -> VarDictionary {
    let order = confirmation(action, version, &quote);
    let mut view = vdict! { "action" => action, "executable" => order.is_some() };
    if let Some(order) = order {
        let mut expected = VarDictionary::new();
        for (key, value) in order {
            expected.set(key, value.as_str());
        }
        view.set("expected", &expected);
    }
    if let Field::Known(Some(reason)) = quote.blocked_by {
        view.set("reason", reason.to_string().as_str());
    }
    if let Field::Known(cost) = quote.military_power_cost {
        view.set("military_power_cost", cost);
    }
    if let Field::Known(balance) = quote.military_power_balance {
        view.set("military_power_balance", balance);
    }
    if let Field::Known(Some(date)) = quote.cooldown_until {
        view.set("cooldown_until", date.to_string().as_str());
    }
    if let Field::Known(reforms) = quote.reform_changes {
        view.set(
            "reform_changes",
            &PackedStringArray::from_iter(reforms.iter().map(|s| GString::from(s.as_str()))),
        );
    }
    if let Field::Known(allies) = quote.alliance_changes {
        view.set(
            "alliance_changes",
            &PackedStringArray::from_iter(allies.iter().map(|c| GString::from(c.tag.as_str()))),
        );
    }
    view.set(
        "consequences",
        &PackedStringArray::from_iter(quote.consequences.iter().map(|s| GString::from(s.as_str()))),
    );
    view
}

#[cfg(test)]
mod f26_quotes {
    use super::*;
    use augustus_core::{GameDate, revolution_types::RevolutionExpectation};

    #[test]
    fn visible_progress_does_not_disclose_hidden_origin_or_invent_zero() {
        let mut row = ProvinceRevolution {
            province: 1,
            center: Field::Known(false),
            source: Field::Known(Some(7)),
            progress: Field::Known(Progress::ZERO),
            remaining_days: Field::Known(Some(3)),
        };
        let open = project_province(&row, |id| format!("P{id}"));
        assert_eq!(open.source.as_deref(), Some("P7"));
        assert_eq!(open.progress, Some(0.0));
        row.source = Field::Hidden;
        row.progress = Field::Unknown;
        let limited = project_province(&row, |_| panic!("hidden source lookup"));
        assert_eq!(limited.state, "spreading");
        assert_eq!(limited.source, None);
        assert_eq!(limited.progress, None);
        row.remaining_days = Field::Hidden;
        assert_eq!(project_province(&row, |_| unreachable!()).state, "unknown");
    }

    #[test]
    fn claim_and_embrace_keep_distinct_confirmation_and_full_token() {
        let mut q = RevolutionQuote {
            executable: true,
            blocked_by: Field::Known(None),
            military_power_cost: Field::Known(0),
            military_power_balance: Field::Known(20),
            alliance_changes: Field::Hidden,
            reform_changes: Field::Unknown,
            cooldown_until: Field::Known(None),
            consequences: vec![],
            expected: Some(RevolutionExpectation {
                actor: CountryInstance {
                    tag: "AAA".into(),
                    generation: 3,
                },
                seat_generation: 4,
                date: GameDate::new(1789, 1, 1).unwrap(),
                scenario_version: 5,
                action_sequence: 6,
                quote_token: u64::MAX,
            }),
        };
        for action in ["claim", "embrace"] {
            let order = confirmation(action, 7, &q).unwrap();
            assert_eq!(order["action"], action);
            assert_eq!(order["quote_token"], u64::MAX.to_string());
        }
        assert!(confirmation("spread", 7, &q).is_none());
        q.expected = None;
        assert!(confirmation("claim", 7, &q).is_none());
    }
}
