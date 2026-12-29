// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    time::Duration,
};

use crate::world::advisors::AdvisorAccounts;
use crate::world::corruption::SavedCorruption;
pub use augustus_engine::save::SaveCodecError;
use augustus_engine::save::{self, decode_with_migration, encode_json_pretty, read_bytes};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    Country, DiplomacyState, GameClock, GameDate, GameSpeed, GovernmentHistory, MilitaryState,
    MonarchPowerPool, Province, Simulation, WarState, World, WorldError,
};

/// Save schema version used by every core save envelope.
pub const SAVE_SCHEMA_VERSION: u32 = 27;
const CAPACITY_SCHEMA_VERSION: u32 = 27;
pub const GREAT_POWERS_SCHEMA_VERSION: u32 = 21;
pub const REVOLUTION_SCHEMA_VERSION: u32 = 21;
pub const REVOLUTIONARY_GUARD_SCHEMA_VERSION: u32 = 21;
pub const COMPANY_INVESTMENTS_SCHEMA_VERSION: u32 = 20;
pub const TRADING_POLICIES_SCHEMA_VERSION: u32 = 20;
pub const TRADE_PROPAGATION_SCHEMA_VERSION: u32 = 20;
pub const ESPIONAGE_SCHEMA_VERSION: u32 = 20;

pub const ADMINISTRATION_SCHEMA_VERSION: u32 = 19;
pub const TRADE_COMPANY_SCHEMA_VERSION: u32 = 19;
pub const TRADITION_SCHEMA_VERSION: u32 = 19;
mod release;
pub(crate) use release::Administration;
pub use release::RulesSelection;
pub const MIN_SUPPORTED_SAVE_SCHEMA_VERSION: u32 = 1;

/// First schema version whose saves carry authoritative government state.
pub const GOVERNMENT_SCHEMA_VERSION: u32 = 12;
/// First schema version whose saves carry private government mechanic state.
pub const MECHANICS_SCHEMA_VERSION: u32 = 13;
/// First schema version whose saves carry private faith resource state.
pub const FAITH_SCHEMA_VERSION: u32 = 14;
/// First schema version whose saves carry private policy state.
pub const POLICY_SCHEMA_VERSION: u32 = 15;
/// First schema version whose saves carry private parliament state.
pub const PARLIAMENT_SCHEMA_VERSION: u32 = 16;
/// 首次保存天朝任期、贤能账户和直属朝贡关系的版本。
pub const CELESTIAL_SCHEMA_VERSION: u32 = 17;
/// 省州状态、上次天命结算范围、腐败和已通过的中华改革首次落盘。
pub const LAND_CONDITIONS_SCHEMA_VERSION: u32 = 18;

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
    pub advisors: Option<AdvisorAccounts>,
    pub corruption: Option<SavedCorruption>,
    pub celestial: Option<crate::CelestialState>,
    pub land_conditions: Option<crate::world::prosperity::LandConditions>,
    pub hre: Option<crate::HreState>,
    pub papacy: Option<crate::PapacyState>,
    pub legacy_ages: bool,
    pub legacy_estates: bool,
    pub ages: crate::AgeState,
    pub disasters: crate::DisasterState,
    pub estates: crate::EstateState,
    pub enabled_religions: BTreeSet<String>,
}

pub(crate) struct DiplomacyRestore {
    pub state: DiplomacyState,
    pub rules: Option<crate::DiplomacyRules>,
}

pub(crate) struct InstitutionRestore {
    pub state: crate::InstitutionState,
    pub replay_history: bool,
}

pub(crate) struct GovernmentRestore {
    pub history: BTreeMap<String, GovernmentHistory>,
    pub legacy: bool,
}

pub(crate) struct MechanicsRestore {
    pub legacy: bool,
}

pub(crate) struct FaithRestore {
    pub legacy: bool,
}

pub(crate) struct PoliciesRestore {
    pub legacy: bool,
}

pub(crate) struct ParliamentRestore {
    pub legacy: bool,
}

pub(crate) struct WorldRestore {
    pub court: crate::CourtSyncSnapshot,
    pub church: crate::ChurchState,
    pub legacy_court: bool,
    pub lineage: crate::identity::IdentitySyncSnapshot,
    pub legacy_capacities: bool,
    pub legacy_ideas: bool,
    pub identity: crate::identity::IdentityHistory,
    pub trade_centers: crate::TradeCentersAndPorts,
    pub rivalry: crate::rivalry::History,
    pub great_powers: crate::world::great_powers::GreatPowerHistory,
    pub revolution: Option<crate::world::revolution::RevolutionHistory>,
    pub wars: WarState,
    pub exploration: BTreeMap<String, BTreeSet<u32>>,
    pub rebels: crate::RebelState,
    pub legacy_trade: bool,
    pub company_investments: Vec<crate::CompanyInvestment>,
    pub trading_policies: crate::TradingPolicySnapshot,
    pub trade_propagation: BTreeMap<String, crate::world::religion::TradePropagationState>,
    pub espionage: crate::espionage::EspionageSnapshot,
    pub defender_of_faith: crate::religion::resources::DefenderOfFaithState,

    pub administration: Option<Administration>,
    pub companies: crate::TradeCompanyState,
    pub traditions: Option<crate::tradition::SavedTraditions>,
    pub government: GovernmentRestore,
    pub mechanics: MechanicsRestore,
    pub faith: FaithRestore,
    pub policies: PoliciesRestore,
    pub parliament: ParliamentRestore,
    pub script: ScriptRestore,
    pub diplomacy: DiplomacyRestore,
    pub institutions: InstitutionRestore,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedGame {
    court: crate::CourtSyncSnapshot,
    church: crate::ChurchState,
    #[serde(skip)]
    legacy_court: bool,
    lineage: crate::identity::IdentitySyncSnapshot,
    #[serde(skip)]
    legacy_ideas: bool,
    #[serde(skip)]
    legacy_national_ideas: bool,
    #[serde(skip)]
    legacy_capacities: bool,
    identity: crate::identity::IdentityHistory,
    trade_centers: crate::TradeCentersAndPorts,
    rivalry: crate::rivalry::History,
    great_powers: crate::world::great_powers::GreatPowerHistory,
    revolution: Option<crate::world::revolution::RevolutionHistory>,
    revolutionary_guard: Option<crate::world::revolution::guard::GuardSave>,
    #[serde(skip)]
    rules_selection: RulesSelection,
    administration: Option<Administration>,
    trade_companies: crate::TradeCompanyState,
    #[serde(skip)]
    legacy_trade: bool,
    company_investments: Vec<crate::CompanyInvestment>,
    trading_policies: crate::TradingPolicySnapshot,
    trade_propagation: BTreeMap<String, crate::world::religion::TradePropagationState>,
    espionage: crate::espionage::EspionageSnapshot,
    defender_of_faith: crate::religion::resources::DefenderOfFaithState,

    traditions: Option<crate::tradition::SavedTraditions>,
    #[serde(skip)]
    legacy_hre_papacy: bool,
    #[serde(default)]
    celestial: Option<crate::CelestialState>,
    #[serde(default)]
    land_conditions: Option<crate::world::prosperity::LandConditions>,
    #[serde(default)]
    advisors: Option<AdvisorAccounts>,
    #[serde(default)]
    corruption: Option<SavedCorruption>,
    hre: Option<crate::HreState>,
    papacy: Option<crate::PapacyState>,
    monarch_rng: Option<augustus_engine::rng::RandomStream>,
    // The new cap depends on content and can only be applied at restore time.
    #[serde(skip)]
    legacy_morale: bool,
    // Historical triggers need the restored provinces and the loaded rules.
    #[serde(skip)]
    legacy_institutions: bool,
    #[serde(default)]
    script: crate::script::ScriptState,
    #[serde(default, skip_serializing_if = "crate::RebelState::is_empty")]
    rebels: crate::RebelState,
    #[serde(default, skip_serializing_if = "crate::MissionState::is_empty")]
    missions: crate::MissionState,
    #[serde(default, skip_serializing_if = "crate::ColonyState::is_empty")]
    colonies: crate::ColonyState,
    #[serde(skip)]
    legacy_ages: bool,
    ages: crate::AgeState,
    disasters: crate::DisasterState,
    #[serde(skip)]
    legacy_estates: bool,
    estates: crate::EstateState,
    enabled_religions: BTreeSet<String>,
    /// Old saves decode with an empty map and rebuild from their opening seed.
    #[serde(skip)]
    legacy_government: bool,
    /// Old saves decode with migrated empty rows and must be restored before encoding.
    #[serde(skip)]
    legacy_mechanics: bool,
    /// Old saves decode with canonical empty faith shells and must be restored before encoding.
    #[serde(skip)]
    legacy_faith: bool,
    /// Old saves decode with canonical empty policy shells and must be restored before encoding.
    #[serde(skip)]
    legacy_policies: bool,
    #[serde(skip)]
    legacy_parliament: bool,
    #[serde(skip)]
    legacy_celestial: bool,
    #[serde(skip)]
    legacy_land: bool,
    government_history: BTreeMap<String, GovernmentHistory>,

    #[serde(default, skip_serializing_if = "crate::InstitutionState::is_empty")]
    institutions: crate::InstitutionState,
    player_country: String,
    clock: SavedClock,
    countries: Vec<Country>,
    provinces: BTreeMap<u32, Province>,
    military: MilitaryState,
    #[serde(default)]
    naval: crate::naval::NavalState,
    #[serde(default)]
    wars: WarState,
    diplomacy: DiplomacyState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    diplomacy_rules: Option<crate::DiplomacyRules>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    exploration: BTreeMap<String, BTreeSet<u32>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SavedClock {
    opening_date: GameDate,
    date: GameDate,
    speed: u32,
    // 只保留未结算日已等过的现实时间；到期的日结须在当前会话提交。
    progress_nanos: u32,
}

pub struct RestoredGame {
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
    /// 旧档没有天朝账本。仅在恢复并重新保存之前提示一次初始化规则。
    pub fn needs_celestial_migration(&self) -> bool {
        self.legacy_celestial
    }

    pub fn needs_land_migration(&self) -> bool {
        self.legacy_land
    }

    pub fn capture(world: &World, simulation: &Simulation, player_country: &str) -> Self {
        let clock = simulation.clock();
        let (countries, provinces) = world.capture_entities();
        Self {
            court: world.capture_court(),
            church: world.capture_church_power_and_reformation(),
            legacy_court: false,
            rules_selection: world.rules_selection().clone(),
            administration: Some(world.capture_administration()),
            trade_companies: world.capture_trade_companies(),
            traditions: world.capture_traditions(),
            legacy_trade: false,
            company_investments: world.capture_company_investments(),
            trading_policies: world.capture_trading_policies(),
            trade_propagation: world.capture_trade_propagation(),
            identity: world.capture_identity(),
            lineage: world.capture_identity_lineage(),
            legacy_ideas: false,
            legacy_national_ideas: false,
            legacy_capacities: false,
            trade_centers: world.capture_trade_centers_and_ports(),
            rivalry: world.capture_rivalry(),
            great_powers: world.capture_great_powers(),
            revolution: Some(world.capture_revolution()),
            revolutionary_guard: Some(world.capture_guard()),
            espionage: world.capture_espionage(),
            defender_of_faith: world.capture_defender_of_faith(),

            legacy_hre_papacy: false,
            legacy_morale: false,
            legacy_institutions: false,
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
            script: world.script_state().clone(),
            rebels: (*world.rebels).clone(),
            missions: world.missions.clone(),
            colonies: world.colonies.clone(),
            legacy_ages: false,
            legacy_estates: false,
            ages: world.ages().clone(),
            disasters: world.disasters.clone(),
            estates: world.estates().clone(),
            legacy_government: false,
            legacy_mechanics: false,
            legacy_faith: false,
            legacy_policies: false,
            legacy_parliament: false,
            legacy_celestial: false,
            legacy_land: false,
            government_history: world.government_histories().clone(),
            celestial: Some(world.celestial.clone()),
            land_conditions: Some((*world.land_conditions).clone()),
            advisors: world.capture_advisors(),
            corruption: world.capture_corruption(),
            hre: Some(world.hre.clone()),
            papacy: Some((*world.papacy).clone()),
            monarch_rng: Some(world.monarch_rng.clone()),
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
            wars: world.clone_wars(),
            diplomacy: world.diplomacy().clone(),
            diplomacy_rules: Some(world.diplomacy_rules().clone()),
            exploration: world.exploration_memory().clone(),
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

    fn restore_with_mode(
        self,
        content: &World,
        allow_observer: bool,
    ) -> Result<RestoredGame, SaveError> {
        if self.administration.is_some() && &self.rules_selection != content.rules_selection() {
            return Err(SaveError::IncompatibleContent);
        }
        let progress = Duration::from_nanos(u64::from(self.clock.progress_nanos));
        let speed = GameSpeed::from_level(self.clock.speed)
            .filter(|speed| {
                (progress.is_zero() || progress < speed.day_interval())
                    && self.clock.opening_date <= self.clock.date
            })
            .ok_or(SaveError::InvalidClock)?;
        if !self.legacy_hre_papacy
            && (self.hre.is_none() || self.papacy.is_none() || self.monarch_rng.is_none())
        {
            return Err(SaveError::InvalidScript);
        }
        if self.legacy_celestial != self.celestial.is_none()
            || self.legacy_land != self.land_conditions.is_none()
            || self.legacy_land != self.corruption.is_none()
            || self.legacy_land != self.advisors.is_none()
        {
            return Err(SaveError::InvalidScript);
        }
        let tracked = self.exploration.contains_key(&self.player_country);
        let mut lineage = self.lineage;
        if self.legacy_national_ideas {
            content.restore_implicit_ideas(&mut lineage);
        }
        let mut world = content.restore_state(
            self.countries,
            self.provinces,
            self.clock.date,
            WorldRestore {
                court: self.court,
                church: self.church,
                legacy_court: self.legacy_court,
                administration: self.administration,
                companies: self.trade_companies,
                company_investments: self.company_investments,
                trading_policies: self.trading_policies,
                trade_propagation: self.trade_propagation,
                identity: self.identity,
                lineage,
                legacy_capacities: self.legacy_capacities,
                legacy_ideas: self.legacy_ideas,
                trade_centers: self.trade_centers,
                rivalry: self.rivalry,
                great_powers: self.great_powers,
                revolution: self.revolution,
                espionage: self.espionage,
                defender_of_faith: self.defender_of_faith,
                wars: self.wars,
                rebels: self.rebels,
                exploration: self.exploration,
                legacy_trade: self.legacy_trade,

                traditions: self.traditions,
                government: GovernmentRestore {
                    history: self.government_history,
                    legacy: self.legacy_government,
                },
                mechanics: MechanicsRestore {
                    legacy: self.legacy_mechanics,
                },
                faith: FaithRestore {
                    legacy: self.legacy_faith,
                },
                parliament: ParliamentRestore {
                    legacy: self.legacy_parliament,
                },
                policies: PoliciesRestore {
                    legacy: self.legacy_policies,
                },
                script: ScriptRestore {
                    opening_date: self.clock.opening_date,
                    state: self.script,
                    celestial: self.celestial,
                    land_conditions: self.land_conditions,
                    advisors: self.advisors,
                    corruption: self.corruption,
                    hre: self.hre,
                    papacy: self.papacy,
                    missions: self.missions,
                    legacy_ages: self.legacy_ages,
                    legacy_estates: self.legacy_estates,
                    ages: self.ages,
                    disasters: self.disasters,
                    estates: self.estates,
                    enabled_religions: self.enabled_religions,
                },
                diplomacy: DiplomacyRestore {
                    state: self.diplomacy,
                    rules: self.diplomacy_rules,
                },
                institutions: InstitutionRestore {
                    state: self.institutions,
                    replay_history: self.legacy_institutions,
                },
            },
        )?;
        if let Some(rng) = self.monarch_rng {
            world.monarch_rng = rng;
        }
        world.restore_colonies(self.colonies, self.clock.date)?;
        // 军队路线校验依赖已恢复的战争关系和通行权。
        world.restore_navy(self.naval, self.clock.date)?;
        let mut military = self.military;
        if self.legacy_morale {
            for army in military.armies.values_mut() {
                let max = world.country_morale_milli(&army.country);
                for regiment in &mut army.regiments {
                    regiment.morale = regiment.morale.min(max);
                }
            }
        }
        world.restore_military(military, self.clock.date)?;
        world.restore_force_bindings()?;
        if let Some(guard) = self.revolutionary_guard {
            world.restore_guard(guard, self.clock.date)?;
        }
        if !(allow_observer && self.player_country.is_empty())
            && world.country(&self.player_country).is_none()
        {
            return Err(SaveError::UnknownPlayer);
        }

        if tracked {
            world.track_player_visibility(Some(&self.player_country));
        }
        Ok(RestoredGame {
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
        if envelope.game.legacy_capacities
            || envelope.game.legacy_national_ideas
            || envelope.game.legacy_court
            || envelope.game.legacy_trade
            || envelope.game.administration.is_none()
            || envelope.game.traditions.is_none()
            || envelope.game.rules_selection != envelope.rules_selection
            || envelope.game.legacy_government
            || envelope.game.legacy_mechanics
            || envelope.game.legacy_faith
            || envelope.game.legacy_policies
            || envelope.game.legacy_parliament
            || envelope.game.advisors.is_none()
            || envelope.game.corruption.is_none()
            || envelope.game.celestial.is_none()
            || envelope.game.land_conditions.is_none()
        {
            return Err(SaveCodecError::Encode(
                <serde_json::Error as serde::ser::Error>::custom(
                    "decoded legacy saves must be restored and captured before encoding",
                ),
            ));
        }
        encode_json_pretty(envelope)
    }

    pub fn decode_current_json(bytes: &[u8]) -> Result<SaveEnvelope, SaveCodecError> {
        #[derive(Deserialize)]
        struct Header {
            schema_version: u32,
        }
        let header: Header = serde_json::from_slice(bytes).map_err(SaveCodecError::Decode)?;
        ensure_schema_version(header.schema_version)?;
        Self::decode_json(bytes)
    }

    pub fn decode_json(bytes: &[u8]) -> Result<SaveEnvelope, SaveCodecError> {
        #[derive(Deserialize)]
        struct Header {
            schema_version: u32,
        }
        let header: Header = serde_json::from_slice(bytes).map_err(SaveCodecError::Decode)?;
        if (MIN_SUPPORTED_SAVE_SCHEMA_VERSION..=SAVE_SCHEMA_VERSION)
            .contains(&header.schema_version)
        {
            release::validate(bytes, header.schema_version)?;
        }
        if (MIN_SUPPORTED_SAVE_SCHEMA_VERSION..SAVE_SCHEMA_VERSION).contains(&header.schema_version)
        {
            let value: Value = serde_json::from_slice(bytes).map_err(SaveCodecError::Decode)?;
            if header.schema_version < 24
                && value["game"]["countries"].as_array().is_some_and(|rows| {
                    rows.iter()
                        .any(|c| c["faith_resources"]["balance"]["kind"] == "church_power")
                })
            {
                return Err(SaveCodecError::Decode(serde::de::Error::custom(
                    "legacy church power balance",
                )));
            }
            if header.schema_version < LAND_CONDITIONS_SCHEMA_VERSION
                && (value["game"].get("land_conditions").is_some()
                    || value["game"].get("corruption").is_some()
                    || value["game"].get("advisors").is_some()
                    || [
                        "tributary_offers",
                        "last_tributary_offer",
                        "tributary_trust",
                    ]
                    .iter()
                    .any(|key| value["game"]["diplomacy"].get(*key).is_some())
                    || value["game"]["countries"].as_array().is_some_and(|rows| {
                        rows.iter().any(|row| {
                            row["finances"]["last_settlement"]
                                .get("advisor_salaries")
                                .is_some()
                        })
                    })
                    || value["game"]["celestial"].get("reign").is_some()
                    || value["game"]["celestial"].get("passed_reforms").is_some())
            {
                return Err(SaveCodecError::Decode(serde::de::Error::custom(
                    "legacy save contains conflicting land, court or tributary state",
                )));
            }
            if header.schema_version < GOVERNMENT_SCHEMA_VERSION {
                validate_legacy_government_fields(&value)?;
            }
            if header.schema_version < MECHANICS_SCHEMA_VERSION {
                validate_legacy_mechanics_fields(&value)?;
            }
            if header.schema_version < FAITH_SCHEMA_VERSION {
                validate_legacy_faith_fields(&value)?;
            }
            if header.schema_version < POLICY_SCHEMA_VERSION {
                validate_legacy_policies_fields(&value)?;
            } else {
                // Value loses duplicate keys. Validate existing keyed rows on the original stream.
                validate_saved_rows(bytes)?;
            }
            if header.schema_version < CELESTIAL_SCHEMA_VERSION
                && (value["game"].get("celestial").is_some()
                    || value["game"]["diplomacy"]
                        .get("tributary_overlords")
                        .is_some())
            {
                return Err(SaveCodecError::Decode(serde::de::Error::custom(
                    "legacy save contains conflicting celestial or tributary state",
                )));
            }
            if header.schema_version < PARLIAMENT_SCHEMA_VERSION
                && value["game"]["countries"]
                    .as_array()
                    .is_some_and(|countries| {
                        countries
                            .iter()
                            .any(|country| country.get("parliament").is_some())
                    })
            {
                return Err(SaveCodecError::Decode(serde::de::Error::custom(
                    "legacy save contains conflicting parliament state",
                )));
            }
        }
        let mut source_version = SAVE_SCHEMA_VERSION;
        let mut envelope: SaveEnvelope = decode_with_migration(
            bytes,
            SAVE_SCHEMA_VERSION,
            MIN_SUPPORTED_SAVE_SCHEMA_VERSION,
            |version, mut value| {
                source_version = version;
                for from in version..SAVE_SCHEMA_VERSION {
                    value = match from {
                        1 => migrate_v1_to_v2(value),
                        2 => migrate_v2_to_v3(value),
                        3 => migrate_v3_to_v4(value),
                        4 => migrate_v4_to_v5(value),
                        5 => migrate_v5_to_v6(value),
                        6 => migrate_v6_to_v7(value),
                        7 => migrate_v7_to_v8(value),
                        8 => migrate_v8_to_v9(value),
                        9 => migrate_v9_to_v10(value),
                        10 => migrate_v10_to_v11(value),
                        11 => migrate_v11_to_v12(value),
                        12 => migrate_v12_to_v13(value),
                        13 => migrate_v13_to_v14(value),
                        14 => migrate_v14_to_v15(value),
                        15 => migrate_v15_to_v16(value),
                        16 => {
                            // 保留缺字段语义，等世界恢复领土、政府和旗标后再决定帝位。
                            value["schema_version"] = json!(CELESTIAL_SCHEMA_VERSION);
                            value
                        }
                        17 => migrate_v17_to_v18(value),
                        18 => release::migrate(value),
                        19 => release::migrate_trade(value),
                        20 => {
                            value["schema_version"] = json!(REVOLUTION_SCHEMA_VERSION);
                            value["game"]["great_powers"] =
                                json!(crate::world::great_powers::GreatPowerHistory::default());
                            value
                        }
                        21 => {
                            value["schema_version"] = json!(22);
                            value["game"]["identity"] =
                                value["game"]["great_powers"]["generations"].clone();
                            value["game"]["rivalry"] = json!([]);
                            value["game"]["trade_centers"] =
                                json!(crate::TradeCentersAndPorts::default());
                            value
                        }
                        22 => {
                            // v22 的部队、领袖与船只沿用原 ID。合同、舰损和贡献均为空。
                            value["schema_version"] = json!(23);
                            value["game"]["military"]["mercenaries"] =
                                json!(crate::mercenaries::MercenarySyncSnapshot::default());
                            if value["game"].get("naval").is_none() {
                                value["game"]["naval"] = json!(crate::naval::NavalState::default());
                            }
                            value["game"]["naval"]["blockade_participation"] = json!({});
                            value["game"]["naval"]["pending_ship_losses"] = json!({});
                            value
                        }
                        23 => {
                            value["schema_version"] = json!(24);
                            value["game"]["court"] = json!(crate::CourtSyncSnapshot::default());
                            value["game"]["church"] = json!(crate::ChurchState::default());
                            value
                        }
                        24 => {
                            value["schema_version"] = json!(25);
                            value["game"]["lineage"] =
                                json!(crate::identity::IdentitySyncSnapshot::default());
                            value
                        }
                        25 => {
                            value["schema_version"] = json!(26);
                            value
                        }
                        26 => {
                            value["schema_version"] = json!(CAPACITY_SCHEMA_VERSION);
                            value
                        }
                        _ => unreachable!(),
                    };
                }
                value
            },
        )?;
        if !envelope.rules_selection.valid() {
            return Err(SaveCodecError::Decode(serde::de::Error::custom(
                "invalid rules_selection",
            )));
        }
        envelope.game.rules_selection = envelope.rules_selection.clone();
        envelope.game.legacy_capacities = source_version < CAPACITY_SCHEMA_VERSION;
        envelope.game.legacy_ideas = source_version < 25;
        envelope.game.legacy_national_ideas = source_version < 26;
        envelope.game.legacy_court = source_version < 24;
        envelope.game.legacy_trade = source_version < TRADING_POLICIES_SCHEMA_VERSION;
        envelope.game.legacy_land = source_version < LAND_CONDITIONS_SCHEMA_VERSION;
        if envelope.game.legacy_land
            && envelope
                .game
                .wars
                .active
                .values()
                .any(|war| matches!(war.casus_belli(), crate::CasusBelli::TakeMandate { .. }))
        {
            return Err(SaveCodecError::Decode(serde::de::Error::custom(
                "legacy save contains a mandate war",
            )));
        }
        if envelope.game.legacy_land
            && envelope
                .game
                .diplomacy
                .opinions
                .values()
                .flatten()
                .any(|m| {
                    matches!(
                        m.kind,
                        crate::OpinionModifierKind::TributaryBrokeFree
                            | crate::OpinionModifierKind::TributaryAbandoned
                    )
                })
        {
            return Err(SaveCodecError::Decode(serde::de::Error::custom(
                "legacy save contains conflicting tributary opinion",
            )));
        }
        if !envelope.game.legacy_land && envelope.game.land_conditions.is_none() {
            return Err(SaveCodecError::Decode(serde::de::Error::custom(
                "missing land conditions",
            )));
        }
        if !envelope.game.legacy_land && envelope.game.advisors.is_none() {
            return Err(SaveCodecError::Decode(serde::de::Error::custom(
                "missing advisor state",
            )));
        }
        if !envelope.game.legacy_land && envelope.game.corruption.is_none() {
            return Err(SaveCodecError::Decode(serde::de::Error::custom(
                "missing corruption state",
            )));
        }
        envelope.game.legacy_celestial = source_version < CELESTIAL_SCHEMA_VERSION;
        if !envelope.game.legacy_celestial && envelope.game.celestial.is_none() {
            return Err(SaveCodecError::Decode(serde::de::Error::custom(
                "missing celestial state",
            )));
        }
        envelope.game.legacy_hre_papacy = source_version < 10;
        envelope.game.legacy_estates = source_version < 9;
        envelope.game.legacy_ages = source_version < 8;
        envelope.game.legacy_morale = source_version < 6;
        envelope.game.legacy_institutions =
            source_version < 7 && envelope.game.institutions.origins.is_empty();
        envelope.game.legacy_government = source_version < GOVERNMENT_SCHEMA_VERSION;
        envelope.game.legacy_mechanics = source_version < MECHANICS_SCHEMA_VERSION;
        envelope.game.legacy_faith = source_version < FAITH_SCHEMA_VERSION;
        envelope.game.legacy_parliament = source_version < PARLIAMENT_SCHEMA_VERSION;
        envelope.game.legacy_policies = source_version < POLICY_SCHEMA_VERSION;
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

fn validate_legacy_government_fields(value: &Value) -> Result<(), SaveCodecError> {
    let conflict = |detail: &'static str| {
        SaveCodecError::Decode(<serde_json::Error as serde::de::Error>::custom(format!(
            "legacy save contains conflicting government state: {detail}"
        )))
    };
    let Some(game) = value.get("game").and_then(Value::as_object) else {
        return Ok(());
    };
    if let Some(history) = game.get("government_history")
        && !history.is_null()
        && !history.as_object().is_some_and(serde_json::Map::is_empty)
    {
        return Err(conflict("government_history"));
    }
    if let Some(countries) = game.get("countries").and_then(Value::as_array) {
        for country in countries.iter().filter_map(Value::as_object) {
            if country
                .get("government")
                .is_some_and(|value| !value.is_null())
            {
                return Err(conflict("country.government"));
            }
            if let Some(progress) = country.get("reform_progress_milli")
                && progress.as_i64() != Some(0)
            {
                return Err(conflict("country.reform_progress_milli"));
            }
        }
    }
    Ok(())
}

fn validate_legacy_mechanics_fields(value: &Value) -> Result<(), SaveCodecError> {
    let conflict = |detail: &'static str| {
        SaveCodecError::Decode(<serde_json::Error as serde::de::Error>::custom(format!(
            "legacy save contains conflicting government mechanics state: {detail}"
        )))
    };
    let Some(game) = value.get("game").and_then(Value::as_object) else {
        return Ok(());
    };
    if let Some(countries) = game.get("countries").and_then(Value::as_array) {
        for country in countries.iter().filter_map(Value::as_object) {
            if country.contains_key("government_mechanics") {
                return Err(conflict("country.government_mechanics"));
            }
        }
    }
    Ok(())
}

fn validate_legacy_faith_fields(value: &Value) -> Result<(), SaveCodecError> {
    let conflict = |detail: &'static str| {
        SaveCodecError::Decode(<serde_json::Error as serde::de::Error>::custom(format!(
            "legacy save contains conflicting faith resource state: {detail}"
        )))
    };
    let Some(game) = value.get("game").and_then(Value::as_object) else {
        return Ok(());
    };
    if let Some(countries) = game.get("countries").and_then(Value::as_array) {
        for country in countries.iter().filter_map(Value::as_object) {
            if country.contains_key("faith_resources") {
                return Err(conflict("country.faith_resources"));
            }
        }
    }
    Ok(())
}

fn validate_saved_rows(bytes: &[u8]) -> Result<(), SaveCodecError> {
    #[derive(Deserialize)]
    struct Envelope {
        #[serde(rename = "game")]
        _game: Game,
    }
    #[derive(Deserialize)]
    struct Game {
        #[serde(rename = "countries")]
        _countries: Vec<Row>,
        #[serde(rename = "celestial")]
        _celestial: Option<Empire>,
        #[serde(rename = "diplomacy")]
        _diplomacy: Option<Ties>,
    }
    #[derive(Deserialize)]
    struct Empire {
        #[serde(
            rename = "meritocracy",
            deserialize_with = "crate::unique_map::deserialize"
        )]
        _accounts: BTreeMap<String, crate::CelestialAccount>,
    }
    #[derive(Deserialize)]
    struct Ties {
        #[serde(
            default,
            rename = "tributary_overlords",
            deserialize_with = "crate::unique_map::deserialize"
        )]
        _overlords: BTreeMap<String, String>,
    }
    #[derive(Deserialize)]
    struct Row {
        #[serde(rename = "policies")]
        _policies: crate::PolicyState,
    }
    serde_json::from_slice::<Envelope>(bytes)
        .map(drop)
        .map_err(SaveCodecError::Decode)
}

fn validate_legacy_policies_fields(value: &Value) -> Result<(), SaveCodecError> {
    let conflict = |detail: &'static str| {
        SaveCodecError::Decode(<serde_json::Error as serde::de::Error>::custom(format!(
            "legacy save contains conflicting policy state: {detail}"
        )))
    };
    let Some(game) = value.get("game").and_then(Value::as_object) else {
        return Ok(());
    };
    if let Some(countries) = game.get("countries").and_then(Value::as_array) {
        for country in countries.iter().filter_map(Value::as_object) {
            if country.contains_key("policies") {
                return Err(conflict("country.policies"));
            }
        }
    }
    Ok(())
}

// Preserve state written by later v1 builds while filling fields absent in older saves.
fn migrate_v1_to_v2(mut envelope: Value) -> Value {
    let opening_date = envelope["opening_date"].clone();
    envelope["schema_version"] = json!(2);
    let Some(game) = envelope.get_mut("game").and_then(Value::as_object_mut) else {
        return envelope;
    };
    if let Some(clock) = game.get_mut("clock").and_then(Value::as_object_mut) {
        clock.insert("opening_date".into(), opening_date);
    }
    if let Some(countries) = game.get_mut("countries").and_then(Value::as_array_mut) {
        for country in countries.iter_mut().filter_map(Value::as_object_mut) {
            country.entry("stability").or_insert(json!(0));
            country
                .entry("monarch_power")
                .or_insert_with(|| json!(MonarchPowerPool::default()));
            if let Some(finances) = country.get_mut("finances").and_then(Value::as_object_mut) {
                for (key, value) in [
                    ("army_maintenance_permille", json!(1000)),
                    ("loans", json!([])),
                    ("next_loan_id", json!(1)),
                    ("bankrupt_until", Value::Null),
                    ("production_remainder", json!("0")),
                    ("fort_remainder", json!("0")),
                    ("interest_remainder", json!("0")),
                ] {
                    finances.entry(key).or_insert(value);
                }
                if let Some(settlement) = finances
                    .get_mut("last_settlement")
                    .and_then(Value::as_object_mut)
                {
                    for field in ["production", "fort_maintenance", "loan_interest"] {
                        settlement.entry(field).or_insert(json!("0"));
                    }
                }
            }
        }
    }
    if let Some(provinces) = game.get_mut("provinces").and_then(Value::as_object_mut) {
        for province in provinces.values_mut().filter_map(Value::as_object_mut) {
            let owner = province.get("owner").and_then(Value::as_str);
            let cores = json!(owner.into_iter().collect::<Vec<_>>());
            for (key, value) in [
                ("cores", cores),
                ("coring", Value::Null),
                ("local_autonomy_milli", json!(0)),
                ("autonomy_changed_until", Value::Null),
                ("autonomy_action", Value::Null),
                ("fort_mothballed", json!(false)),
            ] {
                province.entry(key).or_insert(value);
            }
        }
    }
    envelope
}

fn migrate_v2_to_v3(mut envelope: Value) -> Value {
    envelope["schema_version"] = json!(3);
    let Some(game) = envelope.get_mut("game").and_then(Value::as_object_mut) else {
        return envelope;
    };
    game.entry("diplomacy").or_insert_with(|| json!({}));
    let Some(wars) = game.get_mut("wars").and_then(Value::as_object_mut) else {
        game.insert("wars".into(), json!({}));
        return envelope;
    };
    let Some(active) = wars.get_mut("active").and_then(Value::as_object_mut) else {
        return envelope;
    };
    for war in active.values_mut().filter_map(Value::as_object_mut) {
        let has_new_sides = war
            .get("attackers")
            .and_then(Value::as_object)
            .is_some_and(|side| !side.is_empty())
            || war
                .get("defenders")
                .and_then(Value::as_object)
                .is_some_and(|side| !side.is_empty());
        if has_new_sides {
            continue;
        }
        let started_on = war.get("started_on").cloned().unwrap_or(Value::Null);
        let attacker = war
            .get("attacker")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let defender = war
            .get("defender")
            .and_then(Value::as_str)
            .map(str::to_owned);
        if let (Some(attacker), Some(defender)) = (attacker, defender) {
            let participant = |tag: String| {
                (
                    tag,
                    json!({
                        "role": "leader",
                        "joined_on": started_on,
                        "overlord": null,
                    }),
                )
            };
            war.insert(
                "attackers".into(),
                Value::Object([participant(attacker)].into_iter().collect()),
            );
            war.insert(
                "defenders".into(),
                Value::Object([participant(defender)].into_iter().collect()),
            );
        }
        war.entry("attackers").or_insert_with(|| json!({}));
        war.entry("defenders").or_insert_with(|| json!({}));
        war.entry("casus_belli").or_insert_with(|| json!("no_cb"));
        war.entry("coalition_defense")
            .or_insert_with(|| json!(false));
        war.entry("battles").or_insert_with(|| json!([]));
    }
    envelope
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

fn migrate_v11_to_v12(mut envelope: Value) -> Value {
    envelope["schema_version"] = json!(12);
    if let Some(game) = envelope.get_mut("game").and_then(Value::as_object_mut) {
        if game.get("government_history").is_none_or(Value::is_null) {
            game.insert("government_history".into(), json!({}));
        }
        if let Some(countries) = game.get_mut("countries").and_then(Value::as_array_mut) {
            for country in countries.iter_mut().filter_map(Value::as_object_mut) {
                country.entry("government").or_insert(Value::Null);
                country.entry("reform_progress_milli").or_insert(json!(0));
            }
        }
    }
    envelope
}

fn migrate_v12_to_v13(mut envelope: Value) -> Value {
    envelope["schema_version"] = json!(13);
    if let Some(game) = envelope.get_mut("game").and_then(Value::as_object_mut)
        && let Some(countries) = game.get_mut("countries").and_then(Value::as_array_mut)
    {
        for country in countries.iter_mut().filter_map(Value::as_object_mut) {
            country.entry("government_mechanics").or_insert_with(|| {
                json!({
                    "powers": {},
                    "cooldowns": {},
                    "interaction_serial": 0
                })
            });
        }
    }
    envelope
}

fn migrate_v13_to_v14(mut envelope: Value) -> Value {
    envelope["schema_version"] = json!(14);
    if let Some(game) = envelope.get_mut("game").and_then(Value::as_object_mut)
        && let Some(countries) = game.get_mut("countries").and_then(Value::as_array_mut)
    {
        for country in countries.iter_mut().filter_map(Value::as_object_mut) {
            country.entry("faith_resources").or_insert_with(|| {
                json!({
                    "revision": 0,
                    "balance": null,
                    "active_foci": []
                })
            });
        }
    }
    envelope
}

fn migrate_v14_to_v15(mut envelope: Value) -> Value {
    envelope["schema_version"] = json!(15);
    if let Some(game) = envelope.get_mut("game").and_then(Value::as_object_mut)
        && let Some(countries) = game.get_mut("countries").and_then(Value::as_array_mut)
    {
        for country in countries.iter_mut().filter_map(Value::as_object_mut) {
            country.entry("policies").or_insert_with(|| {
                json!({
                    "revision": 0,
                    "active": {}
                })
            });
        }
    }
    envelope
}

fn migrate_v17_to_v18(mut envelope: Value) -> Value {
    envelope["schema_version"] = json!(LAND_CONDITIONS_SCHEMA_VERSION);
    if let Some(game) = envelope.get_mut("game").and_then(Value::as_object_mut) {
        if let Some(state) = game.get_mut("celestial").and_then(Value::as_object_mut) {
            state.insert("passed_reforms".into(), json!([]));
            state.insert("reign".into(), json!(0));
        }
        // 早期战争未记录理由。现档缺失时不能把夺位战悄悄改为无理由战争。
        if let Some(active) = game
            .get_mut("wars")
            .and_then(|wars| wars.get_mut("active"))
            .and_then(Value::as_object_mut)
        {
            for war in active.values_mut().filter_map(Value::as_object_mut) {
                war.entry("casus_belli")
                    .or_insert_with(|| json!(crate::CasusBelli::NoCb));
            }
        }
        if let Some(diplomacy) = game
            .entry("diplomacy")
            .or_insert_with(|| json!({}))
            .as_object_mut()
        {
            diplomacy.insert("last_tributary_offer".into(), json!(0));
        }
        // 已结清的月份没有顾问支出，不按读档日的人员或费率重算。
        if let Some(countries) = game.get_mut("countries").and_then(Value::as_array_mut) {
            for country in countries {
                if let Some(bill) = country
                    .get_mut("finances")
                    .and_then(|f| f.get_mut("last_settlement"))
                    .and_then(Value::as_object_mut)
                {
                    bill.insert("advisor_salaries".into(), json!(0));
                }
            }
        }
    }
    envelope
}

fn migrate_v15_to_v16(mut envelope: Value) -> Value {
    envelope["schema_version"] = json!(PARLIAMENT_SCHEMA_VERSION);
    if let Some(countries) = envelope["game"]["countries"].as_array_mut() {
        for country in countries.iter_mut().filter_map(Value::as_object_mut) {
            country.insert(
                "parliament".into(),
                json!(crate::ParliamentState::default()),
            );
        }
    }
    envelope
}

fn migrate_v10_to_v11(mut envelope: Value) -> Value {
    // Serde defaults fill missing colony and annexation fields without overwriting saved state.
    envelope["schema_version"] = json!(11);
    envelope
}

fn migrate_v9_to_v10(mut envelope: Value) -> Value {
    // Missing and explicit null both decode as None. Only restore has the opening
    // history and saved holdings needed to fill these fields without losing state.
    envelope["schema_version"] = json!(10);
    envelope
}

fn migrate_v8_to_v9(mut envelope: Value) -> Value {
    if let Some(game) = envelope["game"].as_object_mut()
        && game.get("estates").is_none_or(Value::is_null)
    {
        game.insert("estates".into(), json!(crate::EstateState::default()));
    }
    envelope["schema_version"] = json!(9);
    envelope
}

fn migrate_v7_to_v8(mut envelope: Value) -> Value {
    if let Some(game) = envelope["game"].as_object_mut() {
        // Transitional saves may encode absent state as null. Resolve dated defaults
        // only after the rules and saved holdings are available.
        if game.get("disasters").is_none_or(Value::is_null) {
            game.insert("disasters".into(), json!(crate::DisasterState::default()));
        }
        if game.get("ages").is_none_or(Value::is_null) {
            game.insert("ages".into(), json!(crate::AgeState::default()));
        }
        if game.get("enabled_religions").is_none_or(Value::is_null) {
            game.insert("enabled_religions".into(), json!([]));
        }
        // Country already defaults missing absolutism to zero.
    }
    envelope["schema_version"] = json!(8);
    envelope
}

fn migrate_v6_to_v7(mut envelope: Value) -> Value {
    // Transitional v6 saves can already contain any of the four states.
    // Let serde default only missing states, including an empty history stub.
    envelope["schema_version"] = json!(7);
    if let Some(game) = envelope["game"].as_object_mut()
        && let Some(state) = game.get("institutions")
        && (state == &json!({}) || state == &json!({"origins": {}}))
    {
        game.remove("institutions");
    }
    envelope
}

fn migrate_v5_to_v6(mut envelope: Value) -> Value {
    envelope["schema_version"] = json!(6);
    if let Some(countries) = envelope["game"]["countries"].as_array_mut() {
        for country in countries.iter_mut().filter_map(Value::as_object_mut) {
            let old = country
                .remove("prestige")
                .and_then(|n| n.as_i64())
                .unwrap_or_default();
            country.insert("prestige_milli".into(), json!(old.clamp(-100, 100) * 1000));
            country.insert("legitimacy_milli".into(), json!(100_000));
        }
    }
    // Script variable maps default to empty when absent.
    envelope
}
fn migrate_v4_to_v5(mut envelope: Value) -> Value {
    envelope["schema_version"] = json!(5);
    if let Some(game) = envelope.get_mut("game").and_then(Value::as_object_mut) {
        game.entry("script")
            .or_insert_with(|| json!(crate::script::ScriptState::default()));
    }
    envelope
}
fn migrate_v3_to_v4(mut envelope: Value) -> Value {
    envelope["schema_version"] = json!(4);
    if let Some(clock) = envelope
        .get_mut("game")
        .and_then(|game| game.get_mut("clock"))
        .and_then(Value::as_object_mut)
    {
        let level = match clock.get("speed").and_then(Value::as_u64) {
            Some(1) => GameSpeed::Two,
            Some(2) => GameSpeed::Three,
            Some(4) => GameSpeed::Four,
            Some(8) => GameSpeed::Five,
            _ => {
                clock.insert("speed".into(), json!(0));
                return envelope;
            }
        };
        clock.insert("speed".into(), json!(level.level()));
        if let Some(progress) = clock.get("progress_nanos").and_then(Value::as_u64) {
            // V3 用十亿纳秒表示一整天；按对应新档恢复日内比例。
            let elapsed = if progress < 1_000_000_000 {
                (u128::from(progress) * level.day_interval().as_nanos() / 1_000_000_000) as u32
            } else {
                u32::MAX
            };
            clock.insert("progress_nanos".into(), json!(elapsed));
        }
    }
    envelope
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
