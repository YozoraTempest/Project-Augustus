// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::politics::{CoreGrade, CoreTransition};
use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RulesSelection {
    pub dlcs: Vec<String>,
    pub mods: Vec<String>,
    pub scripts: bool,
}

impl RulesSelection {
    pub fn valid(&self) -> bool {
        (self.scripts || self.dlcs.is_empty())
            && [&self.dlcs, &self.mods].iter().all(|ids| {
                let mut seen = BTreeSet::new();
                ids.iter().all(|id| {
                    !id.contains([':', '\\'])
                        && !id.chars().any(char::is_control)
                        && !id.split('/').any(|part| matches!(part, "" | "." | ".."))
                        && seen.insert(id)
                })
            })
    }
}

impl Default for RulesSelection {
    fn default() -> Self {
        Self {
            dlcs: vec![],
            mods: vec![],
            scripts: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Administration {
    pub grades: BTreeMap<u32, BTreeMap<String, CoreGrade>>,
    pub projects: BTreeMap<u32, CoreTransition>,
    pub revisions: BTreeMap<u32, u64>,
    pub expansions: BTreeMap<String, u32>,
}

impl World {
    pub fn rules_selection(&self) -> &RulesSelection {
        &self.rules_selection
    }
    pub fn set_rules_selection(&mut self, selection: RulesSelection) {
        self.rules_selection = selection;
    }
    pub(crate) fn capture_administration(&self) -> Administration {
        let mut saved = Administration {
            grades: BTreeMap::new(),
            projects: BTreeMap::new(),
            revisions: BTreeMap::new(),
            expansions: self.capture_administration_expansions(),
        };
        for (&id, p) in self.province_entries() {
            if !p.cores.is_empty() {
                saved.grades.insert(
                    id,
                    p.cores
                        .iter()
                        .map(|tag| {
                            (
                                tag.clone(),
                                p.core_grade(tag).unwrap_or(CoreGrade::LegacyUnclassified),
                            )
                        })
                        .collect(),
                );
            }
            if let Some(t) = p.coring.as_ref().and_then(|c| c.transition) {
                saved.projects.insert(id, t);
            }
            if p.administration_revision != 0 {
                saved.revisions.insert(id, p.administration_revision);
            }
        }
        saved
    }
}

pub(super) fn migrate(mut v: Value) -> Value {
    v["schema_version"] = json!(ADMINISTRATION_SCHEMA_VERSION);
    v["rules_selection"] = json!(RulesSelection::default());
    v["game"]["trade_companies"] = json!(crate::TradeCompanyState::default());
    v
}

pub(super) fn migrate_trade(mut v: Value) -> Value {
    v["schema_version"] = json!(TRADING_POLICIES_SCHEMA_VERSION);
    v["game"]["company_investments"] = json!([]);
    v["game"]["trading_policies"] = json!({});
    v["game"]["trade_propagation"] = json!({});
    v["game"]["espionage"] = json!(crate::espionage::EspionageSnapshot::default());
    v["game"]["defender_of_faith"] = json!({"terms":[]});
    v
}

// Walk the original stream before serde defaults or a migration can erase a
// duplicate or an explicit null. Map keys (tags, areas, script IDs) are data.
#[derive(Clone, Copy)]
struct Check<'a> {
    version: u32,
    path: &'a str,
}
impl<'de> DeserializeSeed<'de> for Check<'_> {
    type Value = ();
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        d.deserialize_any(self)
    }
}
impl<'de> Visitor<'de> for Check<'_> {
    type Value = ();
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("save data")
    }
    fn visit_bool<E>(self, _: bool) -> Result<(), E> {
        Ok(())
    }
    fn visit_i64<E>(self, _: i64) -> Result<(), E> {
        Ok(())
    }
    fn visit_u64<E>(self, _: u64) -> Result<(), E> {
        Ok(())
    }
    fn visit_f64<E>(self, _: f64) -> Result<(), E> {
        Ok(())
    }
    fn visit_str<E>(self, _: &str) -> Result<(), E> {
        Ok(())
    }
    fn visit_unit<E: de::Error>(self) -> Result<(), E> {
        if matches!(
            self.path,
            "game.administration"
                | "game.traditions"
                | "game.revolution"
                | "game.revolutionary_guard"
        ) {
            return Err(E::custom(format!("null {}", self.path)));
        }
        Ok(())
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        while seq.next_element_seed(self)?.is_some() {}
        Ok(())
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        let mut keys = BTreeSet::new();
        let parent = self.path;
        let current = self.version >= ADMINISTRATION_SCHEMA_VERSION;
        while let Some(key) = map.next_key::<String>()? {
            let field = key.as_str();
            if !keys.insert(key.clone()) {
                return Err(de::Error::custom(format!("duplicate {parent}.{field}")));
            }
            let path = match parent {
                "" => key.clone(),
                "game.provinces" | "game.land_conditions.states" => "province".to_owned(),
                "game.diplomacy.diplomats" => "diplomat".to_owned(),
                "data" => "data".to_owned(),
                _ => format!("{parent}.{key}"),
            };
            if self.version < 26
                && parent.starts_with("game.lineage.countries.")
                && field == "no_national_ideas"
            {
                return Err(de::Error::custom("unexpected legacy idea selection"));
            }
            if self.version < 25
                && ((parent == "game"
                    && matches!(
                        field,
                        "lineage"
                            | "identity_lineage"
                            | "province_names"
                            | "is_former_colonial_nation"
                    ))
                    || (parent.starts_with("game.countries")
                        && matches!(
                            field,
                            "paid"
                                | "is_former_colonial_nation"
                                | "override_name"
                                | "override_color"
                        ))
                    || (parent == "game.script" && field == "price_changes")
                    || (parent.starts_with("game.advisors") && field == "scripted"))
            {
                return Err(de::Error::custom(format!(
                    "legacy save contains {parent}.{field}"
                )));
            }
            if self.version < 24
                && (parent == "game"
                    || parent.starts_with("game.countries")
                    || matches!(
                        parent,
                        "game.diplomacy" | "game.diplomacy_rules" | "game.papacy"
                    ))
                && matches!(
                    field,
                    "court"
                        | "court_people"
                        | "people"
                        | "person_id"
                        | "opening_court"
                        | "personalities"
                        | "heir_traits"
                        | "consort_traits"
                        | "court_persons"
                        | "households"
                        | "ruler_traits"
                        | "traits"
                        | "succession"
                        | "marriages"
                        | "throne_claims"
                        | "pending_succession"
                        | "succession_disputes"
                        | "weak_heirs"
                        | "succession_wars"
                        | "church"
                        | "church_state"
                        | "church_power"
                        | "ChurchPower"
                        | "church_aspects"
                        | "reformation_progress"
                        | "reformation_targets"
                        | "center_progress"
                )
            {
                return Err(de::Error::custom(format!("legacy save contains {path}")));
            }
            if self.version < 23
                && (parent == "game"
                    || parent.starts_with("game.military")
                    || parent.starts_with("game.naval"))
                && matches!(
                    field,
                    "mercenaries"
                        | "mercenary_contracts"
                        | "mercenary_pools"
                        | "admirals"
                        | "leader_traits"
                        | "commissioned"
                        | "personality"
                        | "is_admiral"
                        | "admiral"
                        | "earned_traits"
                        | "commanders"
                        | "pending_ship_losses"
                        | "blockade_participation"
                        | "blockades"
                        | "captured"
                )
            {
                return Err(de::Error::custom(format!("legacy save contains {path}")));
            }
            if self.version < REVOLUTIONARY_GUARD_SCHEMA_VERSION
                && (parent.starts_with("game.naval")
                    || parent.starts_with("game.military")
                    || parent == "game.countries"
                    || parent == "game")
                && matches!(
                    field,
                    "class"
                        | "regiment_class"
                        | "drill"
                        | "drilling"
                        | "drill_milli"
                        | "drill_remainder"
                        | "army_professionalism"
                        | "professionalism"
                        | "revolutionary_guard"
                )
            {
                return Err(de::Error::custom(format!("unexpected field {path}")));
            }
            if self.version < ESPIONAGE_SCHEMA_VERSION
                && parent == "game.wars.truces"
                && field == "trade"
            {
                return Err(de::Error::custom(format!("unexpected field {path}")));
            }
            if matches!(
                parent,
                "" | "game"
                    | "diplomat"
                    | "diplomat.tasks"
                    | "game.countries.government_resources"
                    | "game.visibility"
                    | "game.great_powers"
                    | "game.rebels"
                    | "game.countries"
                    | "province"
                    | "game.land_conditions"
                    | "game.countries.finances"
                    | "game.countries.finances.last_settlement"
                    | "province.coring"
                    | "game.diplomacy"
                    | "game.military"
                    | "game.administration"
                    | "game.trade_companies"
                    | "game.trade_companies.provinces"
                    | "game.script"
                    | "game.naval"
                    | "game.trade"
                    | "game.country"
                    | "game.province"
                    | "game.countries.government"
                    | "game.countries.faith"
                    | "game.countries.religion"
                    | "game.countries.military"
                    | "game.countries.naval"
                    | "game.land_conditions.provinces"
                    | "game.land_conditions.countries"
                    | "game.countries.faith_resources"
                    | "game.countries.diplomacy"
                    | "game.countries.trade"
                    | "game.countries.government_mechanics"
                    | "game.land_conditions.states"
                    | "game.land_conditions.devastation"
            ) {
                let valid = match field {
                    "government_balances" => {
                        self.version >= ESPIONAGE_SCHEMA_VERSION && parent == "game.countries"
                    }
                    "devotion_milli" | "republican_tradition_milli" | "horde_unity_milli" => false,
                    "rules_selection" => current && parent.is_empty(),
                    "administration" | "trade_companies" | "traditions" => {
                        current && parent == "game"
                    }
                    "state_maintenance_remainder" => current && parent == "game.countries.finances",
                    "state_maintenance" => {
                        current && parent == "game.countries.finances.last_settlement"
                    }
                    "global_flag_dates" => {
                        parent == "game.script" && self.version >= REVOLUTION_SCHEMA_VERSION
                    }
                    "identity" | "rivalry" | "trade_centers" => {
                        parent == "game" && self.version >= 22
                    }
                    "embargoes"
                    | "power_projection"
                    | "independent_trade_port"
                    | "independent_trade_ports"
                    | "trade_sites"
                    | "trade_centers_and_ports" => false,
                    "great_powers" => {
                        parent == "game" && self.version >= GREAT_POWERS_SCHEMA_VERSION
                    }
                    "revolution" | "revolutionary_guard" => {
                        parent == "game" && self.version >= REVOLUTION_SCHEMA_VERSION
                    }
                    "core_grades"
                    | "core_grade"
                    | "core_level"
                    | "administration_revision"
                    | "administration_expansions"
                    | "trade_company"
                    | "trade_company_revision"
                    | "army_tradition"
                    | "navy_tradition"
                    | "naval_tradition"
                    | "spy_tasks"
                    | "spy_assignments"
                    | "BuildSpyNetwork"
                    | "Counterespionage"
                    | "temporary_vision"
                    | "temporary_visibility"
                    | "military_visibility"
                    | "temporary_intel"
                    | "infiltration"
                    | "covert_effects"
                    | "secret_effects"
                    | "covert_operations"
                    | "defender_terms"
                    | "propagation"
                    | "counterespionage_tasks"
                    | "spy_missions"
                    | "spy_streams"
                    | "trade_company_investments"
                    | "investments"
                    | "spy_networks"
                    | "spy_network"
                    | "espionage_rng"
                    | "networks"
                    | "operations"
                    | "counterespionage"
                    | "trade_policies"
                    | "trading_policy"
                    | "trade_propagations"
                    | "defenders_of_faith"
                    | "defender_of_faith_since" => false,
                    "company_investments"
                    | "trading_policies"
                    | "trade_propagation"
                    | "espionage"
                    | "defender_of_faith" => {
                        parent == "game" && self.version >= ESPIONAGE_SCHEMA_VERSION
                    }
                    "transition" => parent != "province.coring",
                    _ => true,
                };
                if !valid {
                    return Err(de::Error::custom(format!("unexpected field {path}")));
                }
            }
            let child = if parent == "data" || parent.matches('.').count() > 4 {
                "data"
            } else {
                &path
            };
            map.next_value_seed(Check {
                path: child,
                ..self
            })?;
        }
        if current {
            let required: &[&str] = match parent {
                "game.diplomacy" if self.version >= 24 => &["succession"],
                "game" if self.version >= REVOLUTION_SCHEMA_VERSION => &[
                    "administration",
                    "trade_companies",
                    "traditions",
                    "great_powers",
                    "revolution",
                    "revolutionary_guard",
                ],
                "game" => &["administration", "trade_companies", "traditions"],
                "game.countries.finances" => &["state_maintenance_remainder"],
                "game.countries.finances.last_settlement" => &["state_maintenance"],
                "game.trade_companies.provinces" => &["reentry_on", "penalty_until"],
                _ => &[],
            };
            for &k in required {
                if !keys.contains(k) {
                    return Err(de::Error::custom(format!("missing {parent}.{k}")));
                }
            }
        }
        Ok(())
    }
}
pub(super) fn validate(bytes: &[u8], version: u32) -> Result<(), SaveCodecError> {
    Check { version, path: "" }
        .deserialize(&mut serde_json::Deserializer::from_slice(bytes))
        .map_err(SaveCodecError::Decode)
}
