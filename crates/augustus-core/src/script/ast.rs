// SPDX-License-Identifier: GPL-3.0-only

use crate::government::PowerModifierValue;
use crate::world::PowerChange;
use crate::{ModifierKey, ModifierValue};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScopeKind {
    Country,
    Province,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScopeRef {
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum VariableOperand {
    Literal(i64),
    Named(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VariableOp {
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
    NumOfSubjects,
    WarScore,
    NumOfLoans,
    Manpower,
    ManpowerPercentage,
    NumOfRebelArmies,
    NumOfRebelControlledProvinces,
    Nationalism,
    ArmySize,
    NavySize,
    Stability,
    Prestige,
    Legitimacy,
    WarExhaustion,
    AdmPower,
    DipPower,
    MilPower,
    Adm,
    Dip,
    Mil,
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
    /// 有效政府等级（正整数）。
    GovernmentRank,
    /// 从第一层起连续有项的层数（正整数）。
    ReformLevel,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerExpr {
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
    IsPermanentClaim(ScopeRef),
    CountryOrSubjectHolds(ScopeRef),
    OwnsOrSubject(ScopeRef),
    AnyOwnedProvince(Box<Self>),
    AllOwnedProvince(Box<Self>),
    AnyCountry(Box<Self>),
    AllCountry(Box<Self>),
    AnyNeighborCountry(Box<Self>),
    AllNeighborCountry(Box<Self>),
    AnyNeighborProvince(Box<Self>),
    AnySubjectCountry(Box<Self>),
    HasSavedEventTarget(String),
    HasSavedGlobalEventTarget(String),
    CheckVariable(String, CompareOp, VariableOperand),
    Compare(Metric, CompareOp, i64),
    HasSpawnedRebels(String),
    HasRebelFaction(String),
    Tag(String),
    Exists(ScopeRef),
    Ai,
    HadCountryFlag(String, u32),
    HasCountryFlag(String),
    HasProvinceFlag(String),
    HasGlobalFlag(String),
    HasCountryModifier(String),
    HasProvinceModifier(String),
    IsSubject,
    IsSubjectOfType(String),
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
    IsAtWar,
    WarWith(ScopeRef),
    HasDlc(String),
    IsBankrupt,
    HasIdeaGroup(String),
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
    HasParliament,
    HighestValueTradeNode,
    StrongestInHighestNode,
    ProvinceHasCenterOfTradeOfLevel(u8),
    IsState,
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
    AllianceWith(ScopeRef),
    TruceWith(ScopeRef),
    IsNeighborOf(ScopeRef),
    ProvinceId(u32),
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

/// Same units as Metric. Duration None denotes a permanent modifier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectStmt {
    AddImperialInfluence(i32),
    AddPapalInfluence(i32),
    AddReformDesire(i32),
    AddReformDesireScale(i32),
    AddCuriaTreasury(i32),
    AddMercantilism(i32),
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
    SaveEventTargetAs(String),
    SaveGlobalEventTargetAs(String),
    ClearGlobalEventTarget(String),
    AddLibertyDesire(i16),
    AddTariffValue(i32),
    CreateGeneral(u8),
    SetCountryFlag(String),
    ClrCountryFlag(String),
    SetGlobalFlag(String),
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
    AddStability(i32),
    Variable(String, VariableOp, VariableOperand),
    AddPrestige(i32),
    AddLegitimacy(i32),
    AddWarExhaustion(i32),
    AddManpower(i64),
    AddYearlyManpower(i32),
    Alliance(ScopeRef, bool),
    CreateVassal(ScopeRef),
    CreateSubject {
        kind: crate::SubjectKind,
        target: ScopeRef,
    },
    AddTruce(ScopeRef),
    AddTechnology(crate::MonarchPowerKind, u32),
    AddSailors(i64),
    AddYearlySailors(i32),
    AddClaim(ScopeRef),
    AddPermanentClaim(ScopeRef),
    AddCore(ScopeRef),
    RemoveCore(ScopeRef),
    ChangeReligion(String),
    ChangePrimaryCulture(String),
    AddAcceptedCulture(String),
    AddOpinion {
        who: ScopeRef,
        value_milli: i32,
        yearly_decay_milli: u32,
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
    /// 直接改写政府机制资源（增、设、冻结、解冻）。消耗与月度结算不走此分支。
    GovernmentPowerChange {
        mechanic_id: String,
        power_id: String,
        change: PowerChange,
    },
    /// 省份静默调整原始自治值，不产生玩家手动路径的冷却、专制或叛乱惩罚。
    AddLocalAutonomyNoAuthorityEffect(i32),
}

impl EffectStmt {
    /// 递归列出效果树中的未支持状态写入键，供改革钩子安全阻断与诊断使用。
    pub fn unsupported_writes(&self, out: &mut Vec<String>) {
        use EffectStmt::*;
        match self {
            Unsupported => out.push("unsupported_effect".into()),
            UnsupportedNamed(key) | UnsupportedGovernment(key) => out.push(key.clone()),
            InvalidGovernmentEffect(key) => out.push(format!("invalid:{key}")),
            Scope(_, body) => {
                for effect in body {
                    effect.unsupported_writes(out);
                }
            }
            If {
                branches,
                otherwise,
            } => {
                for (_, body) in branches {
                    for effect in body {
                        effect.unsupported_writes(out);
                    }
                }
                for effect in otherwise {
                    effect.unsupported_writes(out);
                }
            }
            Random { body, .. }
            | GeoEffect { body, .. }
            | EveryProvince { body, .. }
            | EveryOwnedProvince { body, .. }
            | RandomOwnedProvince { body, .. }
            | EveryCountry { body, .. }
            | RandomCountry { body, .. }
            | EveryNeighborCountry { body, .. }
            | EveryNeighborProvince { body, .. }
            | EverySubjectCountry { body, .. } => {
                for effect in body {
                    effect.unsupported_writes(out);
                }
            }
            EveryElector { body, .. } => {
                for effect in body {
                    effect.unsupported_writes(out);
                }
            }
            RandomList(items) => {
                for (_, body) in items {
                    for effect in body {
                        effect.unsupported_writes(out);
                    }
                }
            }
            _ => {}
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
            | GeoEffect { body, .. }
            | EveryProvince { body, .. }
            | EveryOwnedProvince { body, .. }
            | RandomOwnedProvince { body, .. }
            | EveryCountry { body, .. }
            | RandomCountry { body, .. }
            | EveryNeighborCountry { body, .. }
            | EveryNeighborProvince { body, .. }
            | EverySubjectCountry { body, .. }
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptCatalog {
    #[serde(default)]
    pub four_year_events: Vec<(u64, String)>,
    pub enabled_dlcs: BTreeSet<String>,
    pub modifiers: BTreeMap<String, ModifierDef>,
    pub decisions: BTreeMap<String, DecisionDef>,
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
    // 装配报告只含路径、来源序号与诊断，不进入内容序列化或指纹。
    #[serde(skip)]
    pub government_report: crate::GovernmentAssemblyReport,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum GeoKind {
    Area,
    Region,
    Superregion,
    Continent,
}
