// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    time::Duration,
};

use crate::world::advisors::AdvisorAccounts;
use crate::world::corruption::SavedCorruption;
pub use augustus_engine::save::SaveCodecError;
use augustus_engine::save::{self, encode_json_pretty, read_bytes};
use serde::{Deserialize, Serialize};

use crate::{
    Country, DiplomacyState, GameClock, GameDate, GameSpeed, GovernmentHistory, MilitaryState,
    Province, Simulation, WarState, World, WorldError,
};

/// Save schema version used by every core save envelope.
pub const SAVE_SCHEMA_VERSION: u32 = 28;
mod release;
pub(crate) use release::Administration;
pub use release::RulesSelection;
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaveEnvelope {
    pub schema_version: u32,
    pub module_id: String,
    pub content_root: String,
    pub opening_date: GameDate,
    pub rules_selection: RulesSelection,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub debug_tainted: bool,
    pub game: SavedGame,
}

pub struct SaveCodec;

pub(crate) struct ScriptRestore {
    pub opening_date: GameDate,
    pub state: crate::script::ScriptState,
    pub missions: crate::MissionState,
    pub advisors: AdvisorAccounts,
    pub corruption: SavedCorruption,
    pub celestial: crate::CelestialState,
    pub land_conditions: crate::world::prosperity::LandConditions,
    pub hre: crate::HreState,
    pub papacy: crate::PapacyState,
    pub ages: crate::AgeState,
    pub disasters: crate::DisasterState,
    pub estates: crate::EstateState,
    pub enabled_religions: BTreeSet<String>,
}

pub(crate) struct DiplomacyRestore {
    pub state: DiplomacyState,
    pub rules: Option<crate::DiplomacyRules>,
}

pub(crate) struct WorldRestore {
    pub(crate) campaign: crate::campaign::Campaign,
    pub court: crate::CourtSyncSnapshot,
    pub church: crate::ChurchState,
    pub lineage: crate::identity::IdentitySyncSnapshot,
    pub identity: crate::identity::IdentityHistory,
    pub trade_centers: crate::TradeCentersAndPorts,
    pub rivalry: crate::rivalry::History,
    pub great_powers: crate::world::great_powers::GreatPowerHistory,
    pub revolution: Option<crate::world::revolution::RevolutionHistory>,
    pub wars: WarState,
    pub exploration: BTreeMap<String, BTreeSet<u32>>,
    pub rebels: crate::RebelState,
    pub company_investments: Vec<crate::CompanyInvestment>,
    pub trading_policies: crate::TradingPolicySnapshot,
    pub trade_propagation: BTreeMap<String, crate::world::religion::TradePropagationState>,
    pub espionage: crate::espionage::EspionageSnapshot,
    pub defender_of_faith: crate::religion::resources::DefenderOfFaithState,

    pub administration: Administration,
    pub companies: crate::TradeCompanyState,
    pub faction_accounts: Vec<(String, String, i64)>,
    pub traditions: Option<crate::tradition::SavedTraditions>,
    pub government: BTreeMap<String, GovernmentHistory>,
    pub script: ScriptRestore,
    pub diplomacy: DiplomacyRestore,
    pub institutions: crate::InstitutionState,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedGame {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    required_state: Option<RequiredState>,
    // A top-level field makes v28 readers unaware of paid levels reject the save.
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "crate::unique_map::deserialize"
    )]
    infrastructure_payments: BTreeMap<u32, crate::infrastructure::InfrastructurePayments>,
    campaign: crate::campaign::Campaign,
    court: crate::CourtSyncSnapshot,
    church: crate::ChurchState,
    lineage: crate::identity::IdentitySyncSnapshot,
    identity: crate::identity::IdentityHistory,
    trade_centers: crate::TradeCentersAndPorts,
    rivalry: crate::rivalry::History,
    great_powers: crate::world::great_powers::GreatPowerHistory,
    revolution: Option<crate::world::revolution::RevolutionHistory>,
    revolutionary_guard: crate::world::revolution::guard::GuardSave,
    #[serde(skip)]
    rules_selection: RulesSelection,
    administration: Administration,
    trade_companies: crate::TradeCompanyState,
    company_investments: Vec<crate::CompanyInvestment>,
    trading_policies: crate::TradingPolicySnapshot,
    trade_propagation: BTreeMap<String, crate::world::religion::TradePropagationState>,
    espionage: crate::espionage::EspionageSnapshot,
    defender_of_faith: crate::religion::resources::DefenderOfFaithState,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    faction_accounts: Vec<(String, String, i64)>,
    traditions: Option<crate::tradition::SavedTraditions>,
    celestial: crate::CelestialState,
    land_conditions: crate::world::prosperity::LandConditions,
    #[serde(default)]
    advisors: Option<AdvisorAccounts>,
    #[serde(default)]
    corruption: Option<SavedCorruption>,
    hre: crate::HreState,
    papacy: crate::PapacyState,
    monarch_rng: augustus_engine::rng::RandomStream,
    #[serde(default)]
    script: crate::script::ScriptState,
    #[serde(default, skip_serializing_if = "crate::RebelState::is_empty")]
    rebels: crate::RebelState,
    #[serde(default, skip_serializing_if = "crate::MissionState::is_empty")]
    missions: crate::MissionState,
    #[serde(default, skip_serializing_if = "crate::ColonyState::is_empty")]
    colonies: crate::ColonyState,
    ages: crate::AgeState,
    disasters: crate::DisasterState,
    estates: crate::EstateState,
    enabled_religions: BTreeSet<String>,
    government_history: BTreeMap<String, GovernmentHistory>,

    #[serde(default, skip_serializing_if = "crate::InstitutionState::is_empty")]
    institutions: crate::InstitutionState,
    player_country: String,
    clock: SavedClock,
    countries: Vec<Country>,
    provinces: BTreeMap<u32, Province>,
    military: MilitaryState,
    naval: crate::naval::NavalState,
    #[serde(default)]
    wars: WarState,
    diplomacy: DiplomacyState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    diplomacy_rules: Option<crate::DiplomacyRules>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    exploration: BTreeMap<String, BTreeSet<u32>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    special_bindings: Vec<crate::world::special_units::SpecialBinding>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SavedClock {
    opening_date: GameDate,
    date: GameDate,
    speed: u32,
    // 只保留未结算日已等过的现实时间；到期的日结须在当前会话提交。
    progress_nanos: u32,
}

/// v28 中按旧首都规则生成的围城。仅向读档方说明恢复时保留了哪一轮，
/// 不写回存档，也不向席位同步旧驻军或骰面。
#[derive(Debug, PartialEq, Eq)]
pub struct ResumedCapitalOccupation {
    pub province: u32,
    pub garrison: u32,
    pub siege: crate::SiegeProgress,
}

pub struct RestoredGame {
    pub resumed_capital_occupations: Vec<ResumedCapitalOccupation>,
    pub player_country: String,
    pub simulation: Simulation,
    pub world: World,
}

#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    #[error("invalid save data at {0}")]
    InvalidDomain(String),
    #[error("save script references are invalid")]
    InvalidScript,
    #[error("save content is incompatible with current country or province definitions")]
    IncompatibleContent,
    #[error("save player country does not exist")]
    UnknownPlayer,
    #[error("save clock speed or intra-day progress is invalid")]
    InvalidClock,
    #[error("save construction state is invalid for province {0}")]
    InvalidConstruction(u32),
    #[error("save military, movement, recruitment, or army identifiers are invalid")]
    InvalidMilitary,
    #[error("save naval state or routes are invalid")]
    InvalidNaval,
    #[error("save war state is invalid")]
    InvalidWar,
    #[error("save exploration references unknown countries or inactive provinces")]
    InvalidExploration,
    #[error("save government state is invalid")]
    InvalidGovernment,
    #[error("save government mechanics state is invalid")]
    InvalidMechanics,
    #[error("save faith resource state is invalid")]
    InvalidFaith,
    #[error("save policy state is invalid")]
    InvalidPolicies,
    #[error("save parliament state is invalid")]
    InvalidParliament,
    #[error("save world state is invalid: {0}")]
    InvalidWorld(#[from] WorldError),
}

impl SavedGame {
    pub fn rules_selection(&self) -> &RulesSelection {
        &self.rules_selection
    }
    pub fn capture(world: &World, simulation: &Simulation, player_country: &str) -> Self {
        let clock = simulation.clock();
        let (countries, provinces) = world.capture_entities();
        let wars = world.clone_wars();
        let identity = world.capture_identity();
        Self {
            required_state: RequiredState::collect(
                &countries,
                &wars,
                world.diplomacy(),
                &identity,
                &world.script_catalog().faith_rules,
            )
            .or_else(|| {
                world
                    .has_unfortified_capital_occupation()
                    .then(RequiredState::default)
            }),
            infrastructure_payments: world.infrastructure_payments.clone(),
            court: world.capture_court(),
            campaign: world.campaign.clone(),
            church: world.capture_church_power_and_reformation(),
            rules_selection: world.rules_selection().clone(),
            administration: world.capture_administration(),
            trade_companies: world.capture_trade_companies(),
            faction_accounts: world.capture_factions(),
            traditions: world.capture_traditions(),
            company_investments: world.capture_company_investments(),
            trading_policies: world.capture_trading_policies(),
            trade_propagation: world.capture_trade_propagation(),
            identity,
            lineage: world.capture_identity_lineage(),
            trade_centers: world.capture_trade_centers_and_ports(),
            rivalry: world.capture_rivalry(),
            great_powers: world.capture_great_powers(),
            revolution: Some(world.capture_revolution()),
            revolutionary_guard: world.capture_guard(),
            espionage: world.capture_espionage(),
            defender_of_faith: world.capture_defender_of_faith(),

            player_country: player_country.to_owned(),
            clock: SavedClock {
                opening_date: simulation.opening_date(),
                date: clock.date(),
                speed: clock.speed().level(),
                progress_nanos: if clock.progress() < clock.speed().day_interval() {
                    clock.progress().as_nanos() as u32
                } else {
                    0
                },
            },
            countries,
            provinces,
            script: world.script_state.capture(),
            rebels: (*world.rebels).clone(),
            missions: world.missions.clone(),
            colonies: world.colonies.clone(),
            ages: world.ages().clone(),
            disasters: world.disasters.clone(),
            estates: world.estates().clone(),
            government_history: world.government_histories().clone(),
            celestial: world.celestial.clone(),
            land_conditions: (*world.land_conditions).clone(),
            advisors: world.capture_advisors(),
            corruption: world.capture_corruption(),
            hre: world.hre.clone(),
            papacy: (*world.papacy).clone(),
            monarch_rng: world.monarch_rng.clone(),
            enabled_religions: world.enabled_religions.clone(),

            institutions: world.institutions().clone(),
            military: {
                let mut m = world.military().clone();
                m.mercenaries = world.capture_mercenaries();
                m
            },
            naval: {
                let mut n = (*world.naval).clone();
                n.blockade_participation = world.capture_blockades();
                n
            },
            wars,
            diplomacy: world.diplomacy().clone(),
            diplomacy_rules: Some(world.diplomacy_rules().clone()),
            exploration: world.exploration_memory().clone(),
            special_bindings: world.special_bindings(),
        }
    }

    /// Capture an observer session. An empty player tag is reserved for this mode.
    pub fn capture_observing(world: &World, simulation: &Simulation) -> Self {
        Self::capture(world, simulation, "")
    }

    /// 先构建完整结果，调用者只在全部成功后替换当前会话。
    pub fn restore(self, content: &World) -> Result<RestoredGame, SaveError> {
        self.restore_with_mode(content, false)
    }

    /// Restore a game for a session that supports a spectator without a player country.
    pub fn restore_with_observer(self, content: &World) -> Result<RestoredGame, SaveError> {
        self.restore_with_mode(content, true)
    }

    // Like SaveEnvelope, a serialized checkpoint owns its content selection.
    pub(crate) fn restore_checkpoint(
        mut self,
        content: &World,
        selection: RulesSelection,
    ) -> Result<RestoredGame, SaveError> {
        if !selection.valid() || &selection != content.rules_selection() {
            return Err(SaveError::IncompatibleContent);
        }
        self.rules_selection = selection;
        self.restore_with_observer(content)
    }

    fn restore_with_mode(
        self,
        content: &World,
        allow_observer: bool,
    ) -> Result<RestoredGame, SaveError> {
        let counted = RequiredState::collect(
            &self.countries,
            &self.wars,
            &self.diplomacy,
            &self.identity,
            &content.script_catalog().faith_rules,
        );
        let occupation_marker = self.required_state == Some(RequiredState::default());
        if self.required_state.unwrap_or_default() != counted.unwrap_or_default() {
            return Err(SaveError::InvalidDomain("required_state".into()));
        }
        if &self.rules_selection != content.rules_selection() {
            return Err(SaveError::IncompatibleContent);
        }
        let progress = Duration::from_nanos(u64::from(self.clock.progress_nanos));
        let speed = GameSpeed::from_level(self.clock.speed)
            .filter(|speed| {
                (progress.is_zero() || progress < speed.day_interval())
                    && self.clock.opening_date <= self.clock.date
            })
            .ok_or(SaveError::InvalidClock)?;
        let payments = self.infrastructure_payments;
        let mut count = 0;
        for (&id, p) in &self.provinces {
            if let Some(state) = p.infrastructure {
                count += 1;
                if !payments
                    .get(&id)
                    .zip(content.economy_rules().infrastructure.as_ref())
                    .is_some_and(|(row, rules)| row.matches(state, rules))
                {
                    return Err(SaveError::InvalidConstruction(id));
                }
            }
        }
        if count != payments.len() {
            return Err(SaveError::InvalidDomain("infrastructure_payments".into()));
        }
        let tracked = self.exploration.contains_key(&self.player_country);
        let (mut world, resumed_capital_occupations) = content.restore_state(
            &self.military,
            self.countries,
            self.provinces,
            self.clock.date,
            WorldRestore {
                court: self.court,
                campaign: self.campaign,
                church: self.church,
                administration: self.administration,
                companies: self.trade_companies,
                company_investments: self.company_investments,
                trading_policies: self.trading_policies,
                trade_propagation: self.trade_propagation,
                identity: self.identity,
                lineage: self.lineage,
                trade_centers: self.trade_centers,
                rivalry: self.rivalry,
                great_powers: self.great_powers,
                revolution: self.revolution,
                espionage: self.espionage,
                defender_of_faith: self.defender_of_faith,
                wars: self.wars,
                rebels: self.rebels,
                exploration: self.exploration,

                faction_accounts: self.faction_accounts,
                traditions: self.traditions,
                government: self.government_history,
                script: ScriptRestore {
                    opening_date: self.clock.opening_date,
                    state: self.script,
                    celestial: self.celestial,
                    land_conditions: self.land_conditions,
                    advisors: self.advisors.ok_or(SaveError::InvalidScript)?,
                    corruption: self.corruption.ok_or(SaveError::InvalidScript)?,
                    hre: self.hre,
                    papacy: self.papacy,
                    missions: self.missions,
                    ages: self.ages,
                    disasters: self.disasters,
                    estates: self.estates,
                    enabled_religions: self.enabled_religions,
                },
                diplomacy: DiplomacyRestore {
                    state: self.diplomacy,
                    rules: self.diplomacy_rules,
                },
                institutions: self.institutions,
            },
        )?;
        world.monarch_rng = self.monarch_rng;
        world.infrastructure_payments = payments;
        world.restore_colonies(self.colonies, self.clock.date)?;
        // 军队路线校验依赖已恢复的战争关系和通行权。
        world.restore_navy(self.naval, self.clock.date)?;
        world.restore_military(self.military, self.clock.date)?;
        world.restore_force_bindings()?;
        world.restore_guard(self.revolutionary_guard, self.clock.date)?;
        // 订单、陆军身份和船号都恢复后再双向比对，不能用读档当日价格重算历史付款。
        if self.special_bindings != world.special_bindings() {
            return Err(SaveError::InvalidDomain("game.special_bindings".into()));
        }
        if !(allow_observer && self.player_country.is_empty())
            && world.country(&self.player_country).is_none()
        {
            return Err(SaveError::UnknownPlayer);
        }

        if tracked {
            world.track_player_visibility(Some(&self.player_country));
        }
        // 旧 v28 允许无标记的占领。双零只可指向档内已有、已验证的无堡首都占领，
        // 不能由下面待恢复的围城补出。缺少对该状态支持的读端会拒绝此标记。
        if occupation_marker && !world.has_unfortified_capital_occupation() {
            return Err(SaveError::InvalidDomain("required_state".into()));
        }
        for record in &resumed_capital_occupations {
            world.resume_capital_occupation(record)?;
        }
        Ok(RestoredGame {
            resumed_capital_occupations,
            player_country: self.player_country,
            simulation: Simulation::from_clock(
                self.clock.opening_date,
                GameClock::restore(self.clock.date, speed, progress),
            ),
            world,
        })
    }
}

impl SaveCodec {
    pub fn encode_json(envelope: &SaveEnvelope) -> Result<Vec<u8>, SaveCodecError> {
        ensure_schema_version(envelope.schema_version)?;
        if envelope.game.rules_selection != envelope.rules_selection
            || envelope.game.traditions.is_none()
            || envelope.game.corruption.is_none()
            || envelope.game.advisors.is_none()
        {
            return Err(SaveCodecError::Encode(
                <serde_json::Error as serde::ser::Error>::custom(
                    "cannot encode incomplete or inconsistent game state",
                ),
            ));
        }
        encode_json_pretty(envelope)
    }

    pub fn decode_current_json(bytes: &[u8]) -> Result<SaveEnvelope, SaveCodecError> {
        Self::decode_json(bytes)
    }

    /// Inspect the original JSON before deserializing a listing or a full save.
    pub fn check_schema(bytes: &[u8]) -> Result<(), SaveCodecError> {
        #[derive(Deserialize)]
        struct Header {
            schema_version: u32,
        }
        let header: Header = serde_json::from_slice(bytes).map_err(SaveCodecError::Decode)?;
        if bytes.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
            return Err(SaveCodecError::Decode(serde::de::Error::custom(
                "expected save object",
            )));
        }
        ensure_schema_version(header.schema_version)
    }

    pub fn decode_json(bytes: &[u8]) -> Result<SaveEnvelope, SaveCodecError> {
        Self::check_schema(bytes)?;
        release::validate(bytes)?;
        let mut envelope: SaveEnvelope =
            serde_json::from_slice(bytes).map_err(SaveCodecError::Decode)?;

        if !envelope.rules_selection.valid() {
            return Err(SaveCodecError::Decode(serde::de::Error::custom(
                "invalid rules_selection",
            )));
        }
        envelope.game.rules_selection = envelope.rules_selection.clone();
        if envelope.game.advisors.is_none() || envelope.game.corruption.is_none() {
            return Err(SaveCodecError::Decode(serde::de::Error::custom(
                "missing advisor or corruption state",
            )));
        }
        Ok(envelope)
    }

    pub fn write_atomic(path: &Path, envelope: &SaveEnvelope) -> Result<(), SaveCodecError> {
        let bytes = Self::encode_json(envelope)?;
        Self::write_encoded_atomic(path, &bytes)
    }

    /// Replace the save at `path` with encoded bytes after writing and syncing them.
    pub fn write_encoded_atomic(path: &Path, bytes: &[u8]) -> Result<(), SaveCodecError> {
        save::write_encoded_atomic(path, bytes)
    }

    pub fn read_file(path: &Path) -> Result<SaveEnvelope, SaveCodecError> {
        Self::decode_json(&read_bytes(path)?)
    }
}

fn ensure_schema_version(found: u32) -> Result<(), SaveCodecError> {
    if found != SAVE_SCHEMA_VERSION {
        return Err(SaveCodecError::UnsupportedSchemaVersion {
            found,
            expected: SAVE_SCHEMA_VERSION,
        });
    }
    Ok(())
}

impl SaveError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::InvalidDomain(_) => "save.invalid_domain",
            Self::IncompatibleContent => "save.incompatible_content",
            Self::UnknownPlayer => "save.unknown_player",
            Self::InvalidClock => "save.invalid_clock",
            Self::InvalidConstruction(_) => "save.invalid_construction",
            Self::InvalidScript => "save.invalid_script",
            Self::InvalidMilitary => "save.invalid_military",
            Self::InvalidNaval => "save.invalid_naval",
            Self::InvalidWar => "save.invalid_war",
            Self::InvalidExploration => "save.invalid_exploration",
            Self::InvalidGovernment => "save.invalid_government",
            Self::InvalidMechanics => "save.invalid_mechanics",
            Self::InvalidFaith => "save.invalid_faith",
            Self::InvalidParliament => "save.invalid_parliament",
            Self::InvalidPolicies => "save.invalid_policies",
            Self::InvalidWorld(_) => "save.invalid_world",
        }
    }
}

// Published v28 readers reject unknown SavedGame fields but ignore unknown
// nested fields. Only require newer readers when those fields carry state.
// Fleet missions already use a closed enum, so unknown missions fail decoding.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RequiredState {
    // 只核对国家代次和生效声明，等级真值仍在国家私有行内。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    isolation: BTreeMap<String, (u64, Option<String>)>,
    war_taxes: usize,
    truce_victors: usize,
    // 旧读端会忽略外交表中的新增关系，但会拒绝未识别的必需状态。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    knowledge_sharing: Option<std::num::NonZeroUsize>,
}

impl RequiredState {
    fn collect(
        countries: &[Country],
        wars: &WarState,
        diplomacy: &DiplomacyState,
        identity: &crate::identity::IdentityHistory,
        rules: &crate::FaithResourceRules,
    ) -> Option<Self> {
        let war_taxes = countries.iter().filter(|c| c.finances.war_taxes).count();
        let truce_victors = wars.truces.iter().filter(|t| t.victor.is_some()).count();
        let knowledge_sharing = std::num::NonZeroUsize::new(diplomacy.knowledge_sharing.len());
        let isolation: BTreeMap<_, _> = countries
            .iter()
            .filter(|c| c.faith_resources().has_isolation_record())
            .map(|c| {
                let id = c
                    .faith_resources()
                    .isolation_level()
                    .and_then(|n| rules.isolationism.get(n as usize))
                    .map(|l| l.id.clone());
                (c.tag().to_owned(), (identity.generation(c.tag()), id))
            })
            .collect();
        (!isolation.is_empty()
            || war_taxes != 0
            || truce_victors != 0
            || knowledge_sharing.is_some())
        .then_some(Self {
            isolation,
            knowledge_sharing,
            war_taxes,
            truce_victors,
        })
    }
}
