// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::PeaceRules;

use crate::{Defines, Error, script::scaled_define_or};

pub(super) fn load(defines: &Defines) -> Result<PeaceRules, Error> {
    let defaults = PeaceRules::default();
    let read = |key, scale, fallback| scaled_define_or(defines, "NDiplomacy", key, scale, fallback);
    Ok(PeaceRules {
        demand_province_permille: read(
            "PEACE_COST_DEMAND_PROVINCE",
            1000,
            defaults.demand_province_permille,
        )?,
        non_occupied_province_permille: read(
            "PEACE_COST_DEMAND_NON_OCCUPIED_PROVINCE_MULT",
            1000,
            defaults.non_occupied_province_permille,
        )?,
        capital_province_permille: read(
            "PEACE_COST_DEMAND_CAPITAL_MULT",
            1000,
            defaults.capital_province_permille,
        )?,
        return_core_permille: read(
            "PEACE_COST_RETURN_CORE",
            1000,
            defaults.return_core_permille,
        )?,
        non_cobelligerent_permille: read(
            "ALLY_PEACE_COST_MULT",
            1000,
            defaults.non_cobelligerent_permille,
        )?,
        annul_alliance_cost_milli: read(
            "PEACE_COST_ANNUL",
            1000,
            defaults.annul_alliance_cost_milli,
        )?,
        end_rivalry_cost_milli: read(
            "PEACE_COST_END_RIVALRY",
            1000,
            defaults.end_rivalry_cost_milli,
        )?,
        end_rivalry_prestige_milli: read(
            "PO_END_RIVALRY_PRESTIGE",
            1000,
            defaults.end_rivalry_prestige_milli,
        )?,
        concede_cost_milli: read("PEACE_COST_CONCEDE", 1000, defaults.concede_cost_milli)?,
        concede_prestige_milli: read(
            "PO_CONCEDE_DEFEAT_PRESTIGE",
            1000,
            defaults.concede_prestige_milli,
        )?,
        vassal_cost_permille: read(
            "PEACE_COST_BECOME_VASSAL",
            1000,
            defaults.vassal_cost_permille,
        )?,
        vassal_prestige_milli: read(
            "PO_BECOME_VASSAL_PRESTIGE",
            1000,
            defaults.vassal_prestige_milli,
        )?,
        vassal_ae_milli: read("PO_BECOME_VASSAL_AE", 1000, defaults.vassal_ae_milli)?,
        humiliate_cost_milli: read(
            "PEACE_COST_HUMILIATE_RIVAL",
            1000,
            defaults.humiliate_cost_milli,
        )?,
        humiliate_prestige_milli: read(
            "PO_HUMILIATE_RIVAL_PRESTIGE",
            1000,
            defaults.humiliate_prestige_milli,
        )?,
        humiliate_loss_milli: read(
            "PO_HUMILIATE_PRESTIGE_HIT",
            1000,
            defaults.humiliate_loss_milli,
        )?,
        release_cost_permille: read(
            "PEACE_COST_RELEASE_VASSAL",
            1000,
            defaults.release_cost_permille,
        )?,
        release_prestige_milli: read(
            "PO_RELEASE_VASSAL_PRESTIGE",
            1000,
            defaults.release_prestige_milli,
        )?,
        renounce_claims_cost_milli: read(
            "PEACE_COST_GIVE_UP_CLAIM",
            1000,
            defaults.renounce_claims_cost_milli,
        )?,
        max_option_dip: read("MAX_PEACE_TREATY_COST", 1, defaults.max_option_dip)?,
        rival_power_reduction_permille: scaled_define_or(
            defines,
            "NDiplomacy",
            "RIVAL_PEACE_COST_REDUCTION",
            1000,
            defaults.rival_power_reduction_permille,
        )?,
        non_goal_power_permille: scaled_define_or(
            defines,
            "NCountry",
            "PS_DEMAND_NON_WARGOAL_PEACE",
            1000,
            defaults.non_goal_power_permille,
        )?,
        primitive_power_permille: scaled_define_or(
            defines,
            "NCountry",
            "PS_DEMAND_NON_WARGOAL_PEACE_PRIMITIVES",
            1000,
            defaults.primitive_power_permille,
        )?,
        ducats_loan_cost_milli: read(
            "PEACE_COST_GOLD_STEP",
            1000,
            defaults.ducats_loan_cost_milli,
        )?,
        max_ducats_loans: read("PEACE_COST_GOLD_MAX", 1, defaults.max_ducats_loans)?,
        truce_months: read("TRUCE_YEARS", 12, defaults.truce_months)?,
        scaled_truce_months: read("SCALED_TRUCE_YEARS", 12, defaults.scaled_truce_months)?,
        annul_alliance_months: read("ANNUL_TREATIES_YEARS", 12, defaults.annul_alliance_months)?,
    })
}
