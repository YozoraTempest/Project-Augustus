// SPDX-License-Identifier: GPL-3.0-only

//! 管理国家和省份实体，并解析它们之间的归属关系。

pub(crate) mod advisors;
mod ages;
mod ai;
pub mod campaign;
mod canonical;
pub mod capital;
mod celestial;
mod church;
mod combat;
mod construction;
pub(crate) mod corruption;
mod decrees;
mod diplomacy;
pub use diplomacy::*;
mod disasters;
mod economy;
mod espionage;
mod estates;
mod faith;
pub use church::*;
pub mod abandon_ideas;
mod factions;
mod government;
pub mod great_powers;
mod hre;
mod ideas;
pub mod identity;
#[cfg(test)]
mod modifier_consumption;
mod papacy;
mod reformation;
pub mod rivalry;
pub(crate) mod special_units;
mod trade;
pub(crate) use trade::TradeLedger;
mod trade_companies;
pub use trade::ProvincePowerInputs;
mod tradition;
pub use ideas::{
    Idea, IdeaEffect, IdeaError, IdeaGroup, IdeaGroupProgress, IdeaQuote, IdeaRules,
    NationalIdeaRules, NationalIdeaSelector,
};
mod colonies;
mod infrastructure;
mod institutions;
pub mod leaders;
mod loans;
mod local_yields;
mod manpower;
mod mechanics;
pub mod mercenaries;
mod military;
mod missions;
mod unit_selection;
pub use unit_selection::UnitSelectionError;
pub mod court;
mod culture;
mod movement;
mod naval;
mod occupation;
mod opening_decisions;
mod organization;
mod parliament;
mod peace;
mod peace_ai;
mod policies;
mod politics;
pub(crate) mod prosperity;
mod recruitment_cancellation;
mod reinforcement;
pub(crate) mod religion;
pub mod revolution;
pub(crate) mod rows;
pub use culture::{CultureConversion, CultureError, CultureStatus};
mod land_orders;
mod rebels;
mod rule_views;
mod saved_state;
mod script;
mod shogunate;
mod siege;
pub(crate) mod snapshot;
mod sources;
mod starting_army;
mod supply;
mod technology;
mod visibility;
pub use visibility::{MultiSeatFog, SeatViewKind, SeatVisibility, SightDelta};
pub mod sync;
mod war;
mod war_taxes;

use snapshot::{Shared, SnapshotTable};
use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

// 省份常按片区更新；国家和阶层事务通常只改一个国家，采用更小的默认页。
type ProvinceTable = SnapshotTable<u32, Province, 16>;

use crate::{
    BuildingDefinition, Country, DirtyDomains, EconomyRules, LandConnection, MilitaryRules,
    MilitaryState, ModifierAccumulator, ModifierBreakdown, ModifierKey, Money,
    OCCUPATION_PHASE_DAYS, PoliticsRules, Province, ProvinceKind, WarState, WorldChangeLog,
};

pub use ai::{ArmyChoice, PeaceChoice, RecruitChoice, WarAiDecision, WarDiplomacyChoice};
pub use diplomacy::ScriptedActionQuote;
pub(crate) use faith::FaithRulerChange;
pub use faith::{
    FaithBalance, FaithBalanceSource, FaithBalanceView, FaithBlock, FaithChangeOrigin,
    FaithHistoryIssue, FaithHistoryIssueCode, FaithHistoryOp, FaithMonthlyBreakdown,
    FaithMonthlySource, FaithResourceState, FervorFocusQuote, FervorFocusStop, Isolationism,
};
pub use government::{
    ExpandAdministrationQuote, GovernmentDiagnostic, GovernmentError, GovernmentHistory,
    GovernmentHistoryOp, GovernmentInvariantViolation, GovernmentModifierLine,
    GovernmentNextTierQuote, GovernmentProgressBreakdown, GovernmentProgressError,
    GovernmentProgressPolicy, GovernmentProgressRules, GovernmentProgressSource, GovernmentPublic,
    GovernmentReformAction, GovernmentReformBlock, GovernmentReformQuote, GovernmentReplay,
    GovernmentReplayIssue, GovernmentReplayIssueKind, GovernmentSourceSummary,
    REFORM_PROGRESS_MILLI_PER_POINT, REFORM_PROGRESS_REMAINDER_DENOMINATOR, default_base_rank,
    default_government_history, effective_rank_for, replay_government_history,
};
pub(crate) use mechanics::PlannedPowerWrite;
pub use mechanics::{
    GovernmentInteractionQuote, GovernmentMechanicState, MechanicBlock, MechanicError,
    MechanicStateError, POWER_MICRO_PER_MILLI, POWER_REMAINDER_LIMIT, PowerBalance,
    PowerBalanceView, PowerChange, PowerChangeOutcome, PowerEdge, PowerMonthlyBreakdown,
    PowerMonthlySource, RULER_MONTHLY_MICRO_PER_SKILL, validate_mechanic_state,
};
pub use parliament::SeatPlan;
pub use peace_ai::{
    GovernmentAiCandidateTrace, GovernmentAiTrace, PeaceAiAction, PeaceAiDecision, PeaceAiTrace,
};
pub use policies::{
    POLICY_KINDS, PolicyBudget, PolicyBudgetItem, PolicyCapacity, PolicyChangeReason,
    PolicyExpectation, PolicyFreeBaseSource, PolicyKindBudget, PolicyKindCapacity,
    PolicyModifierEvidence, PolicyPlannedStop, PolicyQuote, PolicySettlement,
};
pub use prosperity::administration::capacity::{
    AdministrationAssessment, AdministrationRules, GoverningBuildingRule, ProvinceGoverningCost,
};
pub use siege::{NodeSiegeModifiers, SiegeContext};
pub use supply::{LandSupplyRules, SupplyForecast};
pub use technology::{
    TECHNOLOGY_BRANCHES, TechnologyError, TechnologyLevel, TechnologyQuote, TechnologyRules,
};

#[derive(Debug, thiserror::Error)]
pub enum WorldError {
    #[error("Invalid conversion task in province {0}")]
    InvalidConversion(u32),
    #[error("Invalid culture conversion in province {0}")]
    InvalidCultureConversion(u32),
    #[error("duplicate country tag: {0}")]
    DuplicateCountry(String),
    #[error("province {province} references unknown country {owner}")]
    UnknownOwner { province: u32, owner: String },
    #[error("province {province} references unknown controller {controller}")]
    UnknownController { province: u32, controller: String },
    #[error("country {country} references unknown capital province {province}")]
    UnknownCapital { country: String, province: u32 },
    #[error("non-land province {0} cannot have an owner")]
    NonLandOwner(u32),
    #[error("province ID 0 is reserved")]
    ReservedProvince,
    #[error("active province {0} has no definition")]
    UnknownActiveProvince(u32),
    #[error("owned active province {0} has no base tax")]
    MissingBaseTax(u32),
    #[error("owned active province {0} has no base manpower")]
    MissingBaseManpower(u32),
    #[error("owned active province {0} has no base production")]
    MissingBaseProduction(u32),
    #[error("invalid manpower reserve: {0}")]
    InvalidManpower(String),
    #[error("invalid or duplicate building definition: {0}")]
    InvalidBuilding(String),
    #[error("province {province} references unknown building {building}")]
    UnknownBuilding { province: u32, building: String },
    #[error("invalid military rules")]
    InvalidMilitaryRules,
    #[error("invalid land connection: {0} - {1}")]
    InvalidLandConnection(u32, u32),
    #[error("province {province} has invalid occupation progress")]
    InvalidOccupation { province: u32 },
    #[error("province {province} has invalid siege or garrison")]
    InvalidSiege { province: u32 },
    #[error("country {0} has invalid stability")]
    InvalidStability(String),
    #[error("country {0} has invalid war exhaustion")]
    InvalidWarExhaustion(String),
    #[error("country {0} has monarch power above its cap")]
    InvalidMonarchPower(String),
    #[error("country {0} has invalid idea group progress")]
    InvalidIdeaProgress(String),
    #[error("country {0} has invalid finances")]
    InvalidFinances(String),
    #[error("province {0} has invalid autonomy")]
    InvalidAutonomy(u32),
    #[error("province {0} has invalid coring")]
    InvalidCoring(u32),
    #[error("country {0} has invalid merchant orders")]
    InvalidMerchant(String),
}

/// 建筑定义和建造规则在内容装载时一起确定，日结和脚本试算共用该目录。
#[derive(Debug, Clone)]
struct BuildingCatalog {
    definitions: BTreeMap<String, BuildingDefinition>,
    rules: crate::ConstructionRules,
}

impl std::ops::Deref for BuildingCatalog {
    type Target = BTreeMap<String, BuildingDefinition>;

    fn deref(&self) -> &Self::Target {
        &self.definitions
    }
}

/// 记录各规则集会提供哪些修正，换规则或通过帝国改革时只重建对应项。
#[derive(Debug, Clone, Default)]
struct ModifierKeys {
    sources: std::sync::OnceLock<Vec<sources::Sources>>,
    imperial: std::sync::OnceLock<BTreeSet<ModifierKey>>,
    papal: std::sync::OnceLock<BTreeSet<ModifierKey>>,
    estate: std::sync::OnceLock<estates::EstateModifierIndex>,
    faith: std::sync::OnceLock<BTreeSet<ModifierKey>>,
}

/// 只在一次国家修正收集内借用。直接收集的调用方可能只需要全局规则，
/// 因此首个需要国家的来源才查表，缺行也按各来源原有语义处理。
struct ModifierCountry<'a> {
    world: &'a World,
    tag: &'a str,
    row: std::cell::OnceCell<Option<&'a Country>>,
}

impl<'a> ModifierCountry<'a> {
    fn new(world: &'a World, tag: &'a str) -> Self {
        Self {
            world,
            tag,
            row: std::cell::OnceCell::new(),
        }
    }

    fn get(&self) -> Option<&'a Country> {
        *self.row.get_or_init(|| self.world.country(self.tag))
    }

    fn required(&self) -> &'a Country {
        self.get().expect("no entry found for key")
    }
}

// Carry the classification already read for local yields to the autonomy fallback.
struct LocalModifiers {
    modifiers: ModifierAccumulator,
    administration: Option<(
        crate::script::LandStatus,
        Option<crate::politics::CoreGrade>,
    )>,
}

#[derive(Default)]
struct LocalContext<'a> {
    // 仅限本次只读遍历已确认的有效陆地，拟建等临时省仍须查询世界。
    active_land: Option<&'a Province>,
    // None 由收集方查行，空切片表示本省已查过且没有条目。
    timed: Option<&'a [crate::script::TimedModifier]>,
    unrest: Option<&'a dyn Fn(crate::GameDate) -> Option<Money>>,
    regions: Option<&'a trade_companies::RegionCache>,
    production_month: Option<&'a prosperity::LandMonth>,
}

#[derive(Debug, Clone)]
pub struct World {
    pub(crate) campaign: campaign::Campaign,
    campaign_rules: std::sync::Arc<campaign::CampaignRules>,
    pub(crate) rules_selection: crate::RulesSelection,
    pub(crate) rebels: Shared<crate::RebelState>,
    rebel_rules: Shared<crate::RebelRules>,
    pub(crate) script_catalog: std::sync::Arc<crate::script::ScriptCatalog>,
    pub(crate) formation_hooks: crate::script::exec::FormationHooks,
    pub(crate) script_index: std::sync::Arc<crate::script::ScriptIndex>,
    pub(crate) script_state: snapshot::ScriptSnapshot,
    court: Shared<court::CourtSyncSnapshot>,
    countries: SnapshotTable<String, Country>,
    pub(crate) domestic_roster: Shared<std::sync::OnceLock<[Vec<String>; 27]>>,
    provinces: ProvinceTable,
    // 内容可以保留废弃省份定义，只有实际存在于地图上的省份参与模拟。
    active_provinces: Shared<BTreeSet<u32>>,
    owned_land: Shared<BTreeMap<String, BTreeSet<u32>>>,
    // Only links absent from owned_land: occupations and non-land territories.
    extra_territory: Shared<BTreeMap<String, BTreeSet<u32>>>,
    non_core_development: Shared<BTreeMap<String, u64>>,
    buildings: Shared<BuildingCatalog>,
    military_rules: Shared<MilitaryRules>,
    land_supply_rules: Shared<LandSupplyRules>,
    faction_accounts: Shared<BTreeMap<String, BTreeMap<String, i64>>>,
    traditions: Shared<BTreeMap<String, crate::tradition::TraditionState>>,
    politics_rules: PoliticsRules,
    religion_rules: Shared<crate::ReligionRules>,
    culture_groups: Shared<BTreeMap<String, String>>,
    culture_conversions: Shared<BTreeSet<u32>>,
    conversions: Shared<BTreeSet<u32>>,
    economy_rules: Shared<EconomyRules>,
    administration_rules: Shared<AdministrationRules>,
    administration_expansions: Shared<BTreeMap<String, u32>>,
    state_maintenance:
        Option<std::sync::Arc<prosperity::administration::maintenance::MaintenanceMap>>,
    company_directory: Shared<trade_companies::Directory>,
    companies: Shared<trade_companies::Companies>,
    capital_rules: Shared<capital::CapitalRules>,
    trade_sites: capital::TradeCentersAndPorts,
    trade_graph: Shared<crate::TradeGraph>,
    merchant_arrivals: BTreeSet<(crate::GameDate, String)>,
    trading_policy_rules: Shared<crate::TradingPolicyRules>,
    // Daily reviews advance the date even when orders and bilateral bonuses stay shared.
    trading_policy_date: Option<crate::GameDate>,
    trading_policies: Shared<crate::trading_policies::TradingPolicies>,
    node_siege: Shared<siege::NodeSiegeIndex>,
    pub(crate) mission_catalog: std::sync::Arc<crate::script::IndexedMissions>,
    pub(crate) colonies: crate::ColonyState,
    diplomacy_rules: Shared<crate::DiplomacyRules>,
    colony_rules: Shared<crate::ColonyRules>,
    pub(crate) missions: crate::MissionState,
    modifier_keys: Shared<ModifierKeys>,
    pub(crate) modifier_date: Option<crate::GameDate>,
    advisors: advisors::Advisors,
    corruption: Shared<BTreeMap<String, corruption::CorruptionAccount>>,
    pub(crate) celestial: crate::CelestialState,
    pub(crate) land_conditions: Shared<prosperity::LandConditions>,
    pub(crate) hre: crate::HreState,
    pub(crate) hre_rules: Shared<crate::HreRules>,
    pub(crate) rivalry: Shared<rivalry::State>,
    identity: Shared<identity::IdentityHistory>,
    lineage: Shared<identity::IdentitySyncSnapshot>,
    identity_events: Vec<identity::WorldEvent>,
    pub(crate) great_powers: Shared<great_powers::GreatPowersState>,
    pub(crate) revolution: Shared<revolution::RevolutionState>,
    church: Shared<ChurchState>,
    pub(crate) papacy: Shared<crate::PapacyState>,
    pub(crate) papacy_rules: Shared<crate::PapacyRules>,
    pub(crate) monarch_rng: augustus_engine::rng::RandomStream,
    pub(crate) estates: snapshot::EstateSnapshot,
    pub(crate) estate_rules: Shared<crate::EstateRules>,
    pub(crate) culture_rules: Shared<crate::CultureRules>,
    pub(crate) government_attributes: Shared<BTreeMap<String, BTreeSet<String>>>,
    pub(crate) country_disabled_estates: Shared<BTreeMap<String, BTreeSet<String>>>,
    pub(crate) government_history: Shared<BTreeMap<String, crate::GovernmentHistory>>,
    government_progress_rules: crate::GovernmentProgressRules,
    pub(crate) government_diagnostics: Vec<crate::GovernmentDiagnostic>,
    pub(crate) ages: Shared<crate::AgeState>,
    pub(crate) disasters: crate::DisasterState,
    pub(crate) enabled_religions: BTreeSet<String>,
    pub(crate) age_rules: Shared<crate::AgeRules>,
    pub(crate) disaster_rules: Shared<crate::DisasterRules>,

    pub(crate) institutions: Shared<crate::InstitutionState>,
    institution_rules: Shared<crate::InstitutionRules>,
    idea_selector: Option<std::sync::Arc<dyn NationalIdeaSelector>>,
    idea_rules: Shared<IdeaRules>,
    technology_rules: Shared<crate::TechnologyRules>,
    military: MilitaryState,
    pub(crate) naval: Shared<crate::naval::NavalState>,
    naval_rules: Shared<crate::NavalRules>,
    blockade_cache: naval::blockade::Cache,
    war_state: WarState,
    pub(crate) diplomacy: snapshot::DiplomacySnapshot,
    subject_upgrade_ties: BTreeMap<String, BTreeSet<String>>,
    next_opinion_expiry: Option<crate::GameDate>,
    pub(crate) espionage: Shared<crate::espionage::EspionageState>,
    spy_targets_need_review: bool,
    improve_relation_bonuses: rows::PagedRows<(String, String), i32>,
    diplomat_travel: Option<Shared<diplomacy::DiplomatTravel>>,
    // Debug-only runtime toggle. It is intentionally outside SavedGame so saves stay compatible.
    yesman: bool,
    // Debug-only runtime toggle for peace AI diagnostics. It is not serialized.
    ai_trace_enabled: bool,
    river_edges: Shared<BTreeSet<(u32, u32)>>,
    land_routes: Shared<BTreeMap<u32, BTreeMap<u32, u32>>>,
    script_regions: Shared<BTreeMap<String, (crate::script::GeoKind, Vec<u32>)>>,
    pub(crate) script_geography: Shared<BTreeMap<u32, crate::script::ProvinceGeography>>,
    province_regions: Shared<BTreeMap<u32, u32>>,
    /// 奇观所在省份的国家 `garrison_size`，千分比。上限由它和当前所有者现算，不写入存档。
    monument_garrison_permille: Shared<BTreeMap<u32, i32>>,
    pub(crate) change_log: WorldChangeLog,
    /// 开局历史中因需要玩家席位而无法装配、需由权威席位边界处理的机制相关国家。
    history_requires_seat: BTreeSet<String>,
    visibility: visibility::FogOfWar,
    // Texture refreshes and change-log readers consume the same change independently.
    control_changed: bool,
    pub(crate) shadow_revolution: sync::SeatRevolution,
    shadow_dynasties: Box<sync::DynastyRows>,
    shadow_forces: Box<sync::ForceView>,
    shadow_competition: Box<sync::PublicCompetition>,
    pub(crate) shadow_great_powers: sync::SeatGreatPowers,
    pub(crate) shadow_administration: sync::SeatAdministration,
    pub(crate) infrastructure_payments:
        BTreeMap<u32, crate::infrastructure::InfrastructurePayments>,
    pub(crate) shadow_target: Option<crate::sync::SeatSyncTarget>,
}

impl World {
    /// 索引使用实体自身的标识，避免调用者提供不一致的键和值。
    pub fn new(
        countries: impl IntoIterator<Item = Country>,
        provinces: BTreeMap<u32, Province>,
        active_provinces: impl IntoIterator<Item = u32>,
        buildings: impl IntoIterator<Item = BuildingDefinition>,
        military_rules: MilitaryRules,
        connections: impl IntoIterator<Item = LandConnection>,
    ) -> Result<Self, WorldError> {
        Self::with_garrison_monuments(
            countries,
            provinces,
            active_provinces,
            buildings,
            military_rules,
            connections,
            BTreeMap::new(),
        )
    }

    /// 与 [`World::new`] 相同，并带上开局奇观的国家驻军修正。
    /// 键是奇观所在省份，值是 `garrison_size` 千分比。同一所有者的多处在计算时相加。
    pub fn with_garrison_monuments(
        countries: impl IntoIterator<Item = Country>,
        mut provinces: BTreeMap<u32, Province>,
        active_provinces: impl IntoIterator<Item = u32>,
        buildings: impl IntoIterator<Item = BuildingDefinition>,
        military_rules: MilitaryRules,
        connections: impl IntoIterator<Item = LandConnection>,
        monument_garrison_permille: BTreeMap<u32, i32>,
    ) -> Result<Self, WorldError> {
        if military_rules.infantry_cost < Money::ZERO
            || military_rules.cavalry_cost < Money::ZERO
            || military_rules.infantry_days == 0
            || military_rules.cavalry_days == 0
            || military_rules.infantry_speed <= Money::ZERO
            || military_rules.cavalry_speed <= Money::ZERO
            || military_rules.artillery_speed <= Money::ZERO
            || military_rules.artillery_cost < Money::ZERO
            || military_rules.artillery_days == 0
            || !(Money::ZERO..=Money::ONE)
                .contains(&military_rules.recruitment_full_refund_progress)
            || military_rules.land_maintenance_factor < Money::ZERO
            || military_rules.monthly_reinforce < Money::ZERO
            || military_rules.extra_land_reinforce_cost < Money::ZERO
            || military_rules.manpower.recovery_months == 0
            || military_rules.manpower.infantry_cost == 0
            || military_rules.manpower.cavalry_cost == 0
            || military_rules.supply_base == 0
            || military_rules.starting_army_size < Money::ZERO
            || military_rules.starting_army_size_at_war < Money::ZERO
            || military_rules.max_army_professionalism < Money::ZERO
            || !military_rules.combat.is_playable()
        {
            return Err(WorldError::InvalidMilitaryRules);
        }
        let mut definitions = BTreeMap::new();
        for building in buildings {
            let id = building.id.clone();
            if building.cost < Money::ZERO
                || building.months == 0
                || definitions.insert(id.clone(), building).is_some()
            {
                return Err(WorldError::InvalidBuilding(id));
            }
        }
        for (&id, province) in &mut provinces {
            for building in &province.buildings {
                if !definitions.contains_key(building) {
                    return Err(WorldError::UnknownBuilding {
                        province: id,
                        building: building.clone(),
                    });
                }
            }
            construction::remove_obsolete(province, &definitions);
        }
        let mut registry = BTreeMap::new();
        for country in countries {
            match registry.entry(country.tag().to_owned()) {
                Entry::Vacant(entry) => {
                    entry.insert(country);
                }
                Entry::Occupied(entry) => {
                    return Err(WorldError::DuplicateCountry(entry.key().clone()));
                }
            }
        }
        for (&id, province) in &provinces {
            if id == 0 {
                return Err(WorldError::ReservedProvince);
            }
            if let Some(owner) = &province.owner {
                if !registry.contains_key(owner) {
                    return Err(WorldError::UnknownOwner {
                        province: id,
                        owner: owner.clone(),
                    });
                }
                if province.kind != ProvinceKind::Land {
                    return Err(WorldError::NonLandOwner(id));
                }
            }
            if let Some(controller) = &province.controller
                && !registry.contains_key(controller)
            {
                return Err(WorldError::UnknownController {
                    province: id,
                    controller: controller.clone(),
                });
            }
            if let Some(progress) = &province.occupation
                && (province.kind != ProvinceKind::Land
                    || progress.days == 0
                    || progress.days >= OCCUPATION_PHASE_DAYS
                    || !registry.contains_key(&progress.occupier))
            {
                return Err(WorldError::InvalidOccupation { province: id });
            }
            let fort_level = siege::fort_level(
                province,
                id,
                |tag| registry.get(tag),
                &definitions,
                military_rules.war_costs.capital_level,
            );
            if let Some(progress) = &province.siege
                && (fort_level == 0
                    || province.kind != ProvinceKind::Land
                    || progress.days == u32::MAX
                    || progress.status > siege::max_siege_status(fort_level)
                    || progress.assault.as_ref().is_some_and(|a| {
                        progress.breaches == 0
                            || a.remaining >= crate::combat::PHASE_DAYS as u8
                            || u32::from(a.attack) >= crate::combat::DICE_SIDES
                            || u32::from(a.defense) >= crate::combat::DICE_SIDES
                            || province.controller.as_ref() != Some(&a.controller)
                            || province.garrison.unwrap_or(0) == 0
                    })
                    || !siege::breach_count_allowed(progress.breaches)
                    || !registry.contains_key(&progress.besieger))
            {
                return Err(WorldError::InvalidSiege { province: id });
            }
            if province.fort_mothballed && fort_level == 0 {
                return Err(WorldError::InvalidSiege { province: id });
            }
            if province.garrison.is_some() && fort_level == 0 {
                return Err(WorldError::InvalidSiege { province: id });
            }
        }
        // 国家修正会随奇观省份易主变化。读档时把超上限的驻军截到上限，避免误报。
        // 对局中奇观易主不主动裁减其他省份的驻军。每月恢复只向上补。
        let owner_permille =
            siege::garrison_permille_by_owner(|id| provinces.get(&id), &monument_garrison_permille);
        for (&id, province) in &mut provinces {
            let fort_level = siege::fort_level(
                province,
                id,
                |tag| registry.get(tag),
                &definitions,
                military_rules.war_costs.capital_level,
            );
            if fort_level == 0 {
                continue;
            }
            let permille = province
                .owner
                .as_ref()
                .and_then(|owner| owner_permille.get(owner).copied())
                .unwrap_or(0);
            let cap = siege::garrison_cap(fort_level, permille);
            if province.garrison.is_some_and(|men| men > cap) {
                province.garrison = Some(cap);
            }
        }
        for country in registry.values() {
            if let Some(capital) = country.capital
                && !provinces.contains_key(&capital)
            {
                return Err(WorldError::UnknownCapital {
                    country: country.tag().into(),
                    province: capital,
                });
            }
        }
        let active_provinces: BTreeSet<_> = active_provinces.into_iter().collect();
        for &id in &active_provinces {
            let province = provinces
                .get(&id)
                .ok_or(WorldError::UnknownActiveProvince(id))?;
            if province.annual_tax().is_none() {
                return Err(WorldError::MissingBaseTax(id));
            }
            if province.kind == ProvinceKind::Land && province.owner.is_some() {
                if province.development.manpower.is_none() {
                    return Err(WorldError::MissingBaseManpower(id));
                }
                if province.development.production.is_none() {
                    return Err(WorldError::MissingBaseProduction(id));
                }
            }
        }
        let mut land_routes: BTreeMap<u32, BTreeMap<u32, u32>> = BTreeMap::new();
        let slowest_speed = military_rules
            .infantry_speed
            .min(military_rules.cavalry_speed)
            .min(military_rules.artillery_speed);
        for connection in connections {
            let LandConnection { from, to, distance } = connection;
            // 最慢兵种的天数能表示时，更快的兵种也不会超出范围。
            if from == to
                || distance == 0
                || u32::try_from((Money::from(distance) / slowest_speed).ceil()).is_err()
                || [from, to].iter().any(|id| {
                    !active_provinces.contains(id) || provinces[id].kind != ProvinceKind::Land
                })
            {
                return Err(WorldError::InvalidLandConnection(from, to));
            }
            land_routes.entry(from).or_default().insert(to, distance);
            land_routes.entry(to).or_default().insert(from, distance);
        }
        let culture_conversions = provinces
            .iter()
            .filter_map(|(&id, p)| p.culture_conversion.is_some().then_some(id))
            .collect::<BTreeSet<_>>();
        let conversions = provinces
            .iter()
            .filter_map(|(&id, p)| p.conversion.is_some().then_some(id))
            .collect::<BTreeSet<_>>();
        let merchant_arrivals = registry
            .iter()
            .flat_map(|(tag, country)| {
                country
                    .merchant_journeys
                    .iter()
                    .map(move |j| (j.travel.completes_on, tag.clone()))
            })
            .collect();
        let mut world = Self {
            script_catalog: Default::default(),
            script_index: Default::default(),
            script_state: Default::default(),
            rebels: Default::default(),
            rebel_rules: Default::default(),
            court: Default::default(),
            countries: registry.into(),
            domestic_roster: Default::default(),
            provinces: provinces.into(),
            active_provinces: active_provinces.into(),
            owned_land: Shared::default(),
            extra_territory: Shared::default(),
            non_core_development: Shared::default(),
            buildings: BuildingCatalog {
                definitions,
                rules: crate::ConstructionRules::default(),
            }
            .into(),
            military_rules: military_rules.into(),
            land_supply_rules: Shared::default(),
            campaign: Default::default(),
            campaign_rules: Default::default(),
            rules_selection: Default::default(),
            faction_accounts: Default::default(),
            traditions: Default::default(),
            politics_rules: PoliticsRules::default(),
            religion_rules: Shared::default(),
            conversions: conversions.into(),
            culture_groups: Shared::default(),
            culture_conversions: culture_conversions.into(),
            economy_rules: Default::default(),
            administration_rules: Default::default(),
            administration_expansions: Default::default(),
            state_maintenance: None,
            company_directory: Default::default(),
            companies: Default::default(),
            capital_rules: Default::default(),
            trade_sites: Default::default(),
            trade_graph: Default::default(),
            merchant_arrivals,
            trading_policy_rules: Default::default(),
            trading_policy_date: None,
            trading_policies: Default::default(),
            node_siege: Default::default(),
            colonies: Default::default(),
            diplomacy_rules: Default::default(),
            colony_rules: Default::default(),
            missions: Default::default(),
            mission_catalog: Default::default(),
            modifier_keys: Default::default(),
            modifier_date: None,
            advisors: Default::default(),
            corruption: Default::default(),
            celestial: Default::default(),
            land_conditions: Shared::default(),
            hre: Default::default(),
            rivalry: Default::default(),
            identity: Default::default(),
            lineage: Default::default(),
            identity_events: Vec::new(),
            great_powers: Default::default(),
            revolution: Default::default(),
            church: Default::default(),
            papacy: Default::default(),
            hre_rules: Default::default(),
            papacy_rules: Default::default(),
            monarch_rng: augustus_engine::rng::RandomStream::seeded(0x4d4f_4e41_5243_4859),
            estates: Default::default(),
            estate_rules: Default::default(),
            culture_rules: Default::default(),
            government_attributes: Default::default(),
            country_disabled_estates: Default::default(),
            government_history: Default::default(),
            government_progress_rules: crate::GovernmentProgressRules::default(),
            government_diagnostics: Vec::new(),
            ages: Default::default(),
            disasters: Default::default(),
            enabled_religions: Default::default(),
            age_rules: Default::default(),
            disaster_rules: Default::default(),

            institutions: Default::default(),
            institution_rules: Default::default(),
            idea_selector: None,
            idea_rules: Shared::default(),
            technology_rules: Shared::default(),
            military: MilitaryState::default(),
            naval: Default::default(),
            blockade_cache: Default::default(),
            naval_rules: Default::default(),
            war_state: WarState::default(),
            diplomacy: Default::default(),
            subject_upgrade_ties: BTreeMap::new(),
            next_opinion_expiry: None,
            espionage: Shared::default(),
            spy_targets_need_review: false,
            improve_relation_bonuses: Default::default(),
            diplomat_travel: None,
            yesman: false,
            ai_trace_enabled: false,
            river_edges: Shared::default(),
            land_routes: land_routes.into(),
            formation_hooks: Default::default(),
            script_regions: Shared::default(),
            script_geography: Shared::default(),
            province_regions: Shared::default(),
            monument_garrison_permille: monument_garrison_permille.into(),
            change_log: WorldChangeLog::default(),
            history_requires_seat: BTreeSet::new(),
            visibility: visibility::FogOfWar::default(),
            control_changed: false,
            shadow_revolution: Default::default(),
            shadow_dynasties: Default::default(),
            shadow_forces: Default::default(),
            shadow_competition: Default::default(),
            shadow_great_powers: Default::default(),
            shadow_administration: Default::default(),
            infrastructure_payments: Default::default(),
            shadow_target: None,
        };
        for tag in world.country_tags().cloned().collect::<Vec<_>>() {
            world.import_household(&tag);
        }
        world.change_log = Default::default();
        world.reindex_owned_land();
        world.reset_capital_autonomies();
        world.initialize_manpower()?;
        world.ensure_garrisons();
        Ok(world)
    }

    /// 将按日期排列的省份历史修正写入开局脚本状态。同名项取末次声明，忽略未知省份、未知修正和开局已到期的项。
    pub fn with_history_province_modifiers(
        mut self,
        modifiers: BTreeMap<u32, Vec<crate::script::TimedModifier>>,
        opening_date: crate::GameDate,
    ) -> Self {
        for (id, entries) in modifiers {
            if self.province(id).is_none() {
                continue;
            }
            let mut active = Vec::<crate::script::TimedModifier>::new();
            for entry in entries {
                if !self.script_catalog.modifiers.contains_key(&entry.id) {
                    continue;
                }
                active.retain(|old| old.id != entry.id);
                if entry.expires_on.is_none_or(|end| end > opening_date) {
                    active.push(entry);
                }
            }
            if !active.is_empty() {
                self.script_state.province_modifiers.insert(id, active);
            }
        }
        self
    }

    pub fn with_script_geography(
        mut self,
        table: BTreeMap<u32, crate::script::ProvinceGeography>,
    ) -> Self {
        use crate::script::GeoKind::*;
        let mut regions = BTreeMap::new();
        for (&id, g) in &table {
            for (kind, name) in [
                (Area, &g.area),
                (Region, &g.region),
                (Superregion, &g.superregion),
                (Continent, &g.continent),
            ] {
                if let Some(name) = name {
                    let (_, ids) = regions.entry(name.clone()).or_insert((kind, Vec::new()));
                    if self.is_active_land(id) {
                        ids.push(id);
                    }
                }
            }
        }
        self.script_regions = regions.into();
        self.script_geography = table.into();
        self
    }

    /// Regions are opening-map data. Unmapped provinces have no region.
    pub fn with_province_regions(mut self, regions: impl IntoIterator<Item = (u32, u32)>) -> Self {
        self.province_regions = regions
            .into_iter()
            .filter(|&(_, region)| region != 0)
            .collect::<BTreeMap<_, _>>()
            .into();
        self
    }

    pub fn ages(&self) -> &crate::AgeState {
        &self.ages
    }
    pub fn age_rules(&self) -> &crate::AgeRules {
        &self.age_rules
    }
    pub fn hre(&self) -> &crate::HreState {
        &self.hre
    }
    pub fn hre_rules(&self) -> &crate::HreRules {
        &self.hre_rules
    }
    pub fn papacy(&self) -> &crate::PapacyState {
        &self.papacy
    }
    pub fn papacy_rules(&self) -> &crate::PapacyRules {
        &self.papacy_rules
    }
    pub fn monarch_rng_count(&self) -> u64 {
        self.monarch_rng.count()
    }
    pub fn monarch_rng_state(&self) -> u64 {
        self.monarch_rng.state()
    }
    pub fn with_hre(mut self, rules: crate::HreRules, state: crate::HreState) -> Self {
        self.modifier_keys.imperial.take();
        self.hre_rules = rules.into();
        self.hre = state;
        self
    }
    pub fn with_papacy(mut self, rules: crate::PapacyRules, state: crate::PapacyState) -> Self {
        self.modifier_keys.papal.take();
        self.papacy_rules = rules.into();
        self.papacy = state.into();
        self
    }
    pub(crate) fn papacy_factor_permille(&self) -> i64 {
        self.current_age_def()
            .map_or(1000, |a| i64::from(a.papacy_factor_permille))
    }
    pub fn estate_rules(&self) -> &crate::EstateRules {
        &self.estate_rules
    }
    pub fn estates(&self) -> &crate::EstateState {
        self.estates.view()
    }
    pub fn culture_rules(&self) -> &crate::CultureRules {
        &self.culture_rules
    }
    pub fn with_estates(mut self, rules: crate::EstateRules, state: crate::EstateState) -> Self {
        self.modifier_keys.estate.take();
        self.estate_rules = rules.into();
        self.estates = state.into();
        self.init_estates();
        self
    }
    pub fn with_culture_rules(mut self, rules: crate::CultureRules) -> Self {
        let id = "accepted_culture_demoted";
        self.modifier_definitions_mut().insert(
            id.into(),
            crate::script::ModifierDef {
                id: id.into(),
                values: BTreeMap::from([(
                    ModifierKey::LocalUnrest,
                    crate::ModifierValue::Flat(rules.demote_local_unrest),
                )]),
                power_values: Vec::new(),
                unsupported_keys: Vec::new(),
                invalid_keys: Vec::new(),
            },
        );
        self.culture_rules = rules.into();
        self
    }
    pub fn with_estate_access(
        mut self,
        attributes: BTreeMap<String, BTreeSet<String>>,
        disabled: BTreeMap<String, BTreeSet<String>>,
    ) -> Self {
        self.government_attributes = attributes.into();
        self.country_disabled_estates = disabled.into();
        self
    }
    pub fn disasters(&self) -> &crate::DisasterState {
        &self.disasters
    }
    pub fn disaster_rules(&self) -> &crate::DisasterRules {
        &self.disaster_rules
    }
    pub(crate) fn religion_enable_date(&self, faith: &str) -> Option<crate::GameDate> {
        self.religion_rules.faiths.get(faith)?.enable_date
    }

    pub fn enabled_religions(&self) -> &BTreeSet<String> {
        &self.enabled_religions
    }
    pub fn is_absolutism_active(&self) -> bool {
        self.age_rules
            .definitions
            .iter()
            .any(|age| age.id == self.ages.current_age && !age.absolutism_actions.is_empty())
    }
    pub fn max_absolutism(&self, tag: &str) -> u32 {
        if !self.is_absolutism_active() {
            return 0;
        }
        let max = Money::from(self.age_rules.base_max_absolutism)
            + self.country_flat(tag, ModifierKey::MaxAbsolutism);
        max.clamp(Money::ZERO, Money::from(100))
            .floor()
            .try_into()
            .unwrap_or_default()
    }
    pub fn with_disasters(
        mut self,
        rules: crate::DisasterRules,
        state: crate::DisasterState,
    ) -> Self {
        self.disasters = state;
        self.disaster_rules = rules.into();
        self.modifier_keys.sources.take();
        self
    }
    pub fn with_age_rules(mut self, rules: crate::AgeRules, date: crate::GameDate) -> Self {
        use crate::script::{Evaluator, ScopeContext};
        self.modifier_date = Some(date);
        self.age_rules = rules.into();
        self.modifier_keys.sources.take();
        self.ages = Default::default();
        self.initialize_religions(date);
        if let Some(index) = self.starting_age_index(date) {
            let rules = self.age_rules.clone();
            let age = &rules.definitions[index];
            self.ages.current_age = age.id.clone();
            self.apply_age_modifiers(&rules.startup_modifiers, date, None, None);
            let eval = Evaluator::new(&self, date, None);
            self.ages.countries = self
                .country_tags()
                .filter(|t| self.owned_land_provinces(t).next().is_some())
                .filter_map(|tag| {
                    let scope = ScopeContext::country(tag);
                    let completed_objectives: BTreeSet<_> = age
                        .objectives
                        .iter()
                        .filter(|o| {
                            eval.eval_bool(&scope, &o.allow) && eval.eval_bool(&scope, &o.condition)
                        })
                        .map(|o| o.id.clone())
                        .collect();
                    (!completed_objectives.is_empty()).then(|| {
                        (
                            tag.clone(),
                            crate::CountryAgeState {
                                completed_objectives,
                                ..Default::default()
                            },
                        )
                    })
                })
                .collect();
        }
        self
    }

    /// Replaces the scenario's politics rules and applies the configured cap to current pools.
    pub fn with_politics_rules(mut self, rules: PoliticsRules) -> Self {
        for country in self.countries.values_mut() {
            let pool = &mut country.monarch_power;
            pool.cap = rules.power_cap;
            pool.adm = pool.adm.min(pool.cap);
            pool.dip = pool.dip.min(pool.cap);
            pool.mil = pool.mil.min(pool.cap);
        }
        self.politics_rules = rules;
        self
    }

    pub fn with_economy_rules(mut self, rules: EconomyRules) -> Self {
        let sailors = self.sailors_before_rule_change(&rules);
        self.economy_rules = rules.into();
        self.modifier_keys.sources.take();
        for (tag, available) in sailors {
            if available > self.sailors(&tag).1 {
                self.reconcile_sailors(&tag);
            } else {
                self.preserve_sailors(&tag, available);
            }
        }
        self
    }

    pub fn economy_rules(&self) -> &EconomyRules {
        &self.economy_rules
    }

    pub fn countries(&self) -> &BTreeMap<String, Country> {
        self.countries.as_map()
    }

    /// 按国家标签顺序借用标签，不复制国家状态。
    pub fn country_tags(&self) -> impl Iterator<Item = &String> {
        self.countries.keys()
    }

    /// 只读批次按国家行号保存估值，国家表变动时随批次丢弃。
    pub(crate) fn country_offset(&self, tag: &str) -> Option<usize> {
        self.countries.offset(tag)
    }

    /// Country scopes with land, in the same order as the full registry.
    pub(crate) fn landed_country_tags(&self) -> impl Iterator<Item = &String> {
        self.owned_land.keys()
    }

    /// 按国家标签顺序借用实体，不建立额外的国家表。
    pub fn country_entries(&self) -> impl Iterator<Item = (&String, &Country)> {
        self.countries.iter()
    }

    pub(crate) fn country_mut(&mut self, tag: &str) -> Option<&mut Country> {
        self.countries.get_mut(tag)
    }

    pub fn diplomacy_rules(&self) -> &crate::DiplomacyRules {
        &self.diplomacy_rules
    }

    pub fn with_diplomacy_rules(mut self, rules: crate::DiplomacyRules) -> Self {
        self.diplomacy_rules = rules.into();
        self.modifier_keys.sources.take();
        self
    }

    /// 注册尚未分配领土的动态国家，不覆盖已有国家。
    pub fn insert_dynamic_country(&mut self, mut country: Country) -> bool {
        let tag = country.tag().to_owned();
        if country.dynamic_meta.is_none()
            || !crate::is_valid_dynamic_colonial_tag(&tag, self.colony_rules.max_colonial_nations)
            || self.countries.contains_key(&tag)
        {
            return false;
        }
        country.manpower = Some(crate::ManpowerPool::full(self.manpower_capacity(&tag)));
        country.monarch_power.cap = self.politics_rules.power_cap;
        self.countries.insert(tag.clone(), country);
        self.import_household(&tag);
        self.domestic_roster = Default::default();
        self.change_log
            .country(crate::DirtyDomains::DYNAMIC_COUNTRIES, &tag);
        true
    }

    pub fn country(&self, tag: &str) -> Option<&Country> {
        self.countries.get(tag)
    }

    /// 开局历史中因 `ai = no` 等席位条件被阻断、尚未补发的机制相关国家。
    pub fn history_requires_seat(&self) -> &BTreeSet<String> {
        &self.history_requires_seat
    }

    pub(crate) fn country_rate(&self, tag: &str, key: ModifierKey) -> i64 {
        self.country_modifier_breakdown(tag, key)
            .map_or(0, |m| m.permille_total)
    }
    pub(crate) fn country_factor(&self, tag: &str, key: ModifierKey) -> i64 {
        (1000 + self.country_rate(tag, key)).max(0)
    }
    pub(crate) fn country_flat(&self, tag: &str, key: ModifierKey) -> Money {
        self.country_modifier_breakdown(tag, key)
            .map_or(Money::ZERO, |m| m.flat_total)
    }
    fn admin_cost_factor(&self, tag: &str) -> i64 {
        1000 - self
            .country_rate(tag, ModifierKey::AdministrativeEfficiency)
            .min(900)
    }
    fn power_cost_rate(&self, tag: &str, key: ModifierKey) -> i64 {
        self.country_rate(tag, key)
            + if key == ModifierKey::AllPowerCost {
                0
            } else {
                self.country_rate(tag, ModifierKey::AllPowerCost)
            }
    }
    fn country_points(&self, tag: &str, key: ModifierKey, base: u32) -> u32 {
        u32::try_from(
            (u64::from(base) * (1000 + self.power_cost_rate(tag, key)).max(100) as u64 / 1000)
                .max(1),
        )
        .unwrap_or(u32::MAX)
    }
    /// Returns the contributions for a country, including any global rules for this key.
    pub fn country_modifier_breakdown(
        &self,
        tag: &str,
        key: ModifierKey,
    ) -> Option<ModifierBreakdown> {
        let input = ModifierCountry::new(self, tag);
        input.get()?;
        let mut modifiers = ModifierAccumulator::new(key);
        self.collect_country_modifiers_for(&input, key, &mut modifiers, None);
        Some(modifiers.finish())
    }

    /// Returns the province's contributions together with applicable rules of its owner.
    pub fn province_modifier_breakdown(
        &self,
        id: u32,
        key: ModifierKey,
    ) -> Option<ModifierBreakdown> {
        let province = self.province(id)?;
        let mut modifiers = self.province_modifiers(id, province, key);
        if matches!(
            key,
            ModifierKey::LocalAutonomyEffect | ModifierKey::LocalManpowerModifier
        ) {
            self.collect_autonomy_modifiers(id, province, key, &mut modifiers);
        }
        Some(modifiers.finish())
    }
    fn province_modifiers(
        &self,
        id: u32,
        province: &Province,
        key: ModifierKey,
    ) -> ModifierAccumulator {
        self.province_modifiers_on(id, province, key, self.modifier_date)
    }

    fn province_modifiers_on(
        &self,
        id: u32,
        province: &Province,
        key: ModifierKey,
        on: Option<crate::GameDate>,
    ) -> ModifierAccumulator {
        self.province_modifiers_with_yields(id, province, key, on)
            .modifiers
    }

    fn province_modifiers_with_yields(
        &self,
        id: u32,
        province: &Province,
        key: ModifierKey,
        on: Option<crate::GameDate>,
    ) -> LocalModifiers {
        let mut modifiers = ModifierAccumulator::new(key);
        let country = if key == ModifierKey::Defensiveness {
            province.controller.as_ref().or(province.owner.as_ref())
        } else {
            province.owner.as_ref()
        };
        if let Some(tag) = country {
            self.collect_country_modifiers(tag, key, &mut modifiers);
        }
        self.economy_rules
            .weather
            .collect(id, key, on, &mut modifiers);
        self.local_modifiers_with_yields(
            id,
            province,
            key,
            modifiers,
            || self.province_tolerance(id),
            LocalContext::default(),
        )
    }

    fn add_province_modifiers(
        &self,
        id: u32,
        province: &Province,
        key: ModifierKey,
        modifiers: ModifierAccumulator,
    ) -> ModifierAccumulator {
        self.add_local_modifiers(
            id,
            province,
            key,
            modifiers,
            || self.province_tolerance(id),
            LocalContext::default(),
        )
    }

    fn add_local_modifiers(
        &self,
        id: u32,
        province: &Province,
        key: ModifierKey,
        modifiers: ModifierAccumulator,
        tolerance: impl FnOnce() -> Option<Money>,
        context: LocalContext<'_>,
    ) -> ModifierAccumulator {
        self.local_modifiers_with_yields(id, province, key, modifiers, tolerance, context)
            .modifiers
    }

    fn local_modifiers_with_yields(
        &self,
        id: u32,
        province: &Province,
        key: ModifierKey,
        mut modifiers: ModifierAccumulator,
        tolerance: impl FnOnce() -> Option<Money>,
        context: LocalContext<'_>,
    ) -> LocalModifiers {
        self.collect_blockaded(id, key, &mut modifiers);
        self.collect_fort_modifiers(id, province, key, &mut modifiers);
        let sources = self.modifier_sources(key);
        self.collect_settlement(id, key, &mut modifiers, context.timed);
        let administration = self.collect_local_yields(id, key, &mut modifiers, &context);
        self.collect_infrastructure(id, province, key, &mut modifiers);
        self.collect_state_actions(
            id,
            province.owner.as_deref(),
            key,
            administration.as_ref().and_then(|a| a.pasha),
            &mut modifiers,
        );
        if sources.land_goods {
            self.collect_land_goods(id, province, &mut modifiers, context.production_month);
        }
        if sources.devastation
            && let Some(rate) =
                self.scaled_devastation(id, self.economy_rules.devastation_permille[&key], None)
            && rate != 0
        {
            modifiers.push(crate::ModifierEntry {
                scope: crate::ModifierScope::Province,
                source: crate::ModifierSource::Devastation,
                value: crate::ModifierValue::Permille(rate),
            });
        }
        if sources.prosperity && self.province_is_prosperous(id) {
            modifiers.push(crate::ModifierEntry {
                scope: crate::ModifierScope::Province,
                source: crate::ModifierSource::Prosperity,
                value: self.economy_rules.prosperity_modifiers[&key],
            });
        }
        if sources.under_siege
            && province.under_siege()
            && let Some(rate) = match key {
                ModifierKey::ProvinceTradePowerModifier => {
                    self.economy_rules.siege_trade_power_permille
                }
                ModifierKey::LocalInstitutionSpread => {
                    self.economy_rules.siege_institution_spread_permille
                }
                _ => None,
            }
        {
            modifiers.push(crate::ModifierEntry {
                scope: crate::ModifierScope::Province,
                source: crate::ModifierSource::UnderSiege,
                value: crate::ModifierValue::Permille(rate),
            });
        }
        if sources.occupied
            && let Some(owner) = province.owner.as_deref()
            && let Some(controller) = province.controller.as_deref()
            && owner != controller
            && self.is_city(id)
            && controller != crate::REBEL_TAG
            && self.at_war(owner, controller)
        {
            modifiers.push(crate::ModifierEntry {
                scope: crate::ModifierScope::Province,
                source: crate::ModifierSource::Occupied,
                value: self.economy_rules.occupied_modifiers[&key],
            });
        }
        self.collect_center_modifiers(id, key, &mut modifiers);
        if key == ModifierKey::GoodsProducedModifier
            && let Some(owner) = province.owner.as_deref()
        {
            self.collect_league_goods(id, owner, &mut modifiers);
        }
        self.collect_company_modifiers(id, key, &mut modifiers, context.regions);
        if province.hre && !self.hre.dissolved {
            for r in self.enacted() {
                for &(k, value) in &r.province_modifiers {
                    if k == key {
                        modifiers.push(crate::ModifierEntry {
                            scope: crate::ModifierScope::Province,
                            source: crate::ModifierSource::HreReform {
                                reform_id: r.id.clone(),
                            },
                            value,
                        });
                    }
                }
            }
        }
        self.collect_seat_modifiers(id, province, key, &mut modifiers);
        self.collect_timed_province_modifiers_with(id, key, &mut modifiers, context.timed);
        self.collect_trade_center_province_modifiers(id, province, key, &mut modifiers);
        if key == ModifierKey::GlobalColonialGrowth
            && let Some(site) = self.colony_rules.sites.get(&id)
            && let Some(climate) = &site.climate
            && let Some(&growth) = self.colony_rules.climate_growth.get(climate)
        {
            modifiers.push(crate::ModifierEntry {
                scope: crate::ModifierScope::Province,
                source: crate::ModifierSource::Climate {
                    id: climate.clone(),
                },
                value: crate::ModifierValue::Flat(growth),
            });
        }
        if matches!(
            key,
            ModifierKey::LocalManpowerModifier
                | ModifierKey::LocalSailorsModifier
                | ModifierKey::LocalTaxModifier
                | ModifierKey::GlobalMissionaryStrength
        ) {
            self.collect_culture_modifier(id, key, &mut modifiers);
        }
        if key == ModifierKey::LocalManpowerModifier
            && let Some(owner) = province.owner.as_deref()
        {
            let conditional = match self.culture_status(id) {
                Some(CultureStatus::Primary) => Some(ModifierKey::ManpowerInOwnCultureProvinces),
                Some(CultureStatus::Accepted) => {
                    Some(ModifierKey::ManpowerInAcceptedCultureProvinces)
                }
                _ => None,
            };
            if let Some(conditional) = conditional {
                self.collect_mechanic_modifiers(
                    &ModifierCountry::new(self, owner),
                    conditional,
                    &mut modifiers,
                );
            }
        }
        if matches!(
            key,
            ModifierKey::LocalManpowerModifier | ModifierKey::LocalInstitutionSpread
        ) && let Some(tag) = &province.owner
            && province.religion.is_some()
            && self
                .country(tag)
                .is_some_and(|c| c.religion == province.religion)
        {
            let conditional = if key == ModifierKey::LocalManpowerModifier {
                ModifierKey::ManpowerInTrueFaithProvinces
            } else {
                ModifierKey::InstitutionSpreadFromTrueFaith
            };
            self.collect_timed_country_modifiers(
                tag,
                conditional,
                &self.modifier_sources(conditional),
                &mut modifiers,
                None,
            );
            if conditional == ModifierKey::ManpowerInTrueFaithProvinces {
                self.collect_policy_modifiers(tag, conditional, &mut modifiers);
            }
        }
        if matches!(
            key,
            ModifierKey::LocalTaxModifier | ModifierKey::GoodsProducedModifier
        ) && let Some(rate) = self.intolerance_rate(key, tolerance)
        {
            modifiers.push(crate::ModifierEntry {
                scope: crate::ModifierScope::Province,
                source: crate::ModifierSource::ReligiousIntolerance,
                value: crate::ModifierValue::Permille(rate),
            });
        }
        if !key.is_political_rate() {
            self.collect_building_modifiers(province, key, &mut modifiers);
        }
        LocalModifiers {
            modifiers,
            administration: administration.map(|a| (a.status, a.grade)),
        }
    }

    fn collect_country_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        modifiers: &mut ModifierAccumulator,
    ) {
        self.collect_country_modifiers_for(&ModifierCountry::new(self, tag), key, modifiers, None);
    }

    fn collect_country_modifiers_for<'a>(
        &'a self,
        input: &ModifierCountry<'_>,
        key: ModifierKey,
        modifiers: &mut ModifierAccumulator,
        timed: Option<&script::TimedInputs<'a>>,
    ) {
        let tag = input.tag;
        if key.is_political_rate() {
            for id in self.owned_land_provinces(tag) {
                self.collect_building_modifiers(&self.provinces[&id], key, modifiers);
            }
        }
        if key == ModifierKey::Merchants {
            self.collect_company_merchants(tag, modifiers);
        }
        self.collect_center_global(tag, key, modifiers);
        self.collect_total_blockaded(tag, key, modifiers);
        if key == ModifierKey::WarExhaustion {
            self.collect_total_occupation(tag, modifiers);
        }
        self.collect_recruitment(tag, key, modifiers);
        self.collect_war_taxes(tag, key, modifiers);
        self.collect_faction_modifiers(tag, key, modifiers);
        self.collect_tradition_modifiers(tag, key, modifiers);
        self.collect_professionalism_modifiers(tag, key, modifiers);
        self.collect_capacity_penalty(tag, key, modifiers);
        self.collect_imperial_modifiers(tag, key, modifiers);
        self.collect_papal_modifiers(tag, key, modifiers);
        self.collect_marriage_modifiers(tag, key, modifiers);
        self.collect_rival_modifiers(tag, key, modifiers);
        self.collect_great_power_modifiers(tag, key, modifiers);
        self.collect_estate_modifiers(tag, key, modifiers);
        self.collect_government_modifiers(input, key, modifiers);
        self.collect_government_balance_modifiers(tag, key, modifiers);
        self.collect_mechanic_modifiers(input, key, modifiers);
        self.collect_daimyo_modifiers(tag, key, modifiers);
        let sources = self.modifier_sources(key);
        if sources.league {
            self.collect_league_modifiers(tag, key, modifiers);
        }
        if sources.campaign {
            self.collect_campaign(tag, key, modifiers);
        }
        if sources.age != 0 {
            self.collect_age_modifiers(tag, key, sources.age, modifiers);
        }
        self.collect_timed_country_modifiers(tag, key, &sources, modifiers, timed);
        if sources.subject {
            self.collect_subject_benefits(tag, key, modifiers);
        }
        if sources.subject_overlord {
            self.collect_subject_overlord_modifiers(tag, key, modifiers);
        }
        if !self.subject_upgrade_ties.is_empty() {
            self.collect_subject_upgrade_modifiers(tag, key, modifiers);
        }
        if sources.center_country {
            self.collect_trade_center_country_modifiers(tag, key, modifiers);
        }
        if sources.institution {
            self.collect_institution_modifiers(tag, key, modifiers);
        }
        if sources.tradition || sources.idea {
            let groups = input.required().idea_groups();
            // 未选任何组时只有传统生效。已选的空组仍可能有完成奖励。
            if sources.tradition || !groups.is_empty() {
                self.collect_idea_entries(tag, groups, key, modifiers);
            }
        }
        if sources.politics != 0 {
            self.collect_politics_country_modifiers(input, key, sources.politics, modifiers);
        }
        if sources.advisor {
            self.collect_advisor_modifiers(tag, key, modifiers);
        }
        self.collect_celestial_modifiers(tag, key, modifiers);
        self.collect_economy_country_modifiers(key, modifiers);
        if sources.technology {
            self.collect_technology_modifiers(tag, key, modifiers);
        }
        if sources.colony {
            self.collect_colony_modifiers(tag, key, modifiers);
        }
        if sources.economy {
            self.collect_country_rule_modifiers(tag, key, modifiers);
        }
        if sources.religion {
            self.collect_faith_modifiers(input, key, modifiers);
        }
        self.collect_faith_resource_modifiers(input, key, modifiers);
        self.collect_policy_entries(input, key, modifiers);
        self.collect_reform_modifiers(tag, key, modifiers);
        self.collect_decree_modifiers(tag, key, modifiers);
        self.collect_parliament_modifiers(tag, key, modifiers);
        if key == ModifierKey::GarrisonSizeModifier {
            for (owner, entry) in siege::monument_garrison_modifiers(
                |id| self.province(id),
                &self.monument_garrison_permille,
            ) {
                if owner == tag {
                    modifiers.push(entry);
                }
            }
        }
    }

    /// 按省份编号返回国家拥有的有效陆地；未知国家返回空迭代器。
    pub fn owned_land_provinces(&self, country: &str) -> impl Iterator<Item = u32> + '_ {
        self.owned_land.get(country).into_iter().flatten().copied()
    }

    /// Active provinces owned or controlled by one country, once each in map order.
    fn territory_ids(&self, tag: &str) -> impl Iterator<Item = u32> + '_ {
        static EMPTY: BTreeSet<u32> = BTreeSet::new();
        self.owned_land
            .get(tag)
            .unwrap_or(&EMPTY)
            .union(self.extra_territory.get(tag).unwrap_or(&EMPTY))
            .copied()
    }

    fn update_control_link(
        extra: &mut Shared<BTreeMap<String, BTreeSet<u32>>>,
        id: u32,
        province: &Province,
        next: Option<&str>,
    ) {
        let owner = province.owner.as_deref();
        if let Some(old) = province
            .controller
            .as_deref()
            .filter(|old| Some(*old) != owner)
            && let Some(ids) = extra.get_mut(old)
        {
            ids.remove(&id);
            if ids.is_empty() {
                extra.remove(old);
            }
        }
        if let Some(tag) = next.filter(|tag| Some(*tag) != owner) {
            extra.entry(tag.to_owned()).or_default().insert(id);
        }
    }

    pub fn provinces(&self) -> &BTreeMap<u32, Province> {
        self.provinces.as_map()
    }

    /// 按省份编号顺序借用实体，不建立额外的省份表。
    pub fn province_entries(&self) -> impl Iterator<Item = (&u32, &Province)> {
        self.provinces.iter()
    }

    pub(crate) fn capture_entities(&self) -> (Vec<Country>, BTreeMap<u32, Province>) {
        (
            self.countries.values().cloned().collect(),
            self.provinces
                .iter()
                .map(|(&id, province)| (id, province.clone()))
                .collect(),
        )
    }

    pub fn province(&self, id: u32) -> Option<&Province> {
        self.provinces.get(&id)
    }

    /// 借用注册表中的同一国家，不在每个省份内复制国家状态。
    /// 无所有者或省份不存在时返回 None。
    pub fn province_owner(&self, id: u32) -> Option<&Country> {
        self.country(self.province(id)?.owner.as_deref()?)
    }

    pub(crate) fn set_in_empire(&mut self, id: u32, join: bool) {
        if let Some(p) = self.provinces.get_mut(&id)
            && p.kind == crate::ProvinceKind::Land
            && p.hre != join
        {
            p.hre = join;
            self.change_log.province(
                DirtyDomains::HRE | DirtyDomains::MAP_CONTROL | DirtyDomains::MODIFIERS,
                id,
                p.owner.as_deref(),
            );
            self.change_log.map_control_provinces.insert(id);
        }
    }
    fn set_province_controller(&mut self, id: u32, controller: &str) {
        if self.port_sea(id).is_some()
            && self
                .economy_rules
                .occupied_modifiers
                .contains_key(&ModifierKey::LocalSailorsModifier)
            && let Some(owner) = self.provinces[&id].owner.clone()
        {
            self.change_sailor_capacity(&owner, |w| w.update_province_controller(id, controller));
        } else {
            self.update_province_controller(id, controller);
        }
    }

    fn update_province_controller(&mut self, id: u32, controller: &str) {
        let province = self.provinces.get_mut(&id).unwrap();
        self.rebels.besiegers.remove(&id);
        self.rebels.province_occupiers.remove(&id);
        self.rebels.occupied_since.remove(&id);
        let domains = DirtyDomains::REBELS
            | DirtyDomains::BLOCKADES
            | DirtyDomains::MANPOWER
            | DirtyDomains::MODIFIERS
            | DirtyDomains::MAP_CONTROL
            | DirtyDomains::TRADE
            | DirtyDomains::PROVINCE_ECO
            | DirtyDomains::TREASURY
            | DirtyDomains::MILITARY;
        self.change_log
            .province(domains, id, province.owner.as_deref());
        if let Some(previous) = &province.controller {
            self.change_log.country(domains, previous);
        }
        self.change_log.country(domains, controller);
        self.change_log.map_control_provinces.insert(id);
        if self.active_provinces.contains(&id) {
            Self::update_control_link(&mut self.extra_territory, id, province, Some(controller));
        }
        if let Some(s) = &mut province.siege {
            s.assault = None;
        }
        province.controller = Some(controller.to_owned());
        self.lose_hostile_depots(id, controller);
        self.control_changed = true;
        self.visibility.invalidate_territory();
        self.remember_lockstep_control(controller, id);
    }

    pub fn change_log(&self) -> &WorldChangeLog {
        &self.change_log
    }

    pub fn take_map_control_changes(&mut self) -> (BTreeSet<u32>, bool) {
        self.change_log.take_map_control_changes()
    }

    pub fn take_change_log(&mut self) -> WorldChangeLog {
        let revision = self.change_log.revision;
        std::mem::replace(
            &mut self.change_log,
            WorldChangeLog {
                revision,
                ..WorldChangeLog::default()
            },
        )
    }

    /// Merge the current transaction's writes into the earlier day log. Both
    /// logs use the same revision sequence started by `take_change_log`.
    pub(crate) fn commit_change_log(
        &mut self,
        mut earlier: WorldChangeLog,
        ledger: Option<&mut TradeLedger>,
    ) {
        if let Some(date) = self.modifier_date.max(self.trading_policy_date) {
            self.review_trading_policies(date, ledger.map(|ledger| (ledger, earlier.revision)));
        }
        let delta = self.take_change_log();
        earlier.revision = delta.revision;
        earlier.domains.insert(delta.domains);
        earlier.countries.extend(delta.countries);
        earlier.provinces.extend(delta.provinces);
        earlier.armies.extend(delta.armies);
        earlier
            .map_control_provinces
            .extend(delta.map_control_provinces);
        earlier.map_ownership_changed |= delta.map_ownership_changed;
        earlier.month_ticked |= delta.month_ticked;
        self.change_log = earlier;
    }

    /// 取出并清除“控制者已变化”标记，供政治地图刷新一次。
    pub fn take_control_changed(&mut self) -> bool {
        std::mem::take(&mut self.control_changed)
    }
}
