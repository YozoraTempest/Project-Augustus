// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    Money,
    script::{ScriptCatalog, ScriptedPeaceTreaty, ScriptedWarscoreCost, TriggerExpr},
};

use super::{
    Compiler, Field,
    action_declarations::{boolean, effect, fields, scalar, score},
    diplomatic_actions::trigger,
};

pub(super) fn compile(c: &mut Compiler<'_>, f: &Field, catalog: &mut ScriptCatalog) {
    catalog.scripted_peace_treaties.remove(&f.key);
    if let Some(treaty) = read_treaty(c, f) {
        catalog
            .scripted_peace_treaties
            .insert(f.key.clone(), treaty);
    } else {
        c.invalid(f);
    }
}

fn read_treaty(c: &mut Compiler<'_>, f: &Field) -> Option<ScriptedPeaceTreaty> {
    if !fields(
        c,
        f,
        &[
            "category",
            "power_projection",
            "power_cost_base",
            "prestige_base",
            "ae_base",
            "warscore_cost",
            "warscore_cap",
            "requires_demand_independence",
            "is_make_subject",
            "requires_is_allowed",
            "applies_to_war_target",
            "is_visible",
            "is_allowed",
            "effect",
            "ai_weight",
        ],
    ) {
        return None;
    }
    let category = field_or(f, "category", 6u8, |part| scalar(part)?.parse().ok())?;
    if category > 6 {
        return None;
    }
    let warscore_cap = field_or(f, "warscore_cap", None, |part| {
        let cap = amount(part)?;
        Some((cap >= Money::ZERO).then_some(cap))
    })?;
    let warscore_cost = match f.get("warscore_cost") {
        Some(block) => cost(c, block)?,
        None => ScriptedWarscoreCost::default(),
    };
    Some(ScriptedPeaceTreaty {
        category,
        power_projection: field_or(f, "power_projection", None, |part| {
            Some(Some(scalar(part)?.to_owned()))
        })?,
        power_cost_base: field_or(f, "power_cost_base", Money::ZERO, amount)?,
        prestige_base: field_or(f, "prestige_base", Money::ZERO, amount)?,
        ae_base: field_or(f, "ae_base", Money::ZERO, amount)?,
        warscore_cost,
        warscore_cap,
        requires_demand_independence: field_or(f, "requires_demand_independence", false, boolean)?,
        is_make_subject: field_or(f, "is_make_subject", false, boolean)?,
        requires_is_allowed: field_or(f, "requires_is_allowed", false, boolean)?,
        applies_to_war_target: field_or(f, "applies_to_war_target", false, boolean)?,
        is_visible: f
            .get("is_visible")
            .map_or(TriggerExpr::Always(true), |part| trigger(c, part)),
        is_allowed: f
            .get("is_allowed")
            .map_or(TriggerExpr::Always(true), |part| trigger(c, part)),
        effect: effect(c, f.get("effect")?)?,
        ai_weight: f.get("ai_weight").map(|block| score(c, block, false)),
    })
}

fn cost(c: &mut Compiler<'_>, f: &Field) -> Option<ScriptedWarscoreCost> {
    if !fields(
        c,
        f,
        &[
            "all_provinces",
            "no_provinces",
            "owner_keeps",
            "conquered",
            "returned_core",
            "released_nation",
            "cancelled_subject",
            "concede_colonial_region",
        ],
    ) {
        return None;
    }
    let coefficient = |name| field_or(f, name, Money::ZERO, amount);
    Some(ScriptedWarscoreCost {
        all_provinces: coefficient("all_provinces")?,
        no_provinces: coefficient("no_provinces")?,
        owner_keeps: coefficient("owner_keeps")?,
        conquered: coefficient("conquered")?,
        returned_core: coefficient("returned_core")?,
        released_nation: coefficient("released_nation")?,
        cancelled_subject: coefficient("cancelled_subject")?,
        concede_colonial_region: coefficient("concede_colonial_region")?,
    })
}

fn amount(f: &Field) -> Option<Money> {
    scalar(f)?.parse().ok()
}

fn field_or<T>(
    f: &Field,
    key: &str,
    default: T,
    parse: impl FnOnce(&Field) -> Option<T>,
) -> Option<T> {
    match f.get(key) {
        Some(part) => parse(part),
        None => Some(default),
    }
}
