// SPDX-License-Identifier: GPL-3.0-only

use super::{Macros, ScriptDiagnostic, declarations, scaled_define};
use crate::{Defines, Error, content::ContentStack};
use augustus_core::HreRules;

pub(crate) fn compile(
    stack: &ContentStack,
    defines: &Defines,
    macros: &Macros,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> Result<HreRules, Error> {
    let mut rules = HreRules {
        desired_electors: scaled_define(defines, "NDiplomacy", "DESIRED_NUM_OF_ELECTORS", 1)?,
        max_free_cities: scaled_define(defines, "NDiplomacy", "MAX_FREE_CITIES", 1)?,
        min_num_electors_for_remove_electorate: defines
            .u32("NDiplomacy", "MIN_NUM_ELECTORS_FOR_REMOVE_ELECTORATE")?
            .unwrap_or_default(),
        prince_authority_threshold: scaled_define(
            defines,
            "NDiplomacy",
            "HRE_PRINCE_AUTHORITY_THRESHOLD",
            1,
        )?,
        ia_from_princes_milli: scaled_define(
            defines,
            "NDiplomacy",
            "IMPERIAL_AUTHORITY_FROM_PRINCES",
            1000,
        )?,
        ia_foreign_province_milli: scaled_define(
            defines,
            "NDiplomacy",
            "HRE_FOREIGN_CONTROL_PENALTY",
            1000,
        )?,
        ia_heretic_prince_milli: scaled_define(defines, "NDiplomacy", "HRE_HERETIC_PENALTY", 1000)?,
        ia_lack_elector_milli: scaled_define(defines, "NDiplomacy", "LACK_OF_ELECTORS_HIT", 1000)?,
        join_hre_development_cap_vassal: defines
            .u32("NDiplomacy", "JOIN_HRE_DEVELOPMENT_CAP_VASSAL")?
            .unwrap_or_default(),
        reform_cost_milli: scaled_define(defines, "NDiplomacy", "IMPERIAL_REFORM_COST", 1000)?,
        reform_ia_acceptance: scaled_define(
            defines,
            "NDiplomacy",
            "IMPERIAL_REFORM_AUTHORITY_ACCEPTANCE",
            1,
        )?,
        vote_cooldown_days: scaled_define(defines, "NDiplomacy", "EMPEROR_VOTE_DAYS", 1)?,
        emperor_revoke_authority_cost: defines
            .money("NDiplomacy", "EMPEROR_REVOKE_AUTHORITY_COST")?
            .unwrap_or_default(),
        emperor_revoke_modifier_days: defines
            .u32("NDiplomacy", "EMPEROR_REVOKE_MODIFIER_DAYS")?
            .unwrap_or_default(),
        extend_regency_imperial_authority_penalty: defines
            .money("NDiplomacy", "EXTEND_REGENCY_IMPERIAL_AUTHORITY_PENALTY")?
            .unwrap_or_default(),
        imperial_authority_modifier_threshold: defines
            .money("NDiplomacy", "IMPERIAL_AUTHORITY_MODIFIER_THRESHOLD")?
            .unwrap_or_default(),
        remove_elector_ia_cost_milli: scaled_define(
            defines,
            "NDiplomacy",
            "REMOVE_ELECTORATE_INFLUENCE_COST",
            1000,
        )?,
        grant_electorate_influence: defines
            .money("NDiplomacy", "GRANT_ELECTORATE_INFLUENCE")?
            .unwrap_or_default(),
        grant_freecity_influence: defines
            .money("NDiplomacy", "GRANT_FREECITY_INFLUENCE")?
            .unwrap_or_default(),
        remove_free_city_ia_cost_milli: scaled_define(
            defines,
            "NDiplomacy",
            "REMOVE_FREECITY_INFLUENCE_COST",
            1000,
        )?,
        ia_free_city_milli: scaled_define(defines, "NDiplomacy", "IMPERIAL_CITY_IA", 1000)?,
        force_join_hre_authority_per_development: defines
            .money("NDiplomacy", "FORCE_JOIN_HRE_AUTHORITY_PER_DEVELOPMENT")?
            .unwrap_or_default(),
        force_join_hre_years_bound_by_treaty: defines
            .u32("NDiplomacy", "FORCE_JOIN_HRE_YEARS_BOUND_BY_TREATY")?
            .unwrap_or_default(),
        voluntary_join_ia_per_dev_milli: scaled_define(
            defines,
            "NDiplomacy",
            "VOLUNTARY_JOIN_HRE_AUTHORITY_PER_DEVELOPMENT",
            1000,
        )?,
        leave_ia_per_dev_milli: scaled_define(
            defines,
            "NDiplomacy",
            "LEAVE_HRE_AUTHORITY_PER_DEVELOPMENT",
            1000,
        )?,
        imperial_realm_war_ia_cost: defines
            .money("NDiplomacy", "IMPERIAL_REALM_WAR_IA_COST")?
            .unwrap_or_default(),
        imperial_realm_war_months: defines
            .u32("NDiplomacy", "IMPERIAL_REALM_WAR_MONTHS")?
            .unwrap_or_default(),
        min_dev_free_city: scaled_define(defines, "NCountry", "MIN_DEV_FOR_FREE_CITY", 1)?,
        max_provinces_free_city: scaled_define(
            defines,
            "NCountry",
            "MAX_PROVINCES_FOR_FREE_CITY",
            1,
        )?,
        hre_rank: defines.u32("NCountry", "HRE_RANK")?.unwrap_or_default(),
        hre_max_rank: defines.u32("NCountry", "HRE_MAX_RANK")?.unwrap_or_default(),
        hre_max_rank_elector: defines
            .u32("NCountry", "HRE_MAX_RANK_ELECTOR")?
            .unwrap_or_default(),
        ia_internal_peace_milli: 100,
        vote_weights: augustus_core::HreVoteWeights {
            enemy: scaled_define(defines, "NDiplomacy", "HRE_VOTE_ENEMY", 1)?,
            league_enemy: scaled_define(defines, "NDiplomacy", "HRE_VOTE_LEGUE_ENEMY", 1)?,
            league_leader: scaled_define(defines, "NDiplomacy", "HRE_VOTE_LEAGUE_LEADER", 1)?,
            league_leader_friend: scaled_define(
                defines,
                "NDiplomacy",
                "HRE_VOTE_LEAGUE_LEADER_FRIEND",
                1,
            )?,
            heretic: scaled_define(defines, "NDiplomacy", "HRE_VOTE_HERETIC", 1)?,
            overlord: scaled_define(defines, "NDiplomacy", "HRE_VOTE_OVERLORD", 1)?,
            vassal_elector: scaled_define(defines, "NDiplomacy", "HRE_VOTE_VASSAL_ELECTOR", 1)?,
            too_small: scaled_define(defines, "NDiplomacy", "HRE_VOTE_TOO_SMALL", 1)?,
            big_country: scaled_define(defines, "NDiplomacy", "HRE_VOTE_BIG_COUNTRY", 1)?,
            very_big_country: scaled_define(defines, "NDiplomacy", "HRE_VOTE_VERY_BIG_COUNTRY", 1)?,
            non_member: scaled_define(defines, "NDiplomacy", "HRE_VOTE_NON_MEMBER", 1)?,
            same_culture_group: scaled_define(
                defines,
                "NDiplomacy",
                "HRE_VOTE_SAME_CULTURE_GROUP",
                1,
            )?,
            alliance: scaled_define(defines, "NDiplomacy", "HRE_VOTE_ALLIANCE", 1)?,
            royal_marriage: scaled_define(defines, "NDiplomacy", "HRE_VOTE_ROYAL_MARRIAGE", 1)?,
            core_claim: scaled_define(defines, "NDiplomacy", "HRE_VOTE_CORE_CLAIM", 1)?,
        },
        ..Default::default()
    };

    declarations(
        stack,
        "common/imperial_reforms",
        macros,
        diagnostics,
        |c, f| {
            use augustus_core::{HreReformBranch as Branch, HreReformDef};
            if f.text("empire") != Some("hre") {
                return;
            }
            let branch = match f.text("gui_container") {
                Some("nodlc") | None => Branch::NoDlc,
                Some("mainline") => Branch::Mainline,
                Some("left_branch") => Branch::LeftBranch,
                Some("right_branch") => Branch::RightBranch,
                _ => {
                    c.invalid(f);
                    return;
                }
            };
            let on = f.get("on_effect");
            let cap = |key| f.get("emperor")?.get(key)?.number(1);
            let flag = |key| match on?.text(key)? {
                "yes" => Some(true),
                "no" => Some(false),
                _ => None,
            };
            let event = on
                .and_then(|b| b.get("emperor"))
                .and_then(|b| b.get("country_event"))
                .and_then(|b| b.text("id"));
            let mut mods = |key| f.get(key).map(|b| c.modifiers(b)).unwrap_or_default();
            let def = HreReformDef {
                id: f.key.clone(),
                branch,
                required_reform: f.text("required_reform").map(str::to_owned),
                disabled_by: f.text("disabled_by").map(str::to_owned),
                province_modifiers: mods("province"),
                member_modifiers: mods("member"),
                emperor_modifiers: mods("emperor"),
                all_modifiers: mods("all"),
                emperor_per_prince_modifiers: mods("emperor_per_prince"),
                elector_per_prince_modifiers: mods("elector_per_prince"),
                max_free_cities_bonus: cap("max_free_cities").unwrap_or_default(),
                max_electors_bonus: cap("max_electors").unwrap_or_default(),
                allows_imperial_ban: flag("imperial_ban_allowed"),
                disables_internal_wars: flag("internal_hre_cb").map(|v| !v),
                makes_inheritable: flag("hre_inheritable") == Some(true),
                enables_realm_war: flag("enable_imperial_realm_war") == Some(true),
                vassalizes_princes: event == Some("9073"),
                unifies_empire: event == Some("9075"),
                on_effect: c.effect_block(f, "on_effect"),
                off_effect: c.effect_block(f, "off_effect"),
            };
            let track = if branch == Branch::NoDlc {
                &mut rules.nodlc_reforms
            } else {
                &mut rules.emperor_reforms
            };
            if let Some(old) = track.iter_mut().find(|d| d.id == def.id) {
                *old = def;
            } else {
                track.push(def);
            }
        },
    );
    Ok(rules)
}
