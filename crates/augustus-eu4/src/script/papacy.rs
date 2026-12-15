// SPDX-License-Identifier: GPL-3.0-only

use super::{Macros, ScriptDiagnostic, declarations, scaled_define};
use crate::{Defines, Error, content::ContentStack};
use augustus_core::PapacyRules;

pub(crate) fn compile(
    stack: &ContentStack,
    defines: &Defines,
    macros: &Macros,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> Result<PapacyRules, Error> {
    let mut rules = PapacyRules {
        great_power_count: scaled_define(defines, "NDiplomacy", "NUM_OF_GREAT_POWERS", 1)?,
        amount_of_active_cardinals: defines
            .u32("NDiplomacy", "AMOUNT_OF_ACTIVE_CARDINALS")?
            .unwrap_or_default(),
        amount_of_future_cardinals: defines
            .u32("NDiplomacy", "AMOUNT_OF_FUTURE_CARDINALS")?
            .unwrap_or_default(),
        excommunicate_cooldown_months: scaled_define(
            defines,
            "NDiplomacy",
            "EXCOMMUNICATE_ACTION_MONTHS",
            1,
        )?,
        crusade_timeout_years: scaled_define(defines, "NDiplomacy", "CRUSADE_TIMEOUT_YEARS", 1)?,
        min_influence_prevent_excomm_milli: scaled_define(
            defines,
            "NDiplomacy",
            "MIN_PAPAL_INFLUENCE_TO_PREVENT_EXCOMMUNICATION",
            1000,
        )?,
        max_christian_reform_centers: scaled_define(
            defines,
            "NReligion",
            "MAX_CHRISTIAN_RELIGIOUS_CENTERS",
            1,
        )?,
        max_religious_center_spread_distance: defines
            .money("NReligion", "MAX_RELIGIOUS_CENTER_SPREAD_DISTANCE")?
            .unwrap_or_default(),
        conversion_zeal_duration: defines
            .u32("NReligion", "CONVERSION_ZEAL_DURATION")?
            .unwrap_or_default(),
        min_cardinals: scaled_define(defines, "NReligion", "MIN_CARDINALS", 1)?,
        max_cardinals: scaled_define(defines, "NReligion", "MAX_CARDINALS", 1)?,
        max_cardinals_per_country: scaled_define(
            defines,
            "NReligion",
            "MAX_CARDINALS_PER_COUNTRY",
            1,
        )?,
        yearly_influence_base_milli: scaled_define(
            defines,
            "NReligion",
            "YEARLY_PAPAL_INFLUENCE_CATHOLIC",
            1000,
        )?,
        yearly_influence_per_cardinal_milli: scaled_define(
            defines,
            "NReligion",
            "YEARLY_PAPAL_INFLUENCE_PER_CARDINAL",
            1000,
        )?,
        yearly_pope_invest_per_cardinal_milli: scaled_define(
            defines,
            "NReligion",
            "YEARLY_POPE_INVESTED_INFLUENCE_PER_CARDINAL",
            1000,
        )?,
        max_papal_influence_milli: scaled_define(
            defines,
            "NReligion",
            "MAX_PAPAL_INFLUENCE",
            1000,
        )?,
        reform_desire_per_year_milli: scaled_define(
            defines,
            "NReligion",
            "REFORM_DESIRE_PER_YEAR",
            100000,
        )?,
        min_cardinal_dev: scaled_define(defines, "NReligion", "MINIMUM_DEVELOPMENT_ALLOWED", 1)?,
        country_dev_divider: scaled_define(defines, "NReligion", "COUNTRY_DEVELOPMENT_DIVIDER", 1)?,
        invest_step: scaled_define(defines, "NReligion", "INVEST_PAPAL_INFLUENCE", 1)?,
        number_of_possible_cardinals: defines
            .u32("NReligion", "NUMBER_OF_POSSIBLE_CARDINALS")?
            .unwrap_or_default(),
        papal_tithe_minimum_division_of_land: defines
            .money("NReligion", "PAPAL_TITHE_MINIMUM_DIVISION_OF_LAND")?
            .unwrap_or_default(),
        papal_tithe_permille: scaled_define(defines, "NReligion", "PAPAL_TITHE_PERCENTAGE", 1000)?,
        papal_tithe_yearly_level_1: defines
            .money("NReligion", "PAPAL_TITHE_YEARLY_LEVEL_1")?
            .unwrap_or_default(),
        papal_tithe_yearly_level_2: defines
            .money("NReligion", "PAPAL_TITHE_YEARLY_LEVEL_2")?
            .unwrap_or_default(),
        papal_tithe_yearly_level_3: defines
            .money("NReligion", "PAPAL_TITHE_YEARLY_LEVEL_3")?
            .unwrap_or_default(),
        papal_tithe_yearly_level_4: defines
            .money("NReligion", "PAPAL_TITHE_YEARLY_LEVEL_4")?
            .unwrap_or_default(),
        buy_indulgence_income_permille: scaled_define(
            defines,
            "NReligion",
            "BUY_INDULGENCE_COST",
            1000,
        )?,
        buy_indulgence_excomm_mult_permille: scaled_define(
            defines,
            "NReligion",
            "BUY_INDULGENCE_COST_EXCOMMUNICATE_MULTIPLIER",
            1000,
        )?,
        buy_indulgence_years: scaled_define(defines, "NReligion", "BUY_INDULGENCE_DURATION", 1)?,
        buy_indulgence_treasury_permille: scaled_define(
            defines,
            "NReligion",
            "BUY_INDULGENCE_TREASURY_CONTRIBUTION",
            1000,
        )?,
        appoint_cardinal_influence: defines
            .money("NReligion", "APPOINT_CARDINAL_INFLUENCE")?
            .unwrap_or_default(),
        appoint_cardinal_corruption: defines
            .money("NReligion", "APPOINT_CARDINAL_CORRUPTION")?
            .unwrap_or_default(),
        appoint_cardinal_influence_papal_state: defines
            .money("NReligion", "APPOINT_CARDINAL_INFLUENCE_PAPAL_STATE")?
            .unwrap_or_default(),
        appoint_cardinal_total_factor: defines
            .money("NReligion", "APPOINT_CARDINAL_TOTAL_FACTOR")?
            .unwrap_or_default(),
        appoint_cardinal_country_factor: defines
            .money("NReligion", "APPOINT_CARDINAL_COUNTRY_FACTOR")?
            .unwrap_or_default(),
        appoint_cardinal_minimum_cost: defines
            .money("NReligion", "APPOINT_CARDINAL_MINIMUM_COST")?
            .unwrap_or_default(),
        pick_golden_bull_cost: defines
            .money("NReligion", "PICK_GOLDEN_BULL_COST")?
            .unwrap_or_default(),
        reform_desire_prov_conversion_speed_modifier: defines
            .money("NReligion", "REFORM_DESIRE_PROV_CONVERSION_SPEED_MODIFIER")?
            .unwrap_or_default(),
        ..Default::default()
    };

    declarations(stack, "common/golden_bulls", macros, diagnostics, |c, f| {
        let def = augustus_core::GoldenBullDef {
            id: f.key.clone(),
            potential: c.condition(f, "potential"),
            trigger: c.condition(f, "trigger"),
            modifiers: f
                .get("modifier")
                .map(|m| c.modifiers(m))
                .unwrap_or_default(),
            mechanics: f
                .named("mechanics")
                .flat_map(|m| m.items.iter().cloned())
                .collect(),
            ai_will_do: c.weight(f.get("ai_will_do")),
        };
        if let Some(old) = rules.golden_bulls.iter_mut().find(|d| d.id == def.id) {
            *old = def;
        } else {
            rules.golden_bulls.push(def);
        }
    });
    declarations(
        stack,
        "common/triggered_modifiers",
        macros,
        diagnostics,
        |c, f| {
            if f.key == "crusader" {
                rules.crusader_modifiers = c.modifiers(f);
            } else if f.key == "excommunication" {
                rules.excommunicated_modifiers = c.modifiers(f);
            }
        },
    );
    Ok(rules)
}

pub(crate) fn actions(c: &mut super::Compiler<'_>, papacy: &super::Field, rules: &mut PapacyRules) {
    if let Some(tag) = papacy.text("papal_tag") {
        rules.papal_tag = tag.into();
    }
    for (key, slot) in [
        ("election_cost", &mut rules.election_cost),
        ("seat_of_papacy", &mut rules.seat_of_papacy),
    ] {
        if let Some(field) = papacy.get(key) {
            if let Some(n) = field.number(1) {
                *slot = n;
            } else {
                c.invalid(field);
            }
        }
    }
    for f in &papacy.fields {
        let existing = rules.actions.iter_mut().find(|a| a.id == f.key);
        if existing.is_none() && f.get("effect").is_none() {
            continue;
        }
        let cost = |key, default| f.get(key).map_or(Some(default), |v| v.number(1));
        let (Some(influence_cost), Some(curia_treasury_cost)) = (
            cost("cost", existing.as_ref().map_or(0, |a| a.influence_cost)),
            cost(
                "curia_treasury_cost",
                existing.as_ref().map_or(0, |a| a.curia_treasury_cost),
            ),
        ) else {
            c.invalid(f);
            continue;
        };
        if let Some(action) = existing {
            action.influence_cost = influence_cost;
            action.curia_treasury_cost = curia_treasury_cost;
            if f.get("potential").is_some() {
                action.potential = c.condition(f, "potential");
            }
            if f.get("allow").is_some() {
                action.allow = c.condition(f, "allow");
            }
            if f.get("effect").is_some() {
                action.effect = c.effect_block(f, "effect");
            }
            if let Some(weight) = f.get("ai_will_do") {
                action.ai_will_do = c.weight(Some(weight));
            }
        } else {
            rules.actions.push(augustus_core::PapalActionDef {
                id: f.key.clone(),
                influence_cost,
                curia_treasury_cost,
                potential: c.condition(f, "potential"),
                allow: c.condition(f, "allow"),
                effect: c.effect_block(f, "effect"),
                ai_will_do: c.weight(f.get("ai_will_do")),
            });
        }
    }
}
