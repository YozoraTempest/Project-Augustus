// SPDX-License-Identifier: GPL-3.0-only

use super::{AugustusSession, ages, query_cache, script_views::Scripts, tooltip};
use crate::text_role::Role;
use augustus_core::{
    GameDate, GovernmentRules, ModifierBreakdown, ModifierKey,
    ModifierKey::*,
    ModifierSource, ModifierValue, Money, PowerModifierValueKind as PowerKind,
    query::{QueryRequest, QueryResponse},
    script::{ScriptState, TimedModifier},
};
use godot::{builtin::vdict, prelude::*};
use std::collections::BTreeMap;

// 修正类型和原版图标基名。相同图标可用于两个不同的计算项，如科技与百分比贸易距离。
const EFFECTS: &[(ModifierKey, &str)] = &[
    (ImperialAuthority, "imperial_authority"),
    (ImperialAuthorityValue, "imperial_authority_value"),
    (PapalInfluence, "papal_influence"),
    (CuriaPowersCost, "curia_powers_cost"),
    (CuriaTreasuryContribution, "curia_treasury_contribution"),
    (
        GlobalHereticMissionaryStrength,
        "global_heretic_missionary_strength",
    ),
    (ImproveRelationModifier, "improve_relation_modifier"),
    (GlobalTaxIncome, "global_tax_income"),
    (GlobalManpower, "global_manpower"),
    (Diplomats, "diplomats"),
    (InflationReduction, "inflation_reduction"),
    (LocalDevelopmentCost, "local_development_cost"),
    (LocalBuildCost, "local_build_cost"),
    (GlobalInstitutionSpread, "global_institution_spread"),
    (LocalInstitutionSpread, "local_institution_spread"),
    (EmbracementCost, "embracement_cost"),
    (FreeLeaderPool, "free_leader_pool"),
    (Merchants, "merchants"),
    (CultureConversionCost, "culture_conversion_cost"),
    (DevelopmentCost, "development_cost"),
    (LocalTaxModifier, "local_tax_modifier"),
    (GlobalTaxModifier, "global_tax_modifier"),
    (LocalProductionEfficiency, "local_production_efficiency"),
    (ProductionEfficiency, "production_efficiency"),
    (TradeEfficiency, "trade_efficiency"),
    (GlobalTariffs, "global_tariffs"),
    (VassalIncome, "vassal_income"),
    (LocalManpowerModifier, "local_manpower_modifier"),
    (GlobalManpowerModifier, "global_manpower_modifier"),
    (LocalUnrest, "local_unrest"),
    (Colonists, "colonists"),
    (GlobalColonialGrowth, "global_colonial_growth"),
    (ColonyCostModifier, "colony_cost_modifier"),
    (
        ColonialSubjectTypeUpgradeCostModifier,
        "colonial_subject_type_upgrade_cost_modifier",
    ),
    (ColonialRange, "range"),
    (ColonistPlacementChance, "colonist_placement_chance"),
    (NativeUprisingChance, "native_uprising_chance"),
    (YearsOfNationalism, "years_of_nationalism"),
    (HarshTreatmentCost, "harsh_treatment_cost"),
    (GlobalUnrest, "global_unrest"),
    (CoreCreationCost, "core_creation"),
    (InterestRate, "interest"),
    (LandMoraleModifier, "land_morale"),
    (FortMaintenanceModifier, "fort_maintenance_modifier"),
    (StateMaintenanceModifier, "state_maintenance_modifier"),
    (
        LocalStateMaintenanceModifier,
        "local_state_maintenance_modifier",
    ),
    (GarrisonSizeModifier, "garrison_size"),
    (MonthlyAutonomyChange, "local_autonomy"),
    (LocalAutonomyEffect, "local_autonomy"),
    (LandForcelimitFlat, "land_forcelimit"),
    (BuildCost, "build_cost"),
    (BuildTime, "build_time"),
    (GreatProjectUpgradeCost, "great_project_upgrade_cost"),
    (
        LocalGreatProjectUpgradeCost,
        "local_great_project_upgrade_cost",
    ),
    (GreatProjectUpgradeTime, "great_project_upgrade_time"),
    (
        LocalGreatProjectUpgradeTime,
        "local_great_project_upgrade_time",
    ),
    (GoodsProducedModifier, "global_trade_goods_size_modifier"),
    (GoodsProducedFlat, "trade_goods_size"),
    (GlobalAutonomy, "global_autonomy"),
    (LandMaintenanceModifier, "land_maintenance_modifier"),
    (Discipline, "discipline"),
    (InfantryPower, "infantry_power"),
    (InfantryCost, "infantry_cost"),
    (MercenaryCost, "mercenary_cost"),
    (CavalryCost, "cavalry_cost"),
    (ArtilleryCost, "artillery_cost"),
    (HeavyShipCost, "heavy_ship_cost"),
    (LightShipCost, "light_ship_cost"),
    (GalleyCost, "galley_cost"),
    (TransportCost, "transport_cost"),
    (CavalryPower, "cavalry_power"),
    (ArtilleryPower, "artillery_power"),
    (ManpowerRecoverySpeed, "manpower_recovery_speed"),
    (LandForcelimitModifier, "land_forcelimit_modifier"),
    (SiegeAbility, "siege_ability"),
    (Defensiveness, "defensiveness"),
    (NavalMoraleModifier, "naval_morale"),
    (NavalForcelimitModifier, "naval_forcelimit_modifier"),
    (NavalForcelimitFlat, "naval_forcelimit"),
    (GlobalTradePower, "global_trade_power"),
    (TradeSteering, "trade_steering"),
    (CaravanPower, "caravan_power"),
    (TradeRange, "trade_range_modifier"),
    (EnvoyTravelTime, "envoy_travel_time"),
    (TradeRangeFromTechnology, "trade_range_modifier"),
    (PrivateerEfficiency, "privateer_efficiency"),
    (NumOfPronoiars, "num_of_pronoiars"),
    (NumOfSoyurghals, "num_of_soyurghals"),
    (EmbargoEfficiency, "embargo_efficiency"),
    (ProvinceTradePowerValue, "province_trade_power_value"),
    (
        ProvinceTradePowerModifier,
        "global_prov_trade_power_modifier",
    ),
    (TechnologyCost, "technology_cost"),
    (AdmTechCostModifier, "adm_tech_cost_modifier"),
    (DipTechCostModifier, "dip_tech_cost_modifier"),
    (MilTechCostModifier, "mil_tech_cost_modifier"),
    (IdeaCost, "idea_cost"),
    (StabilityCostModifier, "stability_cost_modifier"),
    (WarExhaustion, "war_exhaustion"),
    (YearlyPrestige, "prestige"),
    (PrestigeDecay, "prestige_decay"),
    (MonthlyMandate, "imperial_mandate"),
    (YearlyMeritocracy, "meritocracy"),
    (AdvisorCost, "advisor_cost"),
    (SameCultureAdvisorCost, "same_culture_advisor_cost"),
    (SameReligionAdvisorCost, "same_religion_advisor_cost"),
    (AdvisorPool, "advisor_pool"),
    (YearlyCorruption, "yearly_corruption"),
    (YearlyLegitimacy, "legitimacy"),
    (YearlyRepublicanTradition, "republican_tradition"),
    (YearlyDevotion, "devotion"),
    (YearlyHordeUnity, "horde_unity"),
    (SailorsRecoverySpeed, "sailors_recovery_speed"),
    (DiplomaticAnnexationCost, "diplomatic_annexation_cost"),
    (DiplomaticReputation, "diplomatic_reputation"),
    (DiplomaticUpkeep, "diplomatic_upkeep"),
    (AeImpact, "ae_impact"),
    (GlobalMissionaryStrength, "global_missionary_strength"),
    (ToleranceOwn, "tolerance_own"),
    (ToleranceHeretic, "tolerance_heretic"),
    (ToleranceHeathen, "tolerance_heathen"),
    (AdministrativeEfficiency, "administrative_efficiency"),
    (AllPowerCost, "all_power_cost"),
    (MaxAbsolutism, "max_absolutism"),
    (YearlyAbsolutism, "yearly_absolutism"),
    (NumAcceptedCultures, "num_accepted_cultures"),
    (GlobalShipTradePower, "global_ship_trade_power"),
    (CountryAdminPower, "country_admin_power"),
    (CountryDiplomaticPower, "country_diplomatic_power"),
    (CountryMilitaryPower, "country_military_power"),
    (
        AllEstateLoyaltyEquilibrium,
        "all_estate_loyalty_equilibrium",
    ),
    (AllEstateInfluenceModifier, "all_estate_influence_modifier"),
    (
        LibertyDesireFromSubjectDevelopment,
        "liberty_desire_from_subject_development",
    ),
    (MonthlySplendor, "monthly_splendor"),
    (ReducedLibertyDesire, "reduced_liberty_desire"),
    (ReformProgressGrowth, "reform_progress_growth"),
    (
        MonthlyReformProgressModifier,
        "monthly_reform_progress_modifier",
    ),
    (MonthlyReformProgress, "monthly_reform_progress"),
    (MonthlyReformProgressBuilding, "monthly_reform_progress"),
    (MonthlyPiety, "monthly_piety"),
    (MonthlyKarma, "monthly_karma"),
    (YearlyHarmony, "yearly_harmony"),
    (MonthlyFervorIncrease, "monthly_fervor_increase"),
    (PossiblePolicy, "possible_policy"),
    (PossibleAdmPolicy, "possible_adm_policy"),
    (PossibleDipPolicy, "possible_dip_policy"),
    (PossibleMilPolicy, "possible_mil_policy"),
    (FreePolicy, "free_policy"),
    (FreeAdmPolicy, "free_adm_policy"),
    (FreeDipPolicy, "free_dip_policy"),
    (FreeMilPolicy, "free_mil_policy"),
    (LocalSailorsModifier, "local_sailors_modifier"),
    (NumOfParliamentIssues, "num_of_parliament_issues"),
    (StabilityCostToDeclareWar, "stability_cost_to_declare_war"),
    (CenterOfTradeUpgradeCost, "center_of_trade_upgrade_cost"),
    (
        LocalCenterOfTradeUpgradeCost,
        "local_center_of_trade_upgrade_cost",
    ),
    (MayExplore, "may_explore"),
    (HasMarines, "has_marines"),
    (GoverningCapacity, "governing_capacity"),
    (
        ToleranceOfHeathensCapacity,
        "tolerance_of_heathens_capacity",
    ),
    (
        GlobalRebelSuppressionEfficiency,
        "global_rebel_suppression_efficiency",
    ),
    (RivalChangeCost, "rival_change_cost"),
    (SupplyLimitModifier, "supply_limit_modifier"),
    (GlobalSailors, "global_sailors"),
    (ArmyTradition, "army_tradition"),
    (NavyTradition, "navy_tradition"),
    (RecoverArmyMoraleSpeed, "recover_army_morale_speed"),
    (
        ArtilleryLevelsAvailableVsFort,
        "artillery_levels_available_vs_fort",
    ),
    (GoverningCapacityModifier, "governing_capacity_modifier"),
    (LocalGoverningCost, "local_governing_cost"),
    (LocalGoverningCostIncrease, "local_governing_cost_increase"),
    (StateGoverningCost, "state_governing_cost"),
    (TradeCompanyGoverningCost, "trade_company_governing_cost"),
    (ExpandAdministrationCost, "expand_administration_cost"),
    (TradeValueModifier, "trade_value_modifier"),
    (MinLocalAutonomy, "min_local_autonomy"),
    (TradeCompanyInvestmentCost, "trade_company_investment_cost"),
    (SpyOffence, "spy_offence"),
    (GlobalSpyDefence, "global_spy_defence"),
    (SpyActionCostModifier, "spy_action_cost_modifier"),
    (RebelSupportEfficiency, "rebel_support_efficiency"),
    (FabricateClaimsCost, "fabricate_claims_cost"),
    (CanChainClaim, "can_chain_claim"),
    (CanClaimStates, "can_claim_states"),
    (NoClaimCostIncreasement, "no_claim_cost_increasement"),
    (CavToInfRatio, "cav_to_inf_ratio"),
    (HeirChance, "heir_chance"),
    (UnjustifiedDemands, "unjustified_demands"),
    (MissionaryMaintenanceCost, "missionary_maintenance_cost"),
];

pub(super) fn icon_key(key: ModifierKey) -> &'static str {
    EFFECTS
        .iter()
        .find(|(k, _)| key == *k)
        .map_or("", |(_, id)| *id)
}

fn amount(key: ModifierKey, value: ModifierValue, loc: tooltip::Localise<'_>) -> String {
    if key.is_boolean() {
        return tooltip::localised_modifier_value(Some(key), value, loc);
    }
    let (n, text) = match value {
        ModifierValue::Permille(rate) => {
            let percent = Money::new(rate, 1);
            (percent, format!("{percent:+.1}%"))
        }
        ModifierValue::Flat(n) => {
            let text = match key {
                ReducedLibertyDesire => format!("{:+.1}%", -n),
                DiplomaticReputation
                | YearlyPrestige
                | YearlyCorruption
                | InflationReduction
                | WarExhaustion
                | ArmyTradition
                | NavyTradition
                | GlobalAutonomy
                | MonthlyAutonomyChange
                | MonthlyReformProgress
                | MonthlyMandate => {
                    format!("{:+.2}", n.round_dp(2))
                }
                _ => format!("{:+}", n.normalize()),
            };
            (n, text)
        }
    };
    Role::compare(n, Money::ZERO, key.lower_is_better(), Role::Highlight).paint(text)
}

fn amounts(key: ModifierKey, data: &ModifierBreakdown, loc: tooltip::Localise<'_>) -> String {
    let flat = ModifierValue::Flat(data.flat_total);
    let rate = ModifierValue::Permille(data.permille_total);
    match (data.flat_total == Money::ZERO, data.permille_total == 0) {
        (true, true) => String::new(),
        (true, false) => amount(key, rate, loc),
        (false, true) => amount(key, flat, loc),
        (false, false) => format!("{} / {}", amount(key, flat, loc), amount(key, rate, loc)),
    }
}

fn power_key(id: &str, kind: PowerKind) -> String {
    match kind {
        PowerKind::Monthly => format!("monthly_{id}"),
        PowerKind::Gain => format!("{id}_gain_modifier"),
    }
}

fn power_amount(kind: PowerKind, micro: i64, inverse: bool) -> String {
    let value = match kind {
        PowerKind::Monthly => format!("{:+}", Money::new(micro, 6).normalize()),
        PowerKind::Gain => format!("{:+.1}%", Money::new(micro, 4).round_dp(1)),
    };
    Role::compare(micro, 0, inverse, Role::Highlight).paint(value)
}

fn power_source(
    scripts: &Scripts<'_>,
    source: &ModifierSource,
    active: &[TimedModifier],
) -> Option<String> {
    let key: &str = match source {
        ModifierSource::TimedModifier { id } if active.iter().any(|m| m.hidden && &m.id == id) => {
            return None;
        }
        ModifierSource::TimedModifier { id }
        | ModifierSource::Tradition { id, .. }
        | ModifierSource::GovernmentReform { id } => id,
        ModifierSource::GovernmentPower { power_id, .. } => power_id,
        ModifierSource::GovernmentRank { rank } => {
            return Some(format!("{} {rank}", scripts.text("GOV_RANK")?));
        }
        ModifierSource::Overextension { .. } => "over_extension",
        ModifierSource::OverGoverningCapacity => "over_governing_capacity_modifier",
        _ => return None,
    };
    scripts.text(key).map(|_| scripts.actor_text(key))
}

fn power_rows(
    session: &AugustusSession,
    scripts: &Scripts<'_>,
    rules: &GovernmentRules,
    active: &[TimedModifier],
    rows: &mut Vec<(String, VarDictionary)>,
) {
    let reply = query_cache::read(session, QueryRequest::GovernmentMechanics);
    let Some(QueryResponse::GovernmentMechanics(data)) = reply.as_deref() else {
        return;
    };
    for mechanic in &data.mechanics {
        for power in &mechanic.powers {
            let Some(month) = &power.monthly else {
                continue;
            };
            let Some(def) = rules
                .mechanic(&mechanic.id)
                .and_then(|m| m.power(&power.id))
            else {
                continue;
            };
            let inverse = def.is_good == Some(false);
            for (kind, total) in [
                (PowerKind::Monthly, month.monthly_sources_micro),
                (PowerKind::Gain, month.gain_micro),
            ] {
                if total == 0 {
                    continue;
                }
                let key = power_key(&power.id, kind);
                let Some(name) = scripts.text(&key) else {
                    continue;
                };
                let amount = power_amount(kind, total, inverse);
                let text = format!("{}: {amount}", name.trim_end_matches(':'));
                let mut lines = vec![text.clone()];
                for entry in power.passive_sources.iter().filter(|s| s.kind == kind) {
                    if let Some(label) = power_source(scripts, &entry.source, active) {
                        let amount = power_amount(kind, entry.amount_micro, inverse);
                        lines.push(format!("  {label}: {amount}"));
                    }
                }
                rows.push((
                    name.to_lowercase(),
                    vdict! {
                        "id" => key.as_str(),
                        "icon" => key.as_str(),
                        "text" => text.as_str(),
                        "tooltip" => lines.join("\n").as_str(),
                    },
                ));
            }
        }
    }
}

fn estate_label(
    scripts: &Scripts<'_>,
    rules: &augustus_core::EstateRules,
    estate_id: &str,
    kind: &str,
    key: &str,
) -> Option<String> {
    if scripts.text(key).is_some() {
        return Some(scripts.actor_text(key));
    }
    // 部分阶层只为按宗教细分的土地修正提供了名称。
    let def = rules.definitions.iter().find(|d| d.id == estate_id)?;
    let prefix = format!("{estate_id}_");
    def.land_ownership_modifier
        .estate_loyalty_milli
        .keys()
        .filter(|id| id.starts_with(&prefix))
        .find_map(|id| {
            let variant = id.strip_prefix("estate_")?;
            let label = format!("{variant}_{kind}_modifier");
            scripts.text(&label).map(|_| scripts.actor_text(&label))
        })
}

fn estate_rows(
    session: &AugustusSession,
    scripts: &Scripts<'_>,
    rules: &augustus_core::EstateRules,
    rows: &mut Vec<(String, VarDictionary)>,
) {
    let reply = query_cache::read(session, QueryRequest::EstatesOverview);
    let Some(QueryResponse::EstatesOverview(data)) = reply.as_deref() else {
        return;
    };
    // 特权能影响其他阶层；基础值、土地自带影响力、阶层触发条件和上限修正只属于阶层面板。
    let mut sources = BTreeMap::new();
    let land = "estate_land_ownership_modifier";
    sources.insert(land, scripts.actor_text(land));
    for owner in &data.estates {
        let name = scripts.estate_name(&owner.estate_id);
        for privilege in &owner.granted_privileges {
            let label = if scripts.text(&privilege.id).is_some() {
                tooltip::fill_eu4(
                    &scripts.actor_text(&privilege.id),
                    &[("ESTATE_NAME", &name), ("ESTATE", &name)],
                )
            } else {
                name.clone()
            };
            sources.insert(privilege.id.as_str(), label);
        }
    }
    for slot in &data.estates {
        let Some(base) = slot.estate_id.strip_prefix("estate_") else {
            continue;
        };
        for (kind, entries) in [
            ("influence", &slot.influence_breakdown),
            ("loyalty", &slot.loyalty_breakdown),
        ] {
            let mut parts = BTreeMap::<&str, i64>::new();
            for entry in entries {
                let id = entry.desc_key.as_str();
                if entry.expires_on.is_none() && sources.contains_key(id) {
                    *parts.entry(id).or_default() += i64::from(entry.value_milli);
                }
            }
            let total = parts.values().sum::<i64>();
            if total == 0 {
                continue;
            }
            let key = format!("{base}_{kind}_modifier");
            let Some(name) = estate_label(scripts, rules, &slot.estate_id, kind, &key) else {
                continue;
            };
            let amount = |milli: i64| {
                let role = if kind == "influence" {
                    Role::Highlight
                } else {
                    Role::compare(milli, 0, false, Role::Highlight)
                };
                role.paint(format!(
                    "{:+}%",
                    Money::new(milli, 3).round_dp(1).normalize()
                ))
            };
            let text = format!("{}: {}", name.trim_end_matches(':'), amount(total));
            let mut lines = vec![text.clone()];
            for (id, value) in parts {
                if value != 0 {
                    lines.push(format!("  {}: {}", sources[id], amount(value)));
                }
            }
            rows.push((
                name.to_lowercase(),
                vdict! {
                    "id" => key.as_str(),
                    "icon" => key.as_str(),
                    "text" => text.as_str(),
                    "tooltip" => lines.join("\n").as_str(),
                },
            ));
        }
    }
}

fn visible<'a>(
    state: &'a ScriptState,
    tag: &str,
    date: GameDate,
) -> impl Iterator<Item = &'a TimedModifier> {
    state
        .country_modifiers
        .get(tag)
        .into_iter()
        .flatten()
        .filter(move |m| !m.hidden && m.expires_on.is_none_or(|end| end > date))
}

/// 从当前控制国读取可见的活动修正；仅在 `expanded` 为真时汇总各项的数值与来源。
/// 会话没有控制国时返回空字典。
pub(super) fn overview(session: &AugustusSession, expanded: bool) -> VarDictionary {
    let (Some(opening), Some(tag), Some(scripts)) = (
        session.world.as_ref(),
        session.player_country.as_deref(),
        session.scripts(),
    ) else {
        return VarDictionary::new();
    };
    let world = opening.state();
    if world.country(tag).is_none() {
        return VarDictionary::new();
    }
    let date = session.world_date(opening);
    let state = world.script_state();
    let rules = world.government_rules();
    let mut icons = Array::<VarDictionary>::new();
    for item in visible(state, tag, date) {
        let id = item.id.as_str();
        let name = if scripts.text(id).is_some() {
            scripts.actor_text(id)
        } else {
            id.replace('_', " ")
        };
        let mut lines = vec![Role::Highlight.paint(name)];
        let desc = format!("desc_{id}");
        let description = scripts.text(&desc).map(|_| scripts.actor_text(&desc));
        let definition = world.script_catalog().modifiers.get(id);
        if let Some(end) = item.expires_on {
            let end = end.to_string();
            lines.push(
                scripts
                    .text("LASTS_UNTIL_DATE")
                    .map(|text| tooltip::fill_eu4(text, &[("DATE", &end)]))
                    .unwrap_or(end),
            );
        } else if (description.is_none() || definition.is_none_or(|d| d.power_values.is_empty()))
            && let Some(permanent) = scripts.text("PERMANENT")
        {
            lines.push(permanent.trim().to_owned());
        }
        let mut icon = opening.province_modifier_picture(id);
        let mut power_icon = None;
        if let Some(def) = definition {
            for (&key, &value) in &def.values {
                icon.get_or_insert_with(|| icon_key(key));
                lines.push(format!(
                    "{}: {}",
                    ages::modifier_label(opening, key),
                    amount(key, value, &|name| scripts.text(name))
                ));
            }
            for value in &def.power_values {
                let Some(power) = rules
                    .mechanics
                    .values()
                    .find_map(|m| m.power(&value.power_id))
                else {
                    continue;
                };
                let key = power_key(&value.power_id, value.kind);
                if value.kind == PowerKind::Monthly && power.increases_with_global == Some(false) {
                    if let (Some(name), Some(inactive)) =
                        (scripts.text(&key), scripts.text("CONTENTVIEW_INACTIVE"))
                    {
                        lines.push(Role::Muted.paint(format!("{name}: {inactive}")));
                    }
                } else if let Some(name) = scripts.text(&key) {
                    let amount =
                        power_amount(value.kind, value.amount, power.is_good == Some(false));
                    lines.push(format!("{}: {amount}", name.trim_end_matches(':')));
                }
                // 图标按脚本声明顺序选取，月增是否参与本国结算只影响数值。
                power_icon.get_or_insert(key);
            }
        }
        lines.extend(description);
        icons.push(&vdict! {
            "id" => id,
            "icon" => icon.or(power_icon.as_deref()).unwrap_or(id),
            "tooltip" => lines.join("\n").as_str(),
        });
    }

    let mut rows = Vec::new();
    let mut title = String::new();
    if expanded {
        let country = opening.display_name(tag);
        title = scripts
            .text("MODIFIERS_IN_COUNTRY")
            .map(|text| tooltip::fill_eu4(text, &[("COUNTRY", &country)]))
            .unwrap_or_else(|| scripts.actor_text("COUNTRY_MODIFIERS"));
        let active = state
            .country_modifiers
            .get(tag)
            .map_or(&[][..], Vec::as_slice);
        for &(key, icon) in EFFECTS {
            let Some(mut data) = world.country_modifier_breakdown(tag, key) else {
                continue;
            };
            let total = amounts(key, &data, &|name| scripts.text(name));
            if total.is_empty() {
                continue;
            }
            let name = ages::modifier_label(opening, key);
            let text = format!("{}: {total}", name.trim_end_matches(':'));
            data.entries.retain(|entry| {
                !matches!(&entry.source, ModifierSource::TimedModifier { id }
                    if active.iter().any(|m| m.hidden && &m.id == id))
            });
            let details = tooltip::details(opening, data, "");
            rows.push((
                name.to_lowercase(),
                vdict! {
                    "id" => format!("{key:?}").as_str(),
                    "icon" => icon,
                    "text" => text.as_str(),
                    "tooltip" => format!("{text}\n{details}").trim_end(),
                },
            ));
        }
        power_rows(session, &scripts, rules, active, &mut rows);
        estate_rows(session, &scripts, world.estate_rules(), &mut rows);
        rows.sort_by(|a, b| a.0.cmp(&b.0));
    }
    let rows: Array<VarDictionary> = rows.into_iter().map(|(_, row)| row).collect();
    vdict! {
        "tag" => tag,
        "title" => title.as_str(),
        "icons" => &icons,
        "rows" => &rows,
    }
}

#[cfg(test)]
#[path = "../../tests/unit/session/country_modifiers.rs"]
mod tests;
