// SPDX-License-Identifier: GPL-3.0-only

use crate::{Defines, Error, ScriptDiagnostic, content::ContentStack, script};
use augustus_core::{Money, espionage::SpyRules};

const DIP: &str = "NDiplomacy";

fn scaled<T: TryFrom<i64>>(
    defines: &Defines,
    key: &str,
    scale: i64,
    fallback: T,
) -> Result<T, Error> {
    let Some(raw) = defines.money(DIP, key)? else {
        return Ok(fallback);
    };
    raw.checked_mul(Money::from(scale))
        .filter(Money::is_integer)
        .and_then(|value| i64::try_from(value).ok())
        .and_then(|value| T::try_from(value).ok())
        .ok_or_else(|| {
            Error::invalid(
                defines.source_path(DIP, key),
                format!("{DIP}.{key} exceeds the supported range or precision"),
            )
        })
}

fn duration(
    defines: &Defines,
    section: &str,
    key: &str,
    scale: u32,
    fallback: u32,
) -> Result<u32, Error> {
    let Some(value) = defines.u32(section, key)? else {
        return Ok(fallback);
    };
    value.checked_mul(scale).filter(|n| *n > 0).ok_or_else(|| {
        Error::invalid(
            defines.source_path(section, key),
            format!("{section}.{key} must be a positive duration within range"),
        )
    })
}

pub(in crate::world) fn load(
    defines: &Defines,
    stack: &ContentStack,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> Result<SpyRules, Error> {
    let d = SpyRules::default();
    let milli = |key, default: u32| scaled(defines, key, 1000, default);
    let signed = |key, default: i32| scaled(defines, key, 1000, default);
    let period = |key, default| duration(defines, DIP, key, 1, default);
    let share = |key, scale, default: u16| {
        let value = scaled(defines, key, scale, default)?;
        if value > 1000 {
            return Err(Error::invalid(
                defines.source_path(DIP, key),
                format!("{DIP}.{key} exceeds 100%"),
            ));
        }
        Ok(value)
    };
    let annual_ppm = scaled(
        defines,
        "BASE_SPY_DISCOVERY_CHANCE",
        1_000_000,
        d.monthly_discovery_ppm * 12,
    )?;
    if annual_ppm > 1_000_000 {
        return Err(Error::invalid(
            defines.source_path(DIP, "BASE_SPY_DISCOVERY_CHANCE"),
            "BASE_SPY_DISCOVERY_CHANCE exceeds 100%",
        ));
    }
    let loss_min_points = scaled(
        defines,
        "DETECTED_SPY_NETWORK_DAMAGE_MIN",
        1,
        d.loss_min_points,
    )?;
    let loss_max_points = scaled(
        defines,
        "DETECTED_SPY_NETWORK_DAMAGE_MAX",
        1,
        d.loss_max_points,
    )?;
    if loss_min_points > loss_max_points {
        return Err(Error::invalid(
            defines.source_path(DIP, "DETECTED_SPY_NETWORK_DAMAGE_MAX"),
            "DETECTED_SPY_NETWORK_DAMAGE_MIN exceeds DETECTED_SPY_NETWORK_DAMAGE_MAX",
        ));
    }

    let mut trade_months = Ok(d.trade_conflict_months);
    script::for_file(stack, "common/cb_types", diagnostics, |path, fields, _| {
        for cb in fields.iter().filter(|cb| cb.key == "cb_trade_conflict") {
            trade_months = match cb.get("months") {
                None => Ok(d.trade_conflict_months),
                Some(field) => field
                    .value
                    .as_deref()
                    .and_then(|text| text.parse::<u32>().ok())
                    .filter(|n| *n > 0 && field.op == jomini::text::Operator::Equal)
                    .ok_or_else(|| {
                        Error::invalid(&path, "cb_trade_conflict.months must be positive")
                    }),
            };
        }
    });

    Ok(SpyRules {
        growth_milli: milli("BUILD_SPY_NETWORK_SPEED", d.growth_milli)?,
        decay_milli: milli("SPY_NETWORK_DECAY", d.decay_milli)?,
        monthly_discovery_ppm: annual_ppm / 12,
        loss_min_points,
        loss_max_points,
        cooldown_months: defines
            .u32(DIP, "SPY_DISCOVERY_COOLDOWN_MONTHS")?
            .unwrap_or(d.cooldown_months),
        rival_offence_permille: signed("RIVAL_SPY_OFFENCE", d.rival_offence_permille)?,
        distance_effect_permille: milli("SPY_NETWORK_DISTANCE_EFFECT", d.distance_effect_permille)?,
        discovered_penalty_milli: signed(
            "BUILD_SPY_DISCOVERED_PENALTY",
            d.discovered_penalty_milli,
        )?,
        discover_war_milli: milli("SPY_NETWORK_DISCOVER_WAR", d.discover_war_milli)?,
        counter_speed_permille: signed(
            "COUNTERESPIONAGE_NETWORK_IMPACT",
            d.counter_speed_permille,
        )?,
        counter_detection_permille: signed(
            "COUNTERESPIONAGE_DISCOVER_CHANCE",
            d.counter_detection_permille,
        )?,
        siege_permille: scaled(defines, "SPY_NETWORK_SIEGE_EFFECT", 1000, d.siege_permille)?,
        ae_discount_permille: share("SPY_NETWORK_AE_EFFECT", -1000, d.ae_discount_permille)?,
        study_per_level_permille: scaled(
            defines,
            "SPY_NETWORK_TECH_EFFECT",
            -1000,
            d.study_per_level_permille,
        )?,
        study_cap_permille: share("SPY_NETWORK_TECH_EFFECT_MAX", -1000, d.study_cap_permille)?,
        fabricate_claim_cost_milli: milli("FABRICATE_CLAIM_COST", d.fabricate_claim_cost_milli)?,
        per_claim_permille: milli(
            "FABRICATE_CLAIM_COST_MODIFIER_PER_CLAIM",
            d.per_claim_permille,
        )?,
        claim_state_permille: milli("CLAIM_STATE_MODIFIER", d.claim_state_permille)?,
        claim_months: duration(defines, "NCountry", "CLAIM_LOSE", 12, d.claim_months)?,
        trade_actor_permille: share(
            "JUSTIFY_TRADE_CONFLICT_ACTOR_LIMIT",
            1000,
            d.trade_actor_permille,
        )?,
        trade_target_permille: share(
            "JUSTIFY_TRADE_CONFLICT_LIMIT",
            1000,
            d.trade_target_permille,
        )?,
        trade_conflict_cost_milli: milli(
            "JUSTIFY_TRADE_CONFLICT_COST",
            d.trade_conflict_cost_milli,
        )?,
        trade_conflict_months: trade_months?,
        support_rebels_cost_milli: milli("SUPPORT_REBELS_COST", d.support_rebels_cost_milli)?,
        support_rebels_months: duration(
            defines,
            DIP,
            "SUPPORT_REBELS_DURATION",
            12,
            d.support_rebels_months,
        )?,
        support_money_permille: milli("SUPPORT_REBELS_MONEY_FACTOR", d.support_money_permille)?,
        support_effect_bp: scaled(defines, "SUPPORT_REBELS_EFFECT", 100, d.support_effect_bp)?,
        steal_maps_cost_milli: milli("STEAL_MAPS_COST", d.steal_maps_cost_milli)?,
        slander_merchants_cost_milli: milli(
            "SLANDER_MERCHANTS_COST",
            d.slander_merchants_cost_milli,
        )?,
        slander_merchants_months: period("SLANDER_MERCHANTS_DURATION", d.slander_merchants_months)?,
        sabotage_recruitment_cost_milli: milli(
            "SABOTAGE_RECRUITMENT_COST",
            d.sabotage_recruitment_cost_milli,
        )?,
        sabotage_recruitment_months: period(
            "SABOTAGE_RECRUITMENT_DURATION",
            d.sabotage_recruitment_months,
        )?,
        sow_discontent_cost_milli: milli("SOW_DISCONTENT_COST", d.sow_discontent_cost_milli)?,
        sow_discontent_days: period("SOW_DISCONTENT_DURATION", d.sow_discontent_days)?,
        sabotage_reputation_cost_milli: milli(
            "SABOTAGE_REPUTATION_COST",
            d.sabotage_reputation_cost_milli,
        )?,
        sabotage_reputation_days: period(
            "SABOTAGE_REPUTATION_DURATION",
            d.sabotage_reputation_days,
        )?,
        corrupt_officials_cost_milli: milli(
            "CORRUPT_OFFICIALS_COST",
            d.corrupt_officials_cost_milli,
        )?,
        corrupt_officials_days: period("CORRUPT_OFFICIALS_DURATION", d.corrupt_officials_days)?,
        agitate_for_liberty_cost_milli: milli(
            "AGITATE_FOR_LIBERTY_COST",
            d.agitate_for_liberty_cost_milli,
        )?,
        agitate_for_liberty_months: period(
            "AGITATE_FOR_LIBERTY_DURATION",
            d.agitate_for_liberty_months,
        )?,
        agitation_cap: scaled(defines, "AGITATE_FOR_LIBERTY_DESIRE", 1, d.agitation_cap)?,
        agitation_per_month: scaled(
            defines,
            "AGITATE_FOR_LIBERTY_RATE",
            1,
            d.agitation_per_month,
        )?,
        infiltrate_administration_cost_milli: milli(
            "INFILTRATE_ADMINISTRATION_COST",
            d.infiltrate_administration_cost_milli,
        )?,
        infiltrate_administration_months: period(
            "INFILTRATE_ADMINISTRATION_DURATION",
            d.infiltrate_administration_months,
        )?,
        ..d
    })
}
