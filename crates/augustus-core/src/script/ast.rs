// SPDX-License-Identifier: GPL-3.0-only

use super::eval::{MAX_SCOPE_DEPTH, TriggerSupport};
use crate::government::PowerModifierValue;
use crate::world::PowerChange;
use crate::{FaithResourceKind, ModifierKey, ModifierValue, Money, WarSide};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// 可执行政策声明：支持性无阻断且两个钩子均为空。
///
/// 与 `World` 运行期的可执行判定共用同一条件；未链接、受影响或带非空钩子的声明
/// 不能被当作已知未启用的政策来求值。
pub fn policy_definition_executable(def: &crate::PolicyDef) -> bool {
    def.is_executable()
}

/// 已知但本期不执行的信仰相关效果键。
///
/// 全树审计保留这些键的名称。执行时只有实际命中的未知写入才返回错误。
pub const KNOWN_UNSUPPORTED_FAITH_EFFECTS: &[&str] = &[
    "add_active_fervor",
    "add_cardinal",
    "add_harmonization_progress",
    "add_harmonized_religion",
    "add_patriarch_authority",
    "add_scaled_republican_tradition",
    "change_cult",
    "change_personal_deity",
    "change_to_secondary_religion",
    "clear_previous_primary_cults",
    "remove_active_fervor",
    "remove_cardinal",
    "select_primary_cult",
    "set_hre_heretic_religion",
    "set_hre_religion",
    "set_personal_deity",
    "set_religious_school",
    "update_fervor_effects",
];

/// 是否为已知但本期尚未实现的信仰相关效果键。
pub fn is_known_unsupported_faith_effect(key: &str) -> bool {
    KNOWN_UNSUPPORTED_FAITH_EFFECTS.contains(&key)
}

/// 信仰资源增量效果对应的脚本键名。
pub const fn faith_effect_key(kind: FaithResourceKind) -> &'static str {
    match kind {
        FaithResourceKind::Piety => "add_piety",
        FaithResourceKind::Karma => "add_karma",
        FaithResourceKind::Harmony => "add_harmony",
        FaithResourceKind::Fervor => "add_fervor",
        FaithResourceKind::ChurchPower => "add_church_power",
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScopeKind {
    Country,
    Province,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScopeRef {
    This,
    Emperor,
    Root,
    From,
    Prev,
    Owner,
    Controller,
    Capital,
    SeaZone,
    HomeTradeNode,
    ColonialParent,
    Overlord,
    EventTarget(String),
    GlobalEventTarget(String),
    CountryTag(String),
    ProvinceId(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompareOp {
    Eq,
    Ne,
    Gt,
    Ge,
    Lt,
    Le,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum GeographicTarget {
    Name(String),
    Scope(ScopeRef),
}

/// A regiment or ship category used by province-level presence triggers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProvinceUnit {
    Land(crate::UnitKind),
    Ship(crate::ShipKind),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum VariableOperand {
    Literal(i64),
    Named(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VariableOp {
    Subtract,
    Set,
    Change,
    Multiply,
    Divide,
}

/// Money, years, prestige, legitimacy, war score, exhaustion, autonomy, opinion and unrest use thousandths.
/// ImperialInfluence and PapalInfluence use thousandths of a point, CuriaTreasury
/// thousandths of a ducat, and InvestedPapalInfluence whole points.
/// Mercantilism and ReformDesire use thousandths of a percentage point:
/// 1 mercantilism = 1_000, while 0.05 reform desire = 5_000 (5%).
/// Other ratios use permille, manpower uses men, months start at zero. Other values are whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Metric {
    HreSize,
    ImperialInfluence,
    NumOfFreeCities,
    NumOfElectors,
    PapalInfluence,
    InvestedPapalInfluence,
    ReformDesire,
    CuriaTreasury,
    Mercantilism,
    NumOfCardinals,
    CrownLandShare,
    NumOfEstatePrivileges(String),
    EstateLoyaltyMetric(String),
    EstateInfluenceMetric(String),
    EstateTerritoryMetric(String),
    Absolutism,
    MaxAbsolutism,
    Splendor,
    NumOfContinents,
    NumAcceptedCultures,
    NumOfVassals,
    LandForcelimit,
    NumOfAgeRewards,
    ArmySizePercentage,
    NavySizePercentage,
    TradeIncomePercentage,
    NumOfMissionaries,
    NumOfPorts,
    NumOfColonists,
    NumOfGenerals,
    TariffValue,
    LibertyDesire,
    MonthlyAdm,
    MonthlyDip,
    MonthlyMil,
    TradeShare(ScopeRef),
    Year,
    CurrentInstitution,
    InstitutionProgress(String),
    Month,
    Treasury,
    YearsOfIncome,
    MonthlyIncome,
    NumOfAllies,
    NumOfRoyalMarriages,
    NumOfFreeDiplomaticRelations,
    NumOfSubjects,
    NumOfNonTributarySubjects,
    NumSubjectsOfType {
        type_id: String,
        liberty_desire: Option<(CompareOp, i64)>,
    },
    WarScore,
    NumOfLoans,
    CurrentSizeOfParliament,
    Manpower,
    ManpowerPercentage,
    NumOfRebelArmies,
    NumOfRebelControlledProvinces,
    Nationalism,
    ArmySize,
    /// 陆军传统点数，按百万分之一表示。
    ArmyTradition,
    /// 海军传统点数，按百万分之一表示。
    NavyTradition,
    /// 陆军职业度比例，按百万分之一表示。
    ArmyProfessionalism,
    NavySize,
    Stability,
    /// 百万分点。
    Corruption,
    Prestige,
    Legitimacy,
    Inflation,
    RepublicanTradition,
    Devotion,
    CelestialReformCount,
    ImperialMandate,
    Meritocracy,
    WarExhaustion,
    AdmPower,
    DipPower,
    MilPower,
    CourtMetric(crate::court::Role, u8),
    Adm,
    Dip,
    Mil,
    HeirAdm,
    HeirDip,
    HeirMil,
    AdmTech,
    DipTech,
    MilTech,
    OverextensionPercentage,
    ReligiousUnity,
    NumOfCities,
    TotalDevelopment,
    Opinion(ScopeRef),
    BaseTax,
    BaseProduction,
    BaseManpower,
    Development,
    LocalAutonomy,
    Unrest,
    /// 当前政府改革余额，单位千分点（1 点 = 1000）。
    GovernmentReformProgress,
    RevolutionSpread,
    PowerProjection,
    GreatPowerRank,
    NumOfGreatPowers,
    /// 有效政府等级（正整数）。
    GovernmentRank,
    /// 从第一层起连续有项的层数（正整数）。
    ReformLevel,
    /// 信仰资源当前真值，单位为百万分之一（1.0 = 1_000_000）。
    FaithResource(FaithResourceKind),
    /// 当前国家生效修正的脚本原单位值，按百万分之一表示。
    GlobalModifierValue(ModifierKey),
    /// 当前国家三系科技总级数减去上一层国家的总级数。
    TechDifference,
    /// 当前国家对指定国家的信任，单位为千分点。
    Trust(ScopeRef),
    /// 当前国家欠指定国家的人情，单位为千分点。
    OwesFavors(ScopeRef),
    Isolationism,
    Doom,
}

/// `has_active_fervor` 的选择器：空集合、非空集合或具体焦点成员。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FervorSelector {
    None,
    Any,
    Focus(String),
}

/// 战争条件中的 THIS 指向进入此条件时的国家，其他引用沿用脚本作用域。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WarCountry {
    Current,
    Scope(ScopeRef),
}

/// 所有已指定条件必须在当前国家参与的同一场战争中成立。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WarFilter {
    pub attacker_leader: Option<WarCountry>,
    pub defender_leader: Option<WarCountry>,
    pub attackers: Option<WarCountry>,
    pub defenders: Option<WarCountry>,
    pub casus_belli: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerExpr {
    CelestialReformPassed(String),
    IsEmperorOfChina,
    UsesMeritocracy,
    DefenderOfFaith,
    ReligiousBorder,
    HasKnownCountry,
    MonarchLeader,
    HasOwnerCulture,
    HasOwnerAcceptedCulture,
    ProvinceIsOrAcceptsCulture,
    HasOwnerReligion,
    SecondaryReligion(String),
    IsGreatPower,
    IsEmperor,
    IsElector,
    IsPartOfHre,
    IsFreeCity,
    HreReligionLocked,
    HreReligionTreaty,
    IsPapalController,
    IsExcommunicated,
    HreReligion(String),
    InLeague(String),
    HreReformPassed(String),
    HasGoldenBull(String),
    AnyElector(Box<Self>),
    HasEstate(String),
    HasAnyEstates,
    HasEstatePrivilege(String),
    HasEstateAgenda(Option<String>),
    HasEstateAgendaAutoCompletion,
    HasGovernmentAttribute(String),
    HasDisabledEstate(String),
    HasAbsolutismReductionForEstatePrivileges,
    EstateLoyalty {
        estate: String,
        value_milli: i64,
    },
    EstateInfluence {
        estate: String,
        value_milli: i64,
    },
    EstateTerritory {
        estate: String,
        value_milli: i64,
    },
    NumFreeBuildingSlots(u32),
    CurrentAge(String),
    HasDisaster(String),
    HasAnyDisaster,
    /// Threshold in thousandths of one percentage point.
    HasDisasterProgress {
        id: String,
        value: u32,
    },
    IsAbsolutismActive,
    InGoldenAge,
    HasHadGoldenAge,
    IsReligionEnabled(String),
    /// 当前国家对某类信仰资源的实际授权（`uses_piety` 等）。
    UsesFaithResource(FaithResourceKind),
    /// 当前国家活跃热忱焦点集合的成员判断。
    HasActiveFervor(FervorSelector),
    HasAspect(String, bool),
    AspectCount(usize),
    /// 当前省份是否存在于教廷宗教改革中心表。
    IsReformationCenter,
    AllStateProvince(Box<Self>),
    AllSubjectCountry(Box<Self>),
    NumOfOwnedProvincesWith {
        value: usize,
        body: Box<Self>,
    },
    #[default]
    Unsupported,
    Always(bool),
    And(Vec<Self>),
    Or(Vec<Self>),
    Not(Box<Self>),
    ScriptDescription(String, Box<Self>),
    HiddenTrigger(Box<Self>),
    TriggerIf {
        limit: Box<Self>,
        body: Box<Self>,
    },
    Scope(ScopeRef, Box<Self>),
    GeoScope {
        kind: GeoKind,
        name: String,
        all: bool,
        body: Box<Self>,
    },
    CountOwned {
        value: usize,
        include_subjects: bool,
        body: Box<Self>,
    },
    CalcTrueIf {
        amount: usize,
        terms: Vec<Self>,
    },
    MissionCompleted(String),
    HasMission(String),
    FullIdeaGroup(String),
    HasDiscovered(ScopeRef),
    StrongestTradePower(ScopeRef),
    HasTrader(ScopeRef),
    IsNodeInTradeCompanyRegion,
    DominantReligion(ScopeRef),
    TradingPolicyInNode {
        node: ScopeRef,
        policy: String,
        include_upgrade: bool,
    },
    AnyActiveTradeNode(Box<Self>),
    AllTradeNode(Box<Self>),
    AnyCountryActiveInNode(Box<Self>),
    AnyTradeNodeMemberProvince(Box<Self>),
    AllTradeNodeMemberProvince(Box<Self>),
    /// Sibling branches share one level of the evaluation depth budget.
    FirstMatch(Vec<(Self, Self)>),
    IsPermanentClaim(ScopeRef),
    CountryOrSubjectHolds(ScopeRef),
    OwnsOrSubject(ScopeRef),
    AnyOwnedProvince(Box<Self>),
    AllOwnedProvince(Box<Self>),
    AnyCountry(Box<Self>),
    AnyKnownCountry(Box<Self>),
    AnyAlly(Box<Self>),
    AnyProvince(Box<Self>),
    AllCountry(Box<Self>),
    AnyNeighborCountry(Box<Self>),
    AllNeighborCountry(Box<Self>),
    AnyNeighborProvince(Box<Self>),
    AnySubjectCountry(Box<Self>),
    AnyRivalCountry(Box<Self>),
    AllRivalCountry(Box<Self>),
    AnyEnemyCountry(Box<Self>),
    HasSavedEventTarget(String),
    HasSavedGlobalEventTarget(String),
    CheckVariable(String, CompareOp, VariableOperand),
    Compare(Metric, CompareOp, i64),
    /// 比较当前国家和指定国家的同一项指标。
    CompareCountry(Metric, CompareOp, ScopeRef),
    HasSpawnedRebels(String),
    HasRebelFaction(String),
    Tag(String),
    WasTag(String),
    EndGameTagsBlocked,
    HasCustomIdeas,
    FormerColonialNation,
    WasPlayer,
    HasConsortRegency,
    HasAgeAbility(String),
    AdvisorSkill(String, u32),
    InDeficit,
    IsOverseas,
    ConsortCulture(String),
    HasEstateInfluenceModifier(String, String),
    Advisor(String, bool),
    DominantReligionName(String),
    HasConsort,
    HasRuler,
    IdeaGroupLevel(String, usize),
    TagScope(ScopeRef),
    Exists(ScopeRef),
    Ai,
    HadCountryFlag(String, u32),
    HasPersonality(crate::court::Role, String),
    AncestorPersonality(String),
    HasRulerFlag(String),
    HasRulerModifier(String),
    HasRegency,
    HasHeir,
    Dynasty(String),
    FemaleRuler,
    PapacyActive,
    HasCountryFlag(String),
    HasProvinceFlag(String),
    HasGlobalFlag(String),
    HasCountryModifier(String),
    HasProvinceModifier(String),
    HasTradeCompanyInvestmentInArea(ScopeRef, String),
    NumInvestmentsInTradeCompanyRegion(String, u32),
    IsSubject,
    IsOverseasSubject,
    IsSubjectOfType(String),
    IsSubjectOfTypeWithOverlord(ScopeRef, String),
    HasSubjectOfType(String),
    CanBeOverlord(String),
    SameOverlord(ScopeRef),
    IsRival(ScopeRef),
    IsEnemy(ScopeRef),
    IsColonialNation,
    IsColonialNationOf(ScopeRef),
    HasColonialParent,
    SubjectType(crate::SubjectKind),
    SubjectOf(ScopeRef, Option<crate::SubjectKind>),
    OverlordOf(ScopeRef),
    Area(GeographicTarget),
    Region(GeographicTarget),
    Superregion(GeographicTarget),
    Continent(GeographicTarget),
    SameContinent(ScopeRef),
    Terrain(String),
    InCapitalArea,
    HasPort,
    IsSea,
    WarLeader(ScopeRef, bool),
    IndependenceWar,
    IsAtWar,
    WarWith(ScopeRef),
    HasDlc(String),
    IsBankrupt,
    IsInDeficit,
    IsPrimitive,
    IsMigratoryTribe,
    SameDynasty(ScopeRef),
    HasIdeaGroup(String),
    /// 当前国家是否有已启用且可执行的国家政策（仅国家作用域有定义）。
    HasActivePolicy(String),
    HasIdea(String),
    HasInstitution(String),
    IsInstitutionEnabled(String),
    TechnologyGroup(String),
    Government(String),
    HasReform(String),
    HaveHadReform(String),
    HasReformOnLevel(u32),
    HasGovernmentMechanic(String),
    HasUnlockedGovernmentReform(String),
    /// 某国政府机制资源的当前值至少达到阈值（毫点）。
    HasGovernmentPower {
        mechanic_id: String,
        power_id: String,
        at_least_milli: i64,
    },
    /// 某国政府机制资源当前处于冻结状态。
    GovernmentPowerFrozen {
        mechanic_id: String,
        power_id: String,
    },
    /// 省份有效自治减去非核心下限后至少达到阈值（毫点），仅省份作用域有效。
    LocalAutonomyAboveMin(i64),
    IsRevolutionary,
    IsCenterOfRevolution,
    HasRevolutionInProvince,
    IsRevolutionTarget,
    RevolutionTargetExists,
    UsesRevolutionaryZeal,
    HadGlobalFlag(String, u32),
    HasParliament,
    HasActiveDebate,
    CurrentDebate(String),
    HasSeatInParliament,
    HighestValueTradeNode,
    StrongestInHighestNode,
    ProvinceHasCenterOfTradeOfLevel(u8),
    IsState,
    IsStateCore(ScopeRef),
    IsTerritorialCore(ScopeRef),
    IsIsland,
    AnyFriendlyCoastBorderProvince(Box<Self>),
    InstitutionOrigin(String, Box<Self>),
    Religion(String),
    ReligionGroup(String),
    PrimaryCulture(String),
    CultureGroup(String),
    AcceptedCulture(String),
    Owns(ScopeRef),
    OwnsCoreProvince(ScopeRef),
    Controls(ScopeRef),
    Capital(ScopeRef),
    TradeEmbargoBy(ScopeRef),
    TradeEmbargoing(ScopeRef),
    AllianceWith(ScopeRef),
    HasAggressiveExpansion(ScopeRef, Option<(CompareOp, i64)>),
    HasNamedOpinion {
        who: ScopeRef,
        id: String,
        value: Option<(CompareOp, i64)>,
    },
    MarriageWith(ScopeRef),
    GuaranteedBy(ScopeRef),
    HasGuaranteed(ScopeRef),
    SeniorUnionWith(ScopeRef),
    ProvinceUnitCount(ProvinceUnit, CompareOp, i64),
    ProvinceUnitOwner(ProvinceUnit, ScopeRef),
    TruceWith(ScopeRef),
    HasTruce,
    IsNeighborOf(ScopeRef),
    ProvinceId(u32),
    ProvinceIdPrevPrev,
    OwnedBy(ScopeRef),
    ControlledBy(ScopeRef),
    IsCore(ScopeRef),
    IsClaim(ScopeRef),
    IsCapital,
    IsEmpty,
    IsColony,
    ColonialRegion(String),
    IsCity,
    Culture(String),
    TradeGoods(String),
    HasBuilding(String),
    WarWithDefenderLeader(ScopeRef),
    WarWithAttacker(ScopeRef),
    AnyWarEnemyCountry(Box<Self>),
    DefendingAgainstLeader(ScopeRef),
    InTradeRange(ScopeRef),
    /// 当前国家发展度相对于宗主的发展度，阈值按千分比表示。
    DevelopmentOfOverlordFraction(CompareOp, i64),
    IsInWar(Box<WarFilter>),
    HasReligiousSchoolOf(ScopeRef),
    SamePrimaryCulture(ScopeRef),
    CompareModifiers(ModifierKey, ModifierKey),
    UsesDoom,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct Factor {
    pub trigger: TriggerExpr,
    pub factor_milli: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct WeightSpec {
    pub base_milli: u64,
    pub modifiers: Vec<Factor>,
}

impl Default for WeightSpec {
    fn default() -> Self {
        Self {
            base_milli: 1000,
            modifiers: vec![],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct MtthSpec {
    pub base_days_milli: u64,
    pub modifiers: Vec<Factor>,
}

/// 君主姓名来自同一效果块内紧邻的顾问名声明，或按新君文化抽取。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RulerDefinition {
    pub advisor_name_from: Option<ScopeRef>,
    pub dynasty_from: Option<ScopeRef>,
    pub culture_from: ScopeRef,
    pub religion_from: Option<ScopeRef>,
    pub skill_changes: [i32; 3],
    pub min_age: Option<i16>,
    pub male: Option<bool>,
}

/// 脚本可直接指定人物属性，也可显式引用一个国家的主文化或国教。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CourtAttributeSource {
    Literal(String),
    Country(ScopeRef),
}

/// Same units as Metric. Duration None denotes a permanent modifier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectStmt {
    AddImperialInfluence(i32),
    AddPapalInfluence(i32),
    /// Parsed in micro units. The authority balance is not yet modelled.
    AddPatriarchAuthority(i64),
    AddReformDesire(i32),
    AddReformDesireScale(i32),
    AddCuriaTreasury(i32),
    AddPowerProjection(String, i64),
    AddMercantilism(i32),
    SetCapital(ScopeRef),
    SetTradeCenter(u8),
    AddTradeCenterLevel(i8),
    SetInEmpire(bool),
    Elector(bool),
    SetHreReligionTreaty(bool),
    ImperialBanAllowed(bool),
    InternalHreCb(bool),
    HreInheritable(bool),
    EnableImperialRealmWar(bool),
    AddReformCenter(String),
    EveryElector {
        limit: TriggerExpr,
        body: Vec<Self>,
    },
    AddEstateLoyalty {
        estate: String,
        value_milli: i32,
    },
    AddEstateInfluenceModifier {
        estate: String,
        desc_key: String,
        value_milli: i32,
        duration_days: u32,
    },
    AddEstateLoyaltyModifier {
        estate: String,
        desc_key: String,
        value_milli: i32,
        duration_days: u32,
    },
    ChangeEstateLandShare {
        estate: String,
        share_milli: i32,
    },
    SetEstatePrivilege(String),
    RemoveEstatePrivilege(String),
    AddYearsOfEstateLandIncome(i32),
    AutoCompleteEstateAgenda,
    /// Signed change in thousandths of a point.
    AddAbsolutism(i32),
    AddSplendor(i32),
    AddDisasterProgress {
        id: String,
        value_milli: i32,
    },
    EndDisaster(String),
    EnableReligion(String),
    CreateColony(u32),
    AddColonysize(i32),
    AddNationalism(i32),
    SpawnRebels {
        kind: String,
        size: crate::Money,
        friend: Option<ScopeRef>,
        leader: Option<String>,
        religion: Option<String>,
        culture: Option<String>,
        win: bool,
        separatists_target: Option<ScopeRef>,
    },
    Unsupported,
    Scope(ScopeRef, Vec<Self>),
    If {
        branches: Vec<(TriggerExpr, Vec<Self>)>,
        otherwise: Vec<Self>,
    },
    Random {
        chance_milli: u64,
        body: Vec<Self>,
    },
    RandomList(Vec<(WeightSpec, Vec<Self>)>),
    While {
        limit: TriggerExpr,
        body: Vec<Self>,
    },
    Iterate {
        selection: Selection,
        limit: TriggerExpr,
        body: Vec<Self>,
    },
    ChangeTag(String),
    Inherit(ScopeRef),
    AddCasusBelli {
        target: ScopeRef,
        cb: crate::CasusBelli,
        months: u32,
    },
    DeclareWarWithCb(ScopeRef, crate::CasusBelli),
    AddHistoricalFriend(ScopeRef),
    ChangeSkill(crate::MonarchPowerKind, i32),
    SetCourtCulture(crate::court::Role, CourtAttributeSource),
    SetCourtReligion(crate::court::Role, CourtAttributeSource),
    AddAcceptedCultureOrDipPower(String, bool),
    AddDevastation(crate::Money),
    ChangePrice {
        good: String,
        key: String,
        delta: crate::Money,
        days: i32,
    },
    AddUnrest(i64),
    DefineAdvisor {
        kind: String,
        skill: u32,
        name: Option<String>,
        location: Option<u32>,
        culture: Option<CourtAttributeSource>,
        religion: Option<CourtAttributeSource>,
        discounted: bool,
    },
    RemoveAdvisor(String),
    FreeVassal(ScopeRef),
    Release(ScopeRef),
    DismantleHre,
    AddInflation(crate::Money),
    AddRepublicanTradition(i32),
    AddDevotion(i32),
    AddHordeUnity(i32),
    RemoveAcceptedCulture(String),
    ChangeTechnologyGroup(String),
    ChangeUnitType(String),
    ChangeTradeGoods(String),
    RenameCapital(String),
    ChangeProvinceName(String),
    SetGovernmentRank(u8),
    SwapNonGenericMissions,
    SwapFreeIdeaGroup,
    CompleteMission(String),
    Presentation(String),
    GeoEffect {
        kind: GeoKind,
        name: String,
        limit: TriggerExpr,
        body: Vec<Self>,
    },
    EveryProvince {
        limit: TriggerExpr,
        body: Vec<Self>,
    },
    AddStabilityOrAdmPower(i32),
    EveryOwnedProvince {
        limit: TriggerExpr,
        body: Vec<Self>,
    },
    RandomOwnedProvince {
        limit: TriggerExpr,
        body: Vec<Self>,
    },
    EveryCountry {
        limit: TriggerExpr,
        body: Vec<Self>,
    },
    RandomCountry {
        limit: TriggerExpr,
        body: Vec<Self>,
    },
    EveryNeighborCountry {
        limit: TriggerExpr,
        body: Vec<Self>,
    },
    EveryNeighborProvince {
        limit: TriggerExpr,
        body: Vec<Self>,
    },
    EverySubjectCountry {
        limit: TriggerExpr,
        body: Vec<Self>,
    },
    RelatedCountries {
        kind: RelatedCountryKind,
        limit: TriggerExpr,
        body: Vec<Self>,
    },
    SaveEventTargetAs(String),
    SaveGlobalEventTargetAs(String),
    ClearGlobalEventTarget(String),
    AddLibertyDesire(i16),
    AddTariffValue(i32),
    CreateGeneral(u8),
    ChangeCountryColor([u8; 3]),
    CopyCountryColor(ScopeRef),
    RestoreCountryColor,
    OverrideCountryName(String),
    RestoreCountryName,
    ChangePersonality(crate::court::Role, String, bool),
    RulerFlag(String, bool),
    RulerModifier(String, i32),
    DefinePerson(crate::court::Role, Box<crate::court::Definition>),
    SetCountryFlag(String),
    UnlockDiplomaticAction(String),
    ClrCountryFlag(String),
    SetGlobalFlag(String),
    SpawnCenterOfRevolution,
    RemoveCenterOfRevolution,
    SetRevolutionInProvince(bool),
    SetRevolutionTarget(bool),
    AddRevolutionaryZeal(i32),
    KillRuler,
    KillHeir,
    DefineRuler(RulerDefinition),
    TransferHeir(ScopeRef),
    ClrGlobalFlag(String),
    SetProvinceFlag(String),
    ClrProvinceFlag(String),
    AddModifier {
        id: String,
        duration: Option<u32>,
        hidden: bool,
    },
    RemoveModifier(String),
    AddTreasury(i64),
    AddYearsOfIncome(i32),
    AddAdmPower(i32),
    AddDipPower(i32),
    AddMilPower(i32),
    MonarchPowerCost(crate::MonarchPowerKind, i32),
    AddStability(i32),
    Variable(String, VariableOp, VariableOperand),
    SubtractVariable(String, VariableOperand),
    AddPrestige(i32),
    AddArmyTradition(Money),
    AddNavyTradition(Money),
    AddArmyProfessionalism(Money),
    AddLegitimacy(i32),
    AddWarExhaustion(i32),
    AddManpower(i64),
    AddYearlyManpower(i32),
    Alliance(ScopeRef, bool),
    HistoricalFriend(ScopeRef, bool),
    AddFavors {
        who: ScopeRef,
        amount_milli: i32,
    },
    AddTrust {
        who: ScopeRef,
        value_milli: i32,
        mutual: bool,
    },
    JoinWarsOf {
        who: ScopeRef,
        side: WarSide,
    },
    WhitePeace(ScopeRef),
    ForceCreateMarriage(ScopeRef),
    CreateVassal(ScopeRef),
    CreateSubject {
        type_id: String,
        target: ScopeRef,
        keep_liberty_desire: bool,
    },
    ChangeSubjectType {
        type_id: String,
        keep_liberty_desire: bool,
    },
    CreateUnion(ScopeRef),
    GrantIndependence,
    GrantIndependenceKeepingLiberty,
    AddTruce(ScopeRef),
    AddTechnology(crate::MonarchPowerKind, u32),
    AddSailors(i64),
    AddYearlySailors(i32),
    AddClaim(ScopeRef),
    AddPermanentClaim(ScopeRef),
    RemoveClaim(ScopeRef),
    AddCore(ScopeRef),
    RemoveCore(ScopeRef),
    /// 按 Adjust 顺序增减当前国家的信仰资源，单位百万分之一。
    ChurchAspect(crate::world::AspectChange),
    AddFaithResource {
        kind: FaithResourceKind,
        delta_micro: i64,
    },
    ChangeReligion(String),
    /// `change_religion = ROOT/FROM/event_target:...`：运行时按目标作用域读取宗教再写入当前作用域。
    ChangeReligionScoped(ScopeRef),
    ChangePrimaryCulture(String),
    AddAcceptedCulture(String),
    ReverseOpinion {
        who: ScopeRef,
        value_milli: i32,
        yearly_decay_milli: u32,
    },
    AddOpinion {
        who: ScopeRef,
        value_milli: i32,
        yearly_decay_milli: u32,
    },
    AddNamedOpinion {
        who: ScopeRef,
        id: String,
        months: Option<u32>,
        reverse: bool,
    },
    AddBaseTax(i32),
    AddInstitutionEmbracement {
        which: String,
        value_milli: i64,
    },
    AddBaseProduction(i32),
    AddBaseManpower(i32),
    AddLocalAutonomy(i32),
    ChangeCulture(String),
    AddBuilding(String),
    RemoveBuilding(String),
    CedeProvince(ScopeRef),
    ScheduleEvent {
        kind: ScopeKind,
        id: String,
        days: u32,
        random: u32,
    },
    AddGovernmentReform(String),
    RemoveGovernmentReform(String),
    ChangeGovernment(String),
    /// 有符号改革进度点数，已换算为千分点。
    ChangeGovernmentReformProgress(i64),
    UnlockGovernmentReform(String),
    /// 未识别的普通效果，保留键名用于诊断；执行仍跳过以保持全局行为。
    UnsupportedNamed(String),
    /// 与政府改制配套但尚未支持的已知动作；单独执行仍跳过，同一事务出现政府写入时拒绝。
    UnsupportedGovernment(String),
    /// 已识别的政府效果参数非法或被禁用，执行时必须失败而不是静默跳过。
    InvalidGovernmentEffect(String),
    /// 已识别的信仰效果参数非法或被禁用，执行时必须失败而不是静默跳过。
    InvalidFaithEffect(String),
    /// 直接改写政府机制资源（增、设、冻结、解冻）。消耗与月度结算不走此分支。
    GovernmentPowerChange {
        mechanic_id: String,
        power_id: String,
        change: PowerChange,
    },
    /// 省份静默调整原始自治值，不产生玩家手动路径的冷却、专制或叛乱惩罚。
    AddLocalAutonomyNoAuthorityEffect(i32),
    ScriptDescription(String),
    PreviewEffects(Vec<Self>),
    /// 当前国家的腐败增量，单位百万分之一。
    AddCorruption(i64),
    /// 每点直属属国发展度的千分之一金币、人数（脚本以千人为单位）。
    AddSubjectsDevelopmentDucats(i64),
    AddSubjectsDevelopmentManpower(i64),
    JoinTradeLeague(ScopeRef),
    AddIsolationism(i32),
    AddDoom(i64),
}

/// 与当前国家有关系的国家范围，作用域会改变当前国家及 PREV。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RelatedCountryKind {
    Allies,
    WarEnemies,
    RandomSubject,
}

pub(crate) fn unsupported_parliament_write(key: &str) -> bool {
    matches!(
        key,
        "set_seat_in_parliament"
            | "start_debate"
            | "end_current_debate"
            | "back_current_issue"
            | "current_bribe"
    )
}

fn monarch_power_cost_key(kind: crate::MonarchPowerKind) -> &'static str {
    match kind {
        crate::MonarchPowerKind::Adm => "adm_power_cost",
        crate::MonarchPowerKind::Dip => "dip_power_cost",
        crate::MonarchPowerKind::Mil => "mil_power_cost",
    }
}

impl EffectStmt {
    /// The body needs a runtime target, condition or draw. Declaration checks
    /// must not interpret a nested write as an unconditional one.
    pub(crate) fn has_scoped_body(&self) -> bool {
        use EffectStmt::*;
        matches!(
            self,
            Scope(..)
                | If { .. }
                | Random { .. }
                | RandomList(_)
                | While { .. }
                | Iterate { .. }
                | GeoEffect { .. }
                | EveryProvince { .. }
                | EveryOwnedProvince { .. }
                | RandomOwnedProvince { .. }
                | EveryCountry { .. }
                | RandomCountry { .. }
                | EveryNeighborCountry { .. }
                | EveryNeighborProvince { .. }
                | EverySubjectCountry { .. }
                | RelatedCountries { .. }
                | EveryElector { .. }
        )
    }

    /// 递归列出效果树中的未支持状态写入键，供改革钩子安全阻断与诊断使用。
    pub fn unsupported_writes(&self, out: &mut Vec<String>) {
        use EffectStmt::*;
        match self {
            Unsupported => out.push("unsupported_effect".into()),
            UnsupportedNamed(key) | UnsupportedGovernment(key) => out.push(key.clone()),
            InvalidGovernmentEffect(key) => out.push(format!("invalid:{key}")),
            InvalidFaithEffect(key) => out.push(format!("invalid:{key}")),
            Scope(_, body) => {
                for effect in body {
                    effect.unsupported_writes(out);
                }
            }
            If {
                branches,
                otherwise,
            } => {
                for (limit, body) in branches {
                    limit.unsupported_trigger_keys(out);
                    for effect in body {
                        effect.unsupported_writes(out);
                    }
                }
                for effect in otherwise {
                    effect.unsupported_writes(out);
                }
            }
            Random { body, .. } => {
                for effect in body {
                    effect.unsupported_writes(out);
                }
            }
            While { limit, body }
            | Iterate { limit, body, .. }
            | GeoEffect { limit, body, .. }
            | EveryProvince { limit, body }
            | EveryOwnedProvince { limit, body }
            | RandomOwnedProvince { limit, body }
            | EveryCountry { limit, body }
            | RandomCountry { limit, body }
            | EveryNeighborCountry { limit, body }
            | EveryNeighborProvince { limit, body }
            | EverySubjectCountry { limit, body }
            | RelatedCountries { limit, body, .. }
            | EveryElector { limit, body } => {
                limit.unsupported_trigger_keys(out);
                for effect in body {
                    effect.unsupported_writes(out);
                }
            }
            RandomList(items) => {
                for (weights, body) in items {
                    for factor in &weights.modifiers {
                        factor.trigger.unsupported_trigger_keys(out);
                    }
                    for effect in body {
                        effect.unsupported_writes(out);
                    }
                }
            }
            _ => {}
        }
    }

    /// 效果树（含嵌套条件、循环限制与随机权重条件）是否读取政策启用状态。
    pub fn references_policy_lexeme(&self) -> bool {
        self.references_domestic_lexeme::<false>()
    }

    pub(crate) fn references_domestic_lexeme<const INCLUDE_PARLIAMENT: bool>(&self) -> bool {
        use EffectStmt::*;
        let any_body = |body: &[Self]| {
            body.iter()
                .any(Self::references_domestic_lexeme::<INCLUDE_PARLIAMENT>)
        };
        match self {
            UnsupportedNamed(key) if INCLUDE_PARLIAMENT && unsupported_parliament_write(key) => {
                true
            }
            Scope(_, body) | Random { body, .. } => any_body(body),
            If {
                branches,
                otherwise,
            } => {
                branches.iter().any(|(limit, body)| {
                    limit.references_domestic_lexeme::<INCLUDE_PARLIAMENT>() || any_body(body)
                }) || any_body(otherwise)
            }
            RandomList(items) => items.iter().any(|(weights, body)| {
                weights.modifiers.iter().any(|factor| {
                    factor
                        .trigger
                        .references_domestic_lexeme::<INCLUDE_PARLIAMENT>()
                }) || any_body(body)
            }),
            While { limit, body }
            | Iterate { limit, body, .. }
            | GeoEffect { limit, body, .. }
            | EveryProvince { limit, body }
            | EveryOwnedProvince { limit, body }
            | RandomOwnedProvince { limit, body }
            | EveryCountry { limit, body }
            | RandomCountry { limit, body }
            | EveryNeighborCountry { limit, body }
            | EveryNeighborProvince { limit, body }
            | EverySubjectCountry { limit, body }
            | RelatedCountries { limit, body, .. }
            | EveryElector { limit, body } => {
                limit.references_domestic_lexeme::<INCLUDE_PARLIAMENT>() || any_body(body)
            }
            _ => false,
        }
    }

    /// 列出效果树中引用的政府效果，供编译后对象校验与钩子分析。
    pub fn government_effect_refs(&self, out: &mut Vec<GovernmentEffectRef>) {
        use EffectStmt::*;
        match self {
            AddGovernmentReform(id) => out.push(GovernmentEffectRef::AddReform(id.clone())),
            RemoveGovernmentReform(id) => out.push(GovernmentEffectRef::RemoveReform(id.clone())),
            ChangeGovernment(kind) => out.push(GovernmentEffectRef::ChangeGovernment(kind.clone())),
            UnlockGovernmentReform(id) => out.push(GovernmentEffectRef::UnlockReform(id.clone())),
            GovernmentPowerChange {
                mechanic_id,
                power_id,
                ..
            } => out.push(GovernmentEffectRef::GovernmentPower {
                mechanic_id: mechanic_id.clone(),
                power_id: power_id.clone(),
            }),
            Scope(_, body) => {
                for effect in body {
                    effect.government_effect_refs(out);
                }
            }
            If {
                branches,
                otherwise,
            } => {
                for (_, body) in branches {
                    for effect in body {
                        effect.government_effect_refs(out);
                    }
                }
                for effect in otherwise {
                    effect.government_effect_refs(out);
                }
            }
            Random { body, .. }
            | While { body, .. }
            | Iterate { body, .. }
            | GeoEffect { body, .. }
            | EveryProvince { body, .. }
            | EveryOwnedProvince { body, .. }
            | RandomOwnedProvince { body, .. }
            | EveryCountry { body, .. }
            | RandomCountry { body, .. }
            | EveryNeighborCountry { body, .. }
            | EveryNeighborProvince { body, .. }
            | EverySubjectCountry { body, .. }
            | RelatedCountries { body, .. }
            | EveryElector { body, .. } => {
                for effect in body {
                    effect.government_effect_refs(out);
                }
            }
            RandomList(items) => {
                for (_, body) in items {
                    for effect in body {
                        effect.government_effect_refs(out);
                    }
                }
            }
            _ => {}
        }
    }

    /// 按声明顺序列出效果树中实际出现的效果类别键；只描述范围，不含条件树或参数。
    pub fn collect_effect_keys(&self, out: &mut Vec<&'static str>) {
        fn push(out: &mut Vec<&'static str>, key: &'static str) {
            if !out.contains(&key) {
                out.push(key);
            }
        }
        use EffectStmt::*;
        match self {
            Scope(_, body) => {
                for effect in body {
                    effect.collect_effect_keys(out);
                }
            }
            If {
                branches,
                otherwise,
            } => {
                for (_, body) in branches {
                    for effect in body {
                        effect.collect_effect_keys(out);
                    }
                }
                for effect in otherwise {
                    effect.collect_effect_keys(out);
                }
            }
            Random { body, .. }
            | While { body, .. }
            | Iterate { body, .. }
            | GeoEffect { body, .. }
            | EveryProvince { body, .. }
            | EveryOwnedProvince { body, .. }
            | RandomOwnedProvince { body, .. }
            | EveryCountry { body, .. }
            | RandomCountry { body, .. }
            | EveryNeighborCountry { body, .. }
            | EveryNeighborProvince { body, .. }
            | EverySubjectCountry { body, .. }
            | RelatedCountries { body, .. }
            | EveryElector { body, .. } => {
                for effect in body {
                    effect.collect_effect_keys(out);
                }
            }
            RandomList(items) => {
                for (_, body) in items {
                    for effect in body {
                        effect.collect_effect_keys(out);
                    }
                }
            }
            AddImperialInfluence(_) => push(out, "add_imperial_influence"),
            AddPapalInfluence(_) => push(out, "add_papal_influence"),
            AddPatriarchAuthority(_) => push(out, "add_patriarch_authority"),
            AddReformDesire(_) => push(out, "add_reform_desire"),
            AddReformDesireScale(_) => push(out, "add_reform_desire_scale"),
            AddCuriaTreasury(_) => push(out, "add_curia_treasury"),
            AddPowerProjection(..) => push(out, "add_power_projection"),
            AddMercantilism(_) => push(out, "add_mercantilism"),
            AddCasusBelli { .. } => push(out, "add_casus_belli"),
            DeclareWarWithCb(..) => push(out, "declare_war_with_cb"),
            JoinTradeLeague(_) => push(out, "join_trade_league"),
            AddHistoricalFriend(_) => push(out, "add_historical_friend"),
            ChangeSkill(power, _) => push(
                out,
                match power {
                    crate::MonarchPowerKind::Adm => "change_adm",
                    crate::MonarchPowerKind::Dip => "change_dip",
                    crate::MonarchPowerKind::Mil => "change_mil",
                },
            ),
            SetCourtCulture(role, _) => push(
                out,
                match role {
                    crate::court::Role::Ruler => "set_ruler_culture",
                    crate::court::Role::Heir => "set_heir_culture",
                    crate::court::Role::Consort => "set_consort_culture",
                },
            ),
            SetCourtReligion(role, _) => push(
                out,
                match role {
                    crate::court::Role::Ruler => "set_ruler_religion",
                    crate::court::Role::Heir => "set_heir_religion",
                    crate::court::Role::Consort => "set_consort_religion",
                },
            ),
            AddAcceptedCultureOrDipPower(..) => push(out, "add_accepted_culture_or_dip_power"),
            AddDevastation(_) => push(out, "add_devastation"),
            ChangePrice { .. } => push(out, "change_price"),
            AddUnrest(_) => push(out, "add_unrest"),
            DefineAdvisor { .. } => push(out, "define_advisor"),
            RemoveAdvisor(_) => push(out, "remove_advisor"),
            FreeVassal(_) => push(out, "free_vassal"),
            Release(_) => push(out, "release"),
            DismantleHre => push(out, "dismantle_hre"),
            AddInflation(_) => push(out, "add_inflation"),
            AddRepublicanTradition(_) => push(out, "add_republican_tradition"),
            AddDevotion(_) => push(out, "add_devotion"),
            AddHordeUnity(_) => push(out, "add_horde_unity"),
            RemoveAcceptedCulture(_) => push(out, "remove_accepted_culture"),
            ChangeTechnologyGroup(_) => push(out, "change_technology_group"),
            ChangeUnitType(_) => push(out, "change_unit_type"),
            ChangeTradeGoods(_) => push(out, "change_trade_goods"),
            RenameCapital(_) => push(out, "rename_capital"),
            ChangeTag(_) => push(out, "change_tag"),
            Inherit(_) => push(out, "inherit"),
            SetGovernmentRank(_) => push(out, "set_government_rank"),
            SwapNonGenericMissions => push(out, "swap_non_generic_missions"),
            SwapFreeIdeaGroup => push(out, "swap_free_idea_group"),
            CompleteMission(_) => push(out, "complete_mission"),
            ChangeProvinceName(_) => push(out, "change_province_name"),
            Presentation(_) => {}
            ReverseOpinion { .. } => push(out, "reverse_add_opinion"),
            SetCapital(_) => push(out, "set_capital"),
            SetTradeCenter(_) => push(out, "center_of_trade"),
            AddTradeCenterLevel(_) => push(out, "add_center_of_trade_level"),
            SetInEmpire(_) => push(out, "set_in_empire"),
            Elector(_) => push(out, "elector"),
            SetHreReligionTreaty(_) => push(out, "set_hre_religion_treaty"),
            ImperialBanAllowed(_) => push(out, "imperial_ban_allowed"),
            InternalHreCb(_) => push(out, "internal_hre_cb"),
            HreInheritable(_) => push(out, "hre_inheritable"),
            EnableImperialRealmWar(_) => push(out, "enable_imperial_realm_war"),
            AddReformCenter(_) => push(out, "add_reform_center"),
            AddEstateLoyalty { .. } => push(out, "add_estate_loyalty"),
            AddEstateInfluenceModifier { .. } => push(out, "add_estate_influence_modifier"),
            AddEstateLoyaltyModifier { .. } => push(out, "add_estate_loyalty_modifier"),
            ChangeEstateLandShare { .. } => push(out, "change_estate_land_share"),
            SetEstatePrivilege(_) => push(out, "set_estate_privilege"),
            RemoveEstatePrivilege(_) => push(out, "remove_estate_privilege"),
            AddYearsOfEstateLandIncome(_) => push(out, "add_years_of_estate_land_income"),
            AutoCompleteEstateAgenda => push(out, "auto_complete_estate_agenda"),
            AddAbsolutism(_) => push(out, "add_absolutism"),
            AddSplendor(_) => push(out, "add_splendor"),
            AddDisasterProgress { .. } => push(out, "add_disaster_progress"),
            EndDisaster(_) => push(out, "end_disaster"),
            EnableReligion(_) => push(out, "enable_religion"),
            CreateColony(_) => push(out, "create_colony"),
            AddColonysize(_) => push(out, "add_colonysize"),
            AddNationalism(_) => push(out, "add_nationalism"),
            SpawnRebels { .. } => push(out, "spawn_rebels"),
            Unsupported | UnsupportedNamed(_) | UnsupportedGovernment(_) => {
                push(out, "unsupported_effect")
            }
            AddStabilityOrAdmPower(_) => push(out, "add_stability_or_adm_power"),
            SaveEventTargetAs(_) => push(out, "save_event_target_as"),
            SaveGlobalEventTargetAs(_) => push(out, "save_global_event_target_as"),
            ClearGlobalEventTarget(_) => push(out, "clear_global_event_target"),
            AddLibertyDesire(_) => push(out, "add_liberty_desire"),
            AddTariffValue(_) => push(out, "add_tariff_value"),
            CreateGeneral(_) => push(out, "create_general"),
            ChangeCountryColor(_) | CopyCountryColor(_) => push(out, "change_country_color"),
            RestoreCountryColor => push(out, "restore_country_color"),
            OverrideCountryName(_) => push(out, "override_country_name"),
            RestoreCountryName => push(out, "restore_country_name"),
            ChangePersonality(role, _, add) => push(
                out,
                match (role, add) {
                    (crate::court::Role::Ruler, true) => "add_ruler_personality",
                    (crate::court::Role::Heir, true) => "add_heir_personality",
                    (crate::court::Role::Consort, true) => "add_consort_personality",
                    (crate::court::Role::Ruler, false) => "remove_ruler_personality",
                    (crate::court::Role::Heir, false) => "remove_heir_personality",
                    (crate::court::Role::Consort, false) => "remove_consort_personality",
                },
            ),
            RulerFlag(_, set) => push(
                out,
                if *set {
                    "set_ruler_flag"
                } else {
                    "clr_ruler_flag"
                },
            ),
            RulerModifier(..) => push(out, "add_ruler_modifier"),
            DefinePerson(role, _) => push(
                out,
                if *role == crate::court::Role::Heir {
                    "define_heir"
                } else {
                    "define_ruler"
                },
            ),
            SetCountryFlag(_) => push(out, "set_country_flag"),
            UnlockDiplomaticAction(_) => push(out, "unlock_diplomatic_action"),
            ClrCountryFlag(_) => push(out, "clr_country_flag"),
            SpawnCenterOfRevolution => push(out, "spawn_center_of_revolution"),
            RemoveCenterOfRevolution => push(out, "remove_center_of_revolution"),
            SetRevolutionInProvince(_) => push(out, "set_revolution_in_province"),
            SetRevolutionTarget(_) => push(out, "set_revolution_target"),
            AddRevolutionaryZeal(_) => push(out, "add_revolutionary_zeal"),
            KillRuler => push(out, "kill_ruler"),
            KillHeir => push(out, "kill_heir"),
            DefineRuler(def) => {
                if def.advisor_name_from.is_some() {
                    push(out, "set_saved_name");
                }
                push(out, "define_ruler");
            }
            TransferHeir(_) => {
                push(out, "exile_heir_as");
                push(out, "set_heir");
            }
            SetGlobalFlag(_) => push(out, "set_global_flag"),
            ClrGlobalFlag(_) => push(out, "clr_global_flag"),
            SetProvinceFlag(_) => push(out, "set_province_flag"),
            ClrProvinceFlag(_) => push(out, "clr_province_flag"),
            AddModifier { .. } => push(out, "add_country_modifier"),
            RemoveModifier(_) => push(out, "remove_country_modifier"),
            AddTreasury(_) => push(out, "add_treasury"),
            AddYearsOfIncome(_) => push(out, "add_years_of_income"),
            AddAdmPower(_) => push(out, "add_adm_power"),
            AddDipPower(_) => push(out, "add_dip_power"),
            AddMilPower(_) => push(out, "add_mil_power"),
            MonarchPowerCost(kind, _) => push(out, monarch_power_cost_key(*kind)),
            AddStability(_) => push(out, "add_stability"),
            Variable(_, _, _) => push(out, "variable"),
            SubtractVariable(..) => push(out, "subtract_variable"),
            AddPrestige(_) => push(out, "add_prestige"),
            AddArmyTradition(_) => push(out, "add_army_tradition"),
            AddNavyTradition(_) => push(out, "add_navy_tradition"),
            AddArmyProfessionalism(_) => push(out, "add_army_professionalism"),
            AddLegitimacy(_) => push(out, "add_legitimacy"),
            AddWarExhaustion(_) => push(out, "add_war_exhaustion"),
            AddIsolationism(_) => push(out, "add_isolationism"),
            AddDoom(_) => push(out, "add_doom"),
            AddCorruption(_) => push(out, "add_corruption"),
            AddSubjectsDevelopmentDucats(_) => push(out, "add_subjects_development_ducats"),
            AddSubjectsDevelopmentManpower(_) => push(out, "add_subjects_development_manpower"),
            AddManpower(_) => push(out, "add_manpower"),
            AddYearlyManpower(_) => push(out, "add_yearly_manpower"),
            Alliance(_, _) => push(out, "alliance"),
            HistoricalFriend(_, true) => push(out, "add_historical_friend"),
            HistoricalFriend(_, false) => push(out, "remove_historical_friend"),
            AddFavors { .. } => push(out, "add_favors"),
            AddTrust { .. } => push(out, "add_trust"),
            JoinWarsOf { side, .. } => push(
                out,
                match side {
                    WarSide::Attacker => "join_all_offensive_wars_of",
                    WarSide::Defender => "join_all_defensive_wars_of",
                },
            ),
            WhitePeace(_) => push(out, "white_peace"),
            ForceCreateMarriage(_) => push(out, "force_create_marriage"),
            CreateVassal(_) => push(out, "create_vassal"),
            CreateSubject { .. } => push(out, "create_subject"),
            ChangeSubjectType { .. } => push(out, "change_subject_type"),
            CreateUnion(_) => push(out, "create_union"),
            GrantIndependence | GrantIndependenceKeepingLiberty => push(out, "grant_independence"),
            AddTruce(_) => push(out, "add_truce"),
            AddTechnology(_, _) => push(out, "add_technology"),
            AddSailors(_) => push(out, "add_sailors"),
            AddYearlySailors(_) => push(out, "add_yearly_sailors"),
            AddClaim(_) => push(out, "add_claim"),
            AddPermanentClaim(_) => push(out, "add_permanent_claim"),
            RemoveClaim(_) => push(out, "remove_claim"),
            AddCore(_) => push(out, "add_core"),
            RemoveCore(_) => push(out, "remove_core"),
            ChangeReligion(_) => push(out, "change_religion"),
            ChangeReligionScoped(_) => push(out, "change_religion"),
            ChurchAspect(action) => push(out, action.key()),
            AddFaithResource { kind, .. } => push(out, faith_effect_key(*kind)),
            ChangePrimaryCulture(_) => push(out, "change_primary_culture"),
            AddAcceptedCulture(_) => push(out, "add_accepted_culture"),
            AddOpinion { .. } => push(out, "add_opinion"),
            AddNamedOpinion { reverse, .. } => push(
                out,
                if *reverse {
                    "reverse_add_opinion"
                } else {
                    "add_opinion"
                },
            ),
            AddBaseTax(_) => push(out, "add_base_tax"),
            AddInstitutionEmbracement { .. } => push(out, "add_institution_embracement"),
            AddBaseProduction(_) => push(out, "add_base_production"),
            AddBaseManpower(_) => push(out, "add_base_manpower"),
            AddLocalAutonomy(_) => push(out, "add_local_autonomy"),
            ChangeCulture(_) => push(out, "change_culture"),
            AddBuilding(_) => push(out, "add_building"),
            RemoveBuilding(_) => push(out, "remove_building"),
            CedeProvince(_) => push(out, "cede_province"),
            ScheduleEvent { .. } => push(out, "schedule_event"),
            AddGovernmentReform(_) => push(out, "add_government_reform"),
            RemoveGovernmentReform(_) => push(out, "remove_government_reform"),
            ChangeGovernment(_) => push(out, "change_government"),
            ChangeGovernmentReformProgress(_) => push(out, "change_government_reform_progress"),
            UnlockGovernmentReform(_) => push(out, "unlock_government_reform"),
            InvalidGovernmentEffect(_) => push(out, "invalid_government_effect"),
            InvalidFaithEffect(_) => push(out, "invalid_faith_effect"),
            GovernmentPowerChange { .. } => push(out, "government_power_change"),
            AddLocalAutonomyNoAuthorityEffect(_) => {
                push(out, "add_local_autonomy_no_authority_effect")
            }
            ScriptDescription(_) | PreviewEffects(_) => {}
        }
    }

    /// 效果树中隐式扣除国家资源而声明未给出 `cost_type`/`cost` 的原因键。
    pub fn undeclared_cost_key(&self) -> Option<&'static str> {
        use EffectStmt::*;
        match self {
            Scope(_, body) => body.iter().find_map(EffectStmt::undeclared_cost_key),
            If {
                branches,
                otherwise,
            } => branches
                .iter()
                .flat_map(|(_, body)| body.iter())
                .chain(otherwise.iter())
                .find_map(EffectStmt::undeclared_cost_key),
            Random { body, .. }
            | While { body, .. }
            | Iterate { body, .. }
            | GeoEffect { body, .. }
            | EveryProvince { body, .. }
            | EveryOwnedProvince { body, .. }
            | RandomOwnedProvince { body, .. }
            | EveryCountry { body, .. }
            | RandomCountry { body, .. }
            | EveryNeighborCountry { body, .. }
            | EveryNeighborProvince { body, .. }
            | EverySubjectCountry { body, .. }
            | RelatedCountries { body, .. }
            | EveryElector { body, .. } => body.iter().find_map(EffectStmt::undeclared_cost_key),
            RandomList(items) => items
                .iter()
                .flat_map(|(_, body)| body.iter())
                .find_map(EffectStmt::undeclared_cost_key),
            AddTreasury(value) if *value < 0 => Some("add_treasury"),
            AddYearsOfIncome(years) if *years < 0 => Some("add_years_of_income"),
            AddAdmPower(value) if *value < 0 => Some("add_adm_power"),
            AddDipPower(value) if *value < 0 => Some("add_dip_power"),
            AddMilPower(value) if *value < 0 => Some("add_mil_power"),
            MonarchPowerCost(kind, value) if *value > 0 => Some(monarch_power_cost_key(*kind)),
            AddStability(value) if *value < 0 => Some("add_stability"),
            AddPrestige(value) if *value < 0 => Some("add_prestige"),
            AddArmyTradition(value) if *value < Money::ZERO => Some("add_army_tradition"),
            AddNavyTradition(value) if *value < Money::ZERO => Some("add_navy_tradition"),
            AddArmyProfessionalism(value) if *value < Money::ZERO => {
                Some("add_army_professionalism")
            }
            AddLegitimacy(value) if *value < 0 => Some("add_legitimacy"),
            AddSubjectsDevelopmentDucats(value) if *value < 0 => {
                Some("add_subjects_development_ducats")
            }
            AddSubjectsDevelopmentManpower(value) if *value < 0 => {
                Some("add_subjects_development_manpower")
            }
            AddManpower(value) if *value < 0 => Some("add_manpower"),
            AddYearlyManpower(value) if *value < 0 => Some("add_yearly_manpower"),
            AddSailors(value) if *value < 0 => Some("add_sailors"),
            AddYearlySailors(value) if *value < 0 => Some("add_yearly_sailors"),
            ChangeGovernmentReformProgress(value) if *value < 0 => {
                Some("change_government_reform_progress")
            }
            AddFaithResource { kind, delta_micro } if *delta_micro < 0 => {
                Some(faith_effect_key(*kind))
            }
            GovernmentPowerChange { change, .. } => match change {
                PowerChange::SpendMilli(cost) if *cost > 0 => Some("government_power_spend"),
                PowerChange::AddMilli(delta) | PowerChange::AddUnscaledMilli(delta)
                    if *delta < 0 =>
                {
                    Some("government_power_deduction")
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// 递归收集效果树引用的定时事件 ID，供外部费用预检继续展开。
    pub fn collect_scheduled_event_ids(&self, out: &mut Vec<String>) {
        use EffectStmt::*;
        match self {
            ScheduleEvent { id, .. } => out.push(id.clone()),
            Scope(_, body) => {
                for effect in body {
                    effect.collect_scheduled_event_ids(out);
                }
            }
            If {
                branches,
                otherwise,
            } => {
                for (_, body) in branches {
                    for effect in body {
                        effect.collect_scheduled_event_ids(out);
                    }
                }
                for effect in otherwise {
                    effect.collect_scheduled_event_ids(out);
                }
            }
            Random { body, .. }
            | While { body, .. }
            | Iterate { body, .. }
            | GeoEffect { body, .. }
            | EveryProvince { body, .. }
            | EveryOwnedProvince { body, .. }
            | RandomOwnedProvince { body, .. }
            | EveryCountry { body, .. }
            | RandomCountry { body, .. }
            | EveryNeighborCountry { body, .. }
            | EveryNeighborProvince { body, .. }
            | EverySubjectCountry { body, .. }
            | RelatedCountries { body, .. }
            | EveryElector { body, .. } => {
                for effect in body {
                    effect.collect_scheduled_event_ids(out);
                }
            }
            RandomList(items) => {
                for (_, body) in items {
                    for effect in body {
                        effect.collect_scheduled_event_ids(out);
                    }
                }
            }
            _ => {}
        }
    }

    /// 效果树中首个负向信仰资源扣减的脚本键，用于识别未声明的混合支付。
    pub fn faith_deduction_key(&self) -> Option<&'static str> {
        use EffectStmt::*;
        match self {
            Scope(_, body) => body.iter().find_map(Self::faith_deduction_key),
            If {
                branches,
                otherwise,
            } => branches
                .iter()
                .flat_map(|(_, body)| body.iter())
                .chain(otherwise.iter())
                .find_map(Self::faith_deduction_key),
            Random { body, .. }
            | While { body, .. }
            | Iterate { body, .. }
            | GeoEffect { body, .. }
            | EveryProvince { body, .. }
            | EveryOwnedProvince { body, .. }
            | RandomOwnedProvince { body, .. }
            | EveryCountry { body, .. }
            | RandomCountry { body, .. }
            | EveryNeighborCountry { body, .. }
            | EveryNeighborProvince { body, .. }
            | EverySubjectCountry { body, .. }
            | RelatedCountries { body, .. }
            | EveryElector { body, .. } => body.iter().find_map(Self::faith_deduction_key),
            RandomList(items) => items
                .iter()
                .flat_map(|(_, body)| body.iter())
                .find_map(Self::faith_deduction_key),
            AddFaithResource { kind, delta_micro } if *delta_micro < 0 => {
                Some(faith_effect_key(*kind))
            }
            _ => None,
        }
    }

    /// 效果树是否直接或嵌套引用了本期新增的信仰词法。
    pub fn references_faith_lexeme(&self) -> bool {
        use EffectStmt::*;
        match self {
            ChurchAspect(_)
            | AddPatriarchAuthority(_)
            | AddFaithResource { .. }
            | AddIsolationism(_)
            | AddDoom(_)
            | ChangeReligion(_)
            | ChangeReligionScoped(_)
            | InvalidFaithEffect(_) => true,
            Scope(_, body) => body.iter().any(Self::references_faith_lexeme),
            If {
                branches,
                otherwise,
            } => {
                branches.iter().any(|(limit, body)| {
                    limit.references_faith_lexeme()
                        || body.iter().any(Self::references_faith_lexeme)
                }) || otherwise.iter().any(Self::references_faith_lexeme)
            }
            Random { body, .. }
            | While { body, .. }
            | Iterate { body, .. }
            | GeoEffect { body, .. }
            | EveryProvince { body, .. }
            | EveryOwnedProvince { body, .. }
            | RandomOwnedProvince { body, .. }
            | EveryCountry { body, .. }
            | RandomCountry { body, .. }
            | EveryNeighborCountry { body, .. }
            | EveryNeighborProvince { body, .. }
            | EverySubjectCountry { body, .. }
            | RelatedCountries { body, .. }
            | EveryElector { body, .. } => body.iter().any(Self::references_faith_lexeme),
            RandomList(items) => items.iter().any(|(weights, body)| {
                weights
                    .modifiers
                    .iter()
                    .any(|factor| factor.trigger.references_faith_lexeme())
                    || body.iter().any(Self::references_faith_lexeme)
            }),
            _ => false,
        }
    }
}

impl TriggerExpr {
    /// 触发树是否直接或嵌套引用了本期新增的信仰词法。
    pub fn references_faith_lexeme(&self) -> bool {
        use TriggerExpr::*;
        match self {
            HasAspect(..) | AspectCount(_) | UsesFaithResource(_) | HasActiveFervor(_)
            | IsReformationCenter | UsesDoom => true,
            Compare(Metric::FaithResource(_) | Metric::Isolationism | Metric::Doom, ..) => true,
            And(terms) | Or(terms) => terms.iter().any(Self::references_faith_lexeme),
            FirstMatch(arms) => arms
                .iter()
                .any(|(a, b)| a.references_faith_lexeme() || b.references_faith_lexeme()),
            Not(inner) => inner.references_faith_lexeme(),
            TriggerIf { limit, body } => {
                limit.references_faith_lexeme() || body.references_faith_lexeme()
            }
            Scope(_, inner)
            | ScriptDescription(_, inner)
            | HiddenTrigger(inner)
            | GeoScope { body: inner, .. }
            | CountOwned { body: inner, .. }
            | NumOfOwnedProvincesWith { body: inner, .. }
            | InstitutionOrigin(_, inner)
            | AnyElector(inner)
            | AllStateProvince(inner)
            | AllSubjectCountry(inner)
            | AnyActiveTradeNode(inner)
            | AllTradeNode(inner)
            | AnyCountryActiveInNode(inner)
            | AnyTradeNodeMemberProvince(inner)
            | AllTradeNodeMemberProvince(inner)
            | AnyOwnedProvince(inner)
            | AllOwnedProvince(inner)
            | AnyCountry(inner)
            | AllCountry(inner)
            | AnyKnownCountry(inner)
            | AnyAlly(inner)
            | AnyProvince(inner)
            | AnyNeighborCountry(inner)
            | AllNeighborCountry(inner)
            | AnyNeighborProvince(inner)
            | AnyRivalCountry(inner)
            | AllRivalCountry(inner)
            | AnyEnemyCountry(inner)
            | AnyWarEnemyCountry(inner)
            | AnySubjectCountry(inner)
            | AnyFriendlyCoastBorderProvince(inner) => inner.references_faith_lexeme(),
            CalcTrueIf { terms, .. } => terms.iter().any(Self::references_faith_lexeme),
            _ => false,
        }
    }

    /// 触发树（含嵌套作用域与条件）是否读取政策启用状态。
    pub fn references_policy_lexeme(&self) -> bool {
        self.references_domestic_lexeme::<false>()
    }

    pub(crate) fn references_domestic_lexeme<const INCLUDE_PARLIAMENT: bool>(&self) -> bool {
        use TriggerExpr::*;
        match self {
            HasActivePolicy(_) => true,
            CelestialReformPassed(_)
            | Compare(Metric::CelestialReformCount, ..)
            | IsEmperorOfChina
            | UsesMeritocracy
            | HasOwnerCulture
            | HasOwnerAcceptedCulture
            | Compare(Metric::ImperialMandate | Metric::Meritocracy | Metric::Corruption, ..)
            | HasActiveDebate
            | CurrentDebate(_)
            | HasSeatInParliament
            | Compare(Metric::CurrentSizeOfParliament, ..) => INCLUDE_PARLIAMENT,
            And(terms) | Or(terms) => terms
                .iter()
                .any(Self::references_domestic_lexeme::<INCLUDE_PARLIAMENT>),
            FirstMatch(arms) => arms.iter().any(|(a, b)| {
                a.references_domestic_lexeme::<INCLUDE_PARLIAMENT>()
                    || b.references_domestic_lexeme::<INCLUDE_PARLIAMENT>()
            }),
            Not(inner) => inner.references_domestic_lexeme::<INCLUDE_PARLIAMENT>(),
            TriggerIf { limit, body } => {
                limit.references_domestic_lexeme::<INCLUDE_PARLIAMENT>()
                    || body.references_domestic_lexeme::<INCLUDE_PARLIAMENT>()
            }
            Scope(_, inner)
            | ScriptDescription(_, inner)
            | HiddenTrigger(inner)
            | GeoScope { body: inner, .. }
            | CountOwned { body: inner, .. }
            | NumOfOwnedProvincesWith { body: inner, .. }
            | InstitutionOrigin(_, inner)
            | AnyElector(inner)
            | AllStateProvince(inner)
            | AllSubjectCountry(inner)
            | AnyActiveTradeNode(inner)
            | AllTradeNode(inner)
            | AnyCountryActiveInNode(inner)
            | AnyTradeNodeMemberProvince(inner)
            | AllTradeNodeMemberProvince(inner)
            | AnyOwnedProvince(inner)
            | AllOwnedProvince(inner)
            | AnyCountry(inner)
            | AllCountry(inner)
            | AnyKnownCountry(inner)
            | AnyAlly(inner)
            | AnyProvince(inner)
            | AnyNeighborCountry(inner)
            | AllNeighborCountry(inner)
            | AnyNeighborProvince(inner)
            | AnyRivalCountry(inner)
            | AllRivalCountry(inner)
            | AnyEnemyCountry(inner)
            | AnyWarEnemyCountry(inner)
            | AnySubjectCountry(inner)
            | AnyFriendlyCoastBorderProvince(inner) => {
                inner.references_domestic_lexeme::<INCLUDE_PARLIAMENT>()
            }
            CalcTrueIf { terms, .. } => terms
                .iter()
                .any(Self::references_domestic_lexeme::<INCLUDE_PARLIAMENT>),
            _ => false,
        }
    }

    /// 按出现顺序收集触发树中引用的政策 ID（含嵌套作用域与条件）。
    pub fn collect_policy_ids(&self, out: &mut Vec<String>) {
        use TriggerExpr::*;
        match self {
            HasActivePolicy(id) => out.push(id.clone()),
            And(terms) | Or(terms) => {
                for term in terms {
                    term.collect_policy_ids(out);
                }
            }
            FirstMatch(arms) => {
                for (limit, body) in arms {
                    limit.collect_policy_ids(out);
                    body.collect_policy_ids(out);
                }
            }
            Not(inner) => inner.collect_policy_ids(out),
            TriggerIf { limit, body } => {
                limit.collect_policy_ids(out);
                body.collect_policy_ids(out);
            }
            Scope(_, inner)
            | ScriptDescription(_, inner)
            | HiddenTrigger(inner)
            | GeoScope { body: inner, .. }
            | CountOwned { body: inner, .. }
            | NumOfOwnedProvincesWith { body: inner, .. }
            | InstitutionOrigin(_, inner)
            | AnyElector(inner)
            | AllStateProvince(inner)
            | AllSubjectCountry(inner)
            | AnyActiveTradeNode(inner)
            | AllTradeNode(inner)
            | AnyCountryActiveInNode(inner)
            | AnyTradeNodeMemberProvince(inner)
            | AllTradeNodeMemberProvince(inner)
            | AnyOwnedProvince(inner)
            | AllOwnedProvince(inner)
            | AnyCountry(inner)
            | AllCountry(inner)
            | AnyKnownCountry(inner)
            | AnyAlly(inner)
            | AnyProvince(inner)
            | AnyNeighborCountry(inner)
            | AllNeighborCountry(inner)
            | AnyNeighborProvince(inner)
            | AnyRivalCountry(inner)
            | AllRivalCountry(inner)
            | AnyEnemyCountry(inner)
            | AnyWarEnemyCountry(inner)
            | AnySubjectCountry(inner)
            | AnyFriendlyCoastBorderProvince(inner) => inner.collect_policy_ids(out),
            CalcTrueIf { terms, .. } => {
                for term in terms {
                    term.collect_policy_ids(out);
                }
            }
            _ => {}
        }
    }

    /// 触发树中无条件未知、无法求值的触发词法标记；用于效果树伴随写扫描。
    pub fn unsupported_trigger_keys(&self, out: &mut Vec<String>) {
        use TriggerExpr::*;
        match self {
            Unsupported => out.push("unsupported_trigger".into()),
            And(terms) | Or(terms) => {
                for term in terms {
                    term.unsupported_trigger_keys(out);
                }
            }
            FirstMatch(arms) => {
                for (limit, body) in arms {
                    limit.unsupported_trigger_keys(out);
                    body.unsupported_trigger_keys(out);
                }
            }
            Not(inner) => inner.unsupported_trigger_keys(out),
            TriggerIf { limit, body } => {
                limit.unsupported_trigger_keys(out);
                body.unsupported_trigger_keys(out);
            }
            Scope(_, inner)
            | ScriptDescription(_, inner)
            | HiddenTrigger(inner)
            | GeoScope { body: inner, .. }
            | CountOwned { body: inner, .. }
            | NumOfOwnedProvincesWith { body: inner, .. }
            | InstitutionOrigin(_, inner)
            | AnyElector(inner)
            | AllStateProvince(inner)
            | AllSubjectCountry(inner)
            | AnyActiveTradeNode(inner)
            | AllTradeNode(inner)
            | AnyCountryActiveInNode(inner)
            | AnyTradeNodeMemberProvince(inner)
            | AllTradeNodeMemberProvince(inner)
            | AnyOwnedProvince(inner)
            | AllOwnedProvince(inner)
            | AnyCountry(inner)
            | AllCountry(inner)
            | AnyKnownCountry(inner)
            | AnyAlly(inner)
            | AnyProvince(inner)
            | AnyNeighborCountry(inner)
            | AllNeighborCountry(inner)
            | AnyNeighborProvince(inner)
            | AnyRivalCountry(inner)
            | AllRivalCountry(inner)
            | AnyEnemyCountry(inner)
            | AnyWarEnemyCountry(inner)
            | AnySubjectCountry(inner)
            | AnyFriendlyCoastBorderProvince(inner) => inner.unsupported_trigger_keys(out),
            CalcTrueIf { terms, .. } => {
                for term in terms {
                    term.unsupported_trigger_keys(out);
                }
            }
            _ => {}
        }
    }
}

/// 效果树内引用的政府对象，供离线校验。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GovernmentEffectRef {
    AddReform(String),
    RemoveReform(String),
    UnlockReform(String),
    ChangeGovernment(String),
    GovernmentPower {
        mechanic_id: String,
        power_id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ModifierDef {
    pub id: String,
    pub values: BTreeMap<ModifierKey, ModifierValue>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub power_values: Vec<PowerModifierValue>,
    /// 当前普通修正键集未映射的键；仅作为数值覆盖缺口，不伪造数值。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsupported_keys: Vec<String>,
    /// 已知键但数值格式非法；引用该修正的动作必须硬阻断。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub invalid_keys: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct DecisionDef {
    pub id: String,
    pub title_key: String,
    pub desc_key: String,
    pub major: bool,
    pub potential: TriggerExpr,
    pub allow: TriggerExpr,
    pub effect: Vec<EffectStmt>,
    pub ai_will_do: WeightSpec,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct EventDef {
    pub id: String,
    pub kind: ScopeKind,
    pub title_key: String,
    pub desc_key: String,
    pub picture_key: Option<String>,
    pub trigger: TriggerExpr,
    pub mtth: Option<MtthSpec>,
    pub is_triggered_only: bool,
    pub fire_only_once: bool,
    pub hidden: bool,
    pub immediate: Vec<EffectStmt>,
    pub options: Vec<EventOptionDef>,
    pub after: Vec<EffectStmt>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct EventOptionDef {
    pub label_key: String,
    pub trigger: TriggerExpr,
    pub ai_chance: WeightSpec,
    pub effect: Vec<EffectStmt>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct FrameRule {
    pub number: u32,
    pub trigger: TriggerExpr,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct CustomGuiDef {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub frames: Vec<FrameRule>,
    pub widget_name: String,
    pub kind: ScopeKind,
    pub label_key: Option<String>,
    pub hint_key: Option<String>,
    pub picture_key: Option<String>,
    pub visible: TriggerExpr,
    pub enabled: TriggerExpr,
    pub effect: Vec<EffectStmt>,
}

impl EventDef {
    /// 事件定义是否消费或写入本期新增的信仰词法（不含旧脚本的已知未支持伴随词）。
    pub fn references_faith_lexeme(&self) -> bool {
        self.trigger.references_faith_lexeme()
            || self.mtth.as_ref().is_some_and(|mtth| {
                mtth.modifiers
                    .iter()
                    .any(|factor| factor.trigger.references_faith_lexeme())
            })
            || self
                .immediate
                .iter()
                .any(EffectStmt::references_faith_lexeme)
            || self.after.iter().any(EffectStmt::references_faith_lexeme)
            || self.options.iter().any(|option| {
                option.trigger.references_faith_lexeme()
                    || option
                        .effect
                        .iter()
                        .any(EffectStmt::references_faith_lexeme)
            })
    }

    /// 事件定义是否读取政策启用状态（触发、权重、选项或效果内嵌条件）。
    pub fn references_policy_lexeme(&self) -> bool {
        self.references_domestic_lexeme::<false>()
    }

    pub(crate) fn references_domestic_lexeme<const INCLUDE_PARLIAMENT: bool>(&self) -> bool {
        self.trigger
            .references_domestic_lexeme::<INCLUDE_PARLIAMENT>()
            || self.mtth.as_ref().is_some_and(|mtth| {
                mtth.modifiers.iter().any(|factor| {
                    factor
                        .trigger
                        .references_domestic_lexeme::<INCLUDE_PARLIAMENT>()
                })
            })
            || self
                .immediate
                .iter()
                .any(EffectStmt::references_domestic_lexeme::<INCLUDE_PARLIAMENT>)
            || self
                .after
                .iter()
                .any(EffectStmt::references_domestic_lexeme::<INCLUDE_PARLIAMENT>)
            || self.options.iter().any(|option| {
                option
                    .trigger
                    .references_domestic_lexeme::<INCLUDE_PARLIAMENT>()
                    || option
                        .effect
                        .iter()
                        .any(EffectStmt::references_domestic_lexeme::<INCLUDE_PARLIAMENT>)
            })
    }
}

impl DecisionDef {
    /// 决议定义是否消费或写入本期新增的信仰词法。
    pub fn references_faith_lexeme(&self) -> bool {
        self.potential.references_faith_lexeme()
            || self.allow.references_faith_lexeme()
            || self.effect.iter().any(EffectStmt::references_faith_lexeme)
    }

    /// 决议定义是否读取政策启用状态。
    pub fn references_policy_lexeme(&self) -> bool {
        self.references_domestic_lexeme::<false>()
    }

    pub(crate) fn references_domestic_lexeme<const INCLUDE_PARLIAMENT: bool>(&self) -> bool {
        self.potential
            .references_domestic_lexeme::<INCLUDE_PARLIAMENT>()
            || self
                .allow
                .references_domestic_lexeme::<INCLUDE_PARLIAMENT>()
            || self
                .effect
                .iter()
                .any(EffectStmt::references_domestic_lexeme::<INCLUDE_PARLIAMENT>)
    }
}

impl CustomGuiDef {
    /// 自定义 GUI 动作是否消费或写入本期新增的信仰词法。
    pub fn references_faith_lexeme(&self) -> bool {
        self.visible.references_faith_lexeme()
            || self.enabled.references_faith_lexeme()
            || self.effect.iter().any(EffectStmt::references_faith_lexeme)
    }

    /// 自定义 GUI 动作是否读取政策启用状态。
    pub fn references_policy_lexeme(&self) -> bool {
        self.references_domestic_lexeme::<false>()
    }

    pub(crate) fn references_domestic_lexeme<const INCLUDE_PARLIAMENT: bool>(&self) -> bool {
        self.visible
            .references_domestic_lexeme::<INCLUDE_PARLIAMENT>()
            || self
                .enabled
                .references_domestic_lexeme::<INCLUDE_PARLIAMENT>()
            || self
                .effect
                .iter()
                .any(EffectStmt::references_domestic_lexeme::<INCLUDE_PARLIAMENT>)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TributaryRules {
    pub voluntary: bool,
    pub overlord: Option<TriggerExpr>,
    pub broke_free: Option<crate::OpinionModifier>,
    pub abandoned: Option<crate::OpinionModifier>,
    pub decline_trust: Option<i32>,
    pub break_stability: Option<i8>,
    pub truce_years: Option<u32>,
    pub cooldown_months: Option<u32>,
    pub acceptance_per_dev: Option<crate::Money>,
    pub empire_factor: Option<i32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LandRules {
    pub control_yearly: Option<crate::Money>,
    pub passive_yearly: Option<crate::Money>,
    pub occupied_monthly: Option<crate::Money>,
    pub siege_monthly: Option<crate::Money>,
    pub increase_size: Option<crate::Money>,
    pub decline_monthly: Option<crate::Money>,
}

/// 国家资源的实时缩放依据。内容层负责把静态段绑定到对应事实。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CountryPowerBasis {
    ReligiousUnity,
    DefenderOfFaith,
    ToleranceOwn,
    TradeLeagueMembers,
    AverageAutonomy,
    InverseAverageAutonomy,
    AverageSubjectLibertyDesire,
    InverseOverseasSubjectLibertyDesire,
    OverlordBenefit,
    OtherGroupProvinces,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptCatalog {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monarch_skill_bounds: Option<[u32; 2]>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub country_colors: BTreeMap<String, [u8; 3]>,
    #[serde(default, skip_serializing_if = "crate::mercenaries::Catalog::is_empty")]
    pub mercenaries: crate::mercenaries::Catalog,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub on_actions: BTreeMap<String, Vec<super::HookAction>>,
    /// Owned-area add-or-extend clause of the pasha removal hook.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pasha_removal: Option<(String, u32)>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub diplomatic_action_scripts: BTreeMap<String, super::DiplomaticActionScript>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub scripted_diplomatic_actions: BTreeMap<String, super::ScriptedDiplomaticAction>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub scripted_peace_treaties: BTreeMap<String, super::ScriptedPeaceTreaty>,
    #[serde(default)]
    pub tributary_rules: TributaryRules,
    #[serde(default)]
    pub four_year_events: Vec<(u64, String)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gain_great_power: Vec<EffectStmt>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lose_great_power: Vec<EffectStmt>,
    #[serde(default)]
    pub ruler_personalities: crate::court::Personalities,
    #[serde(default)]
    pub leader_traits: crate::leaders::LeaderTraits,
    pub enabled_dlcs: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub known_dlcs: BTreeSet<String>,
    pub modifiers: BTreeMap<String, ModifierDef>,
    /// 事件修正中的 religion = yes 用于展示改变国教时移除的条件。
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub religious_modifiers: BTreeSet<String>,
    pub decisions: BTreeMap<String, DecisionDef>,
    /// 决议条幅的脚本 RGB（0–255）；缺省颜色按普通、重要决议区分。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub decision_colors: BTreeMap<String, [u8; 3]>,
    pub events: BTreeMap<String, EventDef>,
    pub custom_guis: BTreeMap<String, CustomGuiDef>,
    #[serde(default)]
    pub government_rules: crate::GovernmentRules,
    /// 同名跨目录冲突的修正名；保留既有事件定义并阻断歧义动作。
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub ambiguous_modifiers: BTreeSet<String>,
    /// 在未接入来源目录中发现非零值的生成资源修正键；对应被动族不得结算。
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub uncovered_power_modifier_keys: BTreeSet<String>,
    /// 有效但未绑定的静态来源，按生成键列出段名，区分全局抑制和独立衰减。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub unverified_static_power_sources: BTreeMap<String, BTreeSet<String>>,
    /// 只有已核对但尚未模拟的外围来源，独立的账户仍可结算。
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub partial_monthly_keys: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub modernization_advisors: BTreeMap<String, i64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub culture_permits: BTreeMap<String, BTreeSet<crate::ModifierKey>>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub port_permits: BTreeSet<crate::ModifierKey>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub blood_advisors: BTreeMap<String, (String, i64)>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub persian_advisors: BTreeMap<String, i64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub trade_advisors: BTreeMap<String, (String, i64)>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub trade_privileges: BTreeMap<String, (String, i64)>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub modernization_privileges: BTreeMap<String, Vec<crate::PowerModifierValue>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub faction_effects: BTreeMap<String, Vec<(crate::ModifierKey, crate::ModifierValue)>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub political_rates: BTreeMap<String, BTreeMap<String, crate::Money>>,
    /// Key of the political rate block whose basis is the active privateering fleet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub privateering_source: Option<String>,
    /// 实际来自静态目录的传统段。只声明同名事件修正不会自动激活。
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub tradition_modifiers: BTreeSet<String>,
    /// 国家静态资源段，不含省级混合段和同名事件。
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub country_power_modifiers: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub country_power_bases: BTreeMap<String, CountryPowerBasis>,
    // 装配报告只含路径、来源序号与诊断，不进入内容序列化或指纹。
    #[serde(skip)]
    pub government_report: crate::GovernmentAssemblyReport,
    /// 信仰资源声明、静态参数、静态收入/被动分量与热忱焦点。
    #[serde(default)]
    pub faith_rules: crate::FaithResourceRules,
    // 信仰装配报告只含来源、覆盖、引用与缺口，不进入内容序列化或指纹。
    #[serde(skip)]
    pub faith_report: crate::FaithAssemblyReport,
    /// 国家政策声明、静态参数与支持性；只读声明，不含运行态。
    #[serde(default)]
    pub policy_rules: crate::PolicyRules,
    // 政策装配报告只含来源、覆盖、参数、引用与缺口，不进入内容序列化或指纹。
    #[serde(skip)]
    pub policy_report: crate::PolicyAssemblyReport,
    #[serde(default)]
    pub parliament_rules: crate::ParliamentRules,
    #[serde(skip)]
    pub parliament_report: crate::ParliamentAssemblyReport,
    #[serde(default)]
    pub celestial_rules: crate::CelestialRules,
    #[serde(default)]
    pub land_rules: LandRules,
    #[serde(skip)]
    pub celestial_report: crate::CelestialAssemblyReport,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Selection {
    EveryCore,
    EveryKnown,
    RandomKnown,
    RandomNeighborCountry,
    RandomNeighborProvince,
    RandomSubject,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum GeoKind {
    Area,
    Region,
    Superregion,
    Continent,
    ColonialRegion,
}

/// 脚本对象静态支持性缺口的稳定分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScriptSupportCode {
    UnsupportedTrigger,
    UnsupportedEffect,
    UnsupportedFaithEffect,
    InvalidFaithEffect,
    InvalidEffect,
    UnknownTriggerReference,
    UnsupportedAi,
    UnknownModifier,
    AmbiguousModifier,
    InvalidModifier,
    EmptyModifier,
    ModifierCoverage,
    UnknownEvent,
    EventKindMismatch,
    CyclicEvent,
    UnknownReference,
    UnknownFocus,
    UnsupportedReligionTarget,
    BudgetExceeded,
}

impl ScriptSupportCode {
    /// 仅数值覆盖缺口不阻断执行；其余缺口都必须阻断对应写链或条件。
    pub fn is_blocking(self) -> bool {
        !matches!(self, Self::ModifierCoverage | Self::UnsupportedAi)
    }
}

/// 缺口所在的脚本部件。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScriptSection {
    Trigger,
    Potential,
    Allow,
    Immediate,
    After,
    OptionTrigger(usize),
    OptionEffect(usize),
    CustomGuiVisible,
    CustomGuiEnabled,
    CustomGuiEffect,
    NestedEvent,
}

/// 一条可定位到事件/决议/选项/嵌套事件路径的支持性缺口。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptSupportGap {
    pub code: ScriptSupportCode,
    pub section: ScriptSection,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// 效果树中出现的信仰写动作摘要。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaithWriteRef {
    AdjustIsolationism(i32),
    Aspect(crate::AspectChange),
    Adjust {
        kind: FaithResourceKind,
        delta_micro: i64,
    },
    ChangeReligion(String),
    ChangeReligionScoped(ScopeRef),
    Unsupported(String),
    Invalid(String),
}

/// 单个效果树的静态支持性结果；包含可定位缺口与写集合。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScriptTreeAudit {
    pub gaps: Vec<ScriptSupportGap>,
    pub unsupported_effects: Vec<String>,
    pub faith_writes: Vec<FaithWriteRef>,
    pub scheduled_events: BTreeSet<String>,
}

impl ScriptTreeAudit {
    pub fn is_supported(&self) -> bool {
        !self.gaps.iter().any(|gap| gap.code.is_blocking())
    }

    pub fn first_block(&self) -> Option<ScriptSupportCode> {
        self.gaps
            .iter()
            .find(|gap| gap.code.is_blocking())
            .map(|gap| gap.code)
    }

    pub fn has_faith_write(&self) -> bool {
        !self.faith_writes.is_empty()
    }

    /// 是否包含本期新词法或新写法产生的信仰写入口；旧脚本的已知未支持词不计入。
    pub fn has_faith_lexeme_write(&self) -> bool {
        self.faith_writes
            .iter()
            .any(|write| !matches!(write, FaithWriteRef::Unsupported(_)))
    }

    pub fn has_unsupported_faith_write(&self) -> bool {
        self.faith_writes.iter().any(|write| {
            matches!(
                write,
                FaithWriteRef::Unsupported(_) | FaithWriteRef::Invalid(_)
            )
        })
    }
}

/// 单个事件选项的静态可用性与效果支持性。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventOptionScriptAudit {
    pub index: usize,
    pub trigger_support: TriggerSupport,
    pub trigger_gaps: Vec<ScriptSupportGap>,
    /// 触发条件不能被静态证明为恒假。
    pub statically_available: bool,
    pub effect: ScriptTreeAudit,
    /// AI 权重条件中的非阻断缺口（不影响玩家选项合法性）。
    pub ai_gaps: Vec<ScriptSupportGap>,
}

impl EventOptionScriptAudit {
    /// 触发条件静态干净、未被证明恒假且选项效果写链完整时可执行。
    pub fn executable(&self) -> bool {
        self.trigger_support == TriggerSupport::Clean
            && !self.trigger_gaps.iter().any(|gap| gap.code.is_blocking())
            && self.statically_available
            && self.effect.is_supported()
    }
}

/// 事件的完整静态审计结果，供派发、合法选项与待选掩码共用。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventScriptAudit {
    pub id: String,
    pub trigger_support: TriggerSupport,
    pub trigger_gaps: Vec<ScriptSupportGap>,
    pub reads_faith_trigger: bool,
    pub immediate: ScriptTreeAudit,
    pub after: ScriptTreeAudit,
    pub options: Vec<EventOptionScriptAudit>,
}

impl EventScriptAudit {
    pub fn trigger_clean(&self) -> bool {
        self.trigger_support == TriggerSupport::Clean
            && !self.trigger_gaps.iter().any(|gap| gap.code.is_blocking())
    }

    /// 合法选项的静态掩码；`after` 写链不完整时与现有执行路径一致地全部禁用。
    pub fn option_mask(&self) -> Vec<bool> {
        let after_ok = self.after.is_supported();
        self.options
            .iter()
            .map(|option| after_ok && option.executable())
            .collect()
    }

    pub fn legal_option_indices(&self) -> Vec<usize> {
        let mask = self.option_mask();
        self.options
            .iter()
            .filter(|option| mask.get(option.index).copied().unwrap_or(false))
            .map(|option| option.index)
            .collect()
    }

    pub fn has_executable_option(&self) -> bool {
        !self.legal_option_indices().is_empty()
    }

    /// 有选项的事件所有选项都坏时不得视作合法派发。
    pub fn all_options_blocked(&self) -> bool {
        !self.options.is_empty() && !self.has_executable_option()
    }

    /// 静态可派发：触发条件干净、immediate/after 完整，且无选项或至少存在一个合法选项。
    pub fn is_supported(&self) -> bool {
        self.trigger_clean()
            && self.immediate.is_supported()
            && self.after.is_supported()
            && (self.options.is_empty() || self.has_executable_option())
    }

    /// 供索引与派发预检共用的别名，语义与 `is_supported` 相同。
    pub fn dispatchable(&self) -> bool {
        self.is_supported()
    }
}

/// 决议的完整静态审计结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecisionScriptAudit {
    pub id: String,
    pub potential_support: TriggerSupport,
    pub potential_gaps: Vec<ScriptSupportGap>,
    pub allow_support: TriggerSupport,
    pub allow_gaps: Vec<ScriptSupportGap>,
    pub reads_faith_trigger: bool,
    pub effect: ScriptTreeAudit,
    /// AI 权重条件中的非阻断缺口。
    pub ai_gaps: Vec<ScriptSupportGap>,
}

impl DecisionScriptAudit {
    fn trigger_clean(support: TriggerSupport, gaps: &[ScriptSupportGap]) -> bool {
        support == TriggerSupport::Clean && !gaps.iter().any(|gap| gap.code.is_blocking())
    }

    pub fn is_supported(&self) -> bool {
        Self::trigger_clean(self.potential_support, &self.potential_gaps)
            && Self::trigger_clean(self.allow_support, &self.allow_gaps)
            && self.effect.is_supported()
    }
}

/// 自定义 GUI 动作的静态审计结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomGuiScriptAudit {
    pub name: String,
    pub visible_support: TriggerSupport,
    pub visible_gaps: Vec<ScriptSupportGap>,
    pub enabled_support: TriggerSupport,
    pub enabled_gaps: Vec<ScriptSupportGap>,
    pub reads_faith_trigger: bool,
    pub effect: ScriptTreeAudit,
}

impl CustomGuiScriptAudit {
    pub fn is_supported(&self) -> bool {
        self.visible_support == TriggerSupport::Clean
            && !self.visible_gaps.iter().any(|gap| gap.code.is_blocking())
            && self.enabled_support == TriggerSupport::Clean
            && !self.enabled_gaps.iter().any(|gap| gap.code.is_blocking())
            && self.effect.is_supported()
    }
}

/// 仅从语法常量推断触发条件；不做任何世界态求值。
pub fn static_trigger_value(trigger: &TriggerExpr) -> Option<bool> {
    use TriggerExpr::*;
    match trigger {
        Always(value) => Some(*value),
        Not(inner) => static_trigger_value(inner).map(|value| !value),
        ScriptDescription(_, inner) | HiddenTrigger(inner) => static_trigger_value(inner),
        And(terms) => {
            let mut value = Some(true);
            for term in terms {
                match static_trigger_value(term) {
                    Some(false) => return Some(false),
                    Some(true) => {}
                    None => value = None,
                }
            }
            value
        }
        Or(terms) => {
            let mut value = Some(false);
            for term in terms {
                match static_trigger_value(term) {
                    Some(true) => return Some(true),
                    Some(false) => {}
                    None => value = None,
                }
            }
            value
        }
        _ => None,
    }
}

fn dynamic_religion_token(value: &str) -> bool {
    if value.is_empty()
        || value.trim() != value
        || value
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '$' | '{' | '}' | '"'))
    {
        return true;
    }
    if matches!(
        value,
        "ROOT"
            | "root"
            | "FROM"
            | "from"
            | "PREV"
            | "prev"
            | "emperor"
            | "EMPEROR"
            | "colonial_parent"
            | "overlord"
            | "owner"
            | "controller"
            | "sea_zone"
            | "home_trade_node"
            | "capital_scope"
    ) || value.starts_with("event_target:")
        || value.starts_with("global_event_target:")
        || value.contains(':')
    {
        return true;
    }
    let bytes = value.as_bytes();
    (bytes.len() == 3
        && bytes[0].is_ascii_uppercase()
        && bytes
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()))
        || bytes.iter().all(u8::is_ascii_digit)
}

const MAX_AUDIT_NODES: usize = 4096;

struct ScriptAuditor<'a> {
    catalog: &'a ScriptCatalog,
    gaps: Vec<ScriptSupportGap>,
    unsupported_effects: Vec<String>,
    faith_writes: Vec<FaithWriteRef>,
    scheduled_events: BTreeSet<String>,
    event_stack: Vec<String>,
    expanded_events: BTreeSet<String>,
    nodes: usize,
    budget_exhausted: bool,
}

impl<'a> ScriptAuditor<'a> {
    fn new(catalog: &'a ScriptCatalog) -> Self {
        Self {
            catalog,
            gaps: Vec::new(),
            unsupported_effects: Vec::new(),
            faith_writes: Vec::new(),
            scheduled_events: BTreeSet::new(),
            event_stack: Vec::new(),
            expanded_events: BTreeSet::new(),
            nodes: 0,
            budget_exhausted: false,
        }
    }

    fn enter(&mut self, section: ScriptSection, path: &str, depth: u8) -> bool {
        if depth > MAX_SCOPE_DEPTH {
            self.push_budget(section, path);
            return false;
        }
        self.nodes += 1;
        if self.nodes > MAX_AUDIT_NODES {
            self.push_budget(section, path);
            return false;
        }
        true
    }

    fn push_budget(&mut self, section: ScriptSection, path: &str) {
        if !self.budget_exhausted {
            self.budget_exhausted = true;
            self.gaps.push(ScriptSupportGap {
                code: ScriptSupportCode::BudgetExceeded,
                section,
                path: path.to_owned(),
                key: None,
                detail: Some("audit_budget_exhausted".into()),
            });
        }
    }

    fn gap(
        &mut self,
        code: ScriptSupportCode,
        section: ScriptSection,
        path: &str,
        key: Option<&str>,
        detail: Option<String>,
    ) {
        self.gaps.push(ScriptSupportGap {
            code,
            section,
            path: path.to_owned(),
            key: key.map(str::to_owned),
            detail,
        });
    }

    fn push_unsupported_effect(&mut self, key: &str) {
        if !self
            .unsupported_effects
            .iter()
            .any(|existing| existing == key)
        {
            self.unsupported_effects.push(key.to_owned());
        }
    }

    fn check_power_reference(
        &mut self,
        mechanic_id: &str,
        power_id: &str,
        code: ScriptSupportCode,
        section: ScriptSection,
        path: &str,
    ) {
        let rules = &self.catalog.government_rules;
        if rules.mechanics.is_empty() {
            return;
        }
        let Some(mechanic) = rules.mechanic(mechanic_id) else {
            self.gap(
                code,
                section,
                path,
                Some(mechanic_id),
                Some(format!("unknown_mechanic:{mechanic_id}")),
            );
            return;
        };
        if mechanic.is_ambiguous_power(power_id) {
            self.gap(
                code,
                section,
                path,
                Some(power_id),
                Some(format!("ambiguous_power:{mechanic_id}:{power_id}")),
            );
        } else if mechanic.power(power_id).is_none() {
            self.gap(
                code,
                section,
                path,
                Some(power_id),
                Some(format!("unknown_power:{mechanic_id}:{power_id}")),
            );
        }
    }

    fn check_trigger(
        &mut self,
        trigger: &TriggerExpr,
        section: ScriptSection,
        path: &str,
        depth: u8,
    ) {
        if !self.enter(section, path, depth) {
            return;
        }
        use TriggerExpr::*;
        match trigger {
            Unsupported => self.gap(
                ScriptSupportCode::UnsupportedTrigger,
                section,
                path,
                None,
                Some("unsupported_trigger".into()),
            ),
            And(terms) | Or(terms) => {
                for (index, term) in terms.iter().enumerate() {
                    self.check_trigger(term, section, &format!("{path}[{index}]"), depth + 1);
                }
            }
            FirstMatch(arms) => {
                for (i, (limit, body)) in arms.iter().enumerate() {
                    self.check_trigger(limit, section, &format!("{path}[{i}].limit"), depth + 1);
                    self.check_trigger(body, section, &format!("{path}[{i}].body"), depth + 1);
                }
            }
            Not(inner) => self.check_trigger(inner, section, &format!("{path}.not"), depth + 1),
            TriggerIf { limit, body } => {
                self.check_trigger(limit, section, &format!("{path}.limit"), depth + 1);
                self.check_trigger(body, section, &format!("{path}.body"), depth + 1);
            }
            Scope(_, inner) => {
                self.check_trigger(inner, section, &format!("{path}.scope"), depth + 1)
            }
            ScriptDescription(_, inner) | HiddenTrigger(inner) => {
                self.check_trigger(inner, section, &format!("{path}.tooltip"), depth + 1)
            }
            GeoScope { body, .. } => {
                self.check_trigger(body, section, &format!("{path}.area"), depth + 1)
            }
            CountOwned { body, .. } => {
                self.check_trigger(body, section, &format!("{path}.count"), depth + 1)
            }
            NumOfOwnedProvincesWith { body, .. } => {
                self.check_trigger(body, section, &format!("{path}.provinces"), depth + 1)
            }
            CalcTrueIf { terms, .. } => {
                for (index, term) in terms.iter().enumerate() {
                    self.check_trigger(term, section, &format!("{path}.terms[{index}]"), depth + 1);
                }
            }
            InstitutionOrigin(_, inner) => {
                self.check_trigger(inner, section, &format!("{path}.origin"), depth + 1)
            }
            AnyElector(inner)
            | AllStateProvince(inner)
            | AllSubjectCountry(inner)
            | AnyActiveTradeNode(inner)
            | AllTradeNode(inner)
            | AnyCountryActiveInNode(inner)
            | AnyTradeNodeMemberProvince(inner)
            | AllTradeNodeMemberProvince(inner)
            | AnyOwnedProvince(inner)
            | AllOwnedProvince(inner)
            | AnyCountry(inner)
            | AllCountry(inner)
            | AnyKnownCountry(inner)
            | AnyAlly(inner)
            | AnyProvince(inner)
            | AnyNeighborCountry(inner)
            | AllNeighborCountry(inner)
            | AnyNeighborProvince(inner)
            | AnyRivalCountry(inner)
            | AllRivalCountry(inner)
            | AnyEnemyCountry(inner)
            | AnyWarEnemyCountry(inner)
            | AnySubjectCountry(inner)
            | AnyFriendlyCoastBorderProvince(inner) => {
                self.check_trigger(inner, section, &format!("{path}.body"), depth + 1)
            }
            HasGovernmentMechanic(id) => {
                let rules = &self.catalog.government_rules;
                if !rules.mechanics.is_empty() && rules.mechanic(id).is_none() {
                    self.gap(
                        ScriptSupportCode::UnknownTriggerReference,
                        section,
                        path,
                        Some(id),
                        Some(format!("unknown_mechanic:{id}")),
                    );
                }
            }
            HasGovernmentPower {
                mechanic_id,
                power_id,
                ..
            }
            | GovernmentPowerFrozen {
                mechanic_id,
                power_id,
            } => self.check_power_reference(
                mechanic_id,
                power_id,
                ScriptSupportCode::UnknownTriggerReference,
                section,
                path,
            ),
            HasReform(id) | HaveHadReform(id) | HasUnlockedGovernmentReform(id) => {
                let rules = &self.catalog.government_rules;
                if !rules.reforms.is_empty() && rules.reform(id).is_none() {
                    self.gap(
                        ScriptSupportCode::UnknownTriggerReference,
                        section,
                        path,
                        Some(id),
                        Some(format!("unknown_reform:{id}")),
                    );
                }
            }
            Government(kind) => {
                let rules = &self.catalog.government_rules;
                if !rules.governments.is_empty() && rules.government(kind).is_none() {
                    self.gap(
                        ScriptSupportCode::UnknownTriggerReference,
                        section,
                        path,
                        Some(kind),
                        Some(format!("unknown_government:{kind}")),
                    );
                }
            }
            HasActiveFervor(FervorSelector::Focus(id)) => {
                let foci = &self.catalog.faith_rules.foci;
                if !foci.is_empty() && !foci.contains_key(id) {
                    self.gap(
                        ScriptSupportCode::UnknownFocus,
                        section,
                        path,
                        Some(id),
                        Some(format!("unknown_focus:{id}")),
                    );
                }
            }
            CurrentDebate(id)
                if !self.catalog.parliament_rules.issues.is_empty()
                    && !self.catalog.parliament_rules.issues.contains_key(id) =>
            {
                self.gap(
                    ScriptSupportCode::UnknownTriggerReference,
                    section,
                    path,
                    Some(id),
                    Some(format!("unknown_issue:{id}")),
                );
            }
            HasActivePolicy(id) => {
                let rules = &self.catalog.policy_rules;
                if let Some(def) = rules.definition(id) {
                    if !policy_definition_executable(def) {
                        self.gap(
                            ScriptSupportCode::UnsupportedTrigger,
                            section,
                            path,
                            Some(id),
                            Some(format!("policy_unsupported:{id}")),
                        );
                    }
                } else if rules.disabled.contains_key(id) {
                    self.gap(
                        ScriptSupportCode::UnsupportedTrigger,
                        section,
                        path,
                        Some(id),
                        Some(format!("policy_disabled:{id}")),
                    );
                } else {
                    self.gap(
                        ScriptSupportCode::UnknownTriggerReference,
                        section,
                        path,
                        Some(id),
                        Some(format!("unknown_policy:{id}")),
                    );
                }
            }
            _ => {}
        }
    }

    fn check_effects(
        &mut self,
        effects: &[EffectStmt],
        section: ScriptSection,
        path: &str,
        depth: u8,
    ) {
        for (index, effect) in effects.iter().enumerate() {
            self.check_effect(effect, section, &format!("{path}[{index}]"), depth);
        }
    }

    fn check_weight_ai(
        &mut self,
        weight: &WeightSpec,
        section: ScriptSection,
        path: &str,
        depth: u8,
    ) -> Vec<ScriptSupportGap> {
        let mut scratch = ScriptAuditor::new(self.catalog);
        for (index, factor) in weight.modifiers.iter().enumerate() {
            scratch.check_trigger(
                &factor.trigger,
                section,
                &format!("{path}.modifier[{index}]"),
                depth,
            );
        }
        let mut gaps = scratch.finish().gaps;
        for gap in &mut gaps {
            gap.detail = Some(match gap.detail.take() {
                Some(detail) => format!("ai:{detail}"),
                None => "ai".to_owned(),
            });
            if gap.code != ScriptSupportCode::BudgetExceeded {
                gap.code = ScriptSupportCode::UnsupportedAi;
            }
        }
        gaps
    }

    fn check_effect(&mut self, effect: &EffectStmt, section: ScriptSection, path: &str, depth: u8) {
        if !self.enter(section, path, depth) {
            return;
        }
        use EffectStmt::*;
        match effect {
            Unsupported => {
                self.gap(
                    ScriptSupportCode::UnsupportedEffect,
                    section,
                    path,
                    Some("unsupported_effect"),
                    None,
                );
                self.push_unsupported_effect("unsupported_effect");
            }
            AddPatriarchAuthority(_) | UnsupportedNamed(_) => {
                let key = match effect {
                    UnsupportedNamed(key) => key.as_str(),
                    _ => "add_patriarch_authority",
                };
                if is_known_unsupported_faith_effect(key) {
                    self.gap(
                        ScriptSupportCode::UnsupportedFaithEffect,
                        section,
                        path,
                        Some(key),
                        None,
                    );
                    self.faith_writes
                        .push(FaithWriteRef::Unsupported(key.to_owned()));
                } else {
                    self.gap(
                        ScriptSupportCode::UnsupportedEffect,
                        section,
                        path,
                        Some(key),
                        None,
                    );
                }
                self.push_unsupported_effect(key);
            }
            UnsupportedGovernment(key) => {
                self.gap(
                    ScriptSupportCode::UnsupportedEffect,
                    section,
                    path,
                    Some(key),
                    None,
                );
                self.push_unsupported_effect(key);
            }
            InvalidGovernmentEffect(key) => {
                self.gap(
                    ScriptSupportCode::InvalidEffect,
                    section,
                    path,
                    Some(key),
                    Some(format!("invalid:{key}")),
                );
                self.push_unsupported_effect(key);
            }
            InvalidFaithEffect(key) => {
                self.gap(
                    ScriptSupportCode::InvalidFaithEffect,
                    section,
                    path,
                    Some(key),
                    Some(format!("invalid:{key}")),
                );
                self.faith_writes.push(FaithWriteRef::Invalid(key.clone()));
                self.push_unsupported_effect(key);
            }
            AddIsolationism(delta) => self
                .faith_writes
                .push(FaithWriteRef::AdjustIsolationism(*delta)),
            ChurchAspect(action) => self
                .faith_writes
                .push(FaithWriteRef::Aspect(action.clone())),
            AddFaithResource { kind, delta_micro } => {
                self.faith_writes.push(FaithWriteRef::Adjust {
                    kind: *kind,
                    delta_micro: *delta_micro,
                });
            }
            ChangeReligion(target) => {
                if dynamic_religion_token(target) {
                    self.gap(
                        ScriptSupportCode::UnsupportedReligionTarget,
                        section,
                        path,
                        Some(target),
                        None,
                    );
                    self.faith_writes
                        .push(FaithWriteRef::Invalid("change_religion".into()));
                } else {
                    self.faith_writes
                        .push(FaithWriteRef::ChangeReligion(target.clone()));
                }
            }
            ChangeReligionScoped(scope) => {
                self.faith_writes
                    .push(FaithWriteRef::ChangeReligionScoped(scope.clone()));
            }
            Scope(_, body) => {
                self.check_effects(body, section, &format!("{path}.scope"), depth + 1)
            }
            If {
                branches,
                otherwise,
            } => {
                for (index, (limit, body)) in branches.iter().enumerate() {
                    let branch_path = format!("{path}.if[{index}]");
                    self.check_trigger(limit, section, &format!("{branch_path}.limit"), depth + 1);
                    self.check_effects(body, section, &format!("{branch_path}.body"), depth + 1);
                }
                self.check_effects(otherwise, section, &format!("{path}.else"), depth + 1);
            }
            Random { body, .. } => {
                self.check_effects(body, section, &format!("{path}.random"), depth + 1)
            }
            RandomList(items) => {
                for (index, (weights, body)) in items.iter().enumerate() {
                    for (factor_index, factor) in weights.modifiers.iter().enumerate() {
                        self.check_trigger(
                            &factor.trigger,
                            section,
                            &format!("{path}.random_list[{index}].modifier[{factor_index}]"),
                            depth + 1,
                        );
                    }
                    self.check_effects(
                        body,
                        section,
                        &format!("{path}.random_list[{index}].body"),
                        depth + 1,
                    );
                }
            }
            While { limit, body }
            | Iterate { limit, body, .. }
            | GeoEffect { limit, body, .. }
            | EveryProvince { limit, body }
            | EveryOwnedProvince { limit, body }
            | RandomOwnedProvince { limit, body }
            | EveryCountry { limit, body }
            | RandomCountry { limit, body }
            | EveryNeighborCountry { limit, body }
            | EveryNeighborProvince { limit, body }
            | EverySubjectCountry { limit, body }
            | RelatedCountries { limit, body, .. }
            | EveryElector { limit, body } => {
                self.check_trigger(limit, section, &format!("{path}.limit"), depth + 1);
                self.check_effects(body, section, &format!("{path}.body"), depth + 1);
            }
            ScheduleEvent { kind, id, .. } => {
                self.scheduled_events.insert(id.clone());
                self.check_scheduled_event(*kind, id, section, path, depth + 1);
            }
            AddModifier { id, .. } | RemoveModifier(id) => {
                if self.catalog.ambiguous_modifiers.contains(id) {
                    self.gap(
                        ScriptSupportCode::AmbiguousModifier,
                        section,
                        path,
                        Some(id),
                        None,
                    );
                    return;
                }
                let Some(def) = self.catalog.modifiers.get(id) else {
                    self.gap(
                        ScriptSupportCode::UnknownModifier,
                        section,
                        path,
                        Some(id),
                        Some(format!("unknown_modifier:{id}")),
                    );
                    return;
                };
                if matches!(effect, RemoveModifier(_)) {
                    // Removal only needs a resolved modifier ID, never its numeric effects.
                } else if !def.invalid_keys.is_empty() {
                    self.gap(
                        ScriptSupportCode::InvalidModifier,
                        section,
                        path,
                        Some(id),
                        Some(format!("{id}:{}", def.invalid_keys.join(","))),
                    );
                } else if def.values.is_empty() && def.power_values.is_empty() {
                    self.gap(
                        ScriptSupportCode::EmptyModifier,
                        section,
                        path,
                        Some(id),
                        None,
                    );
                } else if !def.unsupported_keys.is_empty() {
                    self.gap(
                        ScriptSupportCode::ModifierCoverage,
                        section,
                        path,
                        Some(id),
                        Some(format!("{id}:{}", def.unsupported_keys.join(","))),
                    );
                }
            }
            AddGovernmentReform(id) | RemoveGovernmentReform(id) | UnlockGovernmentReform(id) => {
                let rules = &self.catalog.government_rules;
                if rules.reforms.is_empty() {
                    return;
                }
                if rules.reform(id).is_none() {
                    self.gap(
                        ScriptSupportCode::UnknownReference,
                        section,
                        path,
                        Some(id),
                        Some(format!("unknown_reform:{id}")),
                    );
                    return;
                }
                if let Some(support) = rules.reform_hook_support(id) {
                    let unsupported = match effect {
                        AddGovernmentReform(_) => !support.effect_supported,
                        RemoveGovernmentReform(_) => {
                            !support.removed_effect_supported
                                || !support.post_removed_effect_supported
                        }
                        _ => false,
                    };
                    if unsupported {
                        self.gap(
                            ScriptSupportCode::UnsupportedEffect,
                            section,
                            path,
                            Some(id),
                            Some(format!("hook_effect:{id}")),
                        );
                    }
                }
            }
            ChangeGovernment(kind) => {
                let rules = &self.catalog.government_rules;
                if rules.governments.is_empty() {
                    return;
                }
                if kind == "native_sponsor_scope" {
                    self.gap(
                        ScriptSupportCode::UnsupportedEffect,
                        section,
                        path,
                        Some(kind),
                        Some("native_sponsor_scope".into()),
                    );
                } else if rules.government(kind).is_none() {
                    self.gap(
                        ScriptSupportCode::UnknownReference,
                        section,
                        path,
                        Some(kind),
                        Some(format!("unknown_government:{kind}")),
                    );
                }
            }
            GovernmentPowerChange {
                mechanic_id,
                power_id,
                ..
            } => self.check_power_reference(
                mechanic_id,
                power_id,
                ScriptSupportCode::UnknownReference,
                section,
                path,
            ),
            _ => {}
        }
    }

    fn check_scheduled_event(
        &mut self,
        kind: ScopeKind,
        id: &str,
        section: ScriptSection,
        path: &str,
        depth: u8,
    ) {
        let Some(event) = self.catalog.events.get(id) else {
            self.gap(
                ScriptSupportCode::UnknownEvent,
                section,
                path,
                Some(id),
                Some(format!("missing:{id}")),
            );
            return;
        };
        if event.kind != kind {
            self.gap(
                ScriptSupportCode::EventKindMismatch,
                section,
                path,
                Some(id),
                Some(format!("kind_mismatch:{id}")),
            );
            return;
        }
        if self.event_stack.iter().any(|entry| entry == id) {
            self.gap(
                ScriptSupportCode::CyclicEvent,
                section,
                path,
                Some(id),
                None,
            );
            return;
        }
        if self.expanded_events.contains(id) {
            return;
        }
        self.expanded_events.insert(id.to_owned());
        self.event_stack.push(id.to_owned());
        let base = format!("{path}.event[{id}]");
        let nested = ScriptSection::NestedEvent;
        self.check_trigger(
            &event.trigger,
            nested,
            &format!("{base}.trigger"),
            depth + 1,
        );
        self.check_effects(
            &event.immediate,
            nested,
            &format!("{base}.immediate"),
            depth + 1,
        );
        for (index, option) in event.options.iter().enumerate() {
            let option_path = format!("{base}.option[{index}]");
            self.check_trigger(
                &option.trigger,
                nested,
                &format!("{option_path}.trigger"),
                depth + 1,
            );
            self.check_effects(
                &option.effect,
                nested,
                &format!("{option_path}.effect"),
                depth + 1,
            );
        }
        self.check_effects(&event.after, nested, &format!("{base}.after"), depth + 1);
        self.event_stack.pop();
    }

    fn finish(mut self) -> ScriptTreeAudit {
        let mut seen = BTreeSet::new();
        self.gaps.retain(|gap| {
            seen.insert((
                gap.code,
                gap.section,
                gap.path.clone(),
                gap.key.clone(),
                gap.detail.clone(),
            ))
        });
        ScriptTreeAudit {
            gaps: self.gaps,
            unsupported_effects: self.unsupported_effects,
            faith_writes: self.faith_writes,
            scheduled_events: self.scheduled_events,
        }
    }
}

fn trigger_gaps(
    catalog: &ScriptCatalog,
    trigger: &TriggerExpr,
    section: ScriptSection,
    path: &str,
) -> Vec<ScriptSupportGap> {
    let mut auditor = ScriptAuditor::new(catalog);
    auditor.check_trigger(trigger, section, path, 0);
    auditor.finish().gaps
}

impl ScriptCatalog {
    /// 国家静态段及由省份汇总到所有者的资源来源，普通地方效果仍按省份读取。
    pub fn static_power_sources(&self) -> impl Iterator<Item = &String> {
        self.country_power_modifiers.iter().chain(
            self.country_power_bases
                .keys()
                .filter(|id| !self.country_power_modifiers.contains(*id)),
        )
    }

    /// 审计单个效果树的引用、未支持伴随写与嵌套定时事件。
    pub fn audit_effects(&self, effects: &[EffectStmt]) -> ScriptTreeAudit {
        let mut auditor = ScriptAuditor::new(self);
        auditor.check_effects(effects, ScriptSection::Immediate, "effects", 0);
        auditor.finish()
    }

    /// 审计触发条件树的语法支持性与引用闭合。
    pub fn audit_trigger(
        &self,
        trigger: &TriggerExpr,
        section: ScriptSection,
        path: &str,
    ) -> Vec<ScriptSupportGap> {
        trigger_gaps(self, trigger, section, path)
    }

    /// 审计事件触发、immediate、选项与 after，并准备合法选项静态掩码。
    pub fn audit_event(&self, id: &str) -> Option<EventScriptAudit> {
        let event = self.events.get(id)?;
        let base = format!("events/{id}");
        let mut trigger_support = event.trigger.support_status();
        let mut trigger_auditor = ScriptAuditor::new(self);
        trigger_auditor.check_trigger(
            &event.trigger,
            ScriptSection::Trigger,
            &format!("{base}.trigger"),
            0,
        );
        let mut reads_faith_trigger = event.trigger.references_faith_lexeme();
        if let Some(mtth) = &event.mtth {
            for (index, factor) in mtth.modifiers.iter().enumerate() {
                let support = factor.trigger.support_status();
                if support > trigger_support {
                    trigger_support = support;
                }
                reads_faith_trigger |= factor.trigger.references_faith_lexeme();
                trigger_auditor.check_trigger(
                    &factor.trigger,
                    ScriptSection::Trigger,
                    &format!("{base}.mtth.modifier[{index}]"),
                    0,
                );
            }
        }
        let event_trigger_gaps = trigger_auditor.finish().gaps;
        reads_faith_trigger = reads_faith_trigger
            || event
                .options
                .iter()
                .any(|option| option.trigger.references_faith_lexeme());
        let mut auditor = ScriptAuditor::new(self);
        auditor.check_effects(
            &event.immediate,
            ScriptSection::Immediate,
            &format!("{base}.immediate"),
            0,
        );
        let immediate = auditor.finish();
        let mut auditor = ScriptAuditor::new(self);
        auditor.check_effects(
            &event.after,
            ScriptSection::After,
            &format!("{base}.after"),
            0,
        );
        let after = auditor.finish();
        let options = event
            .options
            .iter()
            .enumerate()
            .map(|(index, option)| {
                let option_base = format!("{base}.option[{index}]");
                let trigger_support = option.trigger.support_status();
                let option_trigger_gaps = trigger_gaps(
                    self,
                    &option.trigger,
                    ScriptSection::OptionTrigger(index),
                    &format!("{option_base}.trigger"),
                );
                let mut auditor = ScriptAuditor::new(self);
                auditor.check_effects(
                    &option.effect,
                    ScriptSection::OptionEffect(index),
                    &format!("{option_base}.effect"),
                    0,
                );
                let ai_gaps = auditor.check_weight_ai(
                    &option.ai_chance,
                    ScriptSection::OptionEffect(index),
                    &format!("{option_base}.ai_chance"),
                    0,
                );
                EventOptionScriptAudit {
                    index,
                    trigger_support,
                    trigger_gaps: option_trigger_gaps,
                    statically_available: static_trigger_value(&option.trigger) != Some(false),
                    effect: auditor.finish(),
                    ai_gaps,
                }
            })
            .collect();
        Some(EventScriptAudit {
            id: event.id.clone(),
            trigger_support,
            trigger_gaps: event_trigger_gaps,
            reads_faith_trigger,
            immediate,
            after,
            options,
        })
    }

    /// 审计决议 potential/allow/effect，并准备静态支持结果。
    pub fn audit_decision(&self, id: &str) -> Option<DecisionScriptAudit> {
        let decision = self.decisions.get(id)?;
        let base = format!("decisions/{id}");
        let potential_support = decision.potential.support_status();
        let potential_gaps = trigger_gaps(
            self,
            &decision.potential,
            ScriptSection::Potential,
            &format!("{base}.potential"),
        );
        let allow_support = decision.allow.support_status();
        let allow_gaps = trigger_gaps(
            self,
            &decision.allow,
            ScriptSection::Allow,
            &format!("{base}.allow"),
        );
        let reads_faith_trigger = decision.potential.references_faith_lexeme()
            || decision.allow.references_faith_lexeme();
        let mut auditor = ScriptAuditor::new(self);
        auditor.check_effects(
            &decision.effect,
            ScriptSection::Immediate,
            &format!("{base}.effect"),
            0,
        );
        let ai_gaps = auditor.check_weight_ai(
            &decision.ai_will_do,
            ScriptSection::Immediate,
            &format!("{base}.ai_will_do"),
            0,
        );
        Some(DecisionScriptAudit {
            id: decision.id.clone(),
            potential_support,
            potential_gaps,
            allow_support,
            allow_gaps,
            reads_faith_trigger,
            effect: auditor.finish(),
            ai_gaps,
        })
    }

    /// 审计自定义 GUI 动作的 visible/enabled/effect。
    pub fn audit_custom_gui(&self, name: &str) -> Option<CustomGuiScriptAudit> {
        let gui = self.custom_guis.get(name)?;
        let base = format!("custom_gui/{name}");
        let visible_support = gui.visible.support_status();
        let visible_gaps = trigger_gaps(
            self,
            &gui.visible,
            ScriptSection::CustomGuiVisible,
            &format!("{base}.visible"),
        );
        let enabled_support = gui.enabled.support_status();
        let enabled_gaps = trigger_gaps(
            self,
            &gui.enabled,
            ScriptSection::CustomGuiEnabled,
            &format!("{base}.enabled"),
        );
        let reads_faith_trigger =
            gui.visible.references_faith_lexeme() || gui.enabled.references_faith_lexeme();
        let mut auditor = ScriptAuditor::new(self);
        auditor.check_effects(
            &gui.effect,
            ScriptSection::CustomGuiEffect,
            &format!("{base}.effect"),
            0,
        );
        Some(CustomGuiScriptAudit {
            name: gui.widget_name.clone(),
            visible_support,
            visible_gaps,
            enabled_support,
            enabled_gaps,
            reads_faith_trigger,
            effect: auditor.finish(),
        })
    }
}

pub use crate::politics::{CoreGrade, CoreOrder, CoreQuote, CoreTarget, CoreTransition};
pub use crate::world::prosperity::administration::{AreaProvinceChange, AreaQuote, LandStatus};
