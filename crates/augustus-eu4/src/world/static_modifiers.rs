// SPDX-License-Identifier: GPL-3.0-only

//! 静态声明的装配归属。调用方在各自的覆盖顺序中处理声明，保留独立来源。

use crate::script;
use augustus_core::{ModifierKey, ModifierScope, ModifierValue};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StaticBinding {
    /// 领域基础量，沿用该领域的精度、缺省值和校验。
    Base(ModifierKey),
    /// 按当前块的条件进入普通修正表。
    Modifier(ModifierKey),
    /// 专用结算或专门的资格判定（例如属国年税）。
    Settlement(ModifierKey),
    /// 已知字段在此块不适用。
    Unsupported,
}

/// 未纳入此处装配的块、键或作用域返回 None，不能据此推断其他领域不支持。
pub fn resolve_binding(block: &str, field: &str, scope: ModifierScope) -> Option<StaticBinding> {
    use ModifierKey::*;
    use StaticBinding::*;
    if scope != ModifierScope::Country {
        return None;
    }
    let key = script::parse_modifier_key(field)?;
    Some(match (block, key) {
        ("all_nations" | "subject_nation", GlobalTaxIncome) => Settlement(key),
        ("subject_nation", _) => Modifier(key),
        ("base_values", GlobalMissionaryStrength) if field == "local_missionary_strength" => {
            Unsupported
        }
        ("base_values", MonthlyMandate | YearlyMeritocracy | VassalIncome) => Settlement(key),
        (
            "base_values",
            NavyTraditionDecay
            | Merchants
            | NumAcceptedCultures
            | GlobalManpower
            | ToleranceOwn
            | ToleranceHeretic
            | ToleranceHeathen
            | GlobalMissionaryStrength
            | MaxAbsolutism
            | MonthlySplendor
            | Missionaries
            | NumOfParliamentIssues,
        ) => Base(key),
        (
            "base_values" | "peace" | "stability" | "positive_stability" | "negative_stability"
            | "prestige" | "legitimacy",
            _,
        ) => {
            if script::is_fixed_faith_income_key(key) {
                Settlement(key)
            } else {
                Modifier(key)
            }
        }
        _ => return None,
    })
}

/// 普通修正的单位转换。专用基础仍由领域读取器校验。
pub fn parse_value(field: &str, raw: &str) -> Option<(ModifierKey, ModifierValue)> {
    script::parse_modifier_value(field, raw)
}

pub(crate) fn country(block: &str, field: &str) -> Option<StaticBinding> {
    resolve_binding(block, field, ModifierScope::Country)
}
