// SPDX-License-Identifier: GPL-3.0-only

use super::compiler::{Compiler, Field};
use augustus_core::{
    GovernmentRules, ModifierKey, ModifierValue, Money,
    script::{ModifierDef, ScriptCatalog},
};

pub(crate) fn parse_modifier_key(key: &str) -> Option<ModifierKey> {
    use ModifierKey::*;
    Some(match key {
        "local_has_man_of_war" => LocalHasManOfWar,
        "has_man_of_war" => HasManOfWar,
        "allowed_man_of_war_fraction" => AllowedManOfWarFraction,
        "amount_of_man_of_war" => AmountOfManOfWar,
        "local_has_galleon" => LocalHasGalleon,
        "has_galleon" => HasGalleon,
        "allowed_galleon_fraction" => AllowedGalleonFraction,
        "amount_of_galleon" => AmountOfGalleon,
        "local_has_caravel" => LocalHasCaravel,
        "has_caravel" => HasCaravel,
        "allowed_caravel_fraction" => AllowedCaravelFraction,
        "amount_of_caravel" => AmountOfCaravel,
        "local_has_musketeers" => LocalHasMusketeer,
        "has_musketeer" => HasMusketeer,
        "allowed_musketeer_fraction" => AllowedMusketeerFraction,
        "amount_of_musketeer" => AmountOfMusketeer,
        "local_has_qizilbash" => LocalHasQizilbash,
        "has_qizilbash" => HasQizilbash,
        "allowed_qizilbash_fraction" => AllowedQizilbashFraction,
        "amount_of_qizilbash" => AmountOfQizilbash,
        "local_has_mamluks" => LocalHasMamluks,
        "has_mamluks" => HasMamluks,
        "allowed_mamluks_fraction" => AllowedMamluksFraction,
        "amount_of_mamluks" => AmountOfMamluks,
        "has_streltsy" => HasStreltsy,
        "local_has_streltsy" => LocalHasStreltsy,
        "has_carolean" => HasCarolean,
        "local_has_carolean" => LocalHasCarolean,
        "can_recruit_cossacks" => CanRecruitCossacks,
        "can_recruit_rajputs" => CanRecruitRajputs,
        "allowed_streltsy_fraction" => AllowedStreltsyFraction,
        "amount_of_streltsy" => AmountOfStreltsy,
        "amount_of_carolean" => AmountOfCarolean,
        "allowed_cossack_fraction" => AllowedCossackFraction,
        "allowed_rajput_fraction" => AllowedRajputFraction,
        "can_recruit_janissaries" => CanRecruitJanissaries,
        "allow_janissaries_from_own_faith" => JanissariesOwnFaith,
        "has_banners" => HasBanners,
        "local_has_banners" => LocalHasBanners,
        "can_recruit_banners_from_primary_culture_provinces" => PrimaryCultureBanners,
        "amount_of_banners" => AmountOfBanners,
        "amount_of_cawa" => AmountOfCawa,
        "allowed_marine_fraction" => AllowedMarineFraction,
        "can_recruit_hussars" => CanRecruitHussars,
        "amount_of_hussars" => AmountOfHussars,
        "local_has_samurai" => LocalHasSamurai,
        "local_has_tercio" => LocalHasTercio,
        "local_has_geobukseon" => LocalHasGeobukseon,
        "local_has_galleass" => LocalHasGalleass,
        "local_has_voc_indiamen" => LocalHasVocIndiamen,
        "has_samurai" => HasSamurai,
        "allowed_samurai_fraction" => AllowedSamuraiFraction,
        "amount_of_samurai" => AmountOfSamurai,
        "has_tercio" => HasTercio,
        "allowed_tercio_fraction" => AllowedTercioFraction,
        "amount_of_tercio" => AmountOfTercio,
        "has_geobukseon" => HasGeobukseon,
        "allowed_geobukseon_fraction" => AllowedGeobukseonFraction,
        "amount_of_geobukseon" => AmountOfGeobukseon,
        "has_galleass" => HasGalleass,
        "allowed_galleass_fraction" => AllowedGalleassFraction,
        "amount_of_galleass" => AmountOfGalleass,
        "has_voc_indiamen" => HasVocIndiamen,
        "allowed_voc_indiamen_fraction" => AllowedVocIndiamenFraction,
        "amount_of_voc_indiamen" => AmountOfVocIndiamen,
        "movement_speed" => MovementSpeed,
        "land_attrition" => LandAttrition,
        "reinforce_speed" => ReinforceSpeed,
        "shock_damage" => ShockDamage,
        "fire_damage" => FireDamage,
        "fire_damage_received" => FireDamageReceived,
        "shock_damage_received" => ShockDamageReceived,
        "ship_durability" => ShipDurability,
        "cavalry_cost" => CavalryCost,
        "artillery_cost" => ArtilleryCost,
        "heavy_ship_cost" => HeavyShipCost,
        "light_ship_cost" => LightShipCost,
        "galley_cost" => GalleyCost,
        "transport_cost" => TransportCost,
        "infantry_cost" => InfantryCost,
        "mercenary_cost" => MercenaryCost,
        "mercenary_manpower" => MercenaryManpower,
        "merc_maintenance_modifier" => MercMaintenanceModifier,
        "global_regiment_cost" => GlobalRegimentCost,
        "naval_maintenance_modifier" => NavalMaintenanceModifier,
        "max_flagships" => MaxFlagships,
        "flagship_cost" => FlagshipCost,
        "global_ship_cost" => GlobalShipCost,
        "global_regiment_recruit_speed" => GlobalRegimentRecruitSpeed,
        "global_ship_recruit_speed" => GlobalShipRecruitSpeed,
        "recover_navy_morale_speed" => RecoverNavyMoraleSpeed,
        "sunk_ship_morale_hit_recieved" => SunkShipMoraleHitRecieved,
        "vassal_forcelimit_bonus" => VassalForcelimitBonus,
        "hostile_attrition" => HostileAttrition,
        "religious_unity" => ReligiousUnity,
        "spy_offence" => SpyOffence,
        "global_spy_defence" => GlobalSpyDefence,
        "missionaries" => Missionaries,
        "church_loyalty_modifier" => ChurchLoyaltyModifier,
        "nobles_loyalty_modifier" => NoblesLoyaltyModifier,
        "local_prosperity_growth" => LocalProsperityGrowth,
        "global_prosperity_growth" => GlobalProsperityGrowth,
        "promote_culture_cost" => PromoteCultureCost,
        "local_monthly_devastation" => LocalMonthlyDevastation,
        "development_cost_in_primary_culture" => DevelopmentCostInPrimaryCulture,
        "imperial_authority" => ImperialAuthority,
        "imperial_authority_value" => ImperialAuthorityValue,
        "papal_influence" => PapalInfluence,
        "curia_powers_cost" => CuriaPowersCost,
        "curia_treasury_contribution" => CuriaTreasuryContribution,
        "global_heretic_missionary_strength" => GlobalHereticMissionaryStrength,
        "improve_relation_modifier" => ImproveRelationModifier,
        "global_tax_income" => GlobalTaxIncome,
        "global_manpower" => GlobalManpower,
        "supply_limit_modifier" => SupplyLimitModifier,
        "global_sailors" => GlobalSailors,
        "global_sailors_modifier" => GlobalSailorsModifier,
        "army_tradition" => ArmyTradition,
        "navy_tradition" => NavyTradition,
        "recover_army_morale_speed" => RecoverArmyMoraleSpeed,
        "artillery_levels_available_vs_fort" => ArtilleryLevelsAvailableVsFort,
        "diplomats" => Diplomats,
        "inflation_reduction" => InflationReduction,
        "local_development_cost" => LocalDevelopmentCost,
        "local_build_cost" => LocalBuildCost,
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
        "colony_cost_modifier" => ColonyCostModifier,
        "colonial_subject_type_upgrade_cost_modifier" => ColonialSubjectTypeUpgradeCostModifier,
        "may_explore" => MayExplore,
        "has_marines" => HasMarines,
        "colonist_placement_chance" => ColonistPlacementChance,
        "native_uprising_chance" => NativeUprisingChance,
        "years_of_nationalism" => YearsOfNationalism,
        "harsh_treatment_cost" => HarshTreatmentCost,
        "local_unrest" => LocalUnrest,
        "heir_chance" => HeirChance,
        "global_unrest" => GlobalUnrest,
        "interest" | "interest_rate" => InterestRate,
        "state_maintenance_modifier" => StateMaintenanceModifier,
        "local_state_maintenance_modifier" => LocalStateMaintenanceModifier,
        "fort_maintenance_modifier" => FortMaintenanceModifier,
        "local_autonomy" | "monthly_autonomy_change" => MonthlyAutonomyChange,
        "local_autonomy_effect" => LocalAutonomyEffect,
        "land_morale" => LandMoraleModifier,
        "core_creation" => CoreCreationCost,
        "garrison_size" | "garrison_size_modifier" => GarrisonSizeModifier,
        "land_forcelimit" | "land_forcelimit_flat" => LandForcelimitFlat,
        "build_cost" => BuildCost,
        "build_time" | "local_build_time" => BuildTime,
        "great_project_upgrade_cost" => GreatProjectUpgradeCost,
        "local_great_project_upgrade_cost" => LocalGreatProjectUpgradeCost,
        "great_project_upgrade_time" => GreatProjectUpgradeTime,
        "local_great_project_upgrade_time" => LocalGreatProjectUpgradeTime,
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
        "cav_to_inf_ratio" => CavToInfRatio,
        "unjustified_demands" => UnjustifiedDemands,
        "missionary_maintenance_cost" => MissionaryMaintenanceCost,
        "artillery_power" => ArtilleryPower,
        "manpower_recovery_speed" => ManpowerRecoverySpeed,
        "land_forcelimit_modifier" => LandForcelimitModifier,
        "siege_ability" => SiegeAbility,
        "defensiveness" | "local_defensiveness" => Defensiveness,
        "naval_morale" => NavalMoraleModifier,
        "blockade_efficiency" => BlockadeEfficiency,
        "capture_ship_chance" => CaptureShipChance,
        "naval_forcelimit_modifier" => NavalForcelimitModifier,
        "naval_forcelimit" => NavalForcelimitFlat,
        "global_trade_power" => GlobalTradePower,
        "global_own_trade_power" => GlobalOwnTradePower,
        "placed_merchant_power" => PlacedMerchantPower,
        "placed_merchant_power_modifier" => PlacedMerchantPowerModifier,
        "trade_steering" => TradeSteering,
        "caravan_power" => CaravanPower,
        "trade_value_modifier" => TradeValueModifier,
        "min_local_autonomy" => MinLocalAutonomy,
        "trade_company_investment_cost" => TradeCompanyInvestmentCost,
        "trade_range" | "trade_range_modifier" => TradeRange,
        "envoy_travel_time" => EnvoyTravelTime,
        "spy_action_cost_modifier" => SpyActionCostModifier,
        "rebel_support_efficiency" => RebelSupportEfficiency,
        "fabricate_claims_cost" => FabricateClaimsCost,
        "can_chain_claim" => CanChainClaim,
        "can_claim_states" => CanClaimStates,
        "no_claim_cost_increasement" => NoClaimCostIncreasement,
        "privateer_efficiency" => PrivateerEfficiency,
        "embargo_efficiency" => EmbargoEfficiency,
        "province_trade_power_value" => ProvinceTradePowerValue,
        "center_of_trade_upgrade_cost" => CenterOfTradeUpgradeCost,
        "local_center_of_trade_upgrade_cost" => LocalCenterOfTradeUpgradeCost,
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
        "stability_cost_to_declare_war" => StabilityCostToDeclareWar,
        "war_exhaustion" => WarExhaustion,
        "prestige" => YearlyPrestige,
        "legitimacy" => YearlyLegitimacy,
        "yearly_doom_reduction" => YearlyDoomReduction,
        "devotion" => YearlyDevotion,
        "republican_tradition" => YearlyRepublicanTradition,
        "horde_unity" => YearlyHordeUnity,
        "sailors_recovery_speed" => SailorsRecoverySpeed,
        "meritocracy" => YearlyMeritocracy,
        "advisor_cost" => AdvisorCost,
        "advisor_pool" => AdvisorPool,
        "yearly_corruption" => YearlyCorruption,
        "imperial_mandate" => MonthlyMandate,
        "prestige_decay" => PrestigeDecay,
        "diplomatic_annexation_cost" => DiplomaticAnnexationCost,
        "diplomatic_reputation" => DiplomaticReputation,
        "diplomatic_upkeep" => DiplomaticUpkeep,
        "ae_impact" => AeImpact,
        "global_missionary_strength" | "local_missionary_strength" => GlobalMissionaryStrength,
        "local_religious_unity_contribution" => LocalReligiousUnityContribution,
        "tolerance_own" => ToleranceOwn,
        "tolerance_heretic" => ToleranceHeretic,
        "administrative_efficiency" => AdministrativeEfficiency,
        "all_power_cost" => AllPowerCost,
        "num_accepted_cultures" => NumAcceptedCultures,
        "global_ship_trade_power" => GlobalShipTradePower,
        "country_admin_power" => CountryAdminPower,
        "country_diplomatic_power" => CountryDiplomaticPower,
        "country_military_power" => CountryMilitaryPower,
        "all_estate_loyalty_equilibrium" => AllEstateLoyaltyEquilibrium,
        "all_estate_influence_modifier" => AllEstateInfluenceModifier,
        "liberty_desire_from_subject_development" => LibertyDesireFromSubjectDevelopment,
        "max_absolutism" => MaxAbsolutism,
        "yearly_absolutism" => YearlyAbsolutism,
        "monthly_splendor" => MonthlySplendor,
        "years_to_integrate_personal_union" => YearsToIntegratePersonalUnion,
        "reduced_liberty_desire_on_same_continent" => ReducedLibertyDesireOnSameContinent,
        "reduced_liberty_desire" => ReducedLibertyDesire,
        "rival_change_cost" => RivalChangeCost,
        "tolerance_heathen" => ToleranceHeathen,
        "tolerance_of_heathens_capacity" => ToleranceOfHeathensCapacity,
        "global_rebel_suppression_efficiency" => GlobalRebelSuppressionEfficiency,
        "reform_progress_growth" => ReformProgressGrowth,
        "monthly_reform_progress_modifier" => MonthlyReformProgressModifier,
        "monthly_reform_progress" => MonthlyReformProgress,
        "monthly_reform_progress_building" => MonthlyReformProgressBuilding,
        "monthly_piety" => MonthlyPiety,
        "monthly_karma" => MonthlyKarma,
        "yearly_harmony" => YearlyHarmony,
        "monthly_fervor_increase" => MonthlyFervorIncrease,
        "church_power_modifier" => ChurchPowerModifier,
        "same_religion_advisor_cost" => SameReligionAdvisorCost,
        "same_culture_advisor_cost" => SameCultureAdvisorCost,
        "tolerance_of_heretics_capacity" => ToleranceOfHereticsCapacity,
        "manpower_in_own_culture_provinces" => ManpowerInOwnCultureProvinces,
        "manpower_in_accepted_culture_provinces" => ManpowerInAcceptedCultureProvinces,
        "yearly_innovativeness" => YearlyInnovativeness,
        "manpower_in_true_faith_provinces" => ManpowerInTrueFaithProvinces,
        "morale_damage" => MoraleDamage,
        "army_tradition_from_battle" => ArmyTraditionFromBattle,
        "institution_spread_from_true_faith" => InstitutionSpreadFromTrueFaith,
        "warscore_cost_vs_other_religion" => WarscoreCostVsOtherReligion,
        "war_taxes_cost_modifier" => WarTaxesCostModifier,
        "possible_policy" => PossiblePolicy,
        "possible_adm_policy" => PossibleAdmPolicy,
        "possible_dip_policy" => PossibleDipPolicy,
        "possible_mil_policy" => PossibleMilPolicy,
        "free_policy" => FreePolicy,
        "free_adm_policy" => FreeAdmPolicy,
        "free_dip_policy" => FreeDipPolicy,
        "free_mil_policy" => FreeMilPolicy,
        "move_capital_cost_modifier" => MoveCapitalCostModifier,
        "army_tradition_decay" => ArmyTraditionDecay,
        "navy_tradition_decay" => NavyTraditionDecay,
        "expand_infrastructure_cost_modifier" => ExpandInfrastructureCost,
        "allowed_num_of_manufactories" => AllowedNumOfManufactories,
        "allowed_num_of_buildings" => AllowedNumOfBuildings,
        "local_sailors_modifier" => LocalSailorsModifier,
        "num_of_parliament_issues" => NumOfParliamentIssues,
        "num_of_pronoiars" => NumOfPronoiars,
        "pronoia_amount_check_influence" => PronoiaAmountCheckInfluence,
        "num_of_soyurghals" => NumOfSoyurghals,
        "soyurghals_amount_check_influence" => SoyurghalsAmountCheckInfluence,
        "governing_capacity" => GoverningCapacity,
        "governing_capacity_modifier" => GoverningCapacityModifier,
        "local_governing_cost" => LocalGoverningCost,
        "local_governing_cost_increase" => LocalGoverningCostIncrease,
        "state_governing_cost" => StateGoverningCost,
        "trade_company_governing_cost" => TradeCompanyGoverningCost,
        "expand_administration_cost" => ExpandAdministrationCost,
        _ => return None,
    })
}

/// 四个固定信仰收入键按脚本原始小数以 `Flat(Money)` 保存，换算到 micro 时不得提前舍入。
pub(crate) fn is_fixed_faith_income_key(key: ModifierKey) -> bool {
    matches!(
        key,
        ModifierKey::MonthlyPiety
            | ModifierKey::MonthlyKarma
            | ModifierKey::YearlyHarmony
            | ModifierKey::MonthlyFervorIncrease
    )
}

pub(crate) fn fixed_faith_income_key_name(key: ModifierKey) -> Option<&'static str> {
    match key {
        ModifierKey::MonthlyPiety => Some("monthly_piety"),
        ModifierKey::MonthlyKarma => Some("monthly_karma"),
        ModifierKey::YearlyHarmony => Some("yearly_harmony"),
        ModifierKey::MonthlyFervorIncrease => Some("monthly_fervor_increase"),
        _ => None,
    }
}

fn income_micro(amount: Money) -> Option<Money> {
    let scaled = amount.checked_mul(Money::from(1_000_000))?;
    if scaled != scaled.trunc() {
        return None;
    }
    i64::try_from(scaled).ok()?;
    Some(amount)
}

pub(crate) fn parse_modifier_value(key: &str, raw: &str) -> Option<(ModifierKey, ModifierValue)> {
    modifier_value(parse_modifier_key(key)?, key, raw)
}

// A court entry can expose a national modifier before every other source supports
// it. Keep these keys out of the shared capability check used by fervor focuses.
pub(super) fn parse_personality_modifier(
    key: &str,
    raw: &str,
) -> Option<(ModifierKey, ModifierValue)> {
    use ModifierKey::*;
    let kind = match key {
        "available_province_loot" => AvailableProvinceLoot,
        "leader_land_manuever" => LeaderLandManeuver,
        "leader_land_shock" => LeaderLandShock,
        "leader_naval_shock" => LeaderNavalShock,
        "monthly_blood" => MonthlyBlood,
        "raze_power_gain" => RazePowerGain,
        "ship_durability" => ShipDurability,
        "shock_damage" => ShockDamage,
        "unrest_catholic_provinces" => UnrestCatholicProvinces,
        _ => parse_modifier_key(key)?,
    };
    modifier_value(kind, key, raw)
}

pub(crate) fn modifier_value(
    kind: ModifierKey,
    key: &str,
    raw: &str,
) -> Option<(ModifierKey, ModifierValue)> {
    use ModifierKey::*;
    if kind.is_boolean() {
        let value = match raw {
            "yes" => Money::ONE,
            "no" => Money::ZERO,
            _ => return None,
        };
        return Some((kind, ModifierValue::Flat(value)));
    }
    let amount = raw.parse::<Money>().ok()?;
    if is_policy_slot_key(kind)
        || matches!(
            kind,
            MaxFlagships
                | YearsToIntegratePersonalUnion
                | Missionaries
                | AllowedNumOfManufactories
                | AllowedNumOfBuildings
                | NumOfParliamentIssues
                | ArtilleryLevelsAvailableVsFort
                | GlobalSailors
        )
    {
        if amount != amount.trunc() {
            return None;
        }
        return Some((kind, ModifierValue::Flat(amount)));
    }
    let value = match kind {
        AllowedSamuraiFraction
        | AmountOfSamurai
        | AllowedTercioFraction
        | AmountOfTercio
        | AllowedGeobukseonFraction
        | AmountOfGeobukseon
        | AllowedGalleassFraction
        | AmountOfGalleass
        | AllowedVocIndiamenFraction
        | AmountOfVocIndiamen
        | AmountOfHussars
        | AllowedMarineFraction
        | AmountOfBanners
        | AmountOfCawa
        | AllowedStreltsyFraction
        | AmountOfStreltsy
        | AmountOfCarolean
        | AllowedCossackFraction
        | AllowedRajputFraction
        | AllowedMamluksFraction
        | AmountOfMamluks
        | AllowedQizilbashFraction
        | AmountOfQizilbash
        | AllowedMusketeerFraction
        | AmountOfMusketeer
        | AllowedCaravelFraction
        | AmountOfCaravel
        | AllowedGalleonFraction
        | AmountOfGalleon
        | AllowedManOfWarFraction
        | AmountOfManOfWar
        | HostileAttrition
        | LocalMonthlyDevastation
        | LocalProsperityGrowth
        | GlobalProsperityGrowth
        | GoverningCapacity
        | MinLocalAutonomy
        | LocalGoverningCostIncrease
        | Colonists
        | ImperialAuthorityValue
        | PapalInfluence
        | GlobalTaxIncome
        | GlobalManpower
        | ArmyTradition
        | NavyTradition
        | Diplomats
        | InflationReduction
        | GlobalColonialGrowth
        | YearsOfNationalism
        | FreeLeaderPool
        | Merchants
        | LocalUnrest
        | LeaderLandManeuver
        | LeaderLandShock
        | LeaderNavalShock
        | MonthlyBlood
        | UnrestCatholicProvinces
        | GlobalUnrest
        | MonthlyAutonomyChange
        | LandForcelimitFlat
        | GoodsProducedFlat
        | GlobalAutonomy
        | NavalForcelimitFlat
        | ProvinceTradePowerValue
        | StabilityCostToDeclareWar
        | WarExhaustion
        | YearlyPrestige
        | YearlyLegitimacy
        | YearlyInnovativeness
        | YearlyDoomReduction
        | YearlyDevotion
        | YearlyRepublicanTradition
        | YearlyHordeUnity
        | AdvisorPool
        | YearlyCorruption
        | YearlyMeritocracy
        | MonthlyMandate
        | DiplomaticReputation
        | DiplomaticUpkeep
        | ToleranceOwn
        | ToleranceHeretic
        | NumAcceptedCultures
        | NumOfPronoiars
        | PronoiaAmountCheckInfluence
        | NumOfSoyurghals
        | SoyurghalsAmountCheckInfluence
        | PlacedMerchantPower
        | CountryAdminPower
        | CountryDiplomaticPower
        | CountryMilitaryPower
        | MaxAbsolutism
        | YearlyAbsolutism
        | MonthlySplendor
        | ReducedLibertyDesireOnSameContinent
        | ReducedLibertyDesire
        | MonthlyReformProgress
        | MonthlyReformProgressBuilding
        | ToleranceHeathen
        | ToleranceOfHeathensCapacity
        | ToleranceOfHereticsCapacity
        | MonthlyPietyAccelerator
        | MonthlyPiety
        | MonthlyKarma
        | YearlyHarmony
        | MonthlyFervorIncrease => {
            let amount = if is_fixed_faith_income_key(kind)
                || matches!(
                    kind,
                    MonthlyPietyAccelerator | YearlyCorruption | ArmyTradition | NavyTradition
                ) {
                income_micro(amount)?
            } else {
                amount
            };
            ModifierValue::Flat(amount)
        }
        _ => {
            // EU4 interest is expressed in percentage points.
            let scale = if key == "interest" { 10 } else { 1000 };
            ModifierValue::Permille(amount.checked_mul(scale.into())?.round().try_into().ok()?)
        }
    };
    Some((kind, value))
}

/// 八个政策槽位键必须是整格 Flat Money；比例或非整数值不得截断放过。
pub(crate) fn is_policy_slot_key(key: ModifierKey) -> bool {
    augustus_core::POLICY_SLOT_MODIFIER_KEYS.contains(&key)
}

pub(super) fn compile(
    c: &mut Compiler<'_>,
    f: &Field,
    out: &mut ScriptCatalog,
    rules: &GovernmentRules,
) {
    let (values, power_values, unsupported_keys, invalid_keys) =
        c.modifiers_with_power_values(f, rules);
    if f.yes("religion") {
        out.religious_modifiers.insert(f.key.clone());
    } else {
        out.religious_modifiers.remove(&f.key);
    }
    out.modifiers.insert(
        f.key.clone(),
        ModifierDef {
            id: f.key.clone(),
            values: values.into_iter().collect(),
            power_values,
            unsupported_keys,
            invalid_keys,
        },
    );
}

impl Compiler<'_> {
    pub(super) fn estate_bundle(
        &mut self,
        f: &Field,
        key: &str,
    ) -> augustus_core::EstateModifierBundle {
        let mut bundle = augustus_core::EstateModifierBundle::default();
        for entry in f
            .fields
            .iter()
            .filter(|b| b.key == key)
            .flat_map(|b| &b.fields)
        {
            if let Some(pair) = entry
                .value
                .as_deref()
                .and_then(|v| parse_modifier_value(&entry.key, v))
            {
                bundle.modifiers.push(pair);
                continue;
            }
            if parse_modifier_key(&entry.key).is_some() {
                self.invalid(entry);
                continue;
            }
            let (short, map) = if let Some(id) = entry.key.strip_suffix("_loyalty_modifier") {
                (id, &mut bundle.estate_loyalty_milli)
            } else if let Some(id) = entry.key.strip_suffix("_influence_modifier") {
                (id, &mut bundle.estate_influence_milli)
            } else {
                self.unknown(entry);
                continue;
            };
            if let Some(delta) = entry.number::<i32>(100000) {
                *map.entry(format!("estate_{short}")).or_default() += delta;
            } else {
                self.invalid(entry);
            }
        }
        bundle
    }
}

#[cfg(test)]
#[path = "../../tests/unit/script/event_modifiers.rs"]
mod tests;
