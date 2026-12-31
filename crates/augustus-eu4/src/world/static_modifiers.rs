// SPDX-License-Identifier: GPL-3.0-only

//! 静态声明的装配归属。调用方在各自的覆盖顺序中处理声明，保留独立来源。

pub use super::unit_effects::{Block as UnitEffectSource, supports_unit_effect};
use crate::script;
use augustus_core::{ModifierKey, ModifierScope, ModifierValue};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StaticBinding {
    /// 领域基础量，沿用该领域的精度、缺省值和校验。
    Base(ModifierKey),
    /// 按当前块的条件进入普通修正表。
    Modifier(ModifierKey),
    /// 专用结算或专门的资格判定（例如属国年税）。
    Settlement(ModifierKey),
    /// 已知字段在此块不适用。
    Unsupported,
}

pub(crate) fn campaign_block(block: &str) -> bool {
    matches!(
        block,
        "ai_nation"
            | "luck"
            | "difficulty_very_easy_player"
            | "difficulty_easy_player"
            | "difficulty_normal_player"
            | "difficulty_hard_player"
            | "difficulty_very_hard_player"
            | "difficulty_very_easy_ai"
            | "difficulty_easy_ai"
            | "difficulty_normal_ai"
            | "difficulty_hard_ai"
            | "difficulty_very_hard_ai"
    )
}

pub(super) fn daimyo_modifiers_block(block: &str) -> bool {
    matches!(
        block,
        "overlord_daimyo_at_peace"
            | "overlord_daimyo_at_peace_max"
            | "overlord_daimyo_at_peace_min"
            | "overlord_daimyo_same_isolationism"
            | "overlord_daimyo_different_isolationism"
            | "overlord_daimyo_isolationism_max"
            | "overlord_daimyo_isolationism_min"
    )
}

pub fn weather_block(block: &str) -> bool {
    matches!(
        block,
        "arctic"
            | "arid"
            | "tropical"
            | "mild_winter"
            | "normal_winter"
            | "severe_winter"
            | "mild_monsoon"
            | "normal_monsoon"
            | "severe_monsoon"
    )
}

pub fn yield_source(block: &str) -> Option<augustus_core::LocalYieldSource> {
    use augustus_core::LocalYieldSource::*;
    Some(match block {
        "city" => City,
        "port" => Port,
        "active_missionary" => ActiveMissionary,
        "national_defense" => NationalDefense,
        "unrest" => Unrest,
        "development_scaled" => DevelopmentScaled,
        "provincial_production_size" => ProvincialProductionSize,
        "in_state" => InState,
        "in_capital_state" => InCapitalState,
        "provincial_tax_income" => ProvincialTaxIncome,
        "land_province" => Land,
        "core" => FullCore,
        "non_core" => NonCore,
        "colonial_core" => PartialCore,
        "territory_core" => TerritoryCore,
        "territory_non_core" => TerritoryNonCore,
        _ => return None,
    })
}

// 城市驻军基数和扩建的驻军加成共用字段名，但后者只按地方千分率累加。
fn infrastructure_key(field: &str) -> Option<ModifierKey> {
    use ModifierKey::*;
    Some(match field {
        "regiment_recruit_speed" => RegimentRecruitSpeed,
        "ship_recruit_speed" => ShipRecruitSpeed,
        "garrison_growth" => GarrisonGrowth,
        "local_ship_repair" => LocalShipRepair,
        "allowed_num_of_buildings"
        | "allowed_num_of_manufactories"
        | "local_defensiveness"
        | "local_development_cost"
        | "local_production_efficiency"
        | "local_tax_modifier"
        | "local_manpower_modifier"
        | "local_sailors_modifier"
        | "local_autonomy"
        | "local_build_cost"
        | "local_build_time"
        | "province_trade_power_modifier"
        | "trade_goods_size_modifier"
        | "local_governing_cost_increase"
        | "local_governing_cost"
        | "local_great_project_upgrade_cost" => script::parse_modifier_key(field)?,
        _ => return None,
    })
}

pub fn infrastructure_value(field: &str, raw: &str) -> Option<(ModifierKey, ModifierValue)> {
    script::modifier_value(infrastructure_key(field)?, field, raw)
}

/// 未纳入此处装配的块、键或作用域返回 None，不能据此推断其他领域不支持。
pub fn resolve_binding(block: &str, field: &str, scope: ModifierScope) -> Option<StaticBinding> {
    use ModifierKey::*;
    use StaticBinding::*;
    if scope == ModifierScope::Province {
        if block == "bonus_from_merchant_republics_for_trade_league_member"
            && field == "trade_goods_size_modifier"
        {
            return Some(Modifier(GoodsProducedModifier));
        }
        if weather_block(block) {
            return match field {
                "supply_limit_modifier" if !block.ends_with("_monsoon") => {
                    Some(Modifier(SupplyLimitModifier))
                }
                "local_hostile_attrition" => Some(Modifier(HostileAttrition)),
                "local_development_cost" if matches!(block, "tropical" | "arctic" | "arid") => {
                    Some(Modifier(LocalDevelopmentCost))
                }
                field if block.ends_with("_monsoon") => movement_key(field).map(Modifier),
                _ => None,
            };
        }
        if block == "expanded_infrastructure" {
            return infrastructure_key(field).map(Modifier);
        }
        if block == "city" && field == "allowed_num_of_manufactories" {
            return Some(Settlement(AllowedNumOfManufactories));
        }
        return match (block, field) {
            ("provincial_production_size" | "unrest", "ship_recruit_speed") => {
                Some(Modifier(ShipRecruitSpeed))
            }
            ("unrest", "regiment_recruit_speed") => Some(Modifier(RegimentRecruitSpeed)),
            ("unrest", "local_tax_modifier") => Some(Modifier(LocalTaxModifier)),
            ("development_scaled", "local_development_cost") => {
                Some(Modifier(LocalDevelopmentCost))
            }
            ("national_defense", "local_unrest") => Some(Modifier(LocalUnrest)),
            ("active_missionary", "local_unrest" | "local_institution_spread") => {
                Some(Modifier(script::parse_modifier_key(field)?))
            }
            ("in_capital_state", "local_state_maintenance_modifier") => {
                Some(Settlement(LocalStateMaintenanceModifier))
            }
            (
                "port" | "in_state" | "in_capital_state" | "provincial_tax_income",
                "local_institution_spread",
            ) => Some(Modifier(LocalInstitutionSpread)),
            ("provincial_tax_income", "local_build_time") => Some(Modifier(BuildTime)),
            ("city", "local_tax_modifier" | "local_sailors_modifier")
            | ("land_province", "local_manpower_modifier")
            | (
                "core" | "colonial_core" | "territory_core" | "territory_non_core" | "non_core",
                "local_tax_modifier"
                | "local_manpower_modifier"
                | "local_sailors_modifier"
                | "min_local_autonomy"
                | "local_missionary_strength",
            ) => Some(Modifier(script::parse_modifier_key(field)?)),
            ("capital_city", "fort_level") => Some(Settlement(FortLevel)),
            ("city" | "manpower", "garrison_growth") => Some(Settlement(GarrisonGrowth)),
            ("blockaded", "regiment_recruit_speed") => Some(Modifier(RegimentRecruitSpeed)),
            ("blockaded", "ship_recruit_speed") => Some(Modifier(ShipRecruitSpeed)),
            ("blockaded", "local_monthly_devastation") => Some(Modifier(LocalMonthlyDevastation)),
            ("blockaded", "province_trade_power_modifier") => {
                Some(Modifier(ProvinceTradePowerModifier))
            }
            (
                "same_culture_group" | "non_accepted_culture" | "non_accepted_culture_republic",
                "local_manpower_modifier" | "local_sailors_modifier" | "local_tax_modifier",
            )
            | ("non_accepted_culture" | "non_accepted_culture_republic", "local_unrest")
            | ("non_accepted_culture", "local_missionary_strength")
            | ("intolerance", "local_tax_modifier" | "trade_goods_size_modifier")
            | ("tolerance" | "intolerance", "local_unrest") => {
                Some(Modifier(script::parse_modifier_key(field)?))
            }
            ("occupied" | "devastation", "local_manpower_modifier") => {
                Some(Modifier(LocalManpowerModifier))
            }
            ("occupied" | "devastation", "local_sailors_modifier") => {
                Some(Modifier(LocalSailorsModifier))
            }
            ("occupied" | "under_siege", "province_trade_power_modifier") => {
                Some(Modifier(ProvinceTradePowerModifier))
            }
            ("devastation" | "prosperity", "local_development_cost") => {
                Some(Modifier(LocalDevelopmentCost))
            }
            ("autonomy_increased" | "autonomy_decreased", "local_unrest") => {
                Some(Modifier(LocalUnrest))
            }
            ("prosperity", "local_autonomy") => Some(Modifier(MonthlyAutonomyChange)),
            ("devastation", "supply_limit_modifier") => Some(Modifier(SupplyLimitModifier)),
            ("occupied" | "under_siege" | "devastation", "local_institution_spread") => {
                Some(Modifier(LocalInstitutionSpread))
            }
            ("occupied", "local_tax_modifier") => Some(Modifier(LocalTaxModifier)),
            (
                "occupied" | "under_siege" | "devastation" | "prosperity",
                "trade_goods_size_modifier",
            ) => Some(Modifier(GoodsProducedModifier)),
            ("devastation", name) if let Some(key) = movement_key(name) => Some(Modifier(key)),
            _ => None,
        };
    }
    if scope != ModifierScope::Country {
        return None;
    }
    if daimyo_modifiers_block(block)
        && if block.contains("isolationism") {
            field == "prestige"
        } else {
            matches!(field, "legitimacy" | "stability_cost_modifier")
        }
    {
        return Some(Settlement(script::parse_modifier_key(field)?));
    }
    if matches!(
        (block, field),
        (
            "num_of_marriages",
            "legitimacy" | "heir_chance" | "improve_relation_modifier"
        ) | ("trade_refusal", "trade_efficiency")
            | ("total_occupation", "war_exhaustion")
            | (
                "total_blockaded",
                "war_exhaustion" | "global_trade_power" | "trade_steering"
            )
            | (
                "war_taxes",
                "land_maintenance_modifier"
                    | "naval_maintenance_modifier"
                    | "merc_maintenance_modifier"
            )
    ) {
        return Some(Modifier(script::parse_modifier_key(field)?));
    }
    match (block, field) {
        ("maintained_forts", "army_tradition") => return Some(Settlement(ArmyTradition)),
        ("maintained_forts", "nobles_loyalty_modifier_forts") => {
            return Some(Settlement(NoblesLoyaltyModifier));
        }
        ("slackening_modifier", "yearly_army_professionalism") => {
            return Some(Settlement(YearlyArmyProfessionalism));
        }
        ("slackening_modifier", "manpower_recovery_speed") => {
            return Some(Settlement(ManpowerRecoverySpeed));
        }
        _ => {}
    }
    if block == "corruption" && field == "min_autonomy" {
        return Some(Modifier(MinLocalAutonomy));
    }
    if field == "monthly_heir_claim_increase"
        && matches!(block, "prestige" | "corruption" | "base_values")
    {
        return Some(Modifier(MonthlyHeirClaimIncrease));
    }
    let key = loyalty_key(field).or_else(|| script::parse_modifier_key(field))?;
    if augustus_core::government::mechanics::GOVERNMENT_BALANCE_RATES.contains(&(block, field, key))
        || matches!(
            (block, key),
            ("doom", TechnologyCost | IdeaCost | AeImpact) | ("devotion", YearlyDoomReduction)
        )
    {
        return Some(Modifier(key));
    }
    if campaign_block(block) {
        return Some(Modifier(key));
    }
    Some(match (block, key) {
        ("send_officers", Discipline | LandMoraleModifier) => Modifier(key),
        (
            "scaled_trade_league_leader",
            TradeSteering | NavalForcelimitFlat | GlobalSailors | LandForcelimitFlat
            | GlobalManpower,
        )
        | ("in_trade_league", GlobalShipTradePower | DiplomaticUpkeep) => Modifier(key),
        (
            "army_tradition",
            LandMoraleModifier
            | ManpowerRecoverySpeed
            | RecoverArmyMoraleSpeed
            | SiegeAbility
            | NoblesLoyaltyModifier
            | MarathaLoyaltyModifier
            | RajputLoyaltyModifier
            | JanissariesLoyaltyModifier
            | QizilbashLoyaltyModifier
            | GhulamsLoyaltyModifier,
        )
        | (
            "navy_tradition",
            NavalMoraleModifier
            | RecoverNavyMoraleSpeed
            | BlockadeEfficiency
            | TradeSteering
            | SailorsRecoverySpeed
            | BurghersLoyaltyModifier
            | VaisyasLoyaltyModifier,
        ) => Modifier(key),
        ("low_army_professionalism", MercenaryCost | MercenaryManpower)
        | ("high_army_professionalism", SiegeAbility) => Settlement(key),
        ("land_forcelimit", NumOfPronoiars) | ("diplomatic_reputation", NumOfSoyurghals) => {
            Settlement(key)
        }
        ("navy_tradition", PrivateerEfficiency) => Modifier(key),
        ("bankruptcy" | "corruption", MonthlyMandate)
        | ("bankruptcy", GreatProjectUpgradeCost | MonthlyFervorIncrease) => Settlement(key),
        (
            "bankruptcy",
            InterestRate
            | LandMoraleModifier
            | NavalMoraleModifier
            | ReinforceSpeed
            | ManpowerRecoverySpeed
            | SailorsRecoverySpeed
            | AdvisorCost
            | GlobalAutonomy
            | GlobalInstitutionSpread
            | YearlyAbsolutism
            | TechnologyCost
            | IdeaCost,
        ) => Modifier(key),
        (
            "corruption",
            GlobalSpyDefence | SpyOffence | AllPowerCost | GlobalUnrest | MonthlyHeirClaimIncrease,
        ) => Modifier(key),
        ("corruption", _) if loyalty_key(field).is_some() => Modifier(key),
        ("inflation", StateMaintenanceModifier)
        | ("all_nations", GlobalTaxIncome)
        | ("subject_nation", GlobalTaxIncome | LandForcelimitFlat | NavalForcelimitFlat) => {
            Settlement(key)
        }
        (
            "inflation",
            BuildCost
            | AdvisorCost
            | InfantryCost
            | CavalryCost
            | ArtilleryCost
            | FlagshipCost
            | HeavyShipCost
            | LightShipCost
            | GalleyCost
            | TransportCost
            | ColonyCostModifier
            | ColonialSubjectTypeUpgradeCostModifier
            | FortMaintenanceModifier
            | EmbracementCost
            | MercenaryCost,
        )
        | (
            "war_exhaustion",
            GlobalUnrest
            | ManpowerRecoverySpeed
            | SailorsRecoverySpeed
            | GlobalRegimentRecruitSpeed
            | GlobalShipRecruitSpeed
            | CoreCreationCost
            | SiegeAbility,
        ) => Modifier(key),
        (
            "over_extension",
            MercenaryCost
            | StabilityCostModifier
            | GlobalUnrest
            | DiplomaticReputation
            | ImproveRelationModifier,
        ) => Modifier(key),
        ("war_exhaustion", GoodsProducedModifier)
            if field == "global_trade_goods_size_modifier" =>
        {
            Modifier(key)
        }
        ("war_exhaustion", _) => Unsupported,
        ("subject_nation", _) => Modifier(key),
        ("base_values", GlobalMissionaryStrength) if field == "local_missionary_strength" => {
            Unsupported
        }
        ("base_values", MonthlyMandate | YearlyMeritocracy | VassalIncome) => Settlement(key),
        (
            "base_values",
            Merchants
            | NumAcceptedCultures
            | GlobalManpower
            | ToleranceOwn
            | ToleranceHeretic
            | ToleranceHeathen
            | GlobalMissionaryStrength
            | MaxAbsolutism
            | MonthlySplendor
            | Missionaries
            | NumOfParliamentIssues,
        ) => Base(key),
        (
            "base_values" | "peace" | "stability" | "positive_stability" | "negative_stability"
            | "prestige" | "legitimacy",
            _,
        ) => {
            if !script::is_fixed_faith_income_key(key) {
                Modifier(key)
            } else if augustus_core::FaithIncomeCondition::from_segment(block).is_some() {
                Settlement(key)
            } else {
                Unsupported
            }
        }
        _ => return None,
    })
}

/// 脚本领域沿用 Field::get 的段内首项语义。
pub(crate) fn base_field(block: &script::Field, key: ModifierKey) -> Option<&script::Field> {
    block
        .fields
        .iter()
        .find(|field| country(&block.key, &field.key) == Some(StaticBinding::Base(key)))
}

// 只开放静态荒废段，不改变事件、理念等脚本的支持范围。
fn movement_key(field: &str) -> Option<ModifierKey> {
    match field {
        "local_friendly_movement_speed" => Some(ModifierKey::LocalFriendlyMovementSpeed),
        "local_hostile_movement_speed" => Some(ModifierKey::LocalHostileMovementSpeed),
        _ => None,
    }
}

/// 普通修正的单位转换。专用基础仍由领域读取器校验。
pub fn parse_value(field: &str, raw: &str) -> Option<(ModifierKey, ModifierValue)> {
    match field {
        "local_hostile_attrition" => {
            return script::modifier_value(ModifierKey::HostileAttrition, field, raw);
        }
        "fort_level" => {
            return Some((
                ModifierKey::FortLevel,
                ModifierValue::Flat(raw.parse().ok()?),
            ));
        }
        "garrison_growth" => {
            return Some((
                ModifierKey::GarrisonGrowth,
                ModifierValue::Flat(raw.parse().ok()?),
            ));
        }
        "regiment_recruit_speed" => {
            return script::modifier_value(ModifierKey::RegimentRecruitSpeed, field, raw);
        }
        "ship_recruit_speed" => {
            return script::modifier_value(ModifierKey::ShipRecruitSpeed, field, raw);
        }
        _ => {}
    }
    if field == "monthly_heir_claim_increase" {
        return Some((
            ModifierKey::MonthlyHeirClaimIncrease,
            ModifierValue::Flat(raw.parse().ok()?),
        ));
    }
    if field == "min_autonomy" {
        return script::modifier_value(ModifierKey::MinLocalAutonomy, field, raw);
    }
    if let Some(key) = movement_key(field).or_else(|| loyalty_key(field)) {
        return script::modifier_value(key, field, raw);
    }
    script::parse_modifier_value(field, raw)
}

pub(crate) fn country(block: &str, field: &str) -> Option<StaticBinding> {
    resolve_binding(block, field, ModifierScope::Country)
}

// 地权与特权仍使用 EstateModifierBundle 的按标识结算。
pub fn loyalty_key(field: &str) -> Option<ModifierKey> {
    use ModifierKey::*;
    Some(match field {
        "brahmins_hindu_loyalty_modifier" => BrahminsHinduLoyaltyModifier,
        "brahmins_muslim_loyalty_modifier" => BrahminsMuslimLoyaltyModifier,
        "brahmins_other_loyalty_modifier" => BrahminsOtherLoyaltyModifier,
        "maratha_loyalty_modifier" => MarathaLoyaltyModifier,
        "burghers_loyalty_modifier" => BurghersLoyaltyModifier,
        "vaisyas_loyalty_modifier" => VaisyasLoyaltyModifier,
        "cossacks_loyalty_modifier" => CossacksLoyaltyModifier,
        "nomadic_tribes_loyalty_modifier" => NomadicTribesLoyaltyModifier,
        "dhimmi_loyalty_modifier" => DhimmiLoyaltyModifier,
        "jains_loyalty_modifier" => JainsLoyaltyModifier,
        "rajput_loyalty_modifier" => RajputLoyaltyModifier,
        "eunuchs_loyalty_modifier" => EunuchsLoyaltyModifier,
        "janissaries_loyalty_modifier" => JanissariesLoyaltyModifier,
        "qizilbash_loyalty_modifier" => QizilbashLoyaltyModifier,
        "ghulams_loyalty_modifier" => GhulamsLoyaltyModifier,
        "church_loyalty_modifier" => ChurchLoyaltyModifier,
        "nobles_loyalty_modifier" => NoblesLoyaltyModifier,
        _ => return None,
    })
}

/// 可见末段整体替换，段内末项胜出。缺项与显式零在规则表中可区分。
pub(super) fn local_rates(
    stack: &crate::content::ContentStack,
    rebels: &mut augustus_core::RebelRules,
    settlement: &mut augustus_core::SettlementRules,
    diagnostics: &mut Vec<script::ScriptDiagnostic>,
) -> std::collections::BTreeMap<String, augustus_core::Money> {
    let mut climate = std::collections::BTreeMap::new();
    let mut uprising_declared = false;
    script::for_file(
        stack,
        "common/static_modifiers",
        diagnostics,
        |path, fields, diagnostics| {
            for block in fields {
                let mut value = |key: &str| {
                    let field = block.fields.iter().rev().find(|v| v.key == key)?;
                    let amount = field
                        .value
                        .as_deref()
                        .filter(|_| field.op == jomini::text::Operator::Equal)
                        .and_then(|v| v.parse::<augustus_core::Money>().ok())
                        .filter(|v| v.abs() <= augustus_core::Money::from(1_000_000));
                    if amount.is_none() {
                        diagnostics.push(field.invalid(path.clone()));
                    }
                    amount
                };
                match block.key.as_str() {
                    "recent_uprising" => uprising_declared = value("local_unrest").is_some(),
                    "no_adjacent_controlled" => {
                        settlement.isolated_growth = value("local_colonial_growth")
                    }
                    "colony_level" => {
                        settlement.level_declared = true;
                        settlement.level_tax = value("local_tax_modifier");
                        settlement.level_placement = value("local_colonist_placement_chance");
                    }
                    "native_aggressiveness" => {
                        settlement.aggressive_placement = value("local_colonist_placement_chance")
                    }
                    "production_efficiency" => {
                        settlement.efficiency_placement = value("colonist_placement_chance")
                    }
                    "native_assimilation" => {
                        settlement.assimilated_goods = value("trade_goods_size")
                    }
                    "native_policy_trade" => {
                        settlement.trade_assimilation = value("native_assimilation");
                        settlement.trade_uprising = value("native_uprising_chance");
                    }
                    "native_policy_coexist" => {
                        settlement.coexist_uprising = value("native_uprising_chance")
                    }
                    "native_policy_hostile" => {
                        settlement.hostile_growth = value("global_colonial_growth")
                    }
                    "nationalism" => rebels.unrest_per_year = value("local_unrest"),
                    "friendly_regiments" => rebels.unrest_per_suppression = value("local_unrest"),
                    "arctic" | "tropical" | "arid" => {
                        if let Some(amount) = value("local_colonial_growth") {
                            climate.insert(block.key, amount);
                        } else {
                            climate.remove(&block.key);
                        }
                    }
                    _ => {}
                }
            }
        },
    );
    if !uprising_declared {
        rebels.recent_uprising_months = 0;
    }
    climate
}
