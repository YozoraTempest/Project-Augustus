// SPDX-License-Identifier: GPL-3.0-only

use std::{path::Path, sync::LazyLock};

use augustus_core::{
    AcceptanceFactor, AcceptanceReason, DiplomatTask, GameDate, MerchantAssignment,
    MerchantJourney, MerchantRoute, ModifierBreakdown, ModifierKey, ModifierSource, ModifierValue,
    Money, MonthlyBudget, OpinionModifierKind, SpyMission, SubjectKind, World,
};
use augustus_eu4::{
    interface::{LocalisationCatalog, parse_localisation_bytes},
    world::OpeningWorld,
};
use godot::prelude::*;

use crate::text_role::Role;

pub(crate) type Localise<'a> = &'a dyn Fn(&str) -> Option<&'a str>;

static PROJECT_ENGLISH: LazyLock<LocalisationCatalog> = LazyLock::new(|| {
    let mut catalog = LocalisationCatalog::english();
    parse_localisation_bytes(
        Path::new("tooltip_l_english.yml"),
        include_bytes!("tooltip_l_english.yml"),
        &mut catalog,
    )
    .expect("bundled English tooltips must be UTF-8");
    catalog
});

pub(crate) fn english<'a>(opening: &'a OpeningWorld, key: &str) -> Option<&'a str> {
    opening
        .loaded_text(key)
        .or_else(|| PROJECT_ENGLISH.raw(key))
}

fn diplomatic_adjective<'a>(opening: &'a OpeningWorld, tag: &'a str) -> &'a str {
    opening
        .loaded_text(&format!("{tag}_ADJ"))
        .or_else(|| opening.loaded_text(tag))
        .unwrap_or(tag)
}

pub(crate) struct Tooltip {
    text: String,
    delayed_text: String,
    scope: Option<String>,
}

pub(crate) fn script(title: &str, conditions: &str, effects: &str) -> Tooltip {
    Tooltip {
        text: format!("{}\n{conditions}\n{effects}", Role::Highlight.paint(title)),
        delayed_text: String::new(),
        scope: None,
    }
}

struct Text<'a> {
    lines: Vec<String>,
    loc: Localise<'a>,
}

impl<'a> Text<'a> {
    fn new(loc: Localise<'a>) -> Self {
        Self {
            lines: Vec::new(),
            loc,
        }
    }

    fn raw(&self, key: &str, variables: &[(&str, &str)]) -> Option<String> {
        Some(fill_eu4((self.loc)(key)?, variables))
    }

    fn add(&mut self, key: &str, variables: &[(&str, &str)]) {
        if let Some(text) = self.raw(key, variables) {
            self.lines.push(text.trim().into());
        }
    }

    fn score(&mut self, key: &str, amount: Money) {
        self.value(key, &signed_score(amount));
    }

    fn value(&mut self, key: &str, value: &str) {
        if let Some(label) = (self.loc)(key).or_else(|| PROJECT_ENGLISH.raw(key)) {
            self.lines
                .push(format!("{}: {value}", label.trim_end_matches(':')));
        }
    }

    fn modifiers(
        &mut self,
        keys: &[ModifierKey],
        lookup: impl Fn(ModifierKey) -> Option<ModifierBreakdown>,
    ) {
        for &key in keys {
            let Some(data) = lookup(key).filter(|d| !d.entries.is_empty()) else {
                continue;
            };
            let Some(name) = modifier_key(key) else {
                continue;
            };
            if let Some(label) = (self.loc)(name).or_else(|| PROJECT_ENGLISH.raw(name)) {
                self.lines.push(label.to_owned());
            }
            self.breakdown("", data);
        }
    }
    fn breakdown(&mut self, key: &str, breakdown: ModifierBreakdown) {
        if !breakdown.entries.is_empty() && !key.is_empty() {
            self.add(key, &[]);
        }
        self.source_lines(
            breakdown
                .entries
                .into_iter()
                .map(|entry| (entry.source, entry.value)),
            breakdown.key,
            false,
        );
    }

    fn source_lines(
        &mut self,
        entries: impl Iterator<Item = (ModifierSource, ModifierValue)>,
        key: Option<ModifierKey>,
        capacity: bool,
    ) {
        let idea_source = |id: String, suffix: &str| {
            let key = format!("{id}_{suffix}");
            if (self.loc)(&key).is_some() { key } else { id }
        };
        for (source, value) in entries {
            let reform = capacity && matches!(&source, ModifierSource::GovernmentReform { .. });
            let (source, level) = match source {
                ModifierSource::Campaign { block } => (block, String::new()),
                ModifierSource::AnnexedSubjects => ("annexers_legacy".into(), String::new()),
                ModifierSource::LargeColonialNation { .. } => {
                    ("large_colonial_nation".into(), String::new())
                }
                ModifierSource::SubjectStatus { .. } => ("subject_nation".into(), String::new()),
                ModifierSource::SubjectUpgrade {
                    upgrade_id,
                    subject_tag,
                } => (upgrade_id, subject_tag),
                ModifierSource::Prestige => ("prestige".into(), String::new()),
                ModifierSource::Mercantilism => ("mercantilism".into(), String::new()),
                ModifierSource::GovernmentBasis { id } => (id.clone(), String::new()),
                ModifierSource::Legitimacy => ("legitimacy".into(), String::new()),
                ModifierSource::BaseRule => ("base_values".into(), String::new()),
                ModifierSource::GoldenEra => ("in_golden_era".into(), String::new()),
                ModifierSource::Absolutism { permille } => (
                    "absolutism".into(),
                    format!(" {}%", Money::new(i64::from(permille), 1)),
                ),
                ModifierSource::Embargo => ("embargo".into(), String::new()),
                ModifierSource::PowerProjection => ("power_projection".into(), String::new()),
                ModifierSource::GreatPower => ("is_great_power".into(), String::new()),
                ModifierSource::CuriaController => ("curia_controller".into(), String::new()),
                ModifierSource::BoughtIndulgence => ("bought_indulgence".into(), String::new()),
                ModifierSource::Excommunicated => ("excommunication".into(), String::new()),
                ModifierSource::CelestialReform { reform_id } => {
                    let title = format!("{reform_id}_title");
                    let key = if (self.loc)(&title).is_some() {
                        title
                    } else if (self.loc)(&reform_id).is_some() {
                        reform_id
                    } else {
                        "CELESTIAL_DECISIONS".into()
                    };
                    (key, String::new())
                }
                ModifierSource::TimedModifier { id }
                    if id.starts_with("augustus_native_policy_") =>
                {
                    (id.trim_start_matches("augustus_").into(), String::new())
                }
                ModifierSource::HreStatus { role: id }
                | ModifierSource::GoldenBull { bull_id: id }
                | ModifierSource::HreReform { reform_id: id }
                | ModifierSource::AgeAbility { id }
                | ModifierSource::Disaster { id }
                | ModifierSource::EstateStatus { estate_id: id }
                | ModifierSource::EstatePrivilege { privilege_id: id }
                | ModifierSource::CrownLand { level_key: id }
                | ModifierSource::InstitutionPenalty { id }
                | ModifierSource::Climate { id }
                | ModifierSource::InstitutionBonus { id }
                | ModifierSource::TradeCenter { id }
                | ModifierSource::Advisor { id }
                | ModifierSource::Celestial { id }
                | ModifierSource::TimedModifier { id }
                | ModifierSource::Building { id }
                | ModifierSource::GovernmentReform { id }
                | ModifierSource::Religion { id } => (id, String::new()),
                ModifierSource::NationalTraditions { id } => {
                    (idea_source(id, "start"), String::new())
                }
                ModifierSource::NationalAmbition { id } | ModifierSource::IdeaGroupBonus { id } => {
                    (idea_source(id, "bonus"), String::new())
                }
                ModifierSource::Idea { idea, .. } | ModifierSource::NationalIdea { idea, .. } => {
                    (idea, String::new())
                }
                ModifierSource::Stability { level } => ("stability".into(), format!(" {level:+}")),
                ModifierSource::Technology { branch, level } => (
                    ["adm_tech", "dip_tech", "mil_tech"][branch].into(),
                    format!(" {level}"),
                ),
                ModifierSource::LocalAutonomy { permille } => (
                    "local_autonomy".into(),
                    format!(" {}%", Money::new(i64::from(permille), 1)),
                ),
                ModifierSource::WarExhaustion => ("war_exhaustion".into(), String::new()),
                ModifierSource::CapitalCity => ("capital_city".into(), String::new()),
                ModifierSource::City => ("city".into(), String::new()),
                ModifierSource::BaseManpower => ("manpower".into(), String::new()),
                ModifierSource::Blockaded => ("blockaded".into(), String::new()),
                ModifierSource::TotalBlockaded => ("total_blockaded".into(), String::new()),
                ModifierSource::WarTaxes => ("war_taxes".into(), String::new()),
                ModifierSource::Overextension { permille } => (
                    "GOVSC_OVEREXTENSION".into(),
                    format!(" {}%", Money::new(i64::from(permille), 1)),
                ),
                ModifierSource::ImplicitYieldBase => ("BASE".into(), String::new()),
                ModifierSource::LocalYield { source } => {
                    use augustus_core::LocalYieldSource::*;
                    let name = match source {
                        City => "city",
                        Land => "land_province",
                        FullCore => "core",
                        PartialCore => "colonial_core",
                        TerritoryCore => "territory_core",
                        TerritoryNonCore => "territory_non_core",
                        NonCore => "non_core",
                        Port => "port",
                        InState => "in_state",
                        InCapitalState => "in_capital_state",
                        ProvincialTaxIncome => "provincial_tax_income",
                        ActiveMissionary => "active_missionary",
                        NationalDefense => "national_defense",
                        Unrest => "unrest",
                        DevelopmentScaled => "development_scaled",
                        ProvincialProductionSize => "provincial_production_size",
                        ColonyLevel => "colony_level",
                        NoAdjacentControlled => "no_adjacent_controlled",
                        NativeAssimilation => "native_assimilation",
                    };
                    (name.into(), String::new())
                }
                ModifierSource::NonCorePenalty => ("non_core".into(), String::new()),
                ModifierSource::AutonomyChange => ("LOCAL_AUTONOMY_MOD".into(), String::new()),
                ModifierSource::ArmyMaintenance { permille } => (
                    "EXPENSEAM".into(),
                    format!(" {}%", Money::new(i64::from(permille), 1)),
                ),
                ModifierSource::Inflation => ("inflation".into(), String::new()),
                ModifierSource::Bankruptcy => ("bankruptcy".into(), String::new()),
                ModifierSource::Monument { province } => {
                    ("GREAT_PROJECT_OUTLINER".into(), format!(" {province}"))
                }
                ModifierSource::PeaceStatus => ("IS_ATPEACE".into(), String::new()),
                ModifierSource::UnderSiege => ("under_siege".into(), String::new()),
                ModifierSource::Devastation => ("devastation".into(), String::new()),
                ModifierSource::Prosperity => ("prosperity".into(), String::new()),
                ModifierSource::Occupied => ("occupied".into(), String::new()),
                ModifierSource::CulturalDifference => ("culture".into(), String::new()),
                ModifierSource::Separatism => ("nationalism".into(), String::new()),
                ModifierSource::RebelSuppression => ("friendly_regiments".into(), String::new()),
                ModifierSource::ReligiousIntolerance => ("intolerance".into(), String::new()),
                ModifierSource::WarStatus => ("IS_ATWAR".into(), String::new()),
                ModifierSource::GovernmentRank { .. } if capacity => {
                    ("GOV_RANK".into(), String::new())
                }
                ModifierSource::GovernmentRank { rank } => ("GOV_RANK".into(), format!(" {rank}")),
                ModifierSource::Tradition { id, .. } => (id, String::new()),
                ModifierSource::ArmyProfessionalism { high, .. } => (
                    (if high {
                        "high_army_professionalism"
                    } else {
                        "low_army_professionalism"
                    })
                    .into(),
                    String::new(),
                ),
                ModifierSource::GovernmentPower { power_id, .. } => (power_id, String::new()),
                ModifierSource::FaithResource { section, .. } => (section, String::new()),
                ModifierSource::FervorFocus { focus_id } => (focus_id, String::new()),
                ModifierSource::CelestialDecree { decree_id } => (decree_id, String::new()),
                ModifierSource::ParliamentIssue { issue_id } => (issue_id, String::new()),
                ModifierSource::ParliamentSeat { .. } => {
                    ("seat_in_parliament".into(), String::new())
                }
                ModifierSource::Policy { policy_id } => (policy_id, String::new()),
                ModifierSource::TradeLeagueLeader { members } => {
                    ("scaled_trade_league_leader".into(), format!(" ×{members}"))
                }
                ModifierSource::TradeLeagueMember { leader } => (
                    "in_trade_league".into(),
                    format!(" {}", (self.loc)(&leader).unwrap_or(&leader)),
                ),
                ModifierSource::SentOfficers { overlord } => (
                    "send_officers".into(),
                    format!(" {}", (self.loc)(&overlord).unwrap_or(&overlord)),
                ),
                ModifierSource::CentralizedState => ("centralize_state".into(), String::new()),
                ModifierSource::Pasha => ("PASHA".into(), String::new()),
                ModifierSource::DaimyoIsolationism {
                    same,
                    different,
                    incomplete,
                } => (
                    "overlord_daimyo_same_isolationism".into(),
                    format!(
                        " (= ×{same}, ≠ ×{different}){}",
                        if incomplete { " + ?" } else { "" }
                    ),
                ),
                ModifierSource::DaimyoAtPeace { count } => {
                    ("overlord_daimyo_at_peace".into(), format!(" ×{count}"))
                }
                ModifierSource::TotalOccupation => ("total_occupation".into(), String::new()),
                ModifierSource::RoyalMarriages { count } => {
                    ("num_of_marriages".into(), format!(" ×{count}"))
                }
                ModifierSource::Infrastructure { levels } => {
                    ("expanded_infrastructure".into(), format!(" ×{levels}"))
                }
                ModifierSource::TradeCompanyInvestment { investment, .. } => (
                    "trade_company_investment".into(),
                    format!(" {}", (self.loc)(&investment).unwrap_or(&investment)),
                ),
                ModifierSource::TradeCompany { region } => (
                    "in_trade_company".into(),
                    format!(" {}", (self.loc)(&region).unwrap_or(&region)),
                ),
                ModifierSource::TradeCompanyStrong { region } => (
                    "trade_company_strong".into(),
                    format!(" {}", (self.loc)(&region).unwrap_or(&region)),
                ),
                ModifierSource::TradeCompanyBonus { owner, .. } => {
                    let name = (self.loc)(&owner).unwrap_or(&owner);
                    ("trade_company_bonus".into(), format!(" {name}"))
                }
                ModifierSource::LeftTradeCompany { until } => {
                    ("left_trade_company".into(), format!(" {until}"))
                }
                ModifierSource::OverGoverningCapacity => {
                    ("over_governing_capacity_modifier".into(), String::new())
                }
            };
            let label = (self.loc)(&source).or_else(|| PROJECT_ENGLISH.raw(&source));
            if capacity && label.is_none() {
                continue;
            }
            let name = label.unwrap_or(&source);
            let reform_label = if reform {
                self.raw("FROM_REFORM", &[("REFORM", name)])
            } else {
                None
            };
            let name = reform_label
                .as_deref()
                .unwrap_or(name)
                .trim_end_matches(':');
            let amount = match value {
                ModifierValue::Flat(n) if capacity => capacity_amount(n),
                _ => localised_modifier_value(key, value, self.loc),
            };
            self.lines.push(format!("  {name}{level}: {amount}"));
        }
    }

    fn done(self, scope: Option<String>) -> Tooltip {
        Tooltip {
            text: self.lines.join("\n"),
            delayed_text: String::new(),
            scope,
        }
    }
}

pub(crate) fn modifier_key(key: ModifierKey) -> Option<&'static str> {
    use ModifierKey::*;
    Some(match key {
        ChurchPowerModifier => "MODIFIER_CHURCH_POWER",
        SameReligionAdvisorCost => "MODIFIER_SAME_RELIGION_ADVISOR_COST",
        SameCultureAdvisorCost => "MODIFIER_SAME_CULTURE_ADVISOR_COST",
        ToleranceOfHereticsCapacity => "MODIFIER_TOLERANCE_OF_HERETICS_CAPACITY",
        BuildCost => "MODIFIER_BUILD_COST",
        BuildTime => "MODIFIER_BUILD_TIME",
        GoodsProducedModifier => "MODIFIER_GLOBAL_TRADE_GOODS_SIZE_MODIFIER",
        GoodsProducedFlat => "MODIFIER_TRADE_GOODS_SIZE",
        GlobalAutonomy => "MODIFIER_GLOBAL_AUTONOMY",
        LandMaintenanceModifier => "MODIFIER_LAND_MAINTENANCE_MODIFIER",
        Discipline => "MODIFIER_DISCIPLINE",
        InfantryPower => "MODIFIER_INFANTRY_POWER",
        InfantryCost => "INFANTRY_COST",
        MercenaryCost => "MERCENARY_COST",
        FortMaintenanceModifier => "FORT_MAINTENANCE_MODIFIER",
        CavalryCost => "CAVALRY_COST",
        ArtilleryCost => "ARTILLERY_COST",
        HeavyShipCost => "HEAVYSHIP_COST",
        LightShipCost => "LIGHTSHIP_COST",
        GalleyCost => "GALLEY_COST",
        TransportCost => "TRANSPORT_COST",
        CavalryPower => "MODIFIER_CAVALRY_POWER",
        CavToInfRatio => "MODIFIER_CAV_TO_INF_RATIO",
        HeirChance => "MODIFIER_HEIR_CHANCE",
        UnjustifiedDemands => "MODIFIER_UNJUSTIFIED_DEMANDS",
        MissionaryMaintenanceCost => "MODIFIER_MISSIONARY_MAINTENANCE_COST",
        ArtilleryPower => "MODIFIER_ARTILLERY_POWER",
        ManpowerRecoverySpeed => "MODIFIER_MANPOWER_RECOVERY_SPEED",
        LandForcelimitModifier => "MODIFIER_LAND_FORCELIMIT_MODIFIER",
        SiegeAbility => "MODIFIER_SIEGE_ABILITY",
        Defensiveness => "MODIFIER_DEFENSIVENESS",
        GlobalUnrest => "GLOBAL_UNREST",
        CoreCreationCost => "MODIFIER_CORE_CREATION",
        LandMoraleModifier => "MODIFIER_LAND_MORALE",
        NavalMoraleModifier => "MODIFIER_NAVAL_MORALE",
        NavalForcelimitModifier => "MODIFIER_NAVAL_FORCELIMIT_MODIFIER",
        NavalForcelimitFlat => "MODIFIER_NAVAL_FORCELIMIT",
        GlobalTradePower => "MODIFIER_GLOBAL_TRADE_POWER",
        TradeSteering => "MODIFIER_TRADE_STEERING",
        CaravanPower => "CARAVAN_POWER",
        ProvinceTradePowerValue => "MODIFIER_PROVINCE_TRADE_POWER_VALUE",
        ProvinceTradePowerModifier => "MODIFIER_PROVINCE_TRADE_POWER_MODIFIER",
        TechnologyCost => "MODIFIER_TECHNOLOGY_COST",
        IdeaCost => "MODIFIER_IDEA_COST",
        Colonists => "MODIFIER_COLONISTS",
        MayExplore => "MODIFIER_MAY_EXPLORE",
        HasMarines => "MODIFIER_HAS_MARINES",
        GlobalColonialGrowth => "MODIFIER_GLOBAL_COLONIAL_GROWTH",
        ColonyCostModifier => "MODIFIER_COLONY_COST_MODIFIER",
        ColonialSubjectTypeUpgradeCostModifier => {
            "MODIFIER_COLONIAL_SUBJECT_TYPE_UPGRADE_COST_MODIFIER"
        }
        ColonialRange => "MODIFIER_COLONIAL_RANGE",
        ColonistPlacementChance => "MODIFIER_COLONIST_PLACEMENT_CHANCE",
        NativeUprisingChance => "MODIFIER_NATIVE_UPRISING_CHANCE",
        YearsOfNationalism => "MODIFIER_YEARS_OF_NATIONALISM",
        HarshTreatmentCost => "MODIFIER_HARSH_TREATMENT_COST",
        StabilityCostModifier => "MODIFIER_STABILITY_COST_MODIFIER",
        WarExhaustion => "MODIFIER_WAR_EXHAUSTION",
        YearlyPrestige => "AUG_YEARLY_PRESTIGE",
        YearlyCorruption => "MODIFIER_YEARLY_CORRUPTION",
        PrestigeDecay => "AUG_PRESTIGE_DECAY",
        YearlyLegitimacy => "AUG_YEARLY_LEGITIMACY",
        DiplomaticReputation => "MODIFIER_DIPLOMATIC_REPUTATION",
        DiplomaticUpkeep => "MODIFIER_DIPLOMATIC_UPKEEP",
        AeImpact => "MODIFIER_AE_IMPACT",
        GlobalMissionaryStrength => "MODIFIER_GLOBAL_MISSIONARY_STRENGTH",
        LocalReligiousUnityContribution => "MODIFIER_LOCAL_RELIGIOUS_UNITY_CONTRIBUTION",
        ToleranceOwn => "MODIFIER_TOLERANCE_OWN",
        ToleranceHeretic => "MODIFIER_TOLERANCE_HERETIC",
        ToleranceHeathen => "MODIFIER_TOLERANCE_HEATHEN",
        ToleranceOfHeathensCapacity => "MODIFIER_TOLERANCE_OF_HEATHENS_CAPACITY",
        GoverningCapacity => "MODIFIER_GOVERNING_CAPACITY",
        GlobalRebelSuppressionEfficiency => "MODIFIER_GLOBAL_REBEL_SUPPRESSION",
        AdmTechCostModifier => "adm_tech_cost_modifier",
        DipTechCostModifier => "dip_tech_cost_modifier",
        MilTechCostModifier => "mil_tech_cost_modifier",
        GlobalInstitutionSpread => "MODIFIER_GLOBAL_INSTITUTION_SPREAD",
        LocalInstitutionSpread => "MODIFIER_LOCAL_INSTITUTION_SPREAD",
        EmbracementCost => "MODIFIER_EMBRACEMENT_COST",
        FreeLeaderPool => "MODIFIER_FREE_LEADER_POOL",
        Merchants => "YEARLY_MERCHANTS",
        CultureConversionCost => "MODIFIER_CULTURE_CONVERSION_COST",
        DevelopmentCost => "DEVELOPMENT_COST",
        GlobalTaxModifier => "MODIFIER_GLOBAL_TAX_MODIFIER",
        GlobalManpowerModifier => "MODIFIER_GLOBAL_MANPOWER_MODIFIER",
        AdministrativeEfficiency => "MODIFIER_ADMINISTRATIVE_EFFICIENCY",
        AllPowerCost => "MODIFIER_ALL_POWER_COST",
        MaxAbsolutism => "MODIFIER_MAX_ABSOLUTISM",
        YearlyAbsolutism => "MODIFIER_YEARLY_ABSOLUTISM",
        MonthlySplendor => "MODIFIER_MONTHLY_SPLENDOR",
        ReducedLibertyDesire => "MODIFIER_REDUCED_LIBERTY_DESIRE",
        NumAcceptedCultures => "MODIFIER_ACCEPTED_CULTURES",
        GlobalShipTradePower => "MODIFIER_GLOBAL_SHIP_TRADE_POWER",
        CountryAdminPower => "MODIFIER_COUNTRY_ADMIN_POWER",
        CountryDiplomaticPower => "MODIFIER_COUNTRY_DIPLOMATIC_POWER",
        CountryMilitaryPower => "MODIFIER_COUNTRY_MILITARY_POWER",
        AllEstateLoyaltyEquilibrium => "MODIFIER_ALL_ESTATE_LOYALTY_EQUILIBRIUM",
        AllEstateInfluenceModifier => "MODIFIER_ALL_ESTATE_INFLUENCE_MODIFIER",
        LibertyDesireFromSubjectDevelopment => "MODIFIER_LIBERTY_DESIRE_FROM_SUBJECT_DEVELOPMENT",
        ImperialAuthority => "MODIFIER_IMPERIAL_AUTHORITY",
        ImperialAuthorityValue => "MODIFIER_IMPERIAL_AUTHORITY_VALUE",
        PapalInfluence => "MODIFIER_PAPAL_INFLUENCE",
        CuriaPowersCost => "MODIFIER_CURIA_POWERS_COST",
        CuriaTreasuryContribution => "MODIFIER_CURIA_TREASURY_CONTRIBUTION",
        GlobalHereticMissionaryStrength => "MODIFIER_GLOBAL_HERETIC_MISSIONARY_STRENGTH",
        ImproveRelationModifier => "MODIFIER_IMPROVE_RELATION_MODIFIER",
        GlobalTaxIncome => "MODIFIER_GLOBAL_TAX_INCOME",
        GlobalManpower => "MODIFIER_GLOBAL_MANPOWER",
        Diplomats => "YEARLY_DIPLOMATS",
        TradeEfficiency => "TRADE_EFFICIENCY",
        InflationReduction => "MODIFIER_INFLATION_REDUCTION",
        LocalDevelopmentCost => "MODIFIER_LOCAL_DEVELOPMENT_COST",
        LocalBuildCost => "MODIFIER_LOCAL_BUILD_COST",
        ReformProgressGrowth => "MODIFIER_REFORM_PROGRESS_GROWTH",
        MonthlyReformProgressModifier => "MODIFIER_MONTHLY_REFORM_PROGRESS_MODIFIER",
        MonthlyReformProgress => "MODIFIER_MONTHLY_REFORM_PROGRESS",
        MonthlyReformProgressBuilding => "MODIFIER_MONTHLY_REFORM_PROGRESS_BUILDING",
        _ => return None,
    })
}

fn modifier_value(amount: ModifierValue, lower_is_better: bool) -> String {
    let (value, formatted) = match amount {
        ModifierValue::Flat(value) => (value, format!("{value:+.3}")),
        ModifierValue::Permille(value) => (
            Money::from(value),
            format!("{:+}%", Money::new(value, 1).normalize()),
        ),
    };
    Role::compare(value, Money::ZERO, lower_is_better, Role::Highlight).paint(formatted)
}

pub(crate) fn localised_modifier_value(
    key: Option<ModifierKey>,
    amount: ModifierValue,
    loc: Localise<'_>,
) -> String {
    if key.is_some_and(ModifierKey::is_boolean)
        && let ModifierValue::Flat(value) = amount
    {
        let enabled = value > Money::ZERO;
        let (label, fallback) = if enabled {
            ("LEDGER_YES", "YES")
        } else {
            ("LEDGER_NO", "NO")
        };
        let text = loc(label)
            .or_else(|| PROJECT_ENGLISH.raw(fallback))
            .unwrap_or_default();
        return Role::status(enabled).paint(text);
    }
    modifier_value(amount, key.is_some_and(ModifierKey::lower_is_better))
}

/// 修正数值的富文本（含正负色码），供界面紧凑数值槽与提示复用。
pub(crate) fn modifier_value_text(key: ModifierKey, amount: ModifierValue) -> String {
    localised_modifier_value(Some(key), amount, &|_| None)
}

pub(crate) fn label<'a>(opening: &'a OpeningWorld, key: &'a str) -> &'a str {
    english(opening, key).unwrap_or(key)
}

/// 把千分点数值格式化为玩家可见的点数；去掉多余的尾随零，不改动真实精度。
pub(crate) fn points_milli(milli: i64) -> String {
    let sign = if milli < 0 { "-" } else { "" };
    let abs = milli.unsigned_abs();
    let whole = abs / 1000;
    let fraction = abs % 1000;
    if fraction == 0 {
        return format!("{sign}{whole}");
    }
    let mut digits = format!("{fraction:03}");
    while digits.ends_with('0') {
        digits.pop();
    }
    format!("{sign}{whole}.{digits}")
}

/// 按词条的格式码替换变量；颜色留给富文本编译器统一渲染。
pub(crate) fn fill_eu4(template: &str, fields: &[(&str, &str)]) -> String {
    LocalisationCatalog::substitute(template, fields)
}

/// 取原版（或项目英文回退）词条并填变量；缺键返回 `None`，由调用方选择项目回退。
pub(crate) fn eu4_text(
    opening: &OpeningWorld,
    key: &str,
    fields: &[(&str, &str)],
) -> Option<String> {
    english(opening, key).map(|template| fill_eu4(template, fields))
}

/// 改革进度条文本：真实余额与下一目标费用（千分点口径），不把上限硬当 100。
pub(crate) fn government_progress_label(
    balance_milli: i64,
    next_cost_milli: Option<i64>,
) -> String {
    match next_cost_milli {
        Some(cost) => format!(
            "{}/{}",
            points_milli(balance_milli.max(0)),
            points_milli(cost.max(0))
        ),
        None => points_milli(balance_milli.max(0)),
    }
}

/// 改革进度提示：余额/需求与预计日期；无下一层时给出末层说明。
pub(crate) fn government_progress_tooltip(
    opening: &OpeningWorld,
    balance_milli: i64,
    next_cost_milli: Option<i64>,
    expected_date: Option<&str>,
    has_next_tier: bool,
) -> String {
    let balance = points_milli(balance_milli.max(0));
    let required = points_milli(next_cost_milli.unwrap_or(0).max(0));
    let mut lines = Vec::new();
    if let Some(text) = eu4_text(
        opening,
        "CURRENT_REFORM_PROGRESS",
        &[("POINTS", &balance), ("REQPOINTS", &required)],
    ) {
        lines.push(text.trim_end().to_owned());
    } else if let Some(text) = english(opening, "AUG_GOV_PROGRESS_FREE") {
        lines.push(text.to_owned());
    }
    if let Some(date) = expected_date
        && let Some(text) = eu4_text(opening, "NEXT_REFORM_EXPECTED", &[("WHEN", date)])
    {
        lines.push(text.trim_end().to_owned());
    }
    if !has_next_tier && let Some(text) = english(opening, "NO_MORE_UPGRADES") {
        lines.push(text.trim_end().to_owned());
    }
    lines.join("\n")
}

pub(crate) fn modifier_line(
    opening: &OpeningWorld,
    key: ModifierKey,
    amount: ModifierValue,
) -> String {
    let name = label(opening, modifier_key(key).unwrap_or_default());
    // 声明给的是减少量，词条表示属国独立倾向本身。
    let value = match (key, amount) {
        (ModifierKey::ReducedLibertyDesire, ModifierValue::Flat(n)) => {
            modifier_value(ModifierValue::Flat(-n), true)
        }
        _ => localised_modifier_value(Some(key), amount, &|key| english(opening, key)),
    };
    format!("{name}: {value}")
}

pub(crate) fn details(opening: &OpeningWorld, data: ModifierBreakdown, heading: &str) -> String {
    let loc = |key: &str| english(opening, key);
    let mut text = Text::new(&loc);
    text.breakdown(heading, data);
    text.lines.join("\n")
}

fn capacity_amount(value: Money) -> String {
    Role::compare(value, Money::ZERO, false, Role::Highlight)
        .paint(format_args!("{:+}", value.normalize()))
}

pub(crate) fn capacity_tooltip(
    view: &augustus_core::query::AdministrationView,
    loc: Localise<'_>,
) -> Option<String> {
    let mut flat = Text::new(loc);
    let mut rate = Text::new(loc);
    let mut sources: Vec<_> = view.capacity_sources.iter().collect();
    sources.sort_by_key(|(source, _)| match source {
        ModifierSource::BaseRule => 0,
        ModifierSource::GovernmentRank { .. } => 1,
        ModifierSource::GovernmentReform { .. } => 2,
        _ => 3,
    });
    for (source, value) in sources {
        let lines = match value {
            ModifierValue::Flat(_) => &mut flat,
            ModifierValue::Permille(_) => &mut rate,
        };
        lines.source_lines(std::iter::once((source.clone(), *value)), None, true);
    }
    if !view.expansion_capacity.is_zero() {
        flat.value(
            "EXPAND_ADMINISTRATION",
            &capacity_amount(view.expansion_capacity),
        );
    }
    let mut text = flat.raw(
        "GOVERNING_CAPACITY_TOOLTIP",
        &[
            ("USED", &view.used.to_string()),
            ("CAPACITY", &view.limit.to_string()),
            ("MOD", &flat.lines.join("\n")),
        ],
    )?;
    if !rate.lines.is_empty()
        && let Some(multiplier) = rate.raw(
            "GOVERNING_CAPACITY_MODIFIER",
            &[("MODIFIER", &rate.lines.join("\n"))],
        )
    {
        text.push_str(&multiplier);
    }
    Some(text)
}

fn cash(value: Money) -> String {
    let amount = Role::compare(value, Money::ZERO, false, Role::Highlight)
        .paint(format_args!("{value:+.2}"));
    format!("{amount}¤")
}

fn signed_score(value: Money) -> String {
    Role::compare(value, Money::ZERO, false, Role::Highlight).paint(format_args!("{value:+.3}"))
}

pub(crate) fn country_modifiers(opening: &OpeningWorld, tag: &str, keys: &[ModifierKey]) -> String {
    let loc = |key: &str| opening.loaded_text(key);
    let mut text = Text::new(&loc);
    text.modifiers(keys, |key| {
        opening.state().country_modifier_breakdown(tag, key)
    });
    text.lines.join(
        "
",
    )
}
#[allow(clippy::too_many_arguments)]
pub(crate) fn get_tooltip(
    id: &str,
    opening: &OpeningWorld,
    country: Option<&str>,
    province: Option<u32>,
    observer: Option<&str>,
    date: GameDate,
    budget: Option<&MonthlyBudget>,
    monthly_power: impl FnOnce(&str) -> Option<[i64; 3]>,
    acceptance: Option<augustus_core::DiplomaticQuote<String>>,
) -> Option<Tooltip> {
    let loc = |key: &str| opening.loaded_text(key);
    let text = Text::new(&loc);
    let world = opening.state();
    if id == "trade.merchants" {
        merchant_tooltip(opening, country?)
    } else if id.starts_with("finance.") {
        finance_tooltip(text, id, world, country?, date, budget)
    } else if id.starts_with("diplomacy.") {
        diplomacy_tooltip(
            opening,
            id,
            country?,
            observer.or(country)?,
            date,
            acceptance,
        )
    } else if id.starts_with("country.") {
        country_tooltip(text, id, world, country?, monthly_power)
    } else if id.starts_with("province.") {
        province_tooltip(text, id, opening, province?, date)
    } else {
        None
    }
}

pub(crate) fn spy_title(mission: SpyMission) -> &'static str {
    match mission {
        SpyMission::BuildSpyNetwork => "BUILDSPYNETWORKTITLE",
        SpyMission::Counterespionage => "COUNTERESPIONAGETITLE",
    }
}

/// 返回商人的目的地、定位省份、行程提示和状态键。返程指向本国首都，无定位省份时返回零。
pub(crate) fn merchant_journey(
    opening: &OpeningWorld,
    capital: Option<u32>,
    journey: &MerchantJourney,
) -> (String, u32, String, &'static str) {
    let loc = |key: &str| english(opening, key);
    let mut text = Text::new(&loc);
    let (from, destination, province, status) = match &journey.route {
        MerchantRoute::Posting { from, node, .. } => (
            from.as_deref(),
            opening.display_name(node),
            opening.state().trade_graph().location(node),
            "ENVOY_TRAVELING",
        ),
        MerchantRoute::Returning { from } => (
            Some(from.as_str()),
            capital
                .map(|id| opening.province_name(id))
                .unwrap_or_default(),
            capital,
            "RETURNING",
        ),
    };
    let route = match from {
        Some(node) => format!("{} → {destination}", opening.display_name(node)),
        None => destination.clone(),
    };
    text.value(status, &route);
    let date = diplomatic_date(&text, journey.travel.completes_on);
    text.add("MERCHANT_ARRIVE", &[("$DATE$", &date)]);
    (
        destination,
        province.unwrap_or_default(),
        text.lines.join("\n"),
        status,
    )
}

fn merchant_tooltip(opening: &OpeningWorld, tag: &str) -> Option<Tooltip> {
    let country = opening.state().country(tag)?;
    let total = opening.state().merchant_capacity(tag)?;
    let free = total.saturating_sub(country.busy_merchants());
    let loc = |key: &str| english(opening, key);
    let mut text = Text::new(&loc);
    text.add(
        "MERCHANT_IRO",
        &[
            ("$CURRENT$", &free.to_string()),
            ("$TOTAL$", &total.to_string()),
        ],
    );
    for (node, order) in &country.merchants {
        let name = opening.display_name(node);
        match order {
            MerchantAssignment::Collect => text.value("TRADE_MISSION_OFFICE", &name),
            MerchantAssignment::Steer { target } => text.value(
                "TRADE_MISSION_TRANSIT",
                &format!("{name} → {}", opening.display_name(target)),
            ),
        }
    }
    for journey in &country.merchant_journeys {
        text.lines
            .push(merchant_journey(opening, country.capital, journey).2);
    }
    Some(text.done(Some(format!("country:{tag}"))))
}

fn diplomacy_tooltip(
    opening: &OpeningWorld,
    id: &str,
    target: &str,
    observer: &str,
    date: GameDate,
    acceptance: Option<augustus_core::DiplomaticQuote<String>>,
) -> Option<Tooltip> {
    let loc = |key: &str| english(opening, key);
    let mut text = Text::new(&loc);
    let world = opening.state();
    let target_country = world.country(target)?;
    let diplomacy = world.diplomacy();
    let name = |tag: &str| opening.display_name(tag);
    match id {
        "diplomacy.opinion" => {
            let observer_country = world.country(observer)?;
            let score = Money::new(i64::from(world.opinion_milli(observer, target)?), 3);
            text.add(
                "OPINIONOF_IS",
                &[
                    ("$WHO_ADJ$", diplomatic_adjective(opening, observer)),
                    ("$NAME$", &name(target)),
                    ("$VAL|+$", &signed_score(score)),
                ],
            );
            if observer_country.religion.is_some() && target_country.religion.is_some() {
                if observer_country.religion == target_country.religion {
                    text.score("same_religion", Money::new(25, 0));
                } else {
                    text.score("different_religion", Money::new(-10, 0));
                }
            }
            if diplomacy.allied(observer, target) {
                text.score("alliance", Money::new(50, 0));
            }
            if let Some(subject) = diplomacy
                .subject(observer)
                .filter(|tie| tie.overlord == target)
                .or_else(|| {
                    diplomacy
                        .subject(target)
                        .filter(|tie| tie.overlord == observer)
                })
            {
                let key = match subject.kind {
                    SubjectKind::Colony => "colony_title",
                    SubjectKind::Vassal => "is_vassal",
                    SubjectKind::March => "march_title",
                    SubjectKind::PersonalUnion => "in_union",
                };
                text.score(key, Money::new(50, 0));
            }
            if world.at_war(observer, target) {
                text.score("at_war", Money::new(-200, 0));
            }
            for modifier in diplomacy.opinion_modifiers(observer, target) {
                let key = match &modifier.kind {
                    OpinionModifierKind::ImprovedRelations => "improved_relation",
                    OpinionModifierKind::DishonoredCall => "dishonoured_alliance",
                    OpinionModifierKind::Insulted => "insulted",
                    OpinionModifierKind::ScornfullyInsulted => "scornfully_insulted",
                    OpinionModifierKind::TributaryBrokeFree => "tributary_state_broke_free",
                    OpinionModifierKind::TributaryAbandoned => "tributary_state_abandoned",
                    OpinionModifierKind::GreatPower => "great_power",
                    OpinionModifierKind::AggressiveExpansion => "aggressive_expansion",
                    OpinionModifierKind::Named { id, .. } => id.as_str(),
                };
                text.score(key, Money::new(i64::from(modifier.value_milli), 3));
            }
        }
        "diplomacy.acceptance" => {
            world.country(observer)?;
            let quote = acceptance?;
            text.add("ALLIANCETITLE", &[]);
            if quote.allowed {
                text.add(
                    if quote.accepted {
                        "DIPLOMACYACTION_ACCEPT"
                    } else {
                        "DIPLOMACYACTION_NOACCEPT"
                    },
                    &[],
                );
            } else {
                text.add("AUGUSTUS_DIPLOMACY_ALLIANCE_UNAVAILABLE", &[]);
            }
            text.add(
                "AUGUSTUS_DIPLOMACY_ACCEPTANCE_SCORE",
                &[("$SCORE$", &signed_score(Money::from(quote.score)))],
            );
            for reason in quote.reasons {
                if let Some(label) = diplomatic_reason_label(opening, observer, target, &reason) {
                    text.lines.push(format!(
                        "{label} {}",
                        signed_score(Money::from(reason.score))
                    ));
                }
            }
        }
        "diplomacy.ae" => {
            world.country(observer)?;
            let ae = diplomacy.aggressive_expansion_milli(observer, target);
            text.add(
                "AGGRESSIVE_EXPANSION_OPINION",
                &[
                    ("$FROM$", diplomatic_adjective(opening, observer)),
                    ("$TO$", diplomatic_adjective(opening, target)),
                    ("$VAL|+$", &signed_score(Money::new(-i64::from(ae), 3))),
                ],
            );
            text.add(
                if ae >= 50_000 {
                    "AUGUSTUS_DIPLOMACY_COALITION_THRESHOLD_REACHED"
                } else {
                    "AUGUSTUS_DIPLOMACY_COALITION_THRESHOLD_NOT_REACHED"
                },
                &[],
            );
            if let Some(members) = diplomacy.coalition_members(target) {
                text.value("LEDGER_COALITION_MEMBERS", &members.len().to_string());
            }
        }
        "diplomacy.diplomats" => {
            let pool = diplomacy.diplomat_pool(target);
            let total = world.diplomat_capacity(target);
            let available = crate::session::diplomat_availability(&pool, total, date);
            text.add(
                "DIPLOMAT_IRO",
                &[
                    ("$CURRENT$", &available.to_string()),
                    ("$TOTAL$", &total.to_string()),
                ],
            );
            for (index, task) in pool.tasks().iter().enumerate() {
                if let Some(spy) = pool.spy_tasks().get(&index) {
                    text.value(spy_title(spy.mission), &name(&spy.target));
                    continue;
                }
                match task {
                    DiplomatTask::Idle => continue,
                    DiplomatTask::Returning { arrives_on } if *arrives_on <= date => continue,
                    DiplomatTask::Returning { arrives_on } => {
                        let date = diplomatic_date(&text, *arrives_on);
                        text.add("AUGUSTUS_DIPLOMAT_RETURNING", &[("$DATE$", &date)]);
                    }
                    DiplomatTask::AnnexingSubject { subject } => {
                        text.add("OUT_IS_ANNEXING", &[("$COUNTRY$", &name(subject))])
                    }
                    DiplomatTask::ImprovingRelations { target } => {
                        text.add("IMPROVING_RELATIONS_WE", &[("$LIST$", &name(target))]);
                    }
                    DiplomatTask::FabricatingClaim {
                        target_country,
                        completes_on,
                        ..
                    } => {
                        let date = diplomatic_date(&text, *completes_on);
                        text.add(
                            "FABRICATECLAIMS_TARGET",
                            &[("$TARGET$", &name(target_country))],
                        );
                        text.add("DIP_FABRICATE_COMPLETION_DATE", &[("$DATE$", &date)]);
                    }
                }
            }
            for _ in 0..available {
                text.add("ENVOY_FREE", &[]);
            }
        }
        _ => return None,
    }
    Some(text.done(Some(format!("country:{target}"))))
}

/// 用行动发起方、接收方和评分项渲染外交理由标签；缺少声明时返回 `None`。
pub(crate) fn diplomatic_reason_label(
    opening: &OpeningWorld,
    actor: &str,
    target: &str,
    reason: &AcceptanceReason,
) -> Option<String> {
    let loc = |key: &str| english(opening, key);
    let text = Text::new(&loc);
    let actor_name = opening.display_name(actor);
    let target_name = opening.display_name(target);
    let label = match reason.factor {
        AcceptanceFactor::DiplomaticReputation => text.raw("MODIFIER_DIPLOMATIC_REPUTATION", &[]),
        AcceptanceFactor::Base => text.raw("DIPLO_BASE", &[]),
        AcceptanceFactor::Opinion => text.raw(
            "DIPLO_OPINION",
            &[
                ("$COUNTRY01$", diplomatic_adjective(opening, target)),
                ("$COUNTRY02$", &actor_name),
            ],
        ),
        AcceptanceFactor::SameReligion if reason.score != 0 => {
            let religion = opening.state().country(target)?.religion.as_deref()?;
            text.raw("DIPLO_SAME_RELIGION", &[("$NAME$", loc(religion)?)])
        }
        AcceptanceFactor::SameReligion => text.raw("RELIGION", &[]),
        AcceptanceFactor::ExistingAlliances => {
            text.raw("DIPLO_NUMBER_OF_ALLIES", &[("$WHO$", &target_name)])
        }
        AcceptanceFactor::TargetAtWar if reason.score != 0 => {
            text.raw("DIPLO_AT_WAR", &[("$WHO$", &target_name)])
        }
        AcceptanceFactor::TargetAtWar => text.raw("DIPLO_NOT_AT_WAR", &[]),
        AcceptanceFactor::AtWar if reason.score != 0 => text.raw(
            "DIPLO_AT_WAR_AGAINST",
            &[("$WHO$", &actor_name), ("$AGAINST$", &target_name)],
        ),
        AcceptanceFactor::AtWar => text.raw(
            "AUGUSTUS_DIPLOMACY_NOT_AT_WAR_WITH",
            &[("$COUNTRY$", &target_name)],
        ),
        AcceptanceFactor::RelativeArmyStrength => text.raw(
            "DIPLO_ARMY_SIZE",
            &[("$WHO$", diplomatic_adjective(opening, actor))],
        ),
        AcceptanceFactor::AlliedOrSubject => text.raw("AUGUSTUS_DIPLOMACY_ALLIED_OR_SUBJECT", &[]),
    }?;
    Some(format!("{}:", label.trim().trim_end_matches(':')))
}

pub(crate) fn truce_tip(opening: &OpeningWorld, other: &str, until: GameDate) -> Option<String> {
    let loc = |key: &str| english(opening, key);
    let text = Text::new(&loc);
    text.raw(
        "TRUCE_DIPVIEW_IRO",
        &[
            ("$WHO$", &opening.display_name(other)),
            ("$DATE$", &diplomatic_date(&text, until)),
        ],
    )
}

fn diplomatic_date(text: &Text<'_>, date: GameDate) -> String {
    let months = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    (text.loc)(months[usize::from(date.month() - 1)])
        .and_then(|month| {
            text.raw(
                "LONG_EU3_DATE_STRING",
                &[
                    ("$DD$", &date.day().to_string()),
                    ("$MM$", &date.month().to_string()),
                    ("$MONTH$", month),
                    ("$YYYY$", &date.year().to_string()),
                ],
            )
        })
        .unwrap_or_else(|| date.to_string())
}

fn finance_tooltip(
    mut text: Text,
    id: &str,
    world: &World,
    tag: &str,
    date: GameDate,
    budget: Option<&MonthlyBudget>,
) -> Option<Tooltip> {
    let finances = &world.country(tag)?.finances;
    let scope = Some(format!("country:{tag}"));
    if id == "finance.treasury" {
        let amount = format!("{:.2}", finances.treasury());
        let have = text
            .raw("YOU_HAVE_CASH", &[("$CURRENT$", &amount)])
            .unwrap_or_default();
        let mut details = Text::new(text.loc);
        if let Some(last) = finances.last_settlement() {
            text.add(
                "CASH_IRO",
                &[
                    ("$YOU_HAVE$", &have),
                    ("$MONTHLY$", &format!("{:+.2}", last.balance())),
                ],
            );
            details.add("CASH_DRO", &[]);
            for (key, value) in [
                ("INCOMETAX", last.tax),
                ("INCOMEPROD", last.production),
                ("INCOMETRADE", last.trade),
                ("INCOMEVASSAL", last.vassal_income),
                ("COLONIESMAINTENANCE", -last.colony_maintenance),
                ("MISSIONARIESMAINTENANCE", -last.missionary_maintenance),
                ("EXPENSECOURT", -last.advisor_salaries),
                ("EXPENSE_STATE_MAINTENANCE", -last.state_maintenance),
                ("EXPENSEAM", -last.army_maintenance),
                ("MODIFIER_REINFORCE_COST", -last.army_reinforcement),
                ("EXPENSEFM", -last.naval_maintenance),
                ("EXPENSEFORTM", -last.fort_maintenance),
                ("EXPENSEINTEREST", -last.loan_interest),
                ("EXPENSEDIPLOMATIC", -last.vassal_fee),
            ] {
                if !value.is_zero() {
                    details.value(key, &cash(value));
                }
            }
        } else {
            if let Some(heading) = (text.loc)("CASH_IRO").and_then(|source| source.lines().next()) {
                text.lines.push(heading.to_owned());
            }
            text.lines.push(have);
            if let Some(description) = details.raw("CASH_DRO", &[]) {
                details.lines.push(
                    description
                        .split("\n\n")
                        .next()
                        .unwrap_or_default()
                        .trim()
                        .into(),
                );
            }
        }
        let mut tooltip = text.done(scope);
        tooltip.delayed_text = details.lines.join("\n");
        return Some(tooltip);
    }
    let bankrupt_until = finances.bankrupt_until().filter(|&until| date < until);
    match id {
        "finance.balance" => {
            let budget = budget?;
            text.add("CV_BALANCE", &[("$VAL$", &cash(budget.balance()))]);
            for (key, value) in [
                ("INCOMETAX", budget.tax),
                ("INCOMEPROD", budget.production),
                ("INCOMETRADE", budget.trade),
                ("INCOMEVASSAL", budget.vassal_income),
                ("COLONIESMAINTENANCE", -budget.colony_maintenance),
                ("MISSIONARIESMAINTENANCE", -budget.missionary_maintenance),
                ("EXPENSECOURT", -budget.advisor_salaries),
                ("EXPENSE_STATE_MAINTENANCE", -budget.state_maintenance),
                ("EXPENSEAM", -budget.army_maintenance),
                ("MODIFIER_REINFORCE_COST", -budget.army_reinforcement),
                ("EXPENSEFM", -budget.naval_maintenance),
                ("EXPENSEFORTM", -budget.fort_maintenance),
                ("EXPENSEINTEREST", -budget.loan_interest),
                ("EXPENSEDIPLOMATIC", -budget.vassal_fee),
            ] {
                text.value(key, &cash(value));
            }
            text.breakdown(
                "GLOBAL_TAX_MODIFIER",
                world.country_modifier_breakdown(tag, ModifierKey::GlobalTaxModifier)?,
            );
            text.breakdown(
                "PRODUCTION_EFFICIENCY",
                world.country_modifier_breakdown(tag, ModifierKey::ProductionEfficiency)?,
            );
        }
        "finance.income" | "finance.expenses" => {
            let budget = budget?;
            let (key, value) = if id == "finance.income" {
                ("CV_INCOMES_TOTAL_DESC", budget.total_income())
            } else {
                ("CV_EXPENSES_TOTAL_DESC", budget.total_expense())
            };
            text.add(key, &[("$VAL$", &format!("{value:.2}¤"))]);
        }
        "finance.loan" => {
            text.add(
                "CV_TAKE_LOAN",
                &[("$AMOUNT$", &format!("{:.2}", world.country_loan_size(tag)?))],
            );
            text.value(
                "INCOMELOAN",
                &format!(
                    "{} / {}",
                    finances.loans().len(),
                    world.country_loan_limit(tag)?
                ),
            );
            text.add(
                "TIME_MONTHS",
                &[("MONTHS", &world.economy_rules().loan_months.to_string())],
            );
            text.breakdown(
                "LOAN_INTEREST_DESCRIPTION",
                world.country_modifier_breakdown(tag, ModifierKey::InterestRate)?,
            );
        }
        "finance.repay_loan" => {
            text.add(
                "CV_REPAY_LOAN_TITLE",
                &[("$VAL$", &finances.loans().len().to_string())],
            );
            text.add(
                if finances.loans().is_empty() {
                    "CV_ECONOMY_LOAN_NOREPAY_BUTTON_DESC"
                } else {
                    "CV_ECONOMY_LOAN_REPAY_BUTTON_DESC"
                },
                &[],
            );
        }
        "finance.bankruptcy" => {
            text.add("DOMESTIC_GO_BANKRUPT", &[]);
            if let Some(until) = bankrupt_until {
                text.add("BANKRUPT_UNTIL", &[("$DATE$", &until.to_string())]);
                text.breakdown(
                    "LAND_MORALE",
                    world.country_modifier_breakdown(tag, ModifierKey::LandMoraleModifier)?,
                );
            } else {
                text.add(
                    if finances.loans().is_empty() {
                        "VOLUNTEER_BANKRUPT_NO_LOANS"
                    } else {
                        "VOLUNTEER_BANKRUPT"
                    },
                    &[],
                );
            }
        }
        _ => return None,
    }
    use ModifierKey::*;
    let keys: &[_] = match id {
        "finance.income" => &[
            GlobalTradePower,
            TradeSteering,
            GoodsProducedModifier,
            GoodsProducedFlat,
        ],
        "finance.expenses" => &[
            LandMaintenanceModifier,
            LandForcelimitModifier,
            NavalForcelimitModifier,
            NavalForcelimitFlat,
        ],
        "finance.balance" => &[
            BuildCost,
            BuildTime,
            LandMaintenanceModifier,
            GlobalTradePower,
            TradeSteering,
        ],
        _ => &[],
    };
    text.modifiers(keys, |k| world.country_modifier_breakdown(tag, k));
    Some(text.done(scope))
}

fn country_tooltip(
    mut text: Text,
    id: &str,
    world: &World,
    tag: &str,
    monthly_power: impl FnOnce(&str) -> Option<[i64; 3]>,
) -> Option<Tooltip> {
    let country = world.country(tag)?;
    match id {
        "country.manpower" => {
            let summary = world.country_manpower(tag)?;
            if let Some(body) = text.raw(
                "MANPOWER_IRO",
                &[
                    ("$MAX$", &summary.capacity.to_string()),
                    ("$YEARLY$", &summary.monthly_recovery.to_string()),
                ],
            ) {
                text.lines.push(
                    body.lines()
                        .take_while(|line| !line.contains("$NEED$") && !line.contains("$USED$"))
                        .collect::<Vec<_>>()
                        .join("\n"),
                );
            }
            text.breakdown(
                "MANPOWER_SPEED_TT",
                world.country_modifier_breakdown(tag, ModifierKey::GlobalManpowerModifier)?,
            );
        }
        "country.prestige" | "country.legitimacy" => {
            let (decay, prestige, legitimacy) = world.political_changes(tag)?;
            let monthly = if id == "country.prestige" {
                text.value(
                    "prestige",
                    &format!("{:.3}", Money::new(country.prestige_milli.into(), 3)),
                );
                text.score("AUG_ANNUAL_DECAY", Money::new(decay.into(), 3));
                text.score(
                    "AUG_MONTHLY_DECAY",
                    Money::new(decay.into(), 3) / Money::from(12),
                );
                prestige
            } else {
                text.value(
                    "legitimacy",
                    &format!("{:.3}", Money::new(country.legitimacy_milli.into(), 3)),
                );
                legitimacy
            };
            text.score("AUG_MONTHLY_CHANGE", Money::new(monthly.into(), 3));
        }
        "country.stability" | "country.boost_stability" => {
            let power = &country.monarch_power;
            text.add("STABILITY_VAL", &[("VAL", &country.stability.to_string())]);
            if id == "country.boost_stability" {
                if let Ok(cost) = world.quote_stability(tag) {
                    text.add(
                        if power.adm < cost {
                            "STABILITY_BOOST_NOPOWER"
                        } else {
                            "STABILITY_BOOST_SPEND"
                        },
                        &[
                            ("$POWER_COST$", &cost.to_string()),
                            ("$POWER_AVAILABLE$", &power.adm.to_string()),
                        ],
                    );
                } else {
                    text.add("STABILITY_BOOST_MAXED", &[]);
                }
            } else {
                text.add("STAB_DRO", &[]);
            }
            text.add("STAB_CURRENT_EFFECTS", &[]);
            text.breakdown(
                "GLOBAL_TAX_MODIFIER",
                world.country_modifier_breakdown(tag, ModifierKey::GlobalTaxModifier)?,
            );
            text.breakdown(
                "BASE_UNREST",
                world.country_modifier_breakdown(tag, ModifierKey::GlobalUnrest)?,
            );
        }
        "country.power.adm" | "country.power.dip" | "country.power.mil" => {
            let power = &country.monarch_power;
            let (name, points, index, icon) = match id {
                "country.power.adm" => ("ADM_POWER", power.adm, 0, "£adm£"),
                "country.power.dip" => ("DIP_POWER", power.dip, 1, "£dip£"),
                _ => ("MIL_POWER", power.mil, 2, "£mil£"),
            };
            text.value(
                name,
                &format!("{} / {} {icon}", Role::Highlight.paint(points), power.cap),
            );
            if let Some(monthly) = monthly_power(tag) {
                let delta = monthly[index];
                if let Some(line) = text.raw("MONTHLY_CHANGE", &[("VAL", &delta.to_string())]) {
                    text.lines.push(line);
                } else {
                    text.value("AUG_MONTHLY_CHANGE", &format!("{delta:+}"));
                }
            }
            let rules = world.politics_rules();
            text.value("base_values", &format!("+{}", rules.base_monthly_power));
            if let Some(ruler) = &country.monarch {
                let skill = [ruler.adm, ruler.dip, ruler.mil][index];
                text.lines.push(format!("{}: +{skill} {icon}", ruler.name));
            }
        }
        _ => return None,
    }
    use ModifierKey::*;
    let keys: &[_] = match id {
        "country.manpower" => &[
            ManpowerRecoverySpeed,
            LandForcelimitModifier,
            LandMaintenanceModifier,
        ],
        "country.prestige" => &[
            YearlyPrestige,
            PrestigeDecay,
            LandMoraleModifier,
            NavalMoraleModifier,
            GlobalTradePower,
            AeImpact,
            YearlyLegitimacy,
        ],
        "country.legitimacy" => &[YearlyLegitimacy, GlobalUnrest, DiplomaticReputation],
        "country.stability" | "country.boost_stability" => &[
            StabilityCostModifier,
            WarExhaustion,
            GlobalAutonomy,
            ToleranceOwn,
            ToleranceHeretic,
            ToleranceHeathen,
        ],
        "country.power.adm" => &[
            TechnologyCost,
            AdmTechCostModifier,
            GlobalInstitutionSpread,
            EmbracementCost,
            DevelopmentCost,
            IdeaCost,
            GlobalMissionaryStrength,
            BuildCost,
            BuildTime,
        ],
        "country.power.dip" => &[
            TechnologyCost,
            DipTechCostModifier,
            CultureConversionCost,
            Merchants,
            IdeaCost,
            DiplomaticReputation,
            DiplomaticUpkeep,
            AeImpact,
            GlobalTradePower,
            TradeSteering,
            NavalMoraleModifier,
            NavalForcelimitModifier,
            NavalForcelimitFlat,
        ],
        "country.power.mil" => &[
            TechnologyCost,
            MilTechCostModifier,
            FreeLeaderPool,
            IdeaCost,
            Discipline,
            InfantryPower,
            CavalryPower,
            ArtilleryPower,
            SiegeAbility,
            Defensiveness,
        ],
        _ => &[],
    };
    text.modifiers(keys, |k| world.country_modifier_breakdown(tag, k));
    Some(text.done(Some(format!("country:{tag}"))))
}

fn province_tooltip(
    mut text: Text,
    id: &str,
    opening: &OpeningWorld,
    province_id: u32,
    date: GameDate,
) -> Option<Tooltip> {
    let world = opening.state();
    let province = world.province(province_id)?;
    if !world.is_active_land(province_id) {
        return None;
    }
    let modifier = |key| world.province_modifier_breakdown(province_id, key);
    match id {
        "province.production" => {
            let amount = world.province_monthly_production(province_id)?;
            let income = Role::Positive.paint(format_args!("{amount:.3}"));
            text.value("INCOMEPROD", &format!("{income}¤"));
            text.add(
                "PROV_PRODUCTION_DESCR",
                &[("YEARLY", &format!("{:.2}", amount * Money::from(12)))],
            );
            text.breakdown(
                "LOCAL_PRODUCTION_EFFICIENCY",
                modifier(ModifierKey::LocalProductionEfficiency)?,
            );
            text.breakdown(
                "PRODUCTION_EFFICIENCY",
                modifier(ModifierKey::ProductionEfficiency)?,
            );
            text.breakdown(
                "local_autonomy",
                modifier(ModifierKey::LocalAutonomyEffect)?,
            );
        }
        "province.unrest" => {
            let breakdown = world.province_unrest_breakdown(province_id, date)?;
            text.value("LOCAL_UNREST", &format!("{:+.2}", breakdown.flat_total));
            text.breakdown("", breakdown);
        }
        "province.autonomy" => {
            let value = world.province_effective_autonomy_milli(province_id)?;
            text.value(
                "local_autonomy",
                &Role::Highlight.paint(format_args!("{}%", Money::new(i64::from(value), 3))),
            );
            text.add("PROVINCE_LOCAL_AUTONOMY_DESC", &[]);
            text.breakdown("", modifier(ModifierKey::LocalAutonomyEffect)?);
            text.breakdown(
                "LOCAL_AUTONOMY_MOD",
                modifier(ModifierKey::MonthlyAutonomyChange)?,
            );
        }
        "province.coring" => {
            text.add("CV_BUILD_CORE", &[]);
            if let Some(project) = &province.coring {
                text.add(
                    "FINISHED_ON",
                    &[("$DATE$", &project.task.completes_on.to_string())],
                );
            }
            if let Some(project) = province.coring.clone().or_else(|| {
                world
                    .quote_coring(province.owner.as_deref()?, province_id, date)
                    .ok()
            }) {
                text.add(
                    "TOTAL_CORE_POWER_COST",
                    &[("VALUE", &project.paid_adm.to_string())],
                );
                text.breakdown("", modifier(ModifierKey::CoreCreationCost)?);
            }
        }
        _ => return None,
    }
    use ModifierKey::*;
    let keys: &[_] = match id {
        "province.production" => &[
            LocalInstitutionSpread,
            DevelopmentCost,
            GoodsProducedFlat,
            GoodsProducedModifier,
            ProvinceTradePowerValue,
            ProvinceTradePowerModifier,
            GlobalTradePower,
            BuildCost,
            BuildTime,
        ],
        "province.autonomy" => &[GlobalAutonomy, Defensiveness, NavalForcelimitFlat],
        "province.coring" => &[
            GlobalMissionaryStrength,
            ToleranceOwn,
            ToleranceHeretic,
            ToleranceHeathen,
        ],
        _ => &[],
    };
    text.modifiers(keys, modifier);
    Some(text.done(Some(format!("province:{province_id}"))))
}

pub(crate) fn debug_province_tooltip(
    opening: &OpeningWorld,
    id: u32,
    date: GameDate,
) -> Option<Tooltip> {
    let world = opening.state();
    let province = world.province(id)?;
    let loc = |key: &str| opening.loaded_text(key);
    let mut text = Text::new(&loc);
    let development = &province.development;
    let points = |value: Option<u32>| value.map_or_else(|| "—".into(), |n| n.to_string());
    text.lines.push(format!(
        "{}\nOwner: {} · Controller: {}\nDevelopment: {}/{}/{}\nFort {} · Garrison {}/{}",
        Role::Highlight.paint(format_args!(
            "#{id} {} ({:?})",
            opening.province_name(id),
            province.kind
        )),
        province.owner.as_deref().unwrap_or("—"),
        province.controller.as_deref().unwrap_or("—"),
        points(development.tax),
        points(development.production),
        points(development.manpower),
        world.province_fort_level(id),
        world.province_garrison(id).unwrap_or_default(),
        world.province_garrison_cap(id),
    ));
    if world.is_active_land(id) {
        if let Some(autonomy) = world.province_effective_autonomy_milli(id) {
            text.value(
                "local_autonomy",
                &format!("{}%", Money::new(i64::from(autonomy), 3)),
            );
        }
        if let Some(breakdown) = world.province_unrest_breakdown(id, date) {
            text.breakdown("BASE_UNREST", breakdown);
        }
        text.breakdown(
            "local_autonomy",
            world.province_modifier_breakdown(id, ModifierKey::LocalAutonomyEffect)?,
        );
    }
    Some(text.done(None))
}

pub(crate) fn document(tooltip: Option<Tooltip>) -> VarDictionary {
    let Some(tooltip) = tooltip else {
        return VarDictionary::new();
    };
    let mut document = vdict! {
        "text" => tooltip.text.as_str(),
        "read_scope" => &tooltip.scope.map_or_else(Variant::nil, |scope| GString::from(scope.as_str()).to_variant()),
    };
    if !tooltip.delayed_text.is_empty() {
        document.set("delayed_text", tooltip.delayed_text.as_str());
    }
    document
}

pub(crate) fn colonial_resource(opening: &OpeningWorld, id: u32, goods: &[(&str, f64)]) -> String {
    let mut lines = vec![
        label(opening, "unknownDESC").to_owned(),
        String::new(),
        label(opening, "TRADE_GOODS_ONMAP_UNKNOWN_1").to_owned(),
    ];
    for &(key, chance) in goods {
        let percent = (chance * 10. + 1e-9).floor() / 10.;
        lines.push(format!(
            "{}: {}",
            Role::Positive.paint(opening.display_name(key)),
            Role::Highlight.paint(format_args!("{percent:.1}%"))
        ));
    }
    if let Some(history) = opening
        .colony_history(id)
        .filter(|h| !h.latent_trade_goods.is_empty())
    {
        let body = history
            .latent_trade_goods
            .iter()
            .map(|g| Role::Highlight.paint(opening.display_name(g)))
            .collect::<Vec<_>>()
            .join("\n");
        lines.push(label(opening, "LATENT_TRADE_GOODS_TOOLTIP_HEADER").replace("$BODY$", &body));
    }
    lines.join("\n")
}

pub(crate) fn colonist_summary(
    opening: &OpeningWorld,
    free: u32,
    capacity: u32,
    range: u32,
    count: i64,
    maintenance: Money,
) -> String {
    let loc = |key: &str| english(opening, key);
    let mut text = Text::new(&loc);
    text.value(
        "NUMBER_OF_COLONISTS",
        &Role::Highlight.paint(format_args!("{free}/{capacity}")),
    );
    text.value("MODIFIER_COLONIAL_RANGE", &range.to_string());
    text.value("AUG_COLONY_COUNT", &count.to_string());
    text.value(
        "COLONIESMAINTENANCE",
        &format!(
            "{}¤ ({})",
            Role::compare(maintenance, Money::ZERO, true, Role::Highlight)
                .paint(format_args!("{maintenance:.2}")),
            label(opening, "MONTHLY")
        ),
    );
    text.lines.join("\n")
}

pub(crate) fn colonist_task(
    opening: &OpeningWorld,
    state: &str,
    id: u32,
    arrival: Option<GameDate>,
) -> String {
    let key = match state {
        "traveling" => "AUG_COLONY_TRAVELING",
        "returning" => "AUG_COLONY_RETURNING",
        "settling" => "AUG_COLONY_SETTLING",
        _ => return String::new(),
    };
    let mut title = label(opening, key).replace("$PROV$", &opening.province_name(id));
    if let Some(date) = arrival {
        let loc = |key: &str| english(opening, key);
        let when = diplomatic_date(&Text::new(&loc), date);
        title.push('\n');
        title.push_str(&label(opening, "AUG_COLONY_ARRIVAL").replace("$DATE$", &when));
    }
    title
}

pub(crate) fn colonist_duration(opening: &OpeningWorld, days: Option<u32>) -> String {
    days.map_or_else(
        || "—".into(),
        |n| label(opening, "DURATION_DAYS").replace("$NUM$", &Role::Highlight.paint(n)),
    )
}

pub(crate) fn colonist_recall(opening: &OpeningWorld, status: &str) -> String {
    format!("{}\n{status}", label(opening, "RECALL"))
}

pub(crate) fn colonist_send(
    opening: &OpeningWorld,
    quote: Result<augustus_core::ColonizationQuote, augustus_core::ColonyError>,
    time: &str,
) -> String {
    let q = match quote {
        Ok(q) => q,
        Err(augustus_core::ColonyError::NativePolicy) => {
            return label(opening, "alert_no_native_policy_delayed").to_owned();
        }
        Err(e) => return crate::error_text::project(e.error_code(), &[]),
    };
    let loc = |key: &str| english(opening, key);
    let mut text = Text::new(&loc);
    text.value("MODIFIER_COLONIAL_RANGE", &q.range.to_string());
    text.value("AUG_COLONY_DISTANCE", &q.distance.to_string());
    text.value("PP_TIME", time);
    text.lines.join("\n")
}

pub(crate) fn colonial_growth(opening: &OpeningWorld, id: u32, growth: u32) -> String {
    let world = opening.state();
    let Some(c) = world.colonies().active_colonies.get(&id) else {
        return String::new();
    };
    let loc = |key: &str| english(opening, key);
    let mut text = Text::new(&loc);
    text.value(
        "PW_GROWTH",
        &format!(
            "{} ({})",
            Role::Highlight.paint(format_args!("+{growth}")),
            label(opening, "YEARLY")
        ),
    );
    text.score(
        "base_values",
        Money::from(world.colony_rules().annual_growth),
    );
    if let Some(data) = world.province_modifier_breakdown(id, ModifierKey::GlobalColonialGrowth) {
        text.breakdown("", data);
    }
    if world
        .country(&c.owner)
        .is_some_and(|owner| owner.finances.bankrupt_until().is_some())
    {
        text.score(
            "bankruptcy",
            Money::from(world.colony_rules().bankruptcy_growth),
        );
    }
    text.lines.join("\n")
}

pub(crate) fn colonial_chance(opening: &OpeningWorld, bp: u64) -> String {
    format!(
        "{}: {}",
        label(opening, "AUG_COLONY_CHANCE"),
        Role::Highlight.paint(format_args!("{}%", Money::new(bp as i64, 2)))
    )
}

pub(crate) fn abandon_colony(opening: &OpeningWorld, owner: Option<&str>) -> String {
    owner.map_or_else(
        || label(opening, "AUG_COLONY_ABANDON").to_owned(),
        |tag| label(opening, "ABANDONCOLONY").replace("$COUNTRY$", &opening.display_name(tag)),
    )
}
