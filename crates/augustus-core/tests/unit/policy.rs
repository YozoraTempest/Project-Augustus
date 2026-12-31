// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn policy_gap_codes_stay_in_policy_domain_and_keep_blocking_semantics() {
    let mut names = BTreeSet::new();
    for code in PolicySupportGapCode::ALL {
        let name = code.as_str();
        assert!(name.starts_with("policy."), "{name}");
        assert!(!name.starts_with("mechanic."));
        assert!(!name.starts_with("government."));
        assert!(!name.starts_with("faith."));
        assert!(code.is_blocking());
        assert!(names.insert(name));
    }
    assert_eq!(names.len(), PolicySupportGapCode::ALL.len());
    for expected in [
        "policy.unsupported_trigger",
        "policy.unsupported_effect",
        "policy.unsupported_modifier",
        "policy.missing_consumer",
        "policy.missing_reference",
        "policy.unknown_gate",
        "policy.unsupported_scope",
        "policy.invalid_parameter",
        "policy.unverified_model",
        "policy.special_variant",
    ] {
        assert!(names.contains(expected), "missing {expected}");
    }
    let gap = PolicySupportGap::new(
        PolicySupportGapCode::UnknownGate,
        "act",
        "common/policies/00_adm.txt",
        Some("potential"),
    );
    assert_eq!(gap.domain(), "policy");
    assert_eq!(gap.code_str(), "policy.unknown_gate");
}

#[test]
fn policy_support_distinguishes_unresolved_from_blocked_and_supported() {
    let mut support = PolicySupport::new();
    assert!(support.is_supported());
    assert_eq!(support.status, PolicySupportStatus::Supported);
    support.add(
        PolicySupportGapCode::UnresolvedReference,
        "act",
        "common/policies/00_adm.txt",
        Some("trade_ideas"),
    );
    support.finalize();
    assert_eq!(support.status, PolicySupportStatus::Deferred);
    assert!(!support.is_supported());
    assert!(support.has_code(PolicySupportGapCode::UnresolvedReference));
    support.add(
        PolicySupportGapCode::MissingConsumer,
        "act",
        "common/policies/00_adm.txt",
        Some("stability_cost_modifier"),
    );
    support.finalize();
    assert_eq!(support.status, PolicySupportStatus::Blocked);
    assert_eq!(
        support.first_blocking_code(),
        Some(PolicySupportGapCode::MissingConsumer)
    );
}

#[test]
fn policy_gate_evaluation_keeps_unknown_three_valued() {
    let facts = PolicyGateFacts {
        known_groups: ["trade_ideas".to_owned(), "economic_ideas".to_owned()]
            .into_iter()
            .collect(),
        selected_groups: ["trade_ideas".to_owned()].into_iter().collect(),
        completed_groups: BTreeSet::new(),
        enabled_dlcs: BTreeSet::new(),
    };
    let unknown_group = TriggerExpr::HasIdeaGroup("naval_ideas".into());
    assert_eq!(
        evaluate_policy_gate(&unknown_group, &facts),
        TriBool::Unknown
    );
    assert_eq!(
        evaluate_policy_gate(&TriggerExpr::Not(Box::new(unknown_group.clone())), &facts),
        TriBool::Unknown
    );
    let missing_selected = TriggerExpr::HasIdeaGroup("economic_ideas".into());
    assert_eq!(
        evaluate_policy_gate(&missing_selected, &facts),
        TriBool::False
    );
    let selected = TriggerExpr::HasIdeaGroup("trade_ideas".into());
    assert_eq!(evaluate_policy_gate(&selected, &facts), TriBool::True);
    let full = TriggerExpr::FullIdeaGroup("trade_ideas".into());
    assert_eq!(evaluate_policy_gate(&full, &facts), TriBool::False);
    assert_eq!(
        evaluate_policy_gate(
            &TriggerExpr::Or(vec![selected.clone(), unknown_group.clone()]),
            &facts
        ),
        TriBool::True
    );
    assert_eq!(
        evaluate_policy_gate(
            &TriggerExpr::And(vec![selected, unknown_group.clone()]),
            &facts
        ),
        TriBool::Unknown
    );
    assert_eq!(
        evaluate_policy_gate(
            &TriggerExpr::And(vec![TriggerExpr::Always(false), unknown_group.clone()]),
            &facts
        ),
        TriBool::False
    );
    assert_eq!(
        evaluate_policy_gate(&TriggerExpr::Unsupported, &facts),
        TriBool::Unknown
    );
    assert_eq!(
        evaluate_policy_gate(
            &TriggerExpr::Not(Box::new(TriggerExpr::Unsupported)),
            &facts
        ),
        TriBool::Unknown
    );
}

#[test]
fn policy_consumers_match_supported_modifier_keys() {
    let consumers = [
        (
            ModifierKey::YearsToIntegratePersonalUnion,
            PolicyConsumer::YearsToIntegratePersonalUnion,
        ),
        (
            ModifierKey::ReducedLibertyDesireOnSameContinent,
            PolicyConsumer::ReducedLibertyDesireOnSameContinent,
        ),
        (
            ModifierKey::WarscoreCostVsOtherReligion,
            PolicyConsumer::WarscoreCostVsOtherReligion,
        ),
        (ModifierKey::CanChainClaim, PolicyConsumer::CanChainClaim),
        (
            ModifierKey::NativeAssimilation,
            PolicyConsumer::NativeAssimilation,
        ),
        (
            ModifierKey::MayBuildSupplyDepot,
            PolicyConsumer::MayBuildSupplyDepot,
        ),
        (ModifierKey::MaxAbsolutism, PolicyConsumer::MaxAbsolutism),
        (
            ModifierKey::YearsOfNationalism,
            PolicyConsumer::YearsOfNationalism,
        ),
        (ModifierKey::MonthlyPiety, PolicyConsumer::MonthlyPiety),
        (ModifierKey::YearlyHarmony, PolicyConsumer::YearlyHarmony),
        (
            ModifierKey::MonthlyFervorIncrease,
            PolicyConsumer::MonthlyFervorIncrease,
        ),
        (
            ModifierKey::YearlyLegitimacy,
            PolicyConsumer::YearlyLegitimacy,
        ),
        (
            ModifierKey::YearlyRepublicanTradition,
            PolicyConsumer::YearlyRepublicanTradition,
        ),
        (ModifierKey::YearlyDevotion, PolicyConsumer::YearlyDevotion),
        (
            ModifierKey::YearlyHordeUnity,
            PolicyConsumer::YearlyHordeUnity,
        ),
        (
            ModifierKey::GoverningCapacityModifier,
            PolicyConsumer::GoverningCapacityModifier,
        ),
        (
            ModifierKey::StabilityCostModifier,
            PolicyConsumer::StabilityCostModifier,
        ),
        (ModifierKey::IdeaCost, PolicyConsumer::IdeaCost),
        (
            ModifierKey::MilTechCostModifier,
            PolicyConsumer::MilTechCostModifier,
        ),
        (
            ModifierKey::CoreCreationCost,
            PolicyConsumer::CoreCreationCost,
        ),
        (
            ModifierKey::CultureConversionCost,
            PolicyConsumer::CultureConversionCost,
        ),
        (
            ModifierKey::NumAcceptedCultures,
            PolicyConsumer::NumAcceptedCultures,
        ),
        (
            ModifierKey::ReformProgressGrowth,
            PolicyConsumer::ReformProgressGrowth,
        ),
        (ModifierKey::YearlyPrestige, PolicyConsumer::YearlyPrestige),
        (
            ModifierKey::GlobalMissionaryStrength,
            PolicyConsumer::GlobalMissionaryStrength,
        ),
        (
            ModifierKey::GlobalHereticMissionaryStrength,
            PolicyConsumer::GlobalHereticMissionaryStrength,
        ),
        (ModifierKey::GlobalUnrest, PolicyConsumer::GlobalUnrest),
        (
            ModifierKey::HarshTreatmentCost,
            PolicyConsumer::HarshTreatmentCost,
        ),
        (ModifierKey::ToleranceOwn, PolicyConsumer::ToleranceOwn),
        (
            ModifierKey::ToleranceHeretic,
            PolicyConsumer::ToleranceHeretic,
        ),
        (
            ModifierKey::ToleranceHeathen,
            PolicyConsumer::ToleranceHeathen,
        ),
        (
            ModifierKey::GlobalInstitutionSpread,
            PolicyConsumer::GlobalInstitutionSpread,
        ),
        (
            ModifierKey::ManpowerInTrueFaithProvinces,
            PolicyConsumer::ManpowerInTrueFaithProvinces,
        ),
        (
            ModifierKey::AllowedMarineFraction,
            PolicyConsumer::AllowedMarineFraction,
        ),
        (
            ModifierKey::BlockadeEfficiency,
            PolicyConsumer::BlockadeEfficiency,
        ),
        (
            ModifierKey::ArtilleryLevelsAvailableVsFort,
            PolicyConsumer::ArtilleryLevelsAvailableVsFort,
        ),
        (
            ModifierKey::MercenaryManpower,
            PolicyConsumer::MercenaryManpower,
        ),
        (
            ModifierKey::MercMaintenanceModifier,
            PolicyConsumer::MercMaintenanceModifier,
        ),
        (ModifierKey::MercenaryCost, PolicyConsumer::MercenaryCost),
        (
            ModifierKey::MoraleDamageReceived,
            PolicyConsumer::MoraleDamageReceived,
        ),
        (ModifierKey::GalleyPower, PolicyConsumer::GalleyPower),
        (ModifierKey::HeavyShipPower, PolicyConsumer::HeavyShipPower),
        (
            ModifierKey::LeaderNavalManeuver,
            PolicyConsumer::LeaderNavalManeuver,
        ),
        (
            ModifierKey::LeaderNavalShock,
            PolicyConsumer::LeaderNavalShock,
        ),
        (
            ModifierKey::LeaderNavalFire,
            PolicyConsumer::LeaderNavalFire,
        ),
        (ModifierKey::LeaderSiege, PolicyConsumer::LeaderSiege),
        (
            ModifierKey::LeaderLandManeuver,
            PolicyConsumer::LeaderLandManeuver,
        ),
        (
            ModifierKey::LeaderLandShock,
            PolicyConsumer::LeaderLandShock,
        ),
        (ModifierKey::LeaderLandFire, PolicyConsumer::LeaderLandFire),
        (
            ModifierKey::GlobalSailorsModifier,
            PolicyConsumer::GlobalSailorsModifier,
        ),
        (
            ModifierKey::ManpowerRecoverySpeed,
            PolicyConsumer::ManpowerRecoverySpeed,
        ),
        (
            ModifierKey::GlobalManpowerModifier,
            PolicyConsumer::GlobalManpowerModifier,
        ),
        (
            ModifierKey::GarrisonSizeModifier,
            PolicyConsumer::GarrisonSizeModifier,
        ),
        (ModifierKey::Defensiveness, PolicyConsumer::Defensiveness),
        (ModifierKey::SiegeAbility, PolicyConsumer::SiegeAbility),
        (
            ModifierKey::RecoverArmyMoraleSpeed,
            PolicyConsumer::RecoverArmyMoraleSpeed,
        ),
        (
            ModifierKey::NavalMoraleModifier,
            PolicyConsumer::NavalMoraleModifier,
        ),
        (
            ModifierKey::LandMoraleModifier,
            PolicyConsumer::LandMoraleModifier,
        ),
        (ModifierKey::MoraleDamage, PolicyConsumer::MoraleDamage),
        (ModifierKey::CavalryPower, PolicyConsumer::CavalryPower),
        (
            ModifierKey::NavyTraditionDecay,
            PolicyConsumer::NavyTraditionDecay,
        ),
        (
            ModifierKey::ArmyTraditionDecay,
            PolicyConsumer::ArmyTraditionDecay,
        ),
        (ModifierKey::NavyTradition, PolicyConsumer::NavyTradition),
        (ModifierKey::ArmyTradition, PolicyConsumer::ArmyTradition),
        (
            ModifierKey::NavalForcelimitModifier,
            PolicyConsumer::NavalForcelimitModifier,
        ),
        (
            ModifierKey::LandForcelimitModifier,
            PolicyConsumer::LandForcelimitModifier,
        ),
        (
            ModifierKey::FortMaintenanceModifier,
            PolicyConsumer::FortMaintenanceModifier,
        ),
        (
            ModifierKey::LandMaintenanceModifier,
            PolicyConsumer::LandMaintenanceModifier,
        ),
        (
            ModifierKey::ShockDamageReceived,
            PolicyConsumer::ShockDamageReceived,
        ),
        (
            ModifierKey::FireDamageReceived,
            PolicyConsumer::FireDamageReceived,
        ),
        (ModifierKey::MovementSpeed, PolicyConsumer::MovementSpeed),
        (ModifierKey::LandAttrition, PolicyConsumer::LandAttrition),
        (ModifierKey::ReinforceSpeed, PolicyConsumer::ReinforceSpeed),
        (ModifierKey::ShockDamage, PolicyConsumer::ShockDamage),
        (ModifierKey::FireDamage, PolicyConsumer::FireDamage),
        (ModifierKey::ShipDurability, PolicyConsumer::ShipDurability),
        (
            ModifierKey::CaptureShipChance,
            PolicyConsumer::CaptureShipChance,
        ),
        (ModifierKey::CavalryCost, PolicyConsumer::CavalryCost),
        (ModifierKey::ArtilleryCost, PolicyConsumer::ArtilleryCost),
        (ModifierKey::HeavyShipCost, PolicyConsumer::HeavyShipCost),
        (ModifierKey::LightShipCost, PolicyConsumer::LightShipCost),
        (ModifierKey::GalleyCost, PolicyConsumer::GalleyCost),
        (ModifierKey::TransportCost, PolicyConsumer::TransportCost),
        (ModifierKey::InfantryCost, PolicyConsumer::InfantryCost),
        (
            ModifierKey::GlobalRegimentCost,
            PolicyConsumer::GlobalRegimentCost,
        ),
        (
            ModifierKey::NavalMaintenanceModifier,
            PolicyConsumer::NavalMaintenanceModifier,
        ),
        (ModifierKey::GlobalShipCost, PolicyConsumer::GlobalShipCost),
        (
            ModifierKey::GlobalShipRecruitSpeed,
            PolicyConsumer::GlobalShipRecruitSpeed,
        ),
        (
            ModifierKey::RecoverNavyMoraleSpeed,
            PolicyConsumer::RecoverNavyMoraleSpeed,
        ),
        (
            ModifierKey::SunkShipMoraleHitRecieved,
            PolicyConsumer::SunkShipMoraleHitRecieved,
        ),
        (
            ModifierKey::VassalForcelimitBonus,
            PolicyConsumer::VassalForcelimitBonus,
        ),
        (
            ModifierKey::HostileAttrition,
            PolicyConsumer::HostileAttrition,
        ),
        (ModifierKey::ReligiousUnity, PolicyConsumer::ReligiousUnity),
        (ModifierKey::SpyOffence, PolicyConsumer::SpyOffence),
        (
            ModifierKey::GlobalSpyDefence,
            PolicyConsumer::GlobalSpyDefence,
        ),
        (ModifierKey::Missionaries, PolicyConsumer::Missionaries),
        (
            ModifierKey::ChurchLoyaltyModifier,
            PolicyConsumer::ChurchLoyaltyModifier,
        ),
        (
            ModifierKey::NoblesLoyaltyModifier,
            PolicyConsumer::NoblesLoyaltyModifier,
        ),
        (ModifierKey::HeirChance, PolicyConsumer::HeirChance),
        (
            ModifierKey::ChurchPowerModifier,
            PolicyConsumer::ChurchPowerModifier,
        ),
        (
            ModifierKey::LocalProsperityGrowth,
            PolicyConsumer::LocalProsperityGrowth,
        ),
        (
            ModifierKey::LocalMonthlyDevastation,
            PolicyConsumer::LocalMonthlyDevastation,
        ),
        (
            ModifierKey::DevelopmentCostInPrimaryCulture,
            PolicyConsumer::DevelopmentCostInPrimaryCulture,
        ),
        (ModifierKey::GlobalTaxModifier, PolicyConsumer::GlobalTax),
        (ModifierKey::GlobalAutonomy, PolicyConsumer::MonthlyAutonomy),
        (
            ModifierKey::ProductionEfficiency,
            PolicyConsumer::ProductionEfficiency,
        ),
        (
            ModifierKey::TradeEfficiency,
            PolicyConsumer::TradeEfficiency,
        ),
        (
            ModifierKey::GoodsProducedModifier,
            PolicyConsumer::GoodsProduced,
        ),
        (ModifierKey::ArtilleryPower, PolicyConsumer::ArtilleryPower),
        (ModifierKey::InfantryPower, PolicyConsumer::InfantryPower),
        (ModifierKey::AdvisorCost, PolicyConsumer::AdvisorCost),
        (
            ModifierKey::SameCultureAdvisorCost,
            PolicyConsumer::SameCultureAdvisorCost,
        ),
        (
            ModifierKey::SameReligionAdvisorCost,
            PolicyConsumer::SameReligionAdvisorCost,
        ),
        (ModifierKey::AdvisorPool, PolicyConsumer::AdvisorPool),
        (ModifierKey::Discipline, PolicyConsumer::Discipline),
        (
            ModifierKey::YearlyCorruption,
            PolicyConsumer::YearlyCorruption,
        ),
        (ModifierKey::BuildCost, PolicyConsumer::BuildCost),
        (ModifierKey::InterestRate, PolicyConsumer::InterestRate),
        (
            ModifierKey::StateMaintenanceModifier,
            PolicyConsumer::StateMaintenanceModifier,
        ),
        (
            ModifierKey::EmbracementCost,
            PolicyConsumer::EmbracementCost,
        ),
        (
            ModifierKey::DevelopmentCost,
            PolicyConsumer::DevelopmentCost,
        ),
        (ModifierKey::Merchants, PolicyConsumer::Merchants),
        (
            ModifierKey::GlobalTradePower,
            PolicyConsumer::GlobalTradePower,
        ),
        (
            ModifierKey::GlobalOwnTradePower,
            PolicyConsumer::GlobalOwnTradePower,
        ),
        (
            ModifierKey::ProvinceTradePowerModifier,
            PolicyConsumer::ProvinceTradePowerModifier,
        ),
        (ModifierKey::TradeSteering, PolicyConsumer::TradeSteering),
        (ModifierKey::CaravanPower, PolicyConsumer::CaravanPower),
        (
            ModifierKey::PrivateerEfficiency,
            PolicyConsumer::PrivateerEfficiency,
        ),
        (
            ModifierKey::GlobalShipTradePower,
            PolicyConsumer::GlobalShipTradePower,
        ),
        (ModifierKey::TradeRange, PolicyConsumer::TradeRange),
        (
            ModifierKey::GlobalColonialGrowth,
            PolicyConsumer::GlobalColonialGrowth,
        ),
        (ModifierKey::ColonialRange, PolicyConsumer::ColonialRange),
        (
            ModifierKey::ColonistPlacementChance,
            PolicyConsumer::ColonistPlacementChance,
        ),
        (
            ModifierKey::NativeUprisingChance,
            PolicyConsumer::NativeUprisingChance,
        ),
        (ModifierKey::Diplomats, PolicyConsumer::Diplomats),
        (
            ModifierKey::DiplomaticUpkeep,
            PolicyConsumer::DiplomaticUpkeep,
        ),
        (ModifierKey::AeImpact, PolicyConsumer::AeImpact),
        (
            ModifierKey::ImproveRelationModifier,
            PolicyConsumer::ImproveRelationModifier,
        ),
        (
            ModifierKey::DiplomaticAnnexationCost,
            PolicyConsumer::DiplomaticAnnexationCost,
        ),
        (
            ModifierKey::DiplomaticReputation,
            PolicyConsumer::DiplomaticReputation,
        ),
        (
            ModifierKey::FabricateClaimsCost,
            PolicyConsumer::FabricateClaimsCost,
        ),
        (
            ModifierKey::RebelSupportEfficiency,
            PolicyConsumer::RebelSupportEfficiency,
        ),
        (
            ModifierKey::EnvoyTravelTime,
            PolicyConsumer::EnvoyTravelTime,
        ),
        (ModifierKey::GlobalTariffs, PolicyConsumer::GlobalTariffs),
        (
            ModifierKey::ReducedLibertyDesire,
            PolicyConsumer::ReducedLibertyDesire,
        ),
        (
            ModifierKey::LibertyDesireFromSubjectDevelopment,
            PolicyConsumer::LibertyDesireFromSubjectDevelopment,
        ),
        (ModifierKey::VassalIncome, PolicyConsumer::VassalIncome),
    ];
    let mut unique = BTreeSet::new();
    for (key, consumer) in consumers {
        assert_eq!(PolicyConsumer::for_modifier(key), Some(consumer));
        use crate::DirtyDomains as D;
        use PolicyConsumer::*;
        let expected = match consumer {
            CanChainClaim => D::DIPLOMACY,
            NativeAssimilation => D::COLONIES,
            MayBuildSupplyDepot => D::MILITARY,
            BuildCost => D::TREASURY | D::CONSTRUCTION | D::PROVINCE_ECO,
            InterestRate | StateMaintenanceModifier => D::TREASURY,
            EmbracementCost => D::TREASURY | D::INSTITUTIONS,
            DevelopmentCost => D::INSTITUTIONS | D::PROVINCE_ECO | D::TRADE | D::TREASURY,
            Merchants
            | GlobalTradePower
            | GlobalOwnTradePower
            | ProvinceTradePowerModifier
            | TradeSteering
            | CaravanPower
            | PrivateerEfficiency
            | GlobalShipTradePower
            | TradeRange => D::TRADE | D::TREASURY,
            GlobalColonialGrowth
            | ColonialRange
            | ColonistPlacementChance
            | NativeUprisingChance => D::COLONIES | D::PROVINCE_ECO | D::TREASURY,
            Diplomats
            | YearsToIntegratePersonalUnion
            | DiplomaticUpkeep
            | WarscoreCostVsOtherReligion
            | AeImpact
            | ImproveRelationModifier
            | DiplomaticAnnexationCost
            | DiplomaticReputation
            | FabricateClaimsCost => D::DIPLOMACY,
            RebelSupportEfficiency => D::DIPLOMACY | D::REBELS,
            EnvoyTravelTime => D::DIPLOMACY | D::TRADE,
            GlobalTariffs
            | ReducedLibertyDesireOnSameContinent
            | ReducedLibertyDesire
            | LibertyDesireFromSubjectDevelopment
            | VassalIncome => D::DIPLOMACY | D::TREASURY,
            MaxAbsolutism => D::AGES,
            YearsOfNationalism => D::REBELS,
            MonthlyPiety | YearlyHarmony | MonthlyFervorIncrease => D::FAITH,
            YearlyLegitimacy | YearlyRepublicanTradition | YearlyDevotion | YearlyHordeUnity => {
                D::GOVERNMENT | D::MODIFIERS
            }
            GoverningCapacityModifier => {
                D::GOVERNMENT
                    | D::GOVERNMENT_MECHANICS
                    | D::TREASURY
                    | D::DIPLOMACY
                    | D::MONARCH_PWR
            }
            StabilityCostModifier | IdeaCost | MilTechCostModifier | CoreCreationCost => {
                D::MONARCH_PWR
            }
            CultureConversionCost | NumAcceptedCultures => D::MONARCH_PWR | D::PROVINCE_ECO,
            ReformProgressGrowth => D::GOVERNMENT,
            YearlyPrestige => D::MODIFIERS | D::SCRIPT,
            GlobalMissionaryStrength | GlobalHereticMissionaryStrength => {
                D::FAITH | D::PROVINCE_ECO
            }
            GlobalUnrest => D::REBELS | D::PROVINCE_ECO,
            HarshTreatmentCost => D::REBELS | D::MONARCH_PWR,
            ToleranceOwn | ToleranceHeretic | ToleranceHeathen => {
                D::FAITH | D::REBELS | D::PROVINCE_ECO | D::TREASURY | D::TRADE
            }
            GlobalInstitutionSpread => D::INSTITUTIONS,

            ManpowerInTrueFaithProvinces => D::MILITARY | D::MANPOWER | D::PROVINCE_ECO,
            BlockadeEfficiency => {
                D::MILITARY | D::BLOCKADES | D::TRADE | D::TREASURY | D::PROVINCE_ECO
            }
            MercenaryCost | MercMaintenanceModifier | MercenaryManpower => {
                D::MILITARY | D::MERCENARIES | D::TREASURY
            }
            GlobalTax | MonthlyAutonomy => D::TREASURY | D::PROVINCE_ECO,
            ProductionEfficiency | TradeEfficiency | GoodsProduced => {
                D::TREASURY | D::PROVINCE_ECO | D::TRADE
            }
            AdvisorPool | AdvisorCost | SameCultureAdvisorCost | SameReligionAdvisorCost => {
                D::TREASURY | D::MODIFIERS
            }
            YearlyCorruption => D::CELESTIAL | D::SCRIPT,
            AllowedMarineFraction | GlobalManpowerModifier | ManpowerRecoverySpeed => {
                D::MILITARY | D::MANPOWER
            }
            GlobalSailorsModifier => D::MILITARY | D::MANPOWER | D::BLOCKADES,
            ArtilleryPower
            | ArtilleryLevelsAvailableVsFort
            | MoraleDamageReceived
            | GalleyPower
            | HeavyShipPower
            | LeaderNavalManeuver
            | LeaderNavalShock
            | LeaderNavalFire
            | LeaderSiege
            | LeaderLandManeuver
            | LeaderLandShock
            | LeaderLandFire
            | GarrisonSizeModifier
            | Defensiveness
            | SiegeAbility
            | RecoverArmyMoraleSpeed
            | NavalMoraleModifier
            | LandMoraleModifier
            | MoraleDamage
            | CavalryPower
            | NavyTraditionDecay
            | ArmyTraditionDecay
            | NavyTradition
            | ArmyTradition
            | ShockDamageReceived
            | FireDamageReceived
            | InfantryPower
            | Discipline
            | MovementSpeed
            | LandAttrition
            | ReinforceSpeed
            | ShockDamage
            | FireDamage
            | ShipDurability
            | CaptureShipChance
            | RecoverNavyMoraleSpeed
            | SunkShipMoraleHitRecieved
            | HostileAttrition => D::MILITARY,
            CavalryCost
            | NavalForcelimitModifier
            | LandForcelimitModifier
            | FortMaintenanceModifier
            | LandMaintenanceModifier
            | InfantryCost
            | ArtilleryCost
            | HeavyShipCost
            | LightShipCost
            | GalleyCost
            | TransportCost
            | GlobalRegimentCost
            | NavalMaintenanceModifier
            | GlobalShipCost
            | GlobalShipRecruitSpeed
            | VassalForcelimitBonus => D::MILITARY | D::TREASURY,
            ChurchLoyaltyModifier | NoblesLoyaltyModifier => D::ESTATES,
            SpyOffence | GlobalSpyDefence => D::DIPLOMACY,
            HeirChance => D::COURT,
            Missionaries | ChurchPowerModifier | ReligiousUnity => D::FAITH,
            LocalProsperityGrowth | LocalMonthlyDevastation | DevelopmentCostInPrimaryCulture => {
                D::PROVINCE_ECO
            }
        };
        assert_eq!(consumer.domains(), expected, "{key:?}");
        assert!(unique.insert(consumer.as_str()));
    }
    assert_eq!(unique.len(), PolicyConsumer::ALL.len());
    assert_eq!(
        PolicyConsumer::for_modifier(ModifierKey::AdmTechCostModifier),
        None
    );
    assert_eq!(
        PolicyConsumer::for_modifier(ModifierKey::AllPowerCost),
        None
    );
}

#[test]
fn policy_param_fields_map_defines_scopes_and_required_values() {
    let keys: BTreeSet<&str> = PolicyParamField::ALL
        .into_iter()
        .map(PolicyParamField::define_key)
        .collect();
    assert_eq!(
        keys,
        [
            "BASE_POSSIBLE_POLICIES",
            "BASE_FREE_POLICIES",
            "FREE_POLICIES_PER_CATEGORY",
            "MAX_ACTIVE_POLICIES",
            "POLICY_COST",
            "MINIMUM_POLICY_TIME",
        ]
        .into_iter()
        .collect()
    );
    assert_eq!(
        PolicyParamField::TotalLimit.scope(),
        PolicyParamScope::Global
    );
    assert_eq!(
        PolicyParamField::MonthlyCost.scope(),
        PolicyParamScope::Global
    );
    assert_eq!(
        PolicyParamField::MinimumYears.scope(),
        PolicyParamScope::Global
    );
    assert_eq!(
        PolicyParamField::PossiblePerKind.scope(),
        PolicyParamScope::PerKind
    );
    assert_eq!(
        PolicyParamField::FreePerKind.scope(),
        PolicyParamScope::PerKind
    );
    assert_eq!(
        PolicyParamField::AlternativeFree.scope(),
        PolicyParamScope::PerKind
    );
    let params = PolicyParams {
        possible_per_kind: Some(3),
        free_per_kind: Some(1),
        alternative_free: Some(1),
        total_limit: Some(5),
        monthly_cost: Some(1),
        minimum_years: Some(10),
    };
    assert_eq!(params.value(PolicyParamField::TotalLimit), Some(5));
    assert_eq!(params.value(PolicyParamField::MonthlyCost), Some(1));
    assert_eq!(params.value(PolicyParamField::MinimumYears), Some(10));
    assert_eq!(params.value(PolicyParamField::PossiblePerKind), Some(3));
    assert_eq!(params.value(PolicyParamField::FreePerKind), Some(1));
    assert_eq!(params.value(PolicyParamField::AlternativeFree), Some(1));
}
