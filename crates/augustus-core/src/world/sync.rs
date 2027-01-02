// SPDX-License-Identifier: GPL-3.0-only

//! Per-view replication. Keep one SeatSnapshot per distinct target on the authority.
//! Start a new stream (including a fresh baseline) whenever the target changes.
//! The receiving world is read-only between commits. Never advance its simulation.

pub use crate::naval::{
    Expedition, NavalBattle, NavalBattleReport, NavalBattleSide, NavalBattleTotals,
};
use crate::{
    DirtyDomains as D,
    script::{Evaluator, PendingEvent, ScopeTarget, TimedModifier},
    *,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap as Map, BTreeSet as Set, VecDeque};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SeatSyncTarget {
    Country(String),
    Observer { focus: Option<String> },
}

impl SeatSyncTarget {
    pub(crate) fn own(&self) -> Option<&str> {
        match self {
            Self::Country(tag) => Some(tag),
            Self::Observer { focus } => focus.as_deref(),
        }
    }
    pub(crate) fn observer(&self) -> bool {
        matches!(self, Self::Observer { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingChoice {
    pub event: PendingEvent,
    pub legal_option_mask: u32,
}

pub type VisibleArmy = Army;
pub type VisibleFleet = Fleet;
pub type SyncEvent = SimulationEvent;

// An absent field is unchanged. A present null must survive decoding as
// Some(None) so cancellation and loss of sight can clear an old value.
fn present<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(
    input: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(input).map(Some)
}

macro_rules! fields {
    ($patch:ident, $entity:ty, $($key:ident: $ty:ty),+ $(,)? $(; $marker:ident, $color:ident)?) => {
        #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
        pub struct $patch {
            $(
                #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "present")]
                pub $key: Option<$ty>,
            )+
            $(
                /// Seat-projected map marker only. None retains, false clears, true sets.
                #[serde(default, skip_serializing_if = "Option::is_none")]
                pub $marker: Option<bool>,
                #[serde(default,skip_serializing_if="Option::is_none")]
                pub $color:Option<RevolutionMarker>,
            )?
        }

        impl $patch {
            fn between(old: Option<&$entity>, new: &$entity) -> Option<Self> {
                let patch = Self {
                    $($key: old.is_none_or(|v| v.$key != new.$key).then(|| new.$key.clone()),)+
                    $($marker: None,$color:None,)?
                };
                ($(patch.$key.is_some())||+).then_some(patch)
            }

            fn write(&self, to: &mut $entity) {
                $(if let Some(value) = &self.$key { to.$key = value.clone(); })+
            }
        }
    }
}

fields!(
    ProvinceSyncPatch,
    Province,
    owner: Option<String>,
    controller: Option<String>,
    city_name: Option<String>,
    culture: Option<String>,
    religion: Option<String>,
    trade_good: Option<String>,
    development: Development,
    buildings: Set<String>,
    infrastructure: Option<crate::Infrastructure>,
    great_projects: Map<String, crate::building::GreatProjectState>,
    cores: Set<String>,
    garrison: Option<u32>,
    siege: Option<SiegeProgress>,
    occupation: Option<OccupationProgress>,
    fort_mothballed: bool,
    construction: Option<Construction>,
    construction_order_id: u32,
    coring: Option<Coring>,
    conversion: Option<Conversion>,
    culture_conversion: Option<CultureConversion>,
    local_autonomy_milli: u32,
    autonomy_changed_until: Option<GameDate>,
    autonomy_action: Option<AutonomyAction>,
    hre: bool,
    ; trade_company_member, revolution
);

fields!(
    CountryPublicPatch,
    Country,
    capital: Option<u32>,
    merchants: Map<String, MerchantAssignment>,
    accepted_cultures: Set<String>,
    primary_culture: Option<String>,
    religion: Option<String>,
    secondary_religion: Option<String>,
    religious_school: Option<String>,
    adm_tech: Option<u32>,
    dip_tech: Option<u32>,
    mil_tech: Option<u32>,
    monarch: Option<CourtPerson>,
    heir: Option<CourtPerson>,
    consort: Option<CourtPerson>,
    idea_groups: Vec<IdeaGroupProgress>,
    stability: i8,
    prestige_milli: i32,
    legitimacy_milli: u32,
    war_exhaustion_milli: u16,
    military: Option<CountryMilitary>,
    absolutism_milli: u32,
    mercantilism_milli: u32,
    government: Option<GovernmentPublic>,
    override_name: Option<String>,
    override_color: Option<[u8; 3]>,
);

fields!(
    CountryOwnPatch,
    Country,
    finances: CountryFinances,
    monarch_power: MonarchPowerPool,
    national_focus: Option<crate::MonarchPowerKind>,
    merchant_journeys: Vec<crate::MerchantJourney>,
    manpower: Option<ManpowerPool>,
    reform_progress_milli: i64,
    government_mechanics: GovernmentMechanicState,
    faith_resources: FaithResourceState,
    policies: PolicyState,
    parliament: crate::ParliamentState,
    government_balances: Option<[(u32, i32); 3]>,
    automatic_missionaries: u32,
);

/// Keyed upserts and tombstones. The baseline contains only upserts.
pub type Rows<K, V> = Map<K, Option<V>>;

fn diff<K: Ord + Clone, V: Clone + PartialEq>(old: &Map<K, V>, new: &Map<K, V>) -> Rows<K, V> {
    let mut rows = Map::new();
    for (key, value) in new {
        if old.get(key) != Some(value) {
            rows.insert(key.clone(), Some(value.clone()));
        }
    }
    for key in old.keys() {
        if !new.contains_key(key) {
            rows.insert(key.clone(), None);
        }
    }
    rows
}

fn write_rows<K: Ord + Clone, V: Clone>(to: &mut Map<K, V>, rows: &Rows<K, V>) {
    for (key, value) in rows {
        if let Some(value) = value {
            to.insert(key.clone(), value.clone());
        } else {
            to.remove(key);
        }
    }
}

// Keep extraction, tombstone handling and invalidation paired. In particular,
// don't touch shared maps at all on an empty patch.
macro_rules! tables {
    (@write $world:ident, $rows:expr, ages.$field:ident, $own:expr) => {
        for (tag, value) in $rows {
            if value.is_some() || $world.ages.countries.contains_key(tag) {
                let age = $world.ages.countries.entry(tag.clone()).or_default();
                tables!(@age age, $field, value);
            }
        }
    };
    (@age $age:ident, abilities, $value:ident) => {
        $age.abilities = $value.clone().unwrap_or_default();
    };
    (@age $age:ident, golden_age_until, $value:ident) => {
        $age.golden_age_until = *$value;
    };
    (@write $world:ident, $rows:expr, estates.estate_privileges, $own:expr) => {
        let mut countries = $world.estates().countries.clone();
        for (tag, value) in $rows {
            if Some(tag.as_str()) == $own {
                continue;
            }
            match value {
                None => {
                    countries.remove(tag);
                }
                Some(slots) => {
                    countries.insert(
                        tag.clone(),
                        crate::CountryEstateState {
                            slots: slots
                                .iter()
                                .map(|(estate_id, ids)| {
                                    (
                                        estate_id.clone(),
                                        crate::CountryEstateSlot {
                                            privileges: ids
                                                .iter()
                                                .map(|id| crate::GrantedPrivilege {
                                                    id: id.clone(),
                                                    granted_on: public_granted_on(),
                                                    cooldown_until: None,
                                                })
                                                .collect(),
                                            ..Default::default()
                                        },
                                    )
                                })
                                .collect(),
                            ..Default::default()
                        },
                    );
                }
            }
        }
        $world.estates.countries = countries.into();
    };
    (@write $world:ident, $rows:expr, military.armies, $own:expr) => {
        for (&id, row) in $rows {
            if let Some(army) = row {
                $world.military.armies.insert(id, army.clone());
            } else {
                $world.military.armies.remove(&id);
            }
        }
    };
    (@write $world:ident, $rows:expr, $domain:ident.$field:ident, $own:expr) => {
        write_rows(&mut $world.$domain.$field, $rows);
    };
    ($($(#[$attr:meta])* $name:ident: $k:ty, $v:ty => $domain:ident.$field:ident, $bit:ident;)+) => {
        #[derive(Default)]
        struct Tables {
            $($name: Map<$k, $v>,)+
        }

        #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
        pub struct TablePatch {
            $($(#[$attr])* pub $name: Rows<$k, $v>,)+
            // Storage only. Extensions have their own wire section after the legacy tables/lists.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            pub extensions: Option<Box<DeltaExtensions>>,
        }

        impl Tables {
            fn changes(&self, old: &Self) -> TablePatch {
                TablePatch {
                    $($name: diff(&old.$name, &self.$name),)+
                    extensions: None,
                }
            }
        }

        impl TablePatch {
            fn write(&self, world: &mut World, own: Option<&str>) {
                $(if !self.$name.is_empty() {
                    tables!(@write world, &self.$name, $domain.$field, own);
                    world.change_log.domains.insert(D::$bit);
                })+
                if !self.trade_center_levels.is_empty() {
                    world.change_log.domains.insert(D::TRADE | D::MODIFIERS | D::CONSTRUCTION);
                }
            }
        }
    }
}

fn public_granted_on() -> GameDate {
    GameDate::new(1, 1, 1).expect("valid epoch date")
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HreSyncState {
    pub dissolved: bool,
    pub emperor: Option<String>,
    pub authority_milli: i32,
    pub reform_track: crate::HreReformTrack,
    pub enacted_reforms: Vec<String>,
    pub electors: Set<String>,
    pub elector_votes: Map<String, String>,
    pub vote_cooldowns: Map<String, GameDate>,
    pub free_cities: Set<String>,
    pub dominant_religion: String,
    pub religion_locked: bool,
    pub religion_treaty: bool,
    pub internal_peace: bool,
    pub inheritable: bool,
    pub catholic_league: Set<String>,
    pub protestant_league: Set<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnPapacySync {
    pub influence_milli: u32,
    pub bought_indulgence_until: Option<GameDate>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PapacySyncState {
    pub papal_tag: String,
    pub controller: Option<String>,
    pub curia_treasury: Money,
    pub reform_desire_milli: u32,
    pub reform_desire_scale_permille: u32,
    pub protestant_enabled_on: Option<GameDate>,
    pub active_golden_bull: Option<String>,
    pub crusade_target: Option<String>,
    pub crusade_until: Option<GameDate>,
    pub excommunicated: Map<String, GameDate>,
    pub cardinal_provinces: Set<u32>,
    pub reformation_centers: Map<u32, String>,
    pub invested_by_country: Map<String, u32>,
    pub own: Option<OwnPapacySync>,
}

type Pair = (String, String);
tables! {
    #[serde(default)]
    age_abilities: String, Set<String> => ages.abilities, AGES;
    #[serde(default)]
    golden_age_until: String, GameDate => ages.golden_age_until, AGES;
    #[serde(default)]
    active_disasters: String, ActiveDisaster => disasters.active, DISASTERS;
    armies: u32, VisibleArmy => military.armies, MILITARY;
    generals: u32, Leader => military.generals, MILITARY;
    battles: u32, Battle => military.battles, MILITARY;
    reports: u32, BattleReport => military.battle_reports, MILITARY;
    recruitments: u32, Vec<Recruitment> => military.recruitments, MILITARY;
    fleets: u32, VisibleFleet => naval.fleets, MILITARY;
    cargo: u32, Map<u32, Army> => naval.cargo, MILITARY;
    orders: u32, Vec<ShipOrder> => naval.orders, MILITARY;
    wars: u32, War => war_state.active, DIPLOMACY;
    #[serde(default)]
    peace_offers: u64, PeaceOffer => war_state.peace_offers, DIPLOMACY;
    diplomatic_offers: u64, crate::DiplomaticOffer => diplomacy.diplomatic_offers, DIPLOMACY;
    subjects: String, SubjectRelation => diplomacy.subjects, DIPLOMACY;
    tributary_overlords: String, String => diplomacy.tributary_overlords, DIPLOMACY;
    trade_league_leaders: String, String => diplomacy.trade_league_leaders, DIPLOMACY;
    coalitions: String, Set<String> => diplomacy.coalitions, DIPLOMACY;
    claims: String, Set<u32> => diplomacy.claims, DIPLOMACY;
    permanent_claims: String, Set<u32> => diplomacy.permanent_claims, DIPLOMACY;
    #[serde(with = "crate::diplomacy::pair_entries")]
    opinions: Pair, Vec<OpinionModifier> => diplomacy.opinions, DIPLOMACY;
    #[serde(with = "crate::diplomacy::pair_entries")]
    insult_cbs: Pair, GameDate => diplomacy.insult_cbs, DIPLOMACY;
    #[serde(with = "crate::diplomacy::pair_entries")]
    alliance_cooldowns: Pair, GameDate => diplomacy.alliance_cooldowns, DIPLOMACY;
    #[serde(default, with = "crate::diplomacy::pair_entries")]
    rivals: Pair, GameDate => diplomacy.rivals, DIPLOMACY;
    #[serde(default, with = "crate::diplomacy::pair_entries")]
    rival_bans: Pair, GameDate => diplomacy.rival_bans, DIPLOMACY;
    #[serde(with = "crate::diplomacy::pair_entries")]
    insult_opinion_expirations: Pair, GameDate => diplomacy.insult_opinion_expirations, DIPLOMACY;
    origins: String, InstitutionOrigin => institutions.origins, INSTITUTIONS;
    trade_center_levels: u32, u8 => institutions.trade_center_levels, INSTITUTIONS;
    country_embraced: String, Set<String> => institutions.country_embraced, INSTITUTIONS;
    active_colonies: u32, ColonyProgress => colonies.active_colonies, COLONIES;
    native_populations: u32, u32 => colonies.native_populations, COLONIES;
    factions: u32, RebelFaction => rebels.factions, REBELS;
    army_factions: u32, u32 => rebels.army_factions, REBELS;
    province_occupiers: u32, u32 => rebels.province_occupiers, REBELS;
    besiegers: u32, u32 => rebels.besiegers, REBELS;
    occupied_since: u32, GameDate => rebels.occupied_since, REBELS;
    separatism_milli: u32, u32 => rebels.separatism_milli, REBELS;
    completed: String, Set<String> => missions.completed, MISSIONS;
    country_modifiers: String, Vec<TimedModifier> => script_state.country_modifiers, MODIFIERS;
    province_modifiers: u32, Vec<TimedModifier> => script_state.province_modifiers, MODIFIERS;
    global_event_targets: String, ScopeTarget => script_state.global_event_targets, SCRIPT;
    #[serde(default)]
    estate_privileges: String, Map<String, Vec<String>> => estates.estate_privileges, ESTATES;
    #[serde(default)]
    knowledge_sharing:String,crate::KnowledgeSharing=>diplomacy.knowledge_sharing,DIPLOMACY;
}

/// 只发送本席或只读焦点的有效贤能，整行替换使失格时也能清空。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CelestialSyncState {
    pub seat: CelestialSyncSeat,
    pub own_meritocracy: Option<Money>,
    /// 仅在位皇帝的控制席需要改革修正。托管和旁观均用空集撤销。
    #[serde(deserialize_with = "crate::celestial::deserialize_reforms")]
    pub own_reforms: Set<String>,
}

/// 联机只传余额和在行诏令。月账由服务器单独授权查询，余数仅存于权威世界。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CelestialSyncSeat {
    #[default]
    Hidden,
    Vacant,
    Dismantled,
    Held {
        holder: String,
        mandate: Money,
        decree: Option<ActiveCelestialDecree>,
    },
}

impl CelestialSyncSeat {
    fn restore(&self) -> CelestialSeat {
        match self {
            Self::Hidden => CelestialSeat::Disabled,
            Self::Vacant => CelestialSeat::Vacant,
            Self::Dismantled => CelestialSeat::Dismantled,
            Self::Held {
                holder,
                mandate,
                decree,
            } => CelestialSeat::Held {
                holder: holder.clone(),
                mandate: CelestialAccount {
                    balance: *mandate,
                    ..Default::default()
                },
                decree: decree.clone().map(Box::new),
            },
        }
    }
}

/// 本席的外交官命令槽。序号只在当前视图内递增，空行撤销上一次派遣。
#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpySlots {
    pub actor: String,
    pub revision: u64,
    pub assignments: Vec<(usize, SpyAssignment)>,
}

#[derive(Default, Clone)]
struct Lists {
    alliances: Set<Pair>,
    guarantees: Set<Pair>,
    military_access: Set<Pair>,
    historical_friends: Set<Pair>,
    historical_rivals: Set<Pair>,
    truces: Vec<Truce>,
    naval_battles: Vec<NavalBattle>,
    naval_reports: VecDeque<NavalBattleReport>,
    global_flags: Set<String>,
    pending_events: Vec<PendingChoice>,
    diplomats: Option<DiplomatPool>,
    own_spy_slots: SpySlots,
    sailors: Option<u32>,
    expedition: Option<Expedition>,
    colonists: Option<Vec<ColonistTask>>,
    tolerance_penalty_until: Option<GameDate>,
    country_flags: Option<Set<String>>,
    country_flag_dates: Option<Map<String, GameDate>>,
    country_variables: Option<Map<String, i64>>,
    enacted_decisions: Option<Set<String>>,
    current_age: String,
    age_transition_started_on: Option<GameDate>,
    enabled_religions: Set<String>,
    own_age_splendor: u32,
    own_age_objectives: Set<String>,
    own_had_golden_age: bool,
    own_disaster_progress: Map<String, u32>,
    own_estates: Option<CountryEstateState>,
    celestial_state: CelestialSyncState,
    hre_state: HreSyncState,
    papacy_state: PapacySyncState,
    dynamic_countries: Map<String, DynamicCountryMeta>,
    own_annexations: Map<String, AnnexationProgress>,
    own_government_history: Option<GovernmentHistory>,
}

fields!(
    ListPatch,
    Lists,
    alliances: Set<Pair>,
    guarantees: Set<Pair>,
    military_access: Set<Pair>,
    historical_friends: Set<Pair>,
    historical_rivals: Set<Pair>,
    truces: Vec<Truce>,
    naval_battles: Vec<NavalBattle>,
    naval_reports: VecDeque<NavalBattleReport>,
    global_flags: Set<String>,
    pending_events: Vec<PendingChoice>,
    diplomats: Option<DiplomatPool>,
    own_spy_slots: SpySlots,
    sailors: Option<u32>,
    expedition: Option<Expedition>,
    colonists: Option<Vec<ColonistTask>>,
    tolerance_penalty_until: Option<GameDate>,
    country_flags: Option<Set<String>>,
 country_flag_dates:Option<Map<String,GameDate>>,
    country_variables: Option<Map<String, i64>>,
    enacted_decisions: Option<Set<String>>,
    current_age: String,
    age_transition_started_on: Option<GameDate>,
    enabled_religions: Set<String>,
    own_age_splendor: u32,
    own_age_objectives: Set<String>,
    own_had_golden_age: bool,
    own_disaster_progress: Map<String, u32>,
    own_estates: Option<CountryEstateState>,
    celestial_state: CelestialSyncState,
    hre_state: HreSyncState,
    papacy_state: PapacySyncState,
    dynamic_countries: Map<String, DynamicCountryMeta>,
    own_annexations: Map<String, AnnexationProgress>,
    own_government_history: Option<GovernmentHistory>,
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MonthlyPowerChange {
    Set([i64; 3]),
    Clear,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdministrationSummary {
    pub capacity_milli: u64,
    pub used_milli: u64,
    pub state_maintenance: Money,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VisibleCoreLevel {
    Territorial,
    Full,
}

/// Only projected, authorized rows. Rows use None for removal, including loss of access.
/// Names refer to public definitions, never to a runtime purchase or undiscovered target.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeltaExtensions {
    pub marriages: Rows<String, Vec<String>>,
    pub throne_claims: Rows<String, Vec<String>>,
    pub public_courts: Rows<String, PublicCourt>,
    pub court_version: Rows<String, u64>,
    pub succession_version: Rows<String, u64>,
    pub reformation_progress: Rows<u32, (u32, u32)>,
    pub church_version: Rows<String, u64>,
    pub interaction_version: Rows<String, u64>,
    pub identity_generations: Rows<String, u64>,
    pub identity_links: Rows<String, (String, u64)>,
    pub idea_version: Rows<String, u64>,
    pub formation_version: Rows<String, u64>,

    pub revolution_version: Option<u64>,
    pub revolution_target: Rows<String, u64>,
    pub authority: Rows<String, AuthorityView>,
    pub revolution_progress: Rows<u32, u32>,
    pub guard_capacity: Rows<String, GuardCapacity>,
    pub army_training: Rows<u64, ArmyTraining>,
    pub french_events: Rows<u64, bool>,

    pub great_powers: Rows<String, GreatPowerBadge>,
    pub own_great_power: Rows<String, GreatPowerDetail>,
    pub great_powers_version: Option<u64>,
    pub rivals: Rows<String, Vec<String>>,
    pub embargoes: Rows<String, Vec<String>>,
    /// Thresholds are derived from the displayed integer (25 and 50).
    pub power_projection: Rows<String, ProjectionBadge>,
    pub rivalry_quote_version: Rows<String, u64>,
    pub projection_version: Rows<String, u64>,
    pub trade_centers: Rows<u32, u32>,
    pub mercenary_units: Rows<u64, u32>,
    pub commanders: Rows<u64, (u32, u32)>,
    pub blockade_coverage: Rows<u32, u32>,
    pub mercenary_reserves: Rows<u64, u64>,
    pub mercenary_quote_version: Rows<String, u64>,
    pub assignment_version: Rows<String, u64>,
    pub port_devastation: Rows<u32, u32>,
    /// Owner-only contributions. Neither the state progress nor the land RNG is projected.
    pub devastation_units: Rows<u32, Money>,
    pub devastation_goods: Rows<u32, i64>,
    pub prosperous_goods: Rows<u32, bool>,
    pub independent_ports: Rows<String, u32>,
    /// Region -> visible member count, area -> purchased investments, node -> policy.
    pub company_regions: Rows<String, u32>,
    pub investments: Rows<String, Set<String>>,
    pub node_policies: Rows<String, String>,
    pub invalidated_provinces: Set<u32>,
    pub administration: Option<AdministrationSummary>,
    pub core_levels: Rows<u32, VisibleCoreLevel>,
    /// Owner-only state membership. Only true is stored, None removes a row.
    pub state_land: Rows<u32, bool>,
    pub administration_version: Option<u64>,
    pub army_tradition_milli: Option<u32>,
    pub navy_tradition_milli: Option<u32>,
    pub action_version: Option<u64>,
    /// Authorized origin node -> active. No target, progress or random state.
    pub propagation: Rows<String, bool>,
    /// Base-1 province -> number of armies. No paths, owners or sight providers.
    pub military_intel: Rows<u32, u32>,
    /// Private operation ID -> expiry. Details are served only by authorized queries.
    pub covert_effects: Rows<u64, GameDate>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthoritativeDelta {
    pub target: SeatSyncTarget,
    pub date: GameDate,
    pub month_ticked: bool,
    pub visibility: Vec<(u32, u8)>,
    pub provinces: Map<u32, ProvinceSyncPatch>,
    pub province_progress: Rows<u32, Map<String, u32>>,
    pub countries: Map<String, CountryPublicPatch>,
    pub forgotten: Set<String>,
    pub bankrupt_until: Rows<String, GameDate>,
    pub own: Option<CountryOwnPatch>,
    pub budget: Option<MonthlyBudget>,
    /// No update retains the previous value only within the same stream.
    pub monthly_power: Option<MonthlyPowerChange>,
    pub tables: TablePatch,
    pub lists: ListPatch,
    pub events: Vec<SyncEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthoritativeBaseline {
    pub states: Vec<u8>,
    pub initial: AuthoritativeDelta,
}

/// Private authority cursor. Never serialize or send this cache.
pub struct SeatSnapshot {
    human: bool,
    revolution: SeatRevolution,
    dynasties: dynasties::SeatDynasties,
    identities: identities::SeatIdentities,
    forces: forces::SeatForces,
    competition: competition::SeatCompetition,
    great_powers: SeatGreatPowers,
    administration: SeatAdministration,
    limited: bool,
    target: SeatSyncTarget,
    states: Vec<u8>,
    provinces: Map<u32, Province>,
    progress: Map<u32, Map<String, u32>>,
    countries: Map<String, Country>,
    ownership: Map<String, usize>,
    tables: Tables,
    lists: Lists,
    budget: Option<MonthlyBudget>,
    monthly_power: Option<[i64; 3]>,
}

mod administration;
mod dynasties;
mod identities;
pub(crate) use dynasties::DynastyRows;
pub use dynasties::PublicCourt;
mod forces;
pub(crate) use forces::ForceView;
mod competition;
pub use competition::ProjectionBadge;
pub(crate) use competition::PublicCompetition;
mod great_powers;
mod revolution;
pub(crate) use administration::SeatAdministration;
pub(crate) use great_powers::SeatGreatPowers;
pub use great_powers::{GreatPowerBadge, GreatPowerDetail};
pub(crate) use revolution::SeatRevolution;
pub use revolution::{ArmyTraining, AuthorityView, GuardCapacity, RevolutionMarker};
impl SeatSnapshot {
    pub fn retain_visible_events(&self, w: &World, events: &mut Vec<SyncEvent>) {
        let own = self.target.own().filter(|_| !self.target.observer());
        let view = View {
            human: self.human,
            own,
            states: &self.states,
            observer: self.target.observer(),
            known: self
                .ownership
                .keys()
                .map(String::as_str)
                .chain(own)
                .collect(),
            providers: own
                .map(|tag| super::visibility::sight_providers(&w.diplomacy, &w.war_state, tag))
                .unwrap_or_default(),
        };
        events.retain(|e| view.event(e));
    }
}
struct View<'a> {
    human: bool,
    own: Option<&'a str>,
    observer: bool,
    states: &'a [u8],
    providers: Set<&'a str>,
    known: Set<&'a str>,
}

fn select<K: Ord + Clone, V: Clone>(
    map: &Map<K, V>,
    mut keep: impl FnMut(&K, &V) -> bool,
) -> Map<K, V> {
    map.iter()
        .filter(|(k, v)| keep(k, v))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

fn filtered<K: Ord + Clone, V: Clone>(
    map: &Map<K, Vec<V>>,
    mut keep: impl FnMut(&K, &V) -> bool,
) -> Map<K, Vec<V>> {
    let mut result = Map::<K, Vec<V>>::new();
    for (key, items) in map {
        for item in items.iter().filter(|item| keep(key, item)) {
            result.entry(key.clone()).or_default().push(item.clone());
        }
    }
    result
}

fn cb_province(cb: CasusBelli) -> Option<u32> {
    match cb {
        CasusBelli::Conquest { province }
        | CasusBelli::Reconquest { province }
        | CasusBelli::ImperialBan { province } => Some(province),
        _ => None,
    }
}

impl View<'_> {
    fn own(&self, tag: &str) -> bool {
        self.own == Some(tag)
    }
    fn known(&self, tag: &str) -> bool {
        self.observer || self.known.contains(tag)
    }
    fn sight(&self, id: u32) -> u8 {
        self.states.get(id as usize).copied().unwrap_or_default()
    }
    fn visible(&self, id: u32) -> bool {
        self.sight(id) == 2
    }
    fn explored(&self, id: u32) -> bool {
        self.sight(id) > 0
    }
    fn shares(&self, tag: &str) -> bool {
        self.observer || self.providers.contains(tag)
    }
    fn pair(&self, a: &str, b: &str) -> bool {
        self.known(a) || self.known(b)
    }
    fn involved(&self, a: &str, b: &str) -> bool {
        self.own(a) || self.own(b)
    }
    fn private<T: Clone>(&self, map: &Map<String, T>) -> Option<T> {
        self.own.and_then(|tag| map.get(tag)).cloned()
    }

    fn forces(&self, w: &World, t: &mut Tables) {
        let m = &w.military;
        for (&id, a) in m.armies.iter() {
            let shared = self.shares(&a.country);
            if !shared && !self.visible(a.province) {
                continue;
            }
            let mut army = a.clone();
            if !shared {
                army.home_province = 0;
                army.retreat_previous = None;
                army.retreat_return = None;
                if let Some(march) = &mut army.movement {
                    march.legs = vec![march.current_leg().clone()];
                    march.leg_index = 0;
                }
            }
            t.armies.insert(id, army);
        }
        for (&id, f) in &w.naval.fleets {
            let shared = self.shares(&f.country);
            if !shared && !self.visible(f.province) {
                continue;
            }
            let mut fleet = f.clone();
            fleet.admiral = None; // G7.1 carries the binding independently of ship changes.
            if shared {
                if let Some(cargo) = w.naval.cargo.get(&id) {
                    t.cargo.insert(id, cargo.clone());
                }
            } else if let Some(voyage) = &mut fleet.movement {
                voyage.path.truncate(1);
            }
            t.fleets.insert(id, fleet);
        }
        let assigned: Set<_> = t
            .armies
            .values()
            .chain(t.cargo.values().flat_map(Map::values))
            .filter_map(Army::general_id)
            .chain(t.fleets.keys().filter_map(|id| w.fleets()[id].admiral))
            .collect();
        t.generals = select(&m.generals, |id, g| {
            (self.human && self.own(&g.country)) || assigned.contains(id)
        });
        for leader in t.generals.values_mut() {
            if !self.human || !self.own(&leader.country) {
                leader.commissioned = None;
            }
        }
        t.battles = select(&m.battles, |_, b| {
            self.visible(b.province())
                || (0..2)
                    .flat_map(|i| b.side_armies(i))
                    .any(|id| t.armies.get(id).is_some_and(|a| self.own(&a.country)))
        });
        t.reports = select(&m.battle_reports, |_, r| {
            self.visible(r.province)
                || r.sides
                    .iter()
                    .any(|side| side.countries.iter().any(|tag| self.own(tag)))
        });
        t.recruitments = filtered(&m.recruitments, |_, r| self.own(&r.country));
        t.orders = filtered(&w.naval.orders, |_, o| self.own(&o.country));
    }

    fn diplomacy(&self, w: &World, t: &mut Tables) {
        let d = &w.diplomacy;
        t.wars = select(&w.war_state.active, |_, war| {
            war.attackers()
                .keys()
                .chain(war.defenders().keys())
                .any(|tag| self.known(tag))
        });
        if !self.observer {
            for war in t.wars.values_mut() {
                if let Some(goal) = &mut war.historical_goal {
                    goal.country = goal.country.take().filter(|tag| self.known(tag));
                    goal.province = goal.province.filter(|&id| self.explored(id));
                }
                if cb_province(war.casus_belli()).is_some_and(|id| !self.explored(id)) {
                    war.casus_belli = CasusBelli::NoCb;
                }
            }
        }
        // 与普通附庸不同，朝贡不共享视野。任一端未接触时不能借关系发现对方。
        t.tributary_overlords = select(&d.tributary_overlords, |tag, owner| {
            self.known(tag) && self.known(owner)
        });
        t.trade_league_leaders = select(&d.trade_league_leaders, |member, leader| {
            self.known(member) && self.known(leader)
        });
        t.knowledge_sharing = select(&d.knowledge_sharing, |recipient, row| {
            self.involved(recipient, &row.sender)
        });
        t.subjects = select(&d.subjects, |tag, s| self.pair(tag, &s.overlord));
        for (tag, members) in &d.coalitions {
            let known: Set<_> = members
                .iter()
                .filter(|m| self.pair(tag, m))
                .cloned()
                .collect();
            if !known.is_empty() {
                t.coalitions.insert(tag.clone(), known);
            }
        }
        let claims = |entries: &Map<String, Set<u32>>| {
            let mut result = Map::new();
            for (tag, ids) in entries {
                let visible: Set<_> = ids
                    .iter()
                    .copied()
                    .filter(|&id| self.own(tag) || self.explored(id))
                    .collect();
                if !visible.is_empty() {
                    result.insert(tag.clone(), visible);
                }
            }
            result
        };
        t.claims = claims(&d.claims);
        t.permanent_claims = claims(&d.permanent_claims);
        t.opinions = select(&d.opinions, |(a, b), _| self.involved(a, b));
        t.insult_cbs = select(&d.insult_cbs, |(a, b), _| self.involved(a, b));
        t.alliance_cooldowns = select(&d.alliance_cooldowns, |(a, b), _| self.involved(a, b));
        t.rivals = select(&d.rivals, |(a, b), _| self.known(a) && self.known(b));
        t.rival_bans = select(&d.rival_bans, |(a, b), _| self.involved(a, b));
        t.insult_opinion_expirations = select(&d.insult_opinion_expirations, |(a, b), _| {
            self.involved(a, b)
        });
    }

    fn tables(&self, w: &World, controls: bool) -> Tables {
        let mut t = Tables::default();
        self.forces(w, &mut t);
        if !controls {
            for q in t.orders.values_mut().flatten() {
                q.flagship_payment = None;
            }
            t.recruitments.clear();
        }
        // Class and drill are private even when troop strength and paths are shared.
        for army in t
            .armies
            .values_mut()
            .chain(t.cargo.values_mut().flat_map(Map::values_mut))
        {
            if !controls || !self.own(&army.country) {
                army.landing = None;
                for regiment in &mut army.regiments {
                    regiment.class = Default::default();
                    regiment.restore_drill((0, 0)).expect("zero drill");
                }
            }
        }
        self.diplomacy(w, &mut t);
        if controls && let Some(actor) = self.own {
            t.peace_offers = select(&w.war_state.peace_offers, |_, offer| offer.target == actor);
            t.diplomatic_offers = select(&w.diplomacy.diplomatic_offers, |_, offer| {
                offer.target == actor
            });
        }
        for (tag, state) in &w.ages.countries {
            if self.known(tag) {
                if !state.abilities.is_empty() {
                    t.age_abilities.insert(tag.clone(), state.abilities.clone());
                }
                if let Some(until) = state.golden_age_until {
                    t.golden_age_until.insert(tag.clone(), until);
                }
            }
        }
        t.active_disasters = select(&w.disasters.active, |tag, _| self.known(tag));
        for (tag, state) in w.estates.countries.iter() {
            if self.known(tag) {
                let public = state
                    .slots
                    .iter()
                    .map(|(estate_id, slot)| {
                        (
                            estate_id.clone(),
                            slot.privileges.iter().map(|p| p.id.clone()).collect(),
                        )
                    })
                    .collect();
                t.estate_privileges.insert(tag.clone(), public);
            }
        }
        t.origins = w.institutions.origins.clone();
        t.trade_center_levels = select(&w.institutions.trade_center_levels, |id, _| {
            self.explored(*id)
        });
        t.country_embraced = select(&w.institutions.country_embraced, |tag, _| self.known(tag));
        t.active_colonies = select(&w.colonies.active_colonies, |id, _| self.explored(*id));
        for colony in t.active_colonies.values_mut() {
            if !self.own(&colony.owner) {
                colony.native_uprising_cooldown = None;
            }
        }
        t.native_populations = select(&w.colonies.native_populations, |id, _| self.explored(*id));
        let r = &w.rebels;
        t.factions = select(&r.factions, |_, f| controls && self.own(&f.owner_country));
        for faction in t.factions.values_mut() {
            faction.friend = None;
        }
        t.army_factions = select(&r.army_factions, |id, _| {
            t.armies.get(id).is_some_and(|a| self.visible(a.province))
        });
        t.province_occupiers = select(&r.province_occupiers, |id, _| self.explored(*id));
        t.occupied_since = select(&r.occupied_since, |id, _| self.explored(*id));
        t.besiegers = select(&r.besiegers, |id, _| self.visible(*id));
        // Only references that survived fog pruning may expose a foreign
        // faction's identity. Keep the full records already selected for us.
        for id in t
            .army_factions
            .values()
            .chain(t.province_occupiers.values())
            .chain(t.besiegers.values())
        {
            if let Some(f) = r.factions.get(id) {
                t.factions.entry(*id).or_insert_with(|| RebelFaction {
                    owner_country: f.owner_country.clone(),
                    kind: f.kind.clone(),
                    target_tag: f.target_tag.clone(),
                    religion: f.religion.clone(),
                    culture: f.culture.clone(),
                    leader: f.leader.clone(),
                    friend: None,
                    ..RebelFaction::default()
                });
            }
        }
        t.separatism_milli = select(&r.separatism_milli, |id, _| {
            w.provinces
                .get(id)
                .and_then(|p| p.owner.as_deref())
                .is_some_and(|tag| self.own(tag))
        });
        t.completed = select(&w.missions.completed, |tag, _| self.known(tag));
        let s = &w.script_state;
        t.country_modifiers = filtered(&s.country_modifiers, |tag, m| {
            !m.hidden && self.known(tag) && !w.espionage.operations.values().any(|op|&op.target==tag && matches!(&op.effect,crate::espionage::CovertEffect::Modifier(id) if id==&m.id))
        });
        t.province_modifiers = filtered(&s.province_modifiers, |id, m| {
            !m.hidden && self.explored(*id) && World::land_source_visible(m, |tag| self.known(tag))
        });
        t.global_event_targets = s
            .global_event_targets
            .iter()
            .filter(|(_, target)| match target {
                ScopeTarget::Country(tag) => self.known(tag),
                ScopeTarget::Province(id) => self.explored(*id),
            })
            .map(|(name, target)| (name.clone(), target.clone()))
            .collect();
        t
    }

    fn lists(
        &self,
        w: &World,
        frame: &SeatFrame<'_>,
        controller: Option<&str>,
        previous: &Lists,
    ) -> Lists {
        let date = frame.date;
        let humans = frame.humans;
        let d = &w.diplomacy;
        let s = &w.script_state;
        let public = |pairs: &Set<Pair>| {
            pairs
                .iter()
                .filter(|(a, b)| self.pair(a, b))
                .cloned()
                .collect()
        };
        let eval = Evaluator::new(w, date, Some(humans));
        let pending_events = s
            .pending_events
            .iter()
            .filter(|p| controller == Some(p.target_country.as_str()))
            .map(|p| {
                let legal_option_mask = eval
                    .legal_options(p)
                    .into_iter()
                    .filter(|&i| i < 32)
                    .fold(0, |mask, i| mask | (1 << i));
                PendingChoice {
                    event: (**p).clone(),
                    legal_option_mask,
                }
            })
            .collect();
        let age = self.own.and_then(|t| w.ages.countries.get(t));
        let mut diplomats = controller.and_then(|tag| d.diplomats.get(tag)).cloned();
        let old = &previous.own_spy_slots;
        let mut own_spy_slots = SpySlots::default();
        if let Some(pool) = &mut diplomats {
            own_spy_slots.assignments = std::mem::take(&mut pool.spy_tasks)
                .into_iter()
                .filter(|(_, task)| {
                    w.shadow_target.is_none() && self.known(&task.target) && task.started_on <= date
                })
                .collect();
        }
        if let Some(actor) = self.own
            && (!own_spy_slots.assignments.is_empty() || old.revision != 0)
        {
            own_spy_slots.actor = actor.to_owned();
            own_spy_slots.revision = old.revision;
            if own_spy_slots.assignments != old.assignments
                || (!own_spy_slots.assignments.is_empty() && diplomats != previous.diplomats)
            {
                own_spy_slots.revision += 1;
            }
        }
        Lists {
            dynamic_countries: w
                .country_entries()
                .filter_map(|(tag, c)| {
                    let meta = c.dynamic_meta.as_ref()?;
                    (self.known(tag) || self.shares(&meta.parent_tag))
                        .then(|| (tag.clone(), meta.clone()))
                })
                .collect(),
            own_annexations: select(&d.annexations, |subject, p| {
                self.observer || self.involved(&p.overlord, subject)
            }),
            current_age: w.ages.current_age.clone(),
            age_transition_started_on: w.ages.transition_started_on,
            enabled_religions: w.enabled_religions.clone(),
            own_age_splendor: age.map_or(0, |a| a.splendor),
            own_age_objectives: age
                .map(|a| a.completed_objectives.clone())
                .unwrap_or_default(),
            own_had_golden_age: age.is_some_and(|a| a.has_had_golden_age),
            own_disaster_progress: self.private(&w.disasters.progress).unwrap_or_default(),
            own_estates: self
                .own
                .and_then(|tag| w.estates.countries.get(tag))
                .cloned(),
            alliances: public(&d.alliances),
            guarantees: public(&d.guarantees),
            military_access: public(&d.military_access),
            historical_friends: public(&d.historical_friends),
            historical_rivals: public(&d.historical_rivals),
            truces: w.war_state.truces.to_vec(),
            naval_battles: w
                .naval
                .battles
                .iter()
                .filter(|b| self.visible(b.sea))
                .cloned()
                .collect(),
            naval_reports: w
                .naval
                .battle_reports
                .iter()
                .filter(|r| {
                    self.visible(r.sea)
                        || r.sides
                            .iter()
                            .any(|s| s.countries.iter().any(|c| self.own(c)))
                })
                .cloned()
                .collect(),
            global_flags: s.global_flags.clone(),
            pending_events,
            diplomats,
            own_spy_slots,
            sailors: self.private(&w.naval.sailors),
            expedition: self.private(&w.naval.expeditions),
            colonists: self.private(&w.colonies.colonists),
            tolerance_penalty_until: self.private(&w.rebels.tolerance_penalty_until),
            country_flags: self.own.and_then(|tag| s.country_flags.get(tag)).cloned(),
            country_flag_dates: self
                .own
                .and_then(|tag| s.country_flag_dates.get(tag))
                .cloned(),
            country_variables: self
                .own
                .and_then(|tag| s.country_variables.get(tag))
                .cloned(),
            enacted_decisions: controller
                .and_then(|tag| s.enacted_decisions.get(tag))
                .cloned(),
            own_government_history: self.private(&w.government_history),
            celestial_state: CelestialSyncState {
                seat: match &w.celestial.seat {
                    CelestialSeat::Disabled => CelestialSyncSeat::Hidden,
                    CelestialSeat::Vacant => CelestialSyncSeat::Vacant,
                    CelestialSeat::Dismantled => CelestialSyncSeat::Dismantled,
                    CelestialSeat::Held { holder, .. } if !self.known(holder) => {
                        CelestialSyncSeat::Hidden
                    }
                    CelestialSeat::Held {
                        holder,
                        mandate,
                        decree,
                    } => CelestialSyncSeat::Held {
                        holder: holder.clone(),
                        mandate: mandate.balance,
                        decree: decree.as_deref().cloned(),
                    },
                },
                own_meritocracy: self.own.and_then(|tag| w.meritocracy(tag)),
                own_reforms: if !self.observer
                    && w.celestial_emperor()
                        .is_some_and(|tag| self.own(tag) && humans.contains(&tag))
                {
                    w.celestial.passed_reforms.clone()
                } else {
                    Set::new()
                },
            },
            hre_state: self.hre_state(w),
            papacy_state: self.papacy_state(w),
        }
    }

    fn hre_state(&self, w: &World) -> HreSyncState {
        let h = &w.hre;
        HreSyncState {
            dissolved: h.dissolved,
            emperor: h.emperor.clone(),
            authority_milli: h.authority_milli,
            reform_track: h.reform_track,
            enacted_reforms: h.enacted_reforms.clone(),
            electors: h
                .electors
                .iter()
                .filter(|tag| self.known(tag))
                .cloned()
                .collect(),
            elector_votes: h
                .elector_votes
                .iter()
                .filter(|(elector, candidate)| self.known(elector) && self.known(candidate))
                .map(|(elector, candidate)| (elector.clone(), candidate.clone()))
                .collect(),
            vote_cooldowns: self
                .own
                .and_then(|tag| {
                    h.vote_cooldowns
                        .get(tag)
                        .map(|until| (tag.to_owned(), *until))
                })
                .into_iter()
                .collect(),
            free_cities: h
                .free_cities
                .iter()
                .filter(|tag| self.known(tag))
                .cloned()
                .collect(),
            dominant_religion: h.dominant_religion.clone(),
            religion_locked: h.religion_locked,
            religion_treaty: h.religion_treaty,
            internal_peace: h.internal_peace,
            inheritable: h.inheritable,
            catholic_league: h
                .catholic_league
                .iter()
                .filter(|tag| self.known(tag))
                .cloned()
                .collect(),
            protestant_league: h
                .protestant_league
                .iter()
                .filter(|tag| self.known(tag))
                .cloned()
                .collect(),
        }
    }

    fn papacy_state(&self, w: &World) -> PapacySyncState {
        let p = &w.papacy;
        PapacySyncState {
            papal_tag: p.papal_tag.clone(),
            controller: p.controller.clone(),
            curia_treasury: p.curia_treasury,
            reform_desire_milli: p.reform_desire_milli,
            reform_desire_scale_permille: p.reform_desire_scale_permille,
            protestant_enabled_on: p.protestant_enabled_on,
            active_golden_bull: p.active_golden_bull.clone(),
            crusade_target: p.crusade_target.clone(),
            crusade_until: p.crusade_until,
            excommunicated: p
                .excommunicated
                .iter()
                .filter(|(tag, _)| self.known(tag))
                .map(|(tag, until)| (tag.clone(), *until))
                .collect(),
            cardinal_provinces: p
                .cardinal_provinces
                .iter()
                .copied()
                .filter(|&id| self.explored(id))
                .collect(),
            reformation_centers: p
                .reformation_centers
                .iter()
                .filter(|(id, _)| self.explored(**id))
                .map(|(id, religion)| (*id, religion.clone()))
                .collect(),
            invested_by_country: p
                .countries
                .iter()
                .filter(|(tag, slot)| self.known(tag) && slot.invested_influence > 0)
                .map(|(tag, slot)| (tag.clone(), slot.invested_influence))
                .collect(),
            own: self
                .own
                .and_then(|tag| p.countries.get(tag))
                .map(|slot| OwnPapacySync {
                    influence_milli: slot.influence_milli,
                    bought_indulgence_until: slot.bought_indulgence_until,
                }),
        }
    }

    fn event(&self, e: &SimulationEvent) -> bool {
        use EventKind::*;
        match &e.kind {
            ChurchChanged { country } | ForcesChanged { country } => {
                self.human && self.own(country)
            }
            DynastyChanged { actor, target } | RivalryChanged { actor, target } => {
                self.known(actor) && self.known(target)
            }
            AllianceFormed { actor, target } | AllianceBroken { actor, target } => {
                self.pair(actor, target)
            }
            MilitaryAccessGranted { grantee, grantor }
            | MilitaryAccessCanceled { grantee, grantor } => self.pair(grantee, grantor),
            AnnexationStarted {
                overlord, subject, ..
            }
            | AnnexationCancelled {
                overlord, subject, ..
            } => self.observer || self.involved(overlord, subject),
            AnnexationCompleted {
                overlord, subject, ..
            } => self.pair(overlord, subject),
            ColonialNationFormed {
                overlord, colony, ..
            } => self.pair(overlord, colony),
            SubjectChanged {
                overlord, subject, ..
            } => self.pair(overlord, subject),
            WarDeclared {
                attacker, defender, ..
            } => self.pair(attacker, defender),
            WarJoined {
                country,
                leader,
                opposing_leader,
                ..
            } => self.known(country) || self.pair(leader, opposing_leader),
            CoalitionJoined { country, target } | CoalitionLeft { country, target } => {
                self.pair(country, target)
            }
            PeaceSigned {
                proposer,
                target,
                ceded,
                returned_cores,
                ..
            }
            | SeparatePeaceSigned {
                proposer,
                target,
                ceded,
                returned_cores,
                ..
            } => {
                self.involved(proposer, target)
                    || (self.pair(proposer, target)
                        && ceded.iter().all(|&id| self.explored(id))
                        && returned_cores.iter().all(|&(id, _)| self.explored(id)))
            }
            BattleStarted {
                province,
                countries,
                ..
            }
            | BattleEnded {
                province,
                countries,
                ..
            } => self.visible(*province) || countries.iter().any(|c| self.own(c)),
            SiegeCompleted {
                province,
                occupier,
                previous_controller,
            } => self.visible(*province) || self.involved(occupier, previous_controller),
            MonarchDied { country, .. } | HreMembershipChanged { country, .. } => {
                self.known(country)
            }
            PapalActionUsed { country, .. } => self.own(country),
            ElectorateChanged { target, .. }
            | FreeCityChanged { target, .. }
            | ExcommunicationChanged { target, .. } => self.known(target),
            EmperorElected {
                previous,
                emperor: tag,
            }
            | CuriaControllerChanged {
                previous,
                controller: tag,
            } => self.known(tag) && previous.as_deref().is_none_or(|p| self.known(p)),
            ImperialReformEnacted { emperor: tag, .. }
            | HreDismantled { dismantler: tag }
            | GoldenBullPicked {
                controller: tag, ..
            } => self.known(tag),
            ReformationStarted {
                origin_province, ..
            } => self.explored(*origin_province),
            AgeTransitionStarted { .. } | AgeChanged { .. } => true,
            AgeAbilityUnlocked { country, .. }
            | GoldenAgeStarted { country, .. }
            | DisasterStarted { country, .. }
            | CulturePromoted { country, .. }
            | CultureDemoted { country, .. }
            | EstatePrivilegeGranted { country, .. }
            | EstatePrivilegeRevoked { country, .. }
            | DisasterEnded { country, .. } => self.known(country),
            CrownLandInteractionUsed { country, .. }
            | EstateAgendaStarted { country, .. }
            | EstateAgendaResolved { country, .. }
            | FleetMissionChanged { country, .. }
            | DecisionEnacted { country, .. }
            | ScriptEventFired { country, .. }
            | EventOptionResolved { country, .. }
            | CustomGuiTriggered { country, .. }
            | ClaimFabricated { country, .. }
            | CoreCompleted { country, .. }
            | BuildingCompleted { country, .. }
            | RecruitmentCompleted { country, .. }
            | LoanTaken { country, .. }
            | LoanRepaid { country, .. }
            | BankruptcyDeclared { country, .. }
            | StabilityChanged { country, .. }
            | GovernmentReformChanged { country, .. }
            | GovernmentChanged { country, .. }
            | GovernmentInteractionUsed { country, .. }
            | FervorFocusChanged { country, .. }
            | ParliamentDebateChanged { country, .. }
            | ParliamentSeatChanged { country, .. }
            | PolicyChanged { country, .. } => self.own(country),
        }
    }
}

fn prune_province(p: &mut Province, visible: bool) {
    p.infrastructure = None;
    p.construction = None;
    p.construction_order_id = 0;
    p.coring = None;
    p.conversion = None;
    p.culture_conversion = None;
    p.autonomy_action = None;
    p.autonomy_changed_until = None;
    p.local_autonomy_milli = 0;
    if !visible {
        p.siege = None;
        p.occupation = None;
        p.garrison = None;
        p.fort_mothballed = false;
    }
}

fn prune_country(c: &mut Country) {
    let until = c.finances.bankrupt_until;
    c.finances = CountryFinances::default();
    c.finances.bankrupt_until = until;
    c.monarch_power = MonarchPowerPool::default();
    c.national_focus = None;
    c.merchant_journeys.clear();
    c.manpower = None;
    c.reform_progress_milli = 0;
    c.government_balances = None;
    c.automatic_missionaries = 0;
    c.automatic_missionary_targets.clear();
    c.government_mechanics = GovernmentMechanicState::default();
    c.faith_resources = FaithResourceState::default();
    c.policies = PolicyState::default();
    c.parliament = Default::default();
}

/// Inputs from the same committed simulation tick. Supply the entire human
/// roster for script conditions, including when spectating another country.
pub struct SeatFrame<'a> {
    pub date: GameDate,
    pub humans: &'a [&'a str],
    pub events: &'a [SimulationEvent],
}

impl World {
    pub fn extract_seat_baseline(
        &self,
        target: SeatSyncTarget,
        states: &[u8],
        frame: SeatFrame<'_>,
    ) -> (AuthoritativeBaseline, SeatSnapshot) {
        self.extract_seat_baseline_with_policy(target, states, frame, false)
    }

    pub fn extract_seat_baseline_with_policy(
        &self,
        target: SeatSyncTarget,
        states: &[u8],
        frame: SeatFrame<'_>,
        limited: bool,
    ) -> (AuthoritativeBaseline, SeatSnapshot) {
        let mut snapshot = SeatSnapshot {
            human: false,
            revolution: Default::default(),
            dynasties: Default::default(),
            identities: Default::default(),
            forces: Default::default(),
            competition: Default::default(),
            great_powers: Default::default(),
            administration: Default::default(),
            limited,
            target,
            states: states.to_vec(),
            provinces: Map::new(),
            progress: Map::new(),
            ownership: Map::new(),
            countries: Map::new(),
            tables: Tables::default(),
            lists: Lists::default(),
            budget: None,
            monthly_power: None,
        };
        let initial = self.project_seat(&mut snapshot, frame, None, &[]);
        (
            AuthoritativeBaseline {
                states: snapshot.states.clone(),
                initial,
            },
            snapshot,
        )
    }

    /// Advance the cursor even if the transport will coalesce this tick.
    pub fn extract_seat_delta(
        &self,
        snapshot: &mut SeatSnapshot,
        frame: SeatFrame<'_>,
        log: &WorldChangeLog,
        sight: Option<&SightDelta>,
    ) -> AuthoritativeDelta {
        let changes = sight.map_or(&[][..], |s| s.changes.as_slice());
        for &(id, state) in changes {
            if let Some(v) = snapshot.states.get_mut(id as usize) {
                *v = state;
            }
        }
        self.project_seat(snapshot, frame, Some(log), changes)
    }

    fn project_seat(
        &self,
        s: &mut SeatSnapshot,
        frame: SeatFrame<'_>,
        log: Option<&WorldChangeLog>,
        changes: &[(u32, u8)],
    ) -> AuthoritativeDelta {
        let target = &s.target;
        let own = target.own();
        let mut provinces = Map::new();
        let mut province_progress = Map::new();
        let project = |id: u32| {
            let v = s.states.get(id as usize).copied().unwrap_or(0);
            if v == 0 {
                s.progress.remove(&id);
                if let Some(owner) = s.provinces.remove(&id).and_then(|p| p.owner)
                    && let Some(count) = s.ownership.get_mut(&owner)
                {
                    *count -= 1;
                    if *count == 0 {
                        s.ownership.remove(&owner);
                    }
                }
                return;
            }
            let Some(source) = self.provinces.get(&id) else {
                return;
            };
            // Progress and geography use the same dirty/discovery set. Avoid
            // copying every explored province's institution map each day.
            let progress = self.institutions.province_progress.get(&id);
            if s.progress.get(&id) != progress {
                province_progress.insert(id, progress.cloned());
            }
            let mut p = source.clone();
            if !own.is_some_and(|tag| p.owner.as_deref() == Some(tag)) {
                prune_province(&mut p, v == 2);
                if let Some(task) = &source.conversion
                    && own == Some(task.country.as_str())
                {
                    p.conversion = Some(task.clone());
                }
            }
            if target.observer() {
                p.infrastructure = None;
                p.coring = None;
            }
            if let Some(project) = &mut p.coring {
                project.transition = None;
            }
            let old = s.provinces.get(&id);
            let Some(mut patch) = ProvinceSyncPatch::between(old, &p) else {
                return;
            };
            // A rediscovery can coalesce with the loss of sight. Send explicit
            // clears on that path even though this cursor no longer has a row.
            if log.is_none() && p.infrastructure.is_none() {
                patch.infrastructure = None;
            }
            if patch.owner.is_some() {
                if let Some(previous) = old.and_then(|p| p.owner.as_ref())
                    && let Some(count) = s.ownership.get_mut(previous)
                {
                    *count -= 1;
                    if *count == 0 {
                        s.ownership.remove(previous);
                    }
                }
                if let Some(owner) = &p.owner {
                    *s.ownership.entry(owner.clone()).or_default() += 1;
                }
            }
            provinces.insert(id, patch);
            s.provinces.insert(id, p);
        };
        if let Some(log) = log.filter(|l| !l.month_ticked) {
            let mut ids = log.provinces.clone();
            ids.extend(&log.map_control_provinces);
            ids.extend(changes.iter().map(|&(id, _)| id));
            ids.into_iter().for_each(project);
        } else {
            self.provinces.keys().copied().for_each(project);
        }
        write_rows(&mut s.progress, &province_progress);
        let providers = own
            .map(|tag| super::visibility::sight_providers(&self.diplomacy, &self.war_state, tag))
            .unwrap_or_default();
        let controller = own.filter(|tag| !target.observer() && frame.humans.contains(tag));
        let view = View {
            human: controller.is_some(),
            own,
            providers,
            states: &s.states,
            observer: target.observer(),
            known: s.ownership.keys().map(String::as_str).chain(own).collect(),
        };
        let mut countries = Map::new();
        let mut bankrupt_until = Map::new();
        let mut private = None;
        let mut forgotten = Set::new();
        s.countries.retain(|tag, _| {
            if view.known(tag) {
                true
            } else {
                forgotten.insert(tag.clone());
                false
            }
        });
        for (tag, c) in self.countries.iter() {
            if !view.known(tag) {
                continue;
            }
            let old = s.countries.get(tag);
            let public = CountryPublicPatch::between(old, c);
            if view.own(tag) {
                private = CountryOwnPatch::between(old, c);
                // 再改入资格仅在权威端判定，不传历史。
                if let Some(state) = private.as_mut().and_then(|p| p.faith_resources.as_mut()) {
                    state.omit_isolation_history();
                }
                if controller.is_none()
                    && let Some(row) = &mut private
                {
                    row.finances = None;
                    if row
                        .faith_resources
                        .as_ref()
                        .is_some_and(|s| s.isolation_level().is_some())
                        || row
                            .faith_resources
                            .as_ref()
                            .and_then(FaithResourceState::balance)
                            .is_some_and(|b| b.kind() == FaithResourceKind::ChurchPower)
                    {
                        row.faith_resources = if old.is_none() {
                            Some(FaithResourceState::default())
                        } else if old.is_some_and(|prev| prev.religion != c.religion) {
                            // 改宗仍需推进修订号，观察者只看见空行。
                            Some(FaithResourceState::new(
                                c.faith_resources().revision(),
                                None,
                                Default::default(),
                            ))
                        } else {
                            None
                        };
                    }
                    row.merchant_journeys = None;
                    row.government_balances = None;
                    row.automatic_missionaries = None;
                }
                if s.human != controller.is_some() {
                    let row = private.get_or_insert_with(Default::default);
                    row.merchant_journeys =
                        Some(controller.map_or_else(Vec::new, |_| c.merchant_journeys.clone()));
                    row.government_balances = Some(controller.and(c.government_balances));
                    row.automatic_missionaries =
                        Some(controller.map_or(0, |_| c.automatic_missionaries));
                }
            }
            let bankruptcy =
                old.is_none_or(|o| o.finances.bankrupt_until != c.finances.bankrupt_until);
            if bankruptcy {
                bankrupt_until.insert(tag.clone(), c.finances.bankrupt_until);
            }
            if public.is_some() || bankruptcy || (view.own(tag) && private.is_some()) {
                let mut stored = c.clone();
                if !view.own(tag) {
                    prune_country(&mut stored);
                }
                s.countries.insert(tag.clone(), stored);
            }
            if let Some(mut fields) = public {
                // Only the controlling seat needs the receipts for refund quotes.
                if controller != Some(tag.as_str())
                    && let Some(groups) = &mut fields.idea_groups
                {
                    for group in groups {
                        group.paid.clear();
                    }
                }
                countries.insert(tag.clone(), fields);
            }
        }
        let tables = view.tables(self, controller.is_some());
        let lists = view.lists(self, &frame, controller, &s.lists);
        let budget =
            controller.and_then(|tag| self.forecast_country_monthly_budget(tag, frame.date));
        let mut list_patch = ListPatch::between(Some(&s.lists), &lists).unwrap_or_default();
        if list_patch.own_spy_slots.is_some() {
            list_patch
                .diplomats
                .get_or_insert_with(|| lists.diplomats.clone());
        }
        if log.is_none() {
            list_patch.current_age = Some(lists.current_age.clone());
            list_patch.age_transition_started_on = Some(lists.age_transition_started_on);
            list_patch.enabled_religions = Some(lists.enabled_religions.clone());
            if own.is_some() {
                list_patch.own_age_splendor = Some(lists.own_age_splendor);
                list_patch.own_age_objectives = Some(lists.own_age_objectives.clone());
                list_patch.own_had_golden_age = Some(lists.own_had_golden_age);
                list_patch.own_disaster_progress = Some(lists.own_disaster_progress.clone());
                list_patch.own_estates = Some(lists.own_estates.clone());
                list_patch.own_government_history = Some(lists.own_government_history.clone());
            }
            list_patch.hre_state = Some(lists.hre_state.clone());
            list_patch.papacy_state = Some(lists.papacy_state.clone());
        }
        // A focused observer and a seat assigned to AI can still have an own-country view.
        let monthly_power = match target {
            SeatSyncTarget::Country(tag)
                if frame.humans.contains(&tag.as_str()) && self.shadow_target.is_none() =>
            {
                self.monthly_monarch_power(tag)
            }
            _ => None,
        };
        let mut patch = AuthoritativeDelta {
            target: target.clone(),
            date: frame.date,
            month_ticked: log.is_some_and(|l| l.month_ticked),
            visibility: changes.to_vec(),
            provinces,
            province_progress,
            countries,
            forgotten,
            bankrupt_until,
            own: private.filter(|row| row != &CountryOwnPatch::default()),
            monthly_power: (monthly_power != s.monthly_power)
                .then(|| monthly_power.map_or(MonthlyPowerChange::Clear, MonthlyPowerChange::Set)),
            budget: if budget != s.budget {
                budget.clone()
            } else {
                None
            },
            tables: tables.changes(&s.tables),
            lists: list_patch,
            events: frame
                .events
                .iter()
                .filter(|e| view.event(e))
                .cloned()
                .collect(),
        };
        s.administration
            .project(self, &view, frame.humans, s.limited, &mut patch);
        s.revolution.project(self, &view, frame.humans, &mut patch);
        s.great_powers
            .project(self, &view, frame.humans, s.limited, &mut patch);
        s.competition.project(self, &view, frame.humans, &mut patch);
        s.dynasties.project(self, &view, &mut patch);
        s.identities.project(self, &view, &mut patch);
        s.forces
            .project(self, &view, frame.humans, &tables, &mut patch);
        s.tables = tables;
        s.human = controller.is_some();
        patch.lists.write(&mut s.lists);
        s.budget = budget;
        s.monthly_power = monthly_power;
        patch
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("incompatible shadow state or malformed authoritative patch")]
pub struct InvalidPatch;

fn own_scoped_event_country(kind: &EventKind) -> Option<&str> {
    use EventKind::*;
    match kind {
        ChurchChanged { country }
        | ForcesChanged { country }
        | PapalActionUsed { country, .. }
        | CrownLandInteractionUsed { country, .. }
        | EstateAgendaStarted { country, .. }
        | EstateAgendaResolved { country, .. }
        | FleetMissionChanged { country, .. }
        | DecisionEnacted { country, .. }
        | ScriptEventFired { country, .. }
        | EventOptionResolved { country, .. }
        | CustomGuiTriggered { country, .. }
        | ClaimFabricated { country, .. }
        | CoreCompleted { country, .. }
        | BuildingCompleted { country, .. }
        | RecruitmentCompleted { country, .. }
        | LoanTaken { country, .. }
        | LoanRepaid { country, .. }
        | BankruptcyDeclared { country, .. }
        | StabilityChanged { country, .. }
        | GovernmentReformChanged { country, .. }
        | GovernmentChanged { country, .. }
        | GovernmentInteractionUsed { country, .. }
        | FervorFocusChanged { country, .. }
        | ParliamentDebateChanged { country, .. }
        | ParliamentSeatChanged { country, .. }
        | PolicyChanged { country, .. } => Some(country),
        _ => None,
    }
}

fn registered_world(patch: &AuthoritativeDelta, w: &World) -> World {
    let mut candidate = w.clone();
    if let Some(entries) = &patch.lists.dynamic_countries {
        for (name, meta) in entries {
            if !candidate.countries.contains_key(name) {
                candidate
                    .countries
                    .insert(name.clone(), Country::new_dynamic(name, meta.clone()));
            }
        }
    }
    candidate
}

fn faith_candidate_world(patch: &AuthoritativeDelta, w: &World, tag: &str) -> World {
    let mut candidate = registered_world(patch, w);
    if let Some(enabled) = &patch.lists.enabled_religions {
        candidate.enabled_religions = enabled.clone();
    }
    if let Some(flags) = &patch.lists.country_flags {
        match flags {
            Some(flags) => {
                candidate
                    .script_state
                    .country_flags
                    .insert(tag.to_owned(), flags.clone());
            }
            None => {
                candidate.script_state.country_flags.remove(tag);
            }
        }
    }
    if let Some(variables) = &patch.lists.country_variables {
        match variables {
            Some(variables) => {
                candidate
                    .script_state
                    .country_variables
                    .insert(tag.to_owned(), variables.clone());
            }
            None => {
                candidate.script_state.country_variables.remove(tag);
            }
        }
    }
    for (name, fields) in &patch.countries {
        if let Some(country) = candidate.country_mut(name) {
            fields.write(country);
        }
    }
    for (id, row) in &patch.provinces {
        if let Some(province) = candidate.provinces.get_mut(id) {
            row.write(province);
        }
    }
    if let Some(own) = &patch.own
        && let Some(country) = candidate.country_mut(tag)
    {
        own.write(country);
    }
    candidate.reindex_owned_land();
    candidate
}

fn policy_candidate_world(patch: &AuthoritativeDelta, w: &World, tag: &str) -> World {
    let mut candidate = faith_candidate_world(patch, w, tag);
    if let Some(row) = patch.tables.country_modifiers.get(tag) {
        match row {
            Some(modifiers) => {
                candidate
                    .script_state
                    .country_modifiers
                    .insert(tag.to_owned(), modifiers.clone());
            }
            None => {
                candidate.script_state.country_modifiers.remove(tag);
            }
        }
    }
    candidate
}

/// 从旧行迭代器 `old` 和增删表 `patch` 借用提交后的记录；基线忽略旧行，避免混入开局部队。
fn projected_rows<'a, V: 'a>(
    baseline: bool,
    old: impl Iterator<Item = (&'a u32, &'a V)>,
    patch: &'a Rows<u32, V>,
) -> impl Iterator<Item = (u32, &'a V)> {
    (!baseline)
        .then_some(old)
        .into_iter()
        .flatten()
        .filter_map(|(&id, row)| (!patch.contains_key(&id)).then_some((id, row)))
        .chain(
            patch
                .iter()
                .filter_map(|(&id, row)| Some((id, row.as_ref()?))),
        )
}

impl AuthoritativeDelta {
    /// The optional section shares storage with sparse patches so existing
    /// callers constructing a delta with default tables remain source-compatible.
    pub fn extensions(&self) -> Option<&DeltaExtensions> {
        self.tables.extensions.as_deref()
    }

    pub fn extensions_mut(&mut self) -> &mut DeltaExtensions {
        self.tables.extensions.get_or_insert_default()
    }

    /// 对收发两端的席位、日期与外交官池做一致性检查，返回能否接收这组命令槽。
    pub fn valid_spy_slots(&self) -> bool {
        let pool = self.lists.diplomats.as_ref().and_then(Option::as_ref);
        if pool.is_some_and(|p| !p.spy_tasks().is_empty()) {
            return false;
        }
        let Some(slots) = &self.lists.own_spy_slots else {
            return true;
        };
        if !matches!(&self.target, SeatSyncTarget::Country(tag) if tag == &slots.actor)
            || slots.actor == REBEL_TAG
            || slots.revision == 0
            || self.lists.diplomats.is_none()
            || slots
                .assignments
                .windows(2)
                .any(|pair| pair[0].0 >= pair[1].0)
        {
            return false;
        }
        let mut missions = Set::new();
        slots.assignments.iter().all(|(slot, task)| {
            matches!(
                pool.and_then(|p| p.tasks().get(*slot)),
                Some(DiplomatTask::Idle)
            ) && task.target != slots.actor
                && task.target != REBEL_TAG
                && !self.forgotten.contains(&task.target)
                && task.started_on <= self.date
                && missions.insert((&task.target, task.mission == SpyMission::Counterespionage))
        })
    }

    /// A new baseline always discards the previous seat's private read model.
    pub fn updated_monthly_power(
        &self,
        previous: Option<[i64; 3]>,
        baseline: bool,
    ) -> Option<[i64; 3]> {
        match (&self.target, &self.monthly_power) {
            (SeatSyncTarget::Country(_), Some(MonthlyPowerChange::Set(values))) => Some(*values),
            (SeatSyncTarget::Country(_), None) if !baseline => previous,
            _ => None,
        }
    }

    fn validate(&self, w: &World, baseline_states: Option<&[u8]>) -> Result<(), InvalidPatch> {
        if self
            .tables
            .country_modifiers
            .values()
            .flatten()
            .any(|row| !w.valid_native_row(row, true))
            || self
                .tables
                .province_modifiers
                .values()
                .flatten()
                .any(|row| !w.valid_native_row(row, false))
        {
            return Err(InvalidPatch);
        }
        let baseline = baseline_states.is_some();
        let len = baseline_states.map_or_else(|| w.player_visibility().len(), <[u8]>::len);
        let mut states =
            baseline_states.map_or_else(|| w.player_visibility().to_vec(), <[u8]>::to_vec);
        let observer = self.target.observer();
        let own = self.target.own();
        if self
            .lists
            .truces
            .as_ref()
            .is_some_and(|rows| rows.iter().any(|t| !t.valid_terms()))
        {
            return Err(InvalidPatch);
        }
        let dynamic = self.lists.dynamic_countries.as_ref();
        if let Some(entries) = dynamic {
            for (tag, meta) in entries {
                if !is_valid_dynamic_colonial_tag(tag, w.colony_rules().max_colonial_nations)
                    || meta.parent_tag == *tag
                    || meta.name_key.trim().is_empty()
                    || meta.colonial_region.trim().is_empty()
                    || meta.founded_on > self.date
                    || (!w.colony_rules().region_defs.is_empty()
                        && !w
                            .colony_rules()
                            .region_defs
                            .contains_key(&meta.colonial_region))
                    || w.country(tag)
                        .is_some_and(|c| c.dynamic_meta.as_ref() != Some(meta))
                {
                    return Err(InvalidPatch);
                }
            }
            for tag in entries.keys() {
                let mut seen = Set::new();
                let mut current = tag.as_str();
                while !w.countries.contains_key(current) {
                    let Some(meta) = entries.get(current) else {
                        return Err(InvalidPatch);
                    };
                    if !seen.insert(current) {
                        return Err(InvalidPatch);
                    }
                    current = meta.parent_tag.as_str();
                }
            }
        }
        let dynamic_contains = |tag: &str| dynamic.is_some_and(|m| m.contains_key(tag));
        let registered = |tag: &str| w.countries.contains_key(tag) || dynamic_contains(tag);
        for &(id, v) in &self.visibility {
            if id as usize >= len || v > 2 || !w.provinces.contains_key(&id) {
                return Err(InvalidPatch);
            }
            states[id as usize] = v;
        }
        self.validate_administration(w, &states)?;
        if self.tables.orders.values().flatten().flatten().any(|q| {
            q.flagship_payment.is_some_and(|(cash, sailors)| {
                observer
                    || self.target.own() != Some(q.country.as_str())
                    || cash < Money::ZERO
                    || w.naval_rules.flagship.is_none_or(|r| r.sailors != sailors)
                    || w.ship_definition(&q.model)
                        .is_none_or(|m| m.kind == crate::ShipKind::Transport)
            })
        }) {
            return Err(InvalidPatch);
        }
        if observer
            && (self.tables.recruitments.values().any(Option::is_some)
                || self.budget.is_some()
                || self.own.as_ref().is_some_and(|own| {
                    own.finances.is_some()
                        || own.merchant_journeys.is_some()
                        || own.government_balances.is_some()
                        || own.automatic_missionaries.is_some()
                })
                || self.lists.diplomats.as_ref().is_some_and(Option::is_some)
                || self
                    .provinces
                    .values()
                    .any(|row| row.coring.as_ref().is_some_and(Option::is_some)))
        {
            return Err(InvalidPatch);
        }
        if self.provinces.iter().any(|(&id, p)| {
            p.revolution.is_some_and(|m| {
                m != RevolutionMarker::default() && states.get(id as usize) != Some(&2)
            })
        }) {
            return Err(InvalidPatch);
        }
        if let Some(e) = self.extensions()
            && (e.revolution_progress.iter().any(|(&id, row)| {
                row.is_some_and(|progress| progress > 100000 || states.get(id as usize) != Some(&2))
            }) || e.revolution_target.keys().any(|t| !registered(t)))
        {
            return Err(InvalidPatch);
        }
        if let Some(e) = self.extensions()
            && (!e.permits_target(&self.target)
                || !self.valid_forces(w, &states, e)
                || e.great_powers.iter().any(|(tag, row)| {
                    !registered(tag) || row.is_some() && self.forgotten.contains(tag)
                })
                || e.own_great_power
                    .values()
                    .flatten()
                    .any(|row| row.expires_on.is_some_and(|d| d <= self.date)))
        {
            return Err(InvalidPatch);
        }
        if own.is_some_and(|tag| !registered(tag))
            || self.bankrupt_until.keys().any(|tag| !registered(tag))
            || self.forgotten.iter().any(|tag| {
                !w.countries.contains_key(tag)
                    || self.countries.contains_key(tag)
                    || own == Some(tag.as_str())
            })
        {
            return Err(InvalidPatch);
        }
        for (tag, fields) in &self.countries {
            if !registered(tag) {
                return Err(InvalidPatch);
            }
            if !w.countries.contains_key(tag) {
                if fields.capital.is_none()
                    || fields.absolutism_milli.is_none()
                    || fields.government.is_none()
                {
                    return Err(InvalidPatch);
                }
            } else if w.country(tag).is_some_and(|c| c.dynamic_meta.is_some())
                && fields.capital.is_some()
                && fields.absolutism_milli.is_some()
                && fields.government.is_none()
            {
                return Err(InvalidPatch);
            }
        }
        for (id, row) in &self.provinces {
            let old = w.provinces.get(id).ok_or(InvalidPatch)?;
            let owner = row.owner.as_ref().unwrap_or(&old.owner);
            let controller = row.controller.as_ref().unwrap_or(&old.controller);
            if row
                .infrastructure
                .unwrap_or(if baseline { None } else { old.infrastructure })
                .is_some_and(|s| {
                    !s.valid()
                        || observer
                        || own.is_none()
                        || owner.as_deref() != own
                        || states.get(*id as usize).copied().unwrap_or(0) == 0
                        || w.economy_rules.infrastructure.is_none()
                })
            {
                return Err(InvalidPatch);
            }
            if owner.iter().chain(controller).any(|tag| !registered(tag))
                || (owner.is_some()
                    && row
                        .development
                        .as_ref()
                        .unwrap_or(&old.development)
                        .total()
                        .is_none())
            {
                return Err(InvalidPatch);
            }
        }
        let mut known = Set::new();
        if let Some(tag) = own {
            known.insert(tag.to_owned());
        }
        if !observer {
            for (index, state) in states.iter().copied().enumerate() {
                if state == 0 {
                    continue;
                }
                let Ok(id) = u32::try_from(index) else {
                    continue;
                };
                let Some(old) = w.provinces.get(&id) else {
                    continue;
                };
                let owner = self
                    .provinces
                    .get(&id)
                    .and_then(|row| row.owner.as_ref())
                    .unwrap_or(&old.owner);
                if let Some(owner) = owner {
                    known.insert(owner.clone());
                }
            }
        }
        let known = |tag: &str| observer || known.contains(tag);
        if !self.valid_spy_slots() {
            return Err(InvalidPatch);
        }
        if let Some(slots) = &self.lists.own_spy_slots {
            // 行动版本只在控制席的基线出现；同一视图内用槽位序号拒绝旧派遣。
            if (baseline && self.extensions().and_then(|e| e.action_version).is_none())
                || (!baseline && slots.revision <= w.shadow_administration.spy_slot_revision)
                || slots
                    .assignments
                    .iter()
                    .any(|(_, task)| !registered(&task.target) || !known(&task.target))
            {
                return Err(InvalidPatch);
            }
        } else if !baseline
            && let Some(pool) = own.and_then(|tag| w.diplomacy.diplomats.get(tag))
            && !pool.spy_tasks().is_empty()
            && (self.lists.diplomats.is_some()
                || pool.spy_tasks().values().any(|task| !known(&task.target)))
        {
            return Err(InvalidPatch);
        }
        for (to, row) in &self.tables.knowledge_sharing {
            if let Some(row) = row
                && (!registered(to)
                    || !registered(&row.sender)
                    || observer
                    || !(own == Some(to.as_str()) || own == Some(row.sender.as_str()))
                    || !w.valid_sharing_dates(to, row, self.date))
            {
                return Err(InvalidPatch);
            }
        }
        for (&id, row) in &self.tables.diplomatic_offers {
            if let Some(offer) = row
                && (observer
                    || own != Some(offer.target.as_str())
                    || !registered(&offer.actor)
                    || !offer.valid_at(id, self.date))
            {
                return Err(InvalidPatch);
            }
        }
        for (&id, row) in &self.tables.peace_offers {
            if let Some(offer) = row
                && (observer
                    || own != Some(offer.target.as_str())
                    || id == 0
                    || offer.proposer == offer.target
                    || !registered(&offer.proposer)
                    || offer.sent_on > self.date
                    || offer.war_id == 0)
            {
                return Err(InvalidPatch);
            }
        }
        if self.extensions().is_some_and(|e| {
            !self.valid_identities(e, |t| {
                registered(t) && known(t) && !self.forgotten.contains(t)
            }) || !self.valid_dynasties(w, &states, e, |t| {
                registered(t) && known(t) && !self.forgotten.contains(t)
            }) || !e.valid_competition(w, &states, |t| {
                registered(t) && known(t) && !self.forgotten.contains(t)
            }) || e
                .great_powers
                .iter()
                .any(|(tag, row)| row.is_some() && !known(tag))
        }) {
            return Err(InvalidPatch);
        }
        for (tag, tie) in &self.tables.subjects {
            if let Some(tie) = tie
                && tie.officers
                && (tag == &tie.overlord
                    || !registered(tag)
                    || !registered(&tie.overlord)
                    || !w.valid_officers(tie))
            {
                return Err(InvalidPatch);
            }
        }
        for (tag, owner) in self
            .tables
            .tributary_overlords
            .iter()
            .chain(&self.tables.trade_league_leaders)
        {
            if let Some(owner) = owner
                && (tag == owner
                    || !registered(tag)
                    || !registered(owner)
                    || !known(tag)
                    || !known(owner))
            {
                return Err(InvalidPatch);
            }
        }
        if let Some(state) = &self.lists.celestial_state {
            let valid = |balance| (Money::ZERO..=Money::from(100)).contains(&balance);
            if state
                .own_meritocracy
                .is_some_and(|balance| own.is_none() || !valid(balance))
            {
                return Err(InvalidPatch);
            }
            if !state.own_reforms.is_empty()
                && (observer
                    || !matches!(&state.seat, CelestialSyncSeat::Held { holder, .. } if own == Some(holder.as_str()))
                    || !w.valid_celestial_reforms(&state.own_reforms))
            {
                return Err(InvalidPatch);
            }
            if let CelestialSyncSeat::Held {
                holder,
                mandate,
                decree,
            } = &state.seat
                && (!registered(holder)
                    || !known(holder)
                    || !valid(*mandate)
                    || decree
                        .as_ref()
                        .is_some_and(|d| !w.valid_saved_decree(d, self.date)))
            {
                return Err(InvalidPatch);
            }
        }
        if self.forgotten.iter().any(|tag| known(tag))
            || self.countries.iter().any(|(tag, fields)| {
                (fields.government.is_some()
                    || fields.override_name.is_some()
                    || fields.override_color.is_some())
                    && !known(tag)
            })
            || (observer && self.monthly_power.is_some())
            || (own.is_none() && self.own.is_some())
            || (own.is_none() && self.lists.own_government_history.is_some())
        {
            return Err(InvalidPatch);
        }
        if let Some(entries) = dynamic {
            for tag in entries.keys() {
                let placeholder = !w.countries.contains_key(tag)
                    || w.country(tag)
                        .is_some_and(|country| country.capital.is_none());
                if placeholder
                    && known(tag)
                    && !self.countries.get(tag).is_some_and(|fields| {
                        fields.capital.is_some()
                            && fields.absolutism_milli.is_some()
                            && fields.government.is_some()
                    })
                {
                    return Err(InvalidPatch);
                }
            }
        }
        if self.target.observer()
            && (self
                .lists
                .pending_events
                .as_ref()
                .is_some_and(|events| !events.is_empty())
                || self
                    .lists
                    .enacted_decisions
                    .as_ref()
                    .is_some_and(Option::is_some))
        {
            return Err(InvalidPatch);
        }
        if own.is_none() {
            let lists = &self.lists;
            if lists.own_age_splendor.is_some()
                || lists.own_age_objectives.is_some()
                || lists.own_had_golden_age.is_some()
                || lists.own_disaster_progress.is_some()
                || lists.own_estates.is_some()
                || lists.diplomats.is_some()
                || lists.sailors.is_some()
                || lists.expedition.is_some()
                || lists.colonists.is_some()
                || lists.tolerance_penalty_until.is_some()
                || lists.country_flags.is_some()
                || lists.country_flag_dates.is_some()
                || lists.country_variables.is_some()
                || lists.enacted_decisions.is_some()
                || lists.pending_events.is_some()
            {
                return Err(InvalidPatch);
            }
        }
        let rules = w.government_rules();
        for fields in self.countries.values() {
            if let Some(Some(government)) = &fields.government {
                validate_public_government(rules, government)?;
            }
        }
        if let Some(tag) = own {
            if let Some(Some(rows)) = self.own.as_ref().and_then(|row| row.government_balances)
                && rows
                    .iter()
                    .any(|(balance, carry)| *balance > 100_000 || carry.unsigned_abs() >= 12)
            {
                return Err(InvalidPatch);
            }
            if let Some(journeys) = self
                .own
                .as_ref()
                .and_then(|row| row.merchant_journeys.as_ref())
            {
                let posts = self
                    .countries
                    .get(tag)
                    .and_then(|row| row.merchants.as_ref())
                    .or_else(|| w.country(tag).map(|country| &country.merchants))
                    .ok_or(InvalidPatch)?;
                if !w.valid_merchant_orders(posts, journeys, self.date) {
                    return Err(InvalidPatch);
                }
            }
            if baseline
                && (!self
                    .countries
                    .get(tag)
                    .is_some_and(|f| f.government.is_some())
                    || !self.own.as_ref().is_some_and(|o| {
                        o.reform_progress_milli.is_some()
                            && o.government_balances.is_some() == o.finances.is_some()
                            && o.automatic_missionaries.is_some() == o.finances.is_some()
                            && o.government_mechanics.is_some()
                            && o.faith_resources.is_some()
                            && o.policies.is_some()
                            && o.parliament.is_some()
                    })
                    || self.lists.own_government_history.is_none())
            {
                return Err(InvalidPatch);
            }
            let government = match self.countries.get(tag).and_then(|f| f.government.clone()) {
                Some(government) => government,
                None if baseline => None,
                None => w.country(tag).and_then(|c| c.government.clone()),
            };
            let base_progress = if baseline {
                0
            } else {
                w.country(tag)
                    .map_or(0, |country| country.reform_progress_milli)
            };
            let progress = self
                .own
                .as_ref()
                .and_then(|o| o.reform_progress_milli)
                .unwrap_or(base_progress);
            if progress < 0 {
                return Err(InvalidPatch);
            }
            let history = match &self.lists.own_government_history {
                Some(history) => history.clone(),
                None if baseline => None,
                None => w.government_history.get(tag).cloned(),
            };
            match &government {
                Some(government) => {
                    let history = history.as_ref().ok_or(InvalidPatch)?;
                    validate_own_government_history(rules, government, history, progress)?;
                }
                None => {
                    if progress != 0 || history.is_some() {
                        return Err(InvalidPatch);
                    }
                }
            }
            let previous_mechanics = if baseline {
                None
            } else {
                w.country(tag).map(Country::government_mechanics)
            };
            match self
                .own
                .as_ref()
                .and_then(|own| own.government_mechanics.as_ref())
            {
                Some(state) => {
                    if let Some(previous) = previous_mechanics
                        && state.interaction_serial < previous.interaction_serial
                    {
                        return Err(InvalidPatch);
                    }
                    crate::validate_mechanic_state(rules, state, self.date)
                        .map_err(|_| InvalidPatch)?;
                }
                None if baseline => return Err(InvalidPatch),
                None => {}
            }
            let previous_faith = if baseline {
                None
            } else {
                w.country(tag).map(Country::faith_resources)
            };
            let own_faith = self
                .own
                .as_ref()
                .and_then(|own| own.faith_resources.as_ref());
            if observer && own_faith.is_some_and(|state| state.has_isolation_record()) {
                return Err(InvalidPatch);
            }
            if observer
                && own_faith
                    .and_then(FaithResourceState::balance)
                    .is_some_and(|b| b.kind() == FaithResourceKind::ChurchPower)
            {
                return Err(InvalidPatch);
            }
            let previous_religion = w.country(tag).and_then(|country| country.religion.clone());
            let candidate_religion = match self
                .countries
                .get(tag)
                .and_then(|fields| fields.religion.as_ref())
            {
                Some(religion) => religion.clone(),
                None => previous_religion.clone(),
            };
            if candidate_religion != previous_religion {
                if let Some(state) = own_faith {
                    // 改宗先清旧余额，随后同帧脚本或月结可写入新教派的余额。
                    // 下方按更新后的国教与领土检查整行，不能要求最终余额为空。
                    // 改宗本身推进一次修订，只有锁国初值会随改宗直接写入。
                    // 非空余额或焦点还需后续写入，重连整行没有旧修订可比。
                    let required = if state.has_content() && state.isolation_level().is_none() {
                        2
                    } else {
                        1
                    };
                    if previous_faith.is_some_and(|previous| {
                        state.revision().saturating_sub(previous.revision()) < required
                    }) {
                        return Err(InvalidPatch);
                    }
                } else if w.country(tag).is_some() || baseline {
                    return Err(InvalidPatch);
                }
            }
            match own_faith {
                Some(state) => {
                    if let Some(previous) = previous_faith
                        && (state.revision() < previous.revision()
                            || (state.revision() == previous.revision() && state != previous))
                    {
                        return Err(InvalidPatch);
                    }
                    let candidate = faith_candidate_world(self, w, tag);
                    candidate
                        .validate_faith_state_at(tag, state, self.date)
                        .map_err(|_| InvalidPatch)?;
                }
                None if baseline => return Err(InvalidPatch),
                None => {}
            }
            let previous_policies = if baseline {
                None
            } else {
                w.country(tag).map(Country::policies)
            };
            let own_policies = self.own.as_ref().and_then(|own| own.policies.as_ref());
            let mut candidate = policy_candidate_world(self, w, tag);
            let state = candidate.country(tag).ok_or(InvalidPatch)?.parliament();
            if !baseline
                && let Some(old) = w.country(tag).map(Country::parliament)
                && (state.revision < old.revision
                    || (state.revision == old.revision && state != old))
            {
                return Err(InvalidPatch);
            }
            if state != &crate::ParliamentState::default() {
                if baseline {
                    candidate.diplomacy.subjects.clear();
                    candidate.colonies.active_colonies.clear();
                    candidate.script_state.province_modifiers.clear();
                }
                self.tables.write(&mut candidate, Some(tag));
                if baseline || !self.tables.subjects.is_empty() {
                    candidate.reindex_subject_upgrade_ties();
                }
                candidate.commit_lists(Some(tag), &self.lists);
                candidate.reindex_owned_land();
                candidate
                    .validate_parliament_state_at(
                        tag,
                        candidate.country(tag).ok_or(InvalidPatch)?.parliament(),
                        self.date,
                    )
                    .map_err(|_| InvalidPatch)?;
            }
            match own_policies {
                Some(state) => {
                    if let Some(previous) = previous_policies
                        && (state.revision() < previous.revision()
                            || (state.revision() == previous.revision() && state != previous))
                    {
                        return Err(InvalidPatch);
                    }
                    candidate
                        .validate_policy_state_at(tag, state, self.date)
                        .map_err(|_| InvalidPatch)?;
                }
                None if baseline => return Err(InvalidPatch),
                None => {
                    if let Some(previous) = previous_policies {
                        candidate
                            .validate_policy_state_at(tag, previous, self.date)
                            .map_err(|_| InvalidPatch)?;
                    }
                }
            }
        }
        for event in &self.events {
            if observer
                && matches!(
                    event.kind,
                    EventKind::ChurchChanged { .. } | EventKind::ForcesChanged { .. }
                )
            {
                return Err(InvalidPatch);
            }
            if let EventKind::DynastyChanged { actor, target }
            | EventKind::RivalryChanged { actor, target } = &event.kind
                && (!known(actor)
                    || !known(target)
                    || !registered(actor)
                    || !registered(target)
                    || actor == target)
            {
                return Err(InvalidPatch);
            }
            if let Some(country) = own_scoped_event_country(&event.kind)
                && own != Some(country)
            {
                return Err(InvalidPatch);
            }
            if let EventKind::FervorFocusChanged {
                focus_id,
                active,
                reason,
                ..
            } = &event.kind
                && (!w.script_catalog.faith_rules.foci.contains_key(focus_id)
                    || (*active && *reason != FervorFocusChangeReason::Manual))
            {
                return Err(InvalidPatch);
            }
            if let EventKind::ParliamentDebateChanged {
                issue_id,
                reason,
                province,
                ..
            } = &event.kind
                && (!w
                    .script_catalog
                    .parliament_rules
                    .issues
                    .contains_key(issue_id)
                    || province.is_some() != (*reason == crate::DebateChangeReason::Conceded)
                    || province.is_some_and(|id| !w.is_active_land(id)))
            {
                return Err(InvalidPatch);
            }
            if let EventKind::ParliamentSeatChanged {
                province,
                seated,
                reason,
                ..
            } = &event.kind
                && (!w.is_active_land(*province)
                    || *seated
                        != matches!(
                            reason,
                            crate::SeatChangeReason::Manual | crate::SeatChangeReason::Automatic
                        ))
            {
                return Err(InvalidPatch);
            }
            if let EventKind::PolicyChanged {
                policy_id,
                active,
                reason,
                ..
            } = &event.kind
                && (!w.script_catalog.policy_rules.is_known(policy_id)
                    || (*active && *reason != crate::PolicyChangeReason::Manual))
            {
                return Err(InvalidPatch);
            }
        }
        let invalid_target = |id: u32| {
            w.province(id).is_none_or(|p| p.kind != ProvinceKind::Land)
                || (!observer && states.get(id as usize).is_none_or(|&v| v == 0))
        };
        for (id, war) in projected_rows(baseline, w.war_state.active.iter(), &self.tables.wars) {
            if id == 0
                || war.id() != id
                || cb_province(war.casus_belli()).is_some_and(invalid_target)
                || war.historical_goal().is_some_and(|goal| {
                    goal.goal.trim().is_empty()
                        || goal
                            .country
                            .as_deref()
                            .is_some_and(|tag| !registered(tag) || !known(tag))
                        || goal.province.is_some_and(invalid_target)
                })
            {
                return Err(InvalidPatch);
            }
        }
        self.validate_forces(w, baseline, &states)
    }

    /// 以同帧外交关系和视野 `states` 校验部队及将领。每次任命从名册移除一个编号，
    /// 重复或缺失引用返回 `InvalidPatch`，余下的待命将领只能属于当前席位。
    fn validate_forces(
        &self,
        w: &World,
        baseline: bool,
        states: &[u8],
    ) -> Result<(), InvalidPatch> {
        let t = &self.tables;
        let own = self.target.own();
        let mut relations;
        let mut conflicts;
        let providers = if let Some(tag) = own.filter(|_| !self.target.observer()) {
            let diplomacy = if !baseline && self.lists.alliances.is_none() && t.subjects.is_empty()
            {
                w.diplomacy()
            } else {
                relations = DiplomacyState::default();
                if !baseline {
                    relations.subjects.clone_from(&w.diplomacy.subjects);
                }
                if let Some(alliances) = &self.lists.alliances {
                    relations.alliances.clone_from(alliances);
                } else if !baseline {
                    relations.alliances.clone_from(&w.diplomacy.alliances);
                }
                write_rows(&mut relations.subjects, &t.subjects);
                &relations
            };
            let wars = if !baseline && t.wars.is_empty() {
                &w.war_state
            } else {
                conflicts = WarState::default();
                for (id, war) in projected_rows(baseline, w.war_state.active.iter(), &t.wars) {
                    if war.involves(tag) {
                        conflicts.active.insert(id, war.clone());
                    }
                }
                conflicts.reindex();
                &conflicts
            };
            super::visibility::sight_providers(diplomacy, wars, tag)
        } else {
            Set::new()
        };
        let shared = |tag: &str| self.target.observer() || providers.contains(tag);
        let visible = |tag: &str, p: u32| shared(tag) || states.get(p as usize) == Some(&2);
        let mut leaders = Map::new();
        let mut registered = None;
        for (id, leader) in projected_rows(baseline, w.generals().iter(), &t.generals) {
            let world: &World = if w.country(&leader.country).is_some() {
                w
            } else {
                registered.get_or_insert_with(|| registered_world(self, w))
            };
            if id == 0 || !world.valid_leader(leader, self.date) {
                return Err(InvalidPatch);
            }
            leaders.insert(id, leader);
        }
        for (id, f) in projected_rows(baseline, w.fleets().iter(), &t.fleets) {
            if id == 0
                || f.flagships.iter().any(|(key, tag)| {
                    tag.is_empty()
                        || f.ships
                            .get(key)
                            .and_then(|model| w.ship_definition(model))
                            .is_none_or(|d| d.kind == crate::ShipKind::Transport)
                })
                || !w.valid_fleet_mission(f)
                || !w.provinces.contains_key(&f.province)
                || f.movement.as_ref().is_some_and(|m| m.path.is_empty())
                || !visible(&f.country, f.province)
            {
                return Err(InvalidPatch);
            }
            let unit = (u64::from(id) << 1) | 1;
            let admiral = match self.extensions().and_then(|e| e.commanders.get(&unit)) {
                Some(row) => row.map(|(leader, _)| leader),
                None if !baseline => w.shadow_forces.commanders.get(&unit).map(|row| row.0),
                None => None,
            };
            if f.admiral.is_some() && t.fleets.contains_key(&id) {
                return Err(InvalidPatch);
            }
            if let Some(key) = admiral {
                let leader = leaders.remove(&key).ok_or(InvalidPatch)?;
                if leader.country != f.country
                    || !leader.is_naval()
                    || f.explorer != (leader.kind() == LeaderKind::Explorer)
                {
                    return Err(InvalidPatch);
                }
            }
        }
        let mut check_general = |a: &Army| {
            if let Some(key) = a.general_id() {
                let leader = leaders.remove(&key).ok_or(InvalidPatch)?;
                if leader.country != a.country || leader.is_naval() {
                    return Err(InvalidPatch);
                }
            }
            Ok(())
        };
        for (id, a) in projected_rows(baseline, w.army_rows().iter(), &t.armies) {
            if id == 0
                || a.landing.is_some()
                || a.id() != id
                || !w.provinces.contains_key(&a.province)
                || !visible(&a.country, a.province)
                || a.movement
                    .as_ref()
                    .is_some_and(|m| m.leg_index >= m.legs.len())
            {
                return Err(InvalidPatch);
            }
            check_general(a)?;
        }
        for (id, cargo) in projected_rows(baseline, w.naval.cargo.iter(), &t.cargo) {
            let fleet = match t.fleets.get(&id) {
                Some(row) => row.as_ref(),
                None if !baseline => w.fleets().get(&id),
                None => None,
            }
            .ok_or(InvalidPatch)?;
            if !shared(&fleet.country) {
                return Err(InvalidPatch);
            }
            for (&key, army) in cargo {
                if key == 0
                    || army.id() != key
                    || army.country != fleet.country
                    || army.landing.is_some_and(|l| {
                        self.target.observer()
                            || own != Some(army.country.as_str())
                            || l.task.started_on > self.date
                            || l.task.is_complete(self.date)
                            || fleet.movement.is_some()
                            || l.task.started_on >= l.task.completes_on
                            || !w.landing_coast(fleet.province, l.destination)
                    })
                    || army.province != 0
                {
                    return Err(InvalidPatch);
                }
                check_general(army)?;
            }
        }
        if leaders.values().any(|g| Some(g.country.as_str()) != own) {
            return Err(InvalidPatch);
        }
        Ok(())
    }
}

fn valid_government_rank(rules: &crate::government::GovernmentRules, rank: u8) -> bool {
    rank == 1 || rules.ranks.contains_key(&rank)
}

fn validate_public_government(
    rules: &crate::government::GovernmentRules,
    government: &GovernmentPublic,
) -> Result<(), InvalidPatch> {
    let Some(def) = rules.government(&government.kind) else {
        return Err(InvalidPatch);
    };
    if !valid_government_rank(rules, government.base_rank)
        || government.slots.len() != def.tiers.len()
    {
        return Err(InvalidPatch);
    }
    let mut selected = Set::new();
    if let Some(legacy) = government.legacy.as_deref()
        && (!def.legacy_reforms.iter().any(|id| id == legacy)
            || rules.reform(legacy).is_none()
            || government.slots.first().is_some_and(Option::is_some)
            || !selected.insert(legacy))
    {
        return Err(InvalidPatch);
    }
    for (index, slot) in government.slots.iter().enumerate() {
        let Some(id) = slot.as_deref() else {
            continue;
        };
        let Some(tier) = def.tiers.get(index) else {
            return Err(InvalidPatch);
        };
        if rules.reform(id).is_none()
            || def.is_ambiguous(id)
            || def.reform_tiers.get(id).copied() != Some(index)
            || !tier.reforms.iter().any(|reform| reform == id)
            || !selected.insert(id)
        {
            return Err(InvalidPatch);
        }
    }
    if let Some(base) = def.basic_reform.as_deref()
        && (rules.reform(base).is_none() || selected.contains(base))
    {
        return Err(InvalidPatch);
    }
    for group in &def.exclusive_groups {
        if group
            .iter()
            .filter(|id| selected.contains(id.as_str()))
            .count()
            > 1
        {
            return Err(InvalidPatch);
        }
    }
    if !valid_government_rank(rules, crate::effective_rank_for(rules, government)) {
        return Err(InvalidPatch);
    }
    Ok(())
}

fn validate_own_government_history(
    rules: &crate::government::GovernmentRules,
    government: &GovernmentPublic,
    history: &GovernmentHistory,
    progress: i64,
) -> Result<(), InvalidPatch> {
    validate_public_government(rules, government)?;
    if progress < 0
        || !(0..super::government::REFORM_PROGRESS_REMAINDER_DENOMINATOR)
            .contains(&history.remainder)
    {
        return Err(InvalidPatch);
    }
    let def = rules.government(&government.kind).ok_or(InvalidPatch)?;
    let tier_names: Set<&str> = def.tiers.iter().map(|tier| tier.name.as_str()).collect();
    if history
        .opened
        .iter()
        .any(|name| !tier_names.contains(name.as_str()))
        || def
            .tiers
            .first()
            .is_some_and(|first| !history.opened.contains(&first.name))
        || history.ever.iter().any(|id| rules.reform(id).is_none())
        || history.unlocked.iter().any(|id| rules.reform(id).is_none())
    {
        return Err(InvalidPatch);
    }
    if let Some(legacy) = government.legacy.as_deref()
        && !history.ever.contains(legacy)
    {
        return Err(InvalidPatch);
    }
    for (index, slot) in government.slots.iter().enumerate() {
        let Some(id) = slot.as_deref() else {
            continue;
        };
        let Some(tier) = def.tiers.get(index) else {
            return Err(InvalidPatch);
        };
        if !history.ever.contains(id) || !history.opened.contains(&tier.name) {
            return Err(InvalidPatch);
        }
    }
    Ok(())
}

impl World {
    /// Rebuild from the immutable bookmark, including for a hot resync or change
    /// of focus. The caller retains the authoritative budget and option masks.
    pub fn apply_authoritative_baseline(
        &mut self,
        opening: &World,
        base: &AuthoritativeBaseline,
    ) -> Result<(), InvalidPatch> {
        if base.states.len()
            != opening.provinces.keys().next_back().copied().unwrap_or(0) as usize + 1
            || base.states.iter().any(|v| *v > 2)
        {
            return Err(InvalidPatch);
        }
        base.initial.validate(opening, Some(&base.states))?;
        let mut fresh = opening.clone();
        fresh.change_log = WorldChangeLog {
            revision: self.change_log.revision,
            domains: D::ALL,
            ..Default::default()
        };
        fresh.change_log.armies.extend(self.military.armies.keys());
        fresh.shadow_administration = Default::default();
        fresh.shadow_revolution = Default::default();
        fresh.revolution.history = Default::default();
        fresh.court = Default::default();
        fresh.church = Default::default();
        fresh.shadow_dynasties = Default::default();
        fresh.lineage = Default::default();
        fresh.identity = Default::default();
        fresh.identity_events.clear();
        fresh.shadow_forces = Default::default();
        fresh.shadow_competition = Default::default();
        fresh.rivalry.accounts.clear();
        fresh.trade_sites = Default::default();
        fresh.shadow_great_powers = Default::default();
        fresh.great_powers.standings = Default::default();
        fresh.companies = Default::default();
        fresh.faction_accounts = Default::default();
        fresh.traditions = Default::default();
        fresh.espionage = Default::default();
        fresh.trading_policy_date = None;
        fresh.trading_policies = Default::default();
        fresh.merchant_arrivals.clear();
        fresh.node_siege.clear();
        fresh.administration_expansions = Default::default();
        fresh.military = MilitaryState::default();
        fresh.naval = Default::default();
        fresh.war_state = WarState {
            peace_cap_milli: opening.war_state.peace_cap_milli,
            ..Default::default()
        };
        fresh.diplomacy = Default::default();
        fresh.subject_upgrade_ties.clear();
        fresh.next_opinion_expiry = None;
        fresh.rebels = Default::default();
        fresh.colonies = Default::default();
        fresh.ages = Default::default();
        fresh.enabled_religions.clear();
        fresh.disasters = Default::default();
        fresh.institutions = Default::default();
        fresh.missions = Default::default();
        fresh.estates = Default::default();
        fresh.celestial = Default::default();
        fresh.advisors = Default::default();
        fresh.corruption = Default::default();
        fresh.hre = Default::default();
        fresh.papacy = Default::default();
        fresh.monarch_rng = Default::default();
        fresh.script_state = Default::default();
        for c in fresh.countries.values_mut() {
            prune_country(c);
            c.override_name = None;
            c.override_color = None;
            c.government = None;
            c.government_mechanics = GovernmentMechanicState::default();
            c.faith_resources = FaithResourceState::default();
            c.policies = PolicyState::default();
            c.parliament = Default::default();
            c.absolutism_milli = 0;
        }
        fresh.government_history.clear();
        fresh.government_diagnostics.clear();
        for p in fresh.provinces.values_mut() {
            prune_province(p, false);
            p.clear_private_grades();
        }
        fresh.conversions.clear();
        fresh.culture_conversions.clear();
        fresh.replace_shadow_sight(base.states.clone(), self.player_visibility_revision());
        // The first ownership index rebuild must already obey shadow-world rules.
        // Otherwise a difference from the bookmark is replayed as a fresh annexation.
        fresh.infrastructure_payments.clear();
        fresh.shadow_target = Some(base.initial.target.clone());
        fresh.commit_patch(opening, &base.initial, true);
        fresh.land_conditions = Default::default();
        fresh.control_changed = true;
        *self = fresh;
        Ok(())
    }

    /// Validate all fallible lookups before mutating the shadow under exclusive
    /// access. The immutable bookmark supplies stubs for countries losing contact.
    pub fn apply_authoritative_patch(
        &mut self,
        opening: &World,
        patch: &AuthoritativeDelta,
    ) -> Result<(), InvalidPatch> {
        if self
            .shadow_target
            .as_ref()
            .is_some_and(|target| target != &patch.target)
        {
            return Err(InvalidPatch);
        }
        patch.validate(self, None)?;
        self.commit_patch(opening, patch, false);
        Ok(())
    }

    fn commit_patch(&mut self, opening: &World, p: &AuthoritativeDelta, initial: bool) {
        self.modifier_date = Some(p.date);
        let tag = p.target.own();
        if let Some(entries) = &p.lists.dynamic_countries {
            for (name, meta) in entries {
                if !self.countries.contains_key(name) {
                    self.countries
                        .insert(name.clone(), Country::new_dynamic(name, meta.clone()));
                    self.domestic_roster = Default::default();
                    self.change_log.country(D::DYNAMIC_COUNTRIES, name);
                }
            }
        }
        for &(id, state) in &p.visibility {
            if state == 0
                && let Some(province) = self.provinces.get_mut(&id)
            {
                province.infrastructure = None;
            }
        }
        self.patch_shadow_sight(&p.visibility);
        let log = &mut self.change_log;
        log.mark(D::CLOCK);
        log.month_ticked |= p.month_ticked;
        if !p.visibility.is_empty() {
            log.domains.insert(D::MAP_CONTROL | D::MILITARY);
            log.provinces.extend(p.visibility.iter().map(|&(id, _)| id));
        }
        let mut refresh_color = |name: &str, log: &mut WorldChangeLog| {
            log.domains
                .insert(D::SCRIPT | D::MAP_CONTROL | D::DYNAMIC_COUNTRIES);
            log.map_control_provinces
                .extend(self.owned_land.get(name).into_iter().flatten());
            log.map_control_provinces
                .extend(self.extra_territory.get(name).into_iter().flatten());
            self.control_changed = true;
        };
        for name in &p.forgotten {
            let country = self.countries.get_mut(name).unwrap();
            if country.override_color.is_some() {
                refresh_color(name, log);
            }
            if country.override_name.is_some() {
                log.domains.insert(D::DYNAMIC_COUNTRIES);
            }
            if let Some(meta) = country.dynamic_meta.take() {
                *country = Country::new_dynamic(name, meta);
                self.script_state.country_modifiers.remove(name);
                log.domains.insert(D::DYNAMIC_COUNTRIES);
            } else if let Some(original) = opening.countries.get(name) {
                country.clone_from(original);
            } else {
                *country = Country::new(name);
            }
            country.override_name = None;
            country.override_color = None;
            country.government = None;
            country.reform_progress_milli = 0;
            country.government_mechanics = GovernmentMechanicState::default();
            country.faith_resources = FaithResourceState::default();
            country.policies = PolicyState::default();
            country.parliament = Default::default();
            country.absolutism_milli = 0;
            self.government_history.remove(name);
            self.ages.countries.remove(name);
            self.disasters.active.remove(name);
            self.disasters.progress.remove(name);
            self.estates.countries.remove(name);
            self.papacy.countries.remove(name);
            log.domains
                .insert(D::AGES | D::DISASTERS | D::ESTATES | D::PAPACY);
            prune_country(country);
            log.country(
                D::MODIFIERS
                    | D::DIPLOMACY
                    | D::TRADE
                    | D::MILITARY
                    | D::ESTATES
                    | D::PAPACY
                    | D::GOVERNMENT
                    | D::GOVERNMENT_MECHANICS
                    | D::FAITH
                    | D::POLICIES
                    | D::PARLIAMENT
                    | D::SCRIPT,
                name,
            );
        }
        for (name, fields) in &p.countries {
            let country = self.countries.get_mut(name).unwrap();
            let mut domains = D::MODIFIERS | D::DIPLOMACY;
            if fields
                .override_color
                .is_some_and(|color| color != country.override_color)
            {
                refresh_color(name, log);
            }
            if fields
                .override_name
                .as_ref()
                .is_some_and(|value| value != &country.override_name)
            {
                domains.insert(D::SCRIPT | D::DYNAMIC_COUNTRIES);
            }
            fields.write(country);
            if fields.monarch.is_some() {
                domains.insert(D::COURT | D::TREASURY);
            }
            if fields.absolutism_milli.is_some() {
                domains.insert(D::AGES);
            }
            if fields.merchants.is_some() {
                domains.insert(D::TRADE);
            }
            if fields.military.is_some() {
                domains.insert(D::MILITARY);
            }
            if fields.mercantilism_milli.is_some() {
                domains.insert(D::TRADE | D::PROVINCE_ECO);
            }
            if fields.government.is_some() {
                domains.insert(D::GOVERNMENT | D::MODIFIERS | D::SCRIPT);
            }
            if tag == Some(name.as_str()) {
                if fields.prestige_milli.is_some() {
                    domains.insert(D::GOVERNMENT);
                }
                if fields.legitimacy_milli.is_some() || fields.government.is_some() {
                    domains.insert(D::GOVERNMENT | D::CELESTIAL);
                }
            }
            log.country(domains, name);
        }
        for (name, until) in &p.bankrupt_until {
            self.countries
                .get_mut(name)
                .unwrap()
                .finances
                .bankrupt_until = *until;
            log.country(D::MODIFIERS | D::MILITARY, name);
        }
        if let Some(tag) = tag {
            if let Some(own) = &p.own {
                let country = self.countries.get_mut(tag).unwrap();
                let previous_mil = country.monarch_power.mil;
                if let Some(next) = &own.policies {
                    let old = country.policies().active();
                    let new = next.active();
                    let changed = old
                        .keys()
                        .chain(new.keys())
                        .filter(|id| old.contains_key(*id) != new.contains_key(*id))
                        .filter_map(|id| self.script_catalog.policy_rules.definition(id));
                    log.country(Self::policy_change_domains(changed), tag);
                }
                if own
                    .finances
                    .as_ref()
                    .is_some_and(|f| f.inflation != country.finances.inflation)
                {
                    log.country(D::MODIFIERS, tag);
                }
                own.write(country);
                if own.finances.is_some() {
                    log.country(D::TREASURY | D::MILITARY, tag);
                }
                if own.merchant_journeys.is_some() {
                    log.country(D::TRADE, tag);
                }
                if own.manpower.is_some() {
                    log.country(D::MANPOWER, tag);
                }
                if own.monarch_power.is_some() {
                    log.country(D::MONARCH_PWR, tag);
                    if country.monarch_power.mil != previous_mil {
                        log.domains.insert(D::GOVERNMENT | D::CELESTIAL);
                    }
                }
                if own.government_balances.is_some() {
                    log.country(D::GOVERNMENT | D::CELESTIAL | D::MODIFIERS | D::SCRIPT, tag);
                }
                if own.reform_progress_milli.is_some() {
                    log.country(D::GOVERNMENT | D::SCRIPT, tag);
                }
                if own.government_mechanics.is_some() {
                    log.country(D::GOVERNMENT_MECHANICS | D::SCRIPT | D::MODIFIERS, tag);
                }
                if own.faith_resources.is_some() {
                    log.country(D::FAITH | D::SCRIPT | D::MODIFIERS, tag);
                }
                if own.automatic_missionaries.is_some() {
                    log.country(D::PROVINCE_ECO | D::FAITH, tag);
                }
                if own.parliament.is_some() {
                    log.country(D::PARLIAMENT | D::SCRIPT | D::MODIFIERS, tag);
                }
            }
            if p.monthly_power.is_some() {
                log.country(D::MONARCH_PWR, tag);
            }
            if p.budget.is_some() {
                log.country(D::TREASURY | D::TRADE, tag);
            }
        }
        let mut reindex = initial || !p.tables.active_colonies.is_empty();
        for (&id, row) in &p.provinces {
            let province = self.provinces.get_mut(&id).unwrap();
            let old_owner = province.owner.clone();
            let old_control = province.controller.clone();
            if !reindex
                && let Some(next) = &row.controller
                && self.active_provinces.contains(&id)
            {
                Self::update_control_link(&mut self.extra_territory, id, province, next.as_deref());
            }
            row.write(province);
            let ownership = old_owner != province.owner;
            if ownership || old_control != province.controller {
                log.map_control_provinces.insert(id);
                log.map_ownership_changed |= ownership;
                log.domains.insert(D::MAP_CONTROL);
                log.countries.extend(old_owner);
                log.countries.extend(old_control);
                log.countries.extend(province.controller.clone());
                self.control_changed = true;
            }
            reindex |= ownership || row.cores.is_some() || row.development.is_some();
            if row.conversion.is_some() {
                set_membership(&mut self.conversions, id, province.conversion.is_some());
            }
            if row.culture_conversion.is_some() {
                set_membership(
                    &mut self.culture_conversions,
                    id,
                    province.culture_conversion.is_some(),
                );
            }
            let mut domains = D::PROVINCE_ECO;
            if row.hre.is_some() {
                domains.insert(D::HRE | D::MAP_CONTROL | D::MODIFIERS);
            }
            if row.infrastructure.is_some() {
                domains.insert(
                    D::MODIFIERS
                        | D::TRADE
                        | D::MILITARY
                        | D::MANPOWER
                        | D::CONSTRUCTION
                        | D::TREASURY
                        | D::SCRIPT,
                );
            }
            if row.great_projects.is_some() {
                domains.insert(D::CONSTRUCTION | D::MODIFIERS);
            }
            if row.construction.is_some() || row.buildings.is_some() {
                domains.insert(D::CONSTRUCTION);
            }
            if row.siege.is_some()
                || row.occupation.is_some()
                || row.garrison.is_some()
                || row.fort_mothballed.is_some()
            {
                domains.insert(D::MILITARY);
            }
            if row.trade_good.is_some() || row.development.is_some() || ownership {
                domains.insert(D::TRADE);
            }
            log.province(domains, id, province.owner.as_deref());
        }
        let t = &p.tables;
        for (&id, row) in &t.armies {
            log.armies.insert(id);
            for army in self.military.armies.get(&id).into_iter().chain(row) {
                log.province(D::MILITARY, army.province, Some(&army.country));
            }
        }
        for (&id, row) in &t.fleets {
            for fleet in self.naval.fleets.get(&id).into_iter().chain(row) {
                log.province(D::MILITARY, fleet.province, Some(&fleet.country));
            }
        }
        if !p.province_progress.is_empty() {
            write_rows(
                &mut self.institutions.province_progress,
                &p.province_progress,
            );
            log.domains.insert(D::INSTITUTIONS);
        }
        for (&id, row) in &t.battles {
            for battle in self.military.battles.get(&id).into_iter().chain(row) {
                log.provinces.insert(battle.province());
                for side in 0..2 {
                    log.armies.extend(battle.side_armies(side));
                }
            }
        }
        for (&id, row) in &t.wars {
            for war in self.war_state.active.get(&id).into_iter().chain(row) {
                log.countries.extend(
                    war.attackers()
                        .keys()
                        .chain(war.defenders().keys())
                        .cloned(),
                );
            }
        }
        for (a, b) in t
            .opinions
            .keys()
            .chain(t.insult_cbs.keys())
            .chain(t.alliance_cooldowns.keys())
            .chain(t.rivals.keys())
            .chain(t.rival_bans.keys())
        {
            log.countries.extend([a.clone(), b.clone()]);
        }
        for (changes, previous) in [
            (&t.tributary_overlords, &self.diplomacy.tributary_overlords),
            (
                &t.trade_league_leaders,
                &self.diplomacy.trade_league_leaders,
            ),
        ] {
            for (name, owner) in changes {
                log.countries.insert(name.clone());
                log.countries.extend(previous.get(name).cloned());
                log.countries.extend(owner.clone());
            }
        }
        for (to, change) in &t.knowledge_sharing {
            log.countries.insert(to.clone());
            for row in self
                .diplomacy
                .knowledge_sharing
                .get(to)
                .into_iter()
                .chain(change)
            {
                log.countries.insert(row.sender.clone());
            }
        }
        for (name, tie) in &t.subjects {
            log.countries.insert(name.clone());
            for relation in self.diplomacy.subjects.get(name).into_iter().chain(tie) {
                log.countries.insert(relation.overlord.clone());
            }
        }
        for (update, previous) in [
            (&p.lists.alliances, &self.diplomacy.alliances),
            (&p.lists.guarantees, &self.diplomacy.guarantees),
            (&p.lists.military_access, &self.diplomacy.military_access),
        ] {
            let Some(pairs) = update else { continue };
            for (a, b) in pairs.symmetric_difference(previous) {
                log.countries.extend([a.clone(), b.clone()]);
            }
        }
        log.provinces.extend(
            p.province_progress
                .keys()
                .chain(t.trade_center_levels.keys())
                .chain(t.active_colonies.keys())
                .chain(t.native_populations.keys())
                .chain(t.besiegers.keys())
                .chain(t.occupied_since.keys())
                .chain(t.province_modifiers.keys())
                .chain(t.recruitments.keys())
                .chain(t.orders.keys())
                .chain(t.province_occupiers.keys())
                .chain(t.separatism_milli.keys()),
        );
        log.countries.extend(
            t.country_embraced
                .keys()
                .chain(t.country_modifiers.keys())
                .chain(t.age_abilities.keys())
                .chain(t.golden_age_until.keys())
                .chain(t.active_disasters.keys())
                .chain(t.estate_privileges.keys())
                .chain(t.completed.keys())
                .chain(t.coalitions.keys())
                .chain(t.claims.keys())
                .chain(t.permanent_claims.keys())
                .cloned(),
        );
        if !t.age_abilities.is_empty()
            || !t.golden_age_until.is_empty()
            || !t.active_disasters.is_empty()
        {
            log.domains.insert(D::MODIFIERS);
        }
        if !t.tributary_overlords.is_empty() {
            log.domains.insert(D::CELESTIAL);
        }
        if log.domains.contains(D::CONSTRUCTION) {
            for (&id, row) in &p.provinces {
                if row.great_projects.is_some() {
                    self.refresh_great_project_garrison(id);
                }
            }
        }
        t.write(self, tag);
        if !t.opinions.is_empty() {
            self.reindex_opinion_expiry();
        }
        if !t.subjects.is_empty() {
            self.reindex_subject_upgrade_ties();
        }
        if !t.wars.is_empty() {
            self.war_state.reindex();
        }
        self.commit_lists(tag, &p.lists);
        if reindex {
            self.reindex_owned_land();
        }
        self.apply_administration(p);
        self.apply_revolution(p);
        self.apply_great_powers(p);
        self.apply_competition(p);
        self.apply_forces(p);
        self.apply_dynasties(p);
        self.apply_identities(p);
    }

    fn commit_lists(&mut self, tag: Option<&str>, lists: &ListPatch) {
        macro_rules! replace {
            ($key:ident,$dest:expr,$bit:ident) => {
                if let Some(v) = &lists.$key {
                    $dest = v.clone().into();
                    self.change_log.domains.insert(D::$bit);
                }
            };
        }
        replace!(own_annexations, self.diplomacy.annexations, DIPLOMACY);
        replace!(alliances, self.diplomacy.alliances, DIPLOMACY);
        replace!(guarantees, self.diplomacy.guarantees, DIPLOMACY);
        replace!(military_access, self.diplomacy.military_access, DIPLOMACY);
        replace!(
            historical_friends,
            self.diplomacy.historical_friends,
            DIPLOMACY
        );
        replace!(
            historical_rivals,
            self.diplomacy.historical_rivals,
            DIPLOMACY
        );
        replace!(truces, self.war_state.truces, DIPLOMACY);
        replace!(naval_battles, self.naval.battles, MILITARY);
        replace!(naval_reports, self.naval.battle_reports, MILITARY);
        replace!(global_flags, self.script_state.global_flags, SCRIPT);
        replace!(current_age, self.ages.current_age, AGES);
        replace!(
            age_transition_started_on,
            self.ages.transition_started_on,
            AGES
        );
        replace!(enabled_religions, self.enabled_religions, SCRIPT);
        if lists.enabled_religions.is_some() {
            self.change_log.domains.insert(D::AGES);
        }
        if let Some(state) = &lists.celestial_state {
            let seat = state.seat.restore();
            let decree = match &seat {
                CelestialSeat::Held { decree, .. } => decree.as_deref(),
                _ => None,
            };
            if self.active_celestial_decree() != decree {
                self.change_log.domains.insert(D::ESTATES | D::INSTITUTIONS);
            }
            let log = &mut self.change_log;
            log.domains
                .insert(D::CELESTIAL | D::GOVERNMENT | D::MODIFIERS | D::SCRIPT);
            for term in [&self.celestial.seat, &seat] {
                if let CelestialSeat::Held { holder, .. } = term {
                    log.countries.insert(holder.clone());
                }
            }
            if self.celestial.passed_reforms != state.own_reforms {
                self.celestial.passed_reforms.clone_from(&state.own_reforms);
                log.domains.insert(
                    D::DIPLOMACY | D::TRADE | D::TREASURY | D::GOVERNMENT | D::MANPOWER | D::REBELS,
                );
            }
            self.celestial.seat = seat;
            self.celestial.meritocracy.clear();
            if let Some(tag) = tag {
                log.countries.insert(tag.to_owned());
                if let Some(balance) = state.own_meritocracy {
                    self.celestial.meritocracy.insert(
                        tag.to_owned(),
                        CelestialAccount {
                            balance,
                            ..Default::default()
                        },
                    );
                }
            }
        }
        if let Some(state) = &lists.hre_state {
            let hre = &mut self.hre;
            hre.dissolved = state.dissolved;
            hre.emperor.clone_from(&state.emperor);
            hre.authority_milli = state.authority_milli;
            hre.reform_track = state.reform_track;
            hre.enacted_reforms.clone_from(&state.enacted_reforms);
            hre.electors.clone_from(&state.electors);
            hre.elector_votes.clone_from(&state.elector_votes);
            hre.vote_cooldowns.clone_from(&state.vote_cooldowns);
            hre.free_cities.clone_from(&state.free_cities);
            hre.dominant_religion.clone_from(&state.dominant_religion);
            hre.religion_locked = state.religion_locked;
            hre.religion_treaty = state.religion_treaty;
            hre.internal_peace = state.internal_peace;
            hre.inheritable = state.inheritable;
            hre.catholic_league.clone_from(&state.catholic_league);
            hre.protestant_league.clone_from(&state.protestant_league);
            self.change_log.domains.insert(D::HRE);
        }
        if let Some(state) = &lists.papacy_state {
            let papacy = &mut self.papacy;
            papacy.papal_tag.clone_from(&state.papal_tag);
            papacy.controller.clone_from(&state.controller);
            papacy.curia_treasury = state.curia_treasury;
            papacy.reform_desire_milli = state.reform_desire_milli;
            papacy.reform_desire_scale_permille = state.reform_desire_scale_permille;
            papacy.protestant_enabled_on = state.protestant_enabled_on;
            papacy
                .active_golden_bull
                .clone_from(&state.active_golden_bull);
            papacy.crusade_target.clone_from(&state.crusade_target);
            papacy.crusade_until = state.crusade_until;
            papacy.excommunicated.clone_from(&state.excommunicated);
            papacy
                .cardinal_provinces
                .clone_from(&state.cardinal_provinces);
            papacy
                .reformation_centers
                .clone_from(&state.reformation_centers);
            papacy.countries = state
                .invested_by_country
                .iter()
                .map(|(tag, invested)| {
                    (
                        tag.clone(),
                        crate::CountryPapacySlot {
                            influence_milli: 0,
                            invested_influence: *invested,
                            bought_indulgence_until: None,
                        },
                    )
                })
                .collect();
            if let (Some(own), Some(tag)) = (&state.own, tag) {
                let slot = papacy.countries.entry(tag.to_owned()).or_default();
                slot.influence_milli = own.influence_milli;
                slot.bought_indulgence_until = own.bought_indulgence_until;
            }
            papacy.rng = Default::default();
            self.change_log.domains.insert(D::PAPACY);
        }
        let Some(tag) = tag else { return };
        if lists.own_age_splendor.is_some()
            || lists.own_age_objectives.is_some()
            || lists.own_had_golden_age.is_some()
        {
            let age = self.ages.countries.entry(tag.to_owned()).or_default();
            replace!(own_age_splendor, age.splendor, AGES);
            replace!(own_age_objectives, age.completed_objectives, AGES);
            replace!(own_had_golden_age, age.has_had_golden_age, AGES);
            self.change_log.country(D::AGES, tag);
        }
        if let Some(progress) = &lists.own_disaster_progress {
            if progress.is_empty() {
                self.disasters.progress.remove(tag);
            } else {
                self.disasters
                    .progress
                    .insert(tag.to_owned(), progress.clone());
            }
            self.change_log.country(D::DISASTERS, tag);
        }
        if let Some(state) = &lists.own_estates {
            match state {
                Some(state) => {
                    self.estates.countries.insert(tag.to_owned(), state.clone());
                }
                None => {
                    self.estates.countries.remove(tag);
                }
            }
            self.change_log.country(D::ESTATES, tag);
        }
        if let Some(pending) = &lists.pending_events {
            self.script_state.pending_events = pending
                .iter()
                .map(|p| p.event.clone().into())
                .collect::<Vec<_>>()
                .into();
            self.change_log.country(D::SCRIPT, tag);
        }
        if let Some(history) = &lists.own_government_history {
            match history {
                Some(history) => {
                    self.government_history
                        .insert(tag.to_owned(), history.clone());
                }
                None => {
                    self.government_history.remove(tag);
                }
            }
            self.change_log.country(D::GOVERNMENT | D::SCRIPT, tag);
        }
        macro_rules! pool {
            ($key:ident,$dest:expr,$bit:ident) => {
                if let Some(v) = &lists.$key {
                    if let Some(v) = v {
                        $dest.insert(tag.to_owned(), v.clone());
                    } else {
                        $dest.remove(tag);
                    }
                    self.change_log.country(D::$bit, tag);
                }
            };
        }
        pool!(diplomats, self.diplomacy.diplomats, DIPLOMACY);
        if let Some(slots) = &lists.own_spy_slots {
            self.shadow_administration.spy_slot_revision = slots.revision;
            if let Some(pool) = self.diplomacy.diplomats.get_mut(tag) {
                pool.spy_tasks.extend(slots.assignments.iter().cloned());
            }
        }
        pool!(sailors, self.naval.sailors, MILITARY);
        pool!(expedition, self.naval.expeditions, MILITARY);
        pool!(colonists, self.colonies.colonists, COLONIES);
        pool!(
            tolerance_penalty_until,
            self.rebels.tolerance_penalty_until,
            REBELS
        );
        pool!(country_flags, self.script_state.country_flags, SCRIPT);
        pool!(
            country_flag_dates,
            self.script_state.country_flag_dates,
            SCRIPT
        );
        pool!(
            country_variables,
            self.script_state.country_variables,
            SCRIPT
        );
        pool!(
            enacted_decisions,
            self.script_state.enacted_decisions,
            SCRIPT
        );
    }
}

fn set_membership(ids: &mut Set<u32>, id: u32, present: bool) {
    if present {
        ids.insert(id);
    } else {
        ids.remove(&id);
    }
}
