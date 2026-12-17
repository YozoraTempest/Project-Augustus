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
            AddReformDesire(_) => push(out, "add_reform_desire"),
            AddReformDesireScale(_) => push(out, "add_reform_desire_scale"),
            AddCuriaTreasury(_) => push(out, "add_curia_treasury"),
            AddMercantilism(_) => push(out, "add_mercantilism"),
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
            SetCountryFlag(_) => push(out, "set_country_flag"),
            ClrCountryFlag(_) => push(out, "clr_country_flag"),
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
            AddStability(_) => push(out, "add_stability"),
            Variable(_, _, _) => push(out, "variable"),
            AddPrestige(_) => push(out, "add_prestige"),
            AddLegitimacy(_) => push(out, "add_legitimacy"),
            AddWarExhaustion(_) => push(out, "add_war_exhaustion"),
            AddManpower(_) => push(out, "add_manpower"),
            AddYearlyManpower(_) => push(out, "add_yearly_manpower"),
            Alliance(_, _) => push(out, "alliance"),
            CreateVassal(_) => push(out, "create_vassal"),
            CreateSubject { .. } => push(out, "create_subject"),
            AddTruce(_) => push(out, "add_truce"),
            AddTechnology(_, _) => push(out, "add_technology"),
            AddSailors(_) => push(out, "add_sailors"),
            AddYearlySailors(_) => push(out, "add_yearly_sailors"),
            AddClaim(_) => push(out, "add_claim"),
            AddPermanentClaim(_) => push(out, "add_permanent_claim"),
            AddCore(_) => push(out, "add_core"),
            RemoveCore(_) => push(out, "remove_core"),
            ChangeReligion(_) => push(out, "change_religion"),
            ChangePrimaryCulture(_) => push(out, "change_primary_culture"),
            AddAcceptedCulture(_) => push(out, "add_accepted_culture"),
            AddOpinion { .. } => push(out, "add_opinion"),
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
            GovernmentPowerChange { .. } => push(out, "government_power_change"),
            AddLocalAutonomyNoAuthorityEffect(_) => {
                push(out, "add_local_autonomy_no_authority_effect")
            }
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
            | GeoEffect { body, .. }
            | EveryProvince { body, .. }
            | EveryOwnedProvince { body, .. }
            | RandomOwnedProvince { body, .. }
            | EveryCountry { body, .. }
            | RandomCountry { body, .. }
            | EveryNeighborCountry { body, .. }
            | EveryNeighborProvince { body, .. }
            | EverySubjectCountry { body, .. }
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
            AddStability(value) if *value < 0 => Some("add_stability"),
            AddPrestige(value) if *value < 0 => Some("add_prestige"),
            AddLegitimacy(value) if *value < 0 => Some("add_legitimacy"),
            AddManpower(value) if *value < 0 => Some("add_manpower"),
            AddYearlyManpower(value) if *value < 0 => Some("add_yearly_manpower"),
            AddSailors(value) if *value < 0 => Some("add_sailors"),
            AddYearlySailors(value) if *value < 0 => Some("add_yearly_sailors"),
            ChangeGovernmentReformProgress(value) if *value < 0 => {
                Some("change_government_reform_progress")
            }
            GovernmentPowerChange { change, .. } => match change {
                PowerChange::SpendMilli(cost) if *cost > 0 => Some("government_power_spend"),
                PowerChange::AddMilli(delta) if *delta < 0 => Some("government_power_deduction"),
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
    /// 信仰资源声明、静态参数、静态收入/被动分量与热忱焦点。
    #[serde(default)]
    pub faith_rules: crate::FaithResourceRules,
    // 信仰装配报告只含来源、覆盖、引用与缺口，不进入内容序列化或指纹。
    #[serde(skip)]
    pub faith_report: crate::FaithAssemblyReport,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum GeoKind {
    Area,
    Region,
    Superregion,
    Continent,
}
