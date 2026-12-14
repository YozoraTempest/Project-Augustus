// SPDX-License-Identifier: GPL-3.0-only

use super::compiler::{Compiler, Field};
use augustus_core::{
    ModifierKey, ModifierValue, Money,
    script::{ModifierDef, ScriptCatalog},
};

pub(crate) fn parse_modifier_key(key: &str) -> Option<ModifierKey> {
    use ModifierKey::*;
    Some(match key {
        "local_tax_modifier" => LocalTaxModifier,
        "global_tax_modifier" => GlobalTaxModifier,
        "local_production_efficiency" => LocalProductionEfficiency,
        "production_efficiency" => ProductionEfficiency,
        "trade_efficiency" => TradeEfficiency,
        "global_tariffs" => GlobalTariffs,
        "vassal_income" => VassalIncome,
        "local_manpower_modifier" => LocalManpowerModifier,
        "global_manpower_modifier" => GlobalManpowerModifier,
        "colonists" => Colonists,
        "global_colonial_growth" => GlobalColonialGrowth,
        "range" => ColonialRange,
        "colonist_placement_chance" => ColonistPlacementChance,
        "native_uprising_chance" => NativeUprisingChance,
        "years_of_nationalism" => YearsOfNationalism,
        "harsh_treatment_cost" => HarshTreatmentCost,
        "local_unrest" => LocalUnrest,
        "global_unrest" => GlobalUnrest,
        "interest" | "interest_rate" => InterestRate,
        "fort_maintenance_modifier" => FortMaintenanceModifier,
        "local_autonomy" | "monthly_autonomy_change" => MonthlyAutonomyChange,
        "local_autonomy_effect" => LocalAutonomyEffect,
        "land_morale" => LandMoraleModifier,
        "core_creation" => CoreCreationCost,
        "garrison_size" | "garrison_size_modifier" => GarrisonSizeModifier,
        "land_forcelimit" | "land_forcelimit_flat" => LandForcelimitFlat,
        "build_cost" | "local_build_cost" => BuildCost,
        "build_time" | "local_build_time" => BuildTime,
        "global_trade_goods_size_modifier"
        | "trade_goods_size_modifier"
        | "goods_produced_modifier"
        | "local_goods_produced_modifier" => GoodsProducedModifier,
        "trade_goods_size" => GoodsProducedFlat,
        "global_autonomy" => GlobalAutonomy,
        "land_maintenance_modifier" => LandMaintenanceModifier,
        "discipline" => Discipline,
        "infantry_power" => InfantryPower,
        "cavalry_power" => CavalryPower,
        "artillery_power" => ArtilleryPower,
        "manpower_recovery_speed" => ManpowerRecoverySpeed,
        "land_forcelimit_modifier" => LandForcelimitModifier,
        "siege_ability" => SiegeAbility,
        "defensiveness" | "local_defensiveness" => Defensiveness,
        "naval_morale" => NavalMoraleModifier,
        "naval_forcelimit_modifier" => NavalForcelimitModifier,
        "naval_forcelimit" => NavalForcelimitFlat,
        "global_trade_power" => GlobalTradePower,
        "trade_steering" => TradeSteering,
        "province_trade_power_value" => ProvinceTradePowerValue,
        "global_institution_spread" => GlobalInstitutionSpread,
        "local_institution_spread" => LocalInstitutionSpread,
        "embracement_cost" => EmbracementCost,
        "free_leader_pool" => FreeLeaderPool,
        "merchants" => Merchants,
        "culture_conversion_cost" => CultureConversionCost,
        "development_cost" => DevelopmentCost,
        "global_prov_trade_power_modifier" | "province_trade_power_modifier" => {
            ProvinceTradePowerModifier
        }
        "technology_cost" => TechnologyCost,
        "adm_tech_cost_modifier" => AdmTechCostModifier,
        "dip_tech_cost_modifier" => DipTechCostModifier,
        "mil_tech_cost_modifier" => MilTechCostModifier,
        "idea_cost" => IdeaCost,
        "stability_cost_modifier" => StabilityCostModifier,
        "war_exhaustion" => WarExhaustion,
        "prestige" => YearlyPrestige,
        "legitimacy" => YearlyLegitimacy,
        "prestige_decay" => PrestigeDecay,
        "diplomatic_reputation" => DiplomaticReputation,
        "diplomatic_upkeep" => DiplomaticUpkeep,
        "ae_impact" => AeImpact,
        "global_missionary_strength" | "local_missionary_strength" => GlobalMissionaryStrength,
        "tolerance_own" => ToleranceOwn,
        "tolerance_heretic" => ToleranceHeretic,
        "administrative_efficiency" => AdministrativeEfficiency,
        "all_power_cost" => AllPowerCost,
        "max_absolutism" => MaxAbsolutism,
        "yearly_absolutism" => YearlyAbsolutism,
        "monthly_splendor" => MonthlySplendor,
        "reduced_liberty_desire" => ReducedLibertyDesire,
        "tolerance_heathen" => ToleranceHeathen,
        _ => return None,
    })
}

pub(crate) fn parse_modifier_value(key: &str, raw: &str) -> Option<(ModifierKey, ModifierValue)> {
    use ModifierKey::*;
    let kind = parse_modifier_key(key)?;
    let amount = raw.parse::<Money>().ok()?;
    let value = match kind {
        Colonists
        | GlobalColonialGrowth
        | YearsOfNationalism
        | FreeLeaderPool
        | Merchants
        | LocalUnrest
        | GlobalUnrest
        | MonthlyAutonomyChange
        | LandForcelimitFlat
        | GoodsProducedFlat
        | GlobalAutonomy
        | NavalForcelimitFlat
        | ProvinceTradePowerValue
        | WarExhaustion
        | YearlyPrestige
        | YearlyLegitimacy
        | DiplomaticReputation
        | DiplomaticUpkeep
        | ToleranceOwn
        | ToleranceHeretic
        | MaxAbsolutism
        | YearlyAbsolutism
        | MonthlySplendor
        | ReducedLibertyDesire
        | ToleranceHeathen => ModifierValue::Flat(amount),
        _ => {
            // EU4 interest is expressed in percentage points.
            let scale = if key == "interest" { 10 } else { 1000 };
            ModifierValue::Permille(amount.checked_mul(scale.into())?.round().try_into().ok()?)
        }
    };
    Some((kind, value))
}

pub(super) fn compile(c: &mut Compiler<'_>, f: &Field, out: &mut ScriptCatalog) {
    let values = c.modifiers(f).into_iter().collect();
    out.modifiers.insert(
        f.key.clone(),
        ModifierDef {
            id: f.key.clone(),
            values,
        },
    );
}
