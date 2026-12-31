// SPDX-License-Identifier: GPL-3.0-only

// 使用同一个注册表生成枚举、数值类型校验与变更通知。新项追加在既有枚举尾部。
macro_rules! with_economic_consumers {
    ($register:ident { $($existing:tt)* }) => {
        $register! {
            $($existing)*
            CanChainClaim => CanChainClaim, Flat, "world.espionage.can_chain_claim", D::DIPLOMACY;
            BuildCost => BuildCost, Permille, "world.construction.build_cost", D::TREASURY | D::CONSTRUCTION | D::PROVINCE_ECO;
            InterestRate => InterestRate, Permille, "world.finance.interest_rate", D::TREASURY;
            StateMaintenanceModifier => StateMaintenanceModifier, Permille, "world.finance.state_maintenance_modifier", D::TREASURY;
            EmbracementCost => EmbracementCost, Permille, "world.institutions.embracement_cost", D::TREASURY | D::INSTITUTIONS;
            DevelopmentCost => DevelopmentCost, Permille, "world.development.development_cost", D::INSTITUTIONS | D::PROVINCE_ECO | D::TRADE | D::TREASURY;
            Merchants => Merchants, Flat, "world.trade.merchants", D::TRADE | D::TREASURY;
            GlobalTradePower => GlobalTradePower, Permille, "world.trade.global_trade_power", D::TRADE | D::TREASURY;
            GlobalOwnTradePower => GlobalOwnTradePower, Permille, "world.trade.global_own_trade_power", D::TRADE | D::TREASURY;
            ProvinceTradePowerModifier => ProvinceTradePowerModifier, Permille, "world.trade.province_trade_power_modifier", D::TRADE | D::TREASURY;
            TradeSteering => TradeSteering, Permille, "world.trade.trade_steering", D::TRADE | D::TREASURY;
            CaravanPower => CaravanPower, Permille, "world.trade.caravan_power", D::TRADE | D::TREASURY;
            PrivateerEfficiency => PrivateerEfficiency, Permille, "world.trade.privateer_efficiency", D::TRADE | D::TREASURY;
            GlobalShipTradePower => GlobalShipTradePower, Permille, "world.trade.global_ship_trade_power", D::TRADE | D::TREASURY;
            TradeRange => TradeRange, Permille, "world.trade.trade_range", D::TRADE | D::TREASURY;
            GlobalColonialGrowth => GlobalColonialGrowth, Flat, "world.colonies.global_colonial_growth", D::COLONIES | D::PROVINCE_ECO | D::TREASURY;
            ColonialRange => ColonialRange, Permille, "world.colonies.colonial_range", D::COLONIES | D::PROVINCE_ECO | D::TREASURY;
            ColonistPlacementChance => ColonistPlacementChance, Permille, "world.colonies.colonist_placement_chance", D::COLONIES | D::PROVINCE_ECO | D::TREASURY;
            NativeUprisingChance => NativeUprisingChance, Permille, "world.colonies.native_uprising_chance", D::COLONIES | D::PROVINCE_ECO | D::TREASURY;
            Diplomats => Diplomats, Flat, "world.diplomacy.diplomats", D::DIPLOMACY;
            DiplomaticUpkeep => DiplomaticUpkeep, Flat, "world.diplomacy.diplomatic_upkeep", D::DIPLOMACY;
            WarscoreCostVsOtherReligion => WarscoreCostVsOtherReligion, Permille, "world.diplomacy.religious_warscore", D::DIPLOMACY;
            AeImpact => AeImpact, Permille, "world.diplomacy.ae_impact", D::DIPLOMACY;
            ImproveRelationModifier => ImproveRelationModifier, Permille, "world.diplomacy.improve_relation_modifier", D::DIPLOMACY;
            DiplomaticAnnexationCost => DiplomaticAnnexationCost, Permille, "world.diplomacy.diplomatic_annexation_cost", D::DIPLOMACY;
            DiplomaticReputation => DiplomaticReputation, Flat, "world.diplomacy.diplomatic_reputation", D::DIPLOMACY;
            FabricateClaimsCost => FabricateClaimsCost, Permille, "world.diplomacy.fabricate_claims_cost", D::DIPLOMACY;
            RebelSupportEfficiency => RebelSupportEfficiency, Permille, "world.espionage.rebel_support_efficiency", D::DIPLOMACY | D::REBELS;
            EnvoyTravelTime => EnvoyTravelTime, Permille, "world.envoys.envoy_travel_time", D::DIPLOMACY | D::TRADE;
            GlobalTariffs => GlobalTariffs, Permille, "world.subjects.global_tariffs", D::DIPLOMACY | D::TREASURY;
            ReducedLibertyDesire => ReducedLibertyDesire, Flat, "world.subjects.reduced_liberty_desire", D::DIPLOMACY | D::TREASURY;
            LibertyDesireFromSubjectDevelopment => LibertyDesireFromSubjectDevelopment, Permille, "world.subjects.liberty_desire_from_subject_development", D::DIPLOMACY | D::TREASURY;
            VassalIncome => VassalIncome, Permille, "world.subjects.vassal_income", D::DIPLOMACY | D::TREASURY;
            YearsToIntegratePersonalUnion => YearsToIntegratePersonalUnion, Flat, "world.subjects.integration_years", D::DIPLOMACY;
            ReducedLibertyDesireOnSameContinent => ReducedLibertyDesireOnSameContinent, Flat, "world.subjects.same_continent_liberty_desire", D::DIPLOMACY | D::TREASURY;
            NativeAssimilation => NativeAssimilation, Permille, "world.colonies.native_assimilation", D::COLONIES;
            MayBuildSupplyDepot => MayBuildSupplyDepot, Flat, "world.land_orders.may_build_supply_depot", D::MILITARY;
        }
    };
}
pub(super) use with_economic_consumers;

pub(super) fn valid_quantity(consumer: super::PolicyConsumer, value: crate::ModifierValue) -> bool {
    use super::PolicyConsumer::*;
    let crate::ModifierValue::Flat(amount) = value else {
        return true;
    };
    match consumer {
        Diplomats | DiplomaticUpkeep | Merchants | YearsToIntegratePersonalUnion => {
            amount == amount.trunc()
        }
        CanChainClaim | MayBuildSupplyDepot => amount.is_zero() || amount == crate::Money::ONE,
        _ => true,
    }
}
