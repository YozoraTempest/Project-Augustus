// SPDX-License-Identifier: GPL-3.0-only

//! 革命领域的纯状态转移。调用方提供同一结算批次的有效事实。

mod ai;
mod claim;
mod daily;
mod disaster;
mod hooks;
mod land;
mod modifiers;
mod transition;
mod weights;

pub mod center;
pub mod coverage;
pub mod france;
pub mod guard;
pub mod legacy;
pub mod quotes;
pub mod spread;
pub mod target;
pub mod treaty;
pub mod war;
pub mod zeal;

use crate::{
    GameDate, World,
    revolution_types::{CountryInstance, RevolutionRules},
    script::WeightSpec,
};
use augustus_engine::rng::RandomStream;
use center::{CenterChain, CenterTiming};
use france::people::Court;
use std::collections::{BTreeMap, BTreeSet};

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct RevolutionHistory {
    pub center: CenterChain,
    pub spread: spread::Spread,
    pub target: target::RevolutionTarget,
    #[serde(
        serialize_with = "crate::diplomacy::pair_entries::serialize",
        deserialize_with = "crate::diplomacy::pair_entries::deserialize_unique"
    )]
    pub authorities: BTreeMap<CountryInstance, zeal::Authority>,
    #[serde(
        serialize_with = "crate::diplomacy::pair_entries::serialize",
        deserialize_with = "crate::diplomacy::pair_entries::deserialize_unique"
    )]
    pub dormant_absolutism: BTreeMap<CountryInstance, u32>,
    #[serde(
        serialize_with = "crate::diplomacy::pair_entries::serialize",
        deserialize_with = "crate::diplomacy::pair_entries::deserialize_unique"
    )]
    pub courts: BTreeMap<CountryInstance, Court>,
    pub ideas: BTreeSet<CountryInstance>,
    #[serde(
        serialize_with = "crate::diplomacy::pair_entries::serialize",
        deserialize_with = "crate::diplomacy::pair_entries::deserialize_unique"
    )]
    pub pulses: BTreeMap<(CountryInstance, String), (i16, u8)>,
    pub action_sequences: BTreeMap<String, u64>,
    pub last_day: Option<GameDate>,
    pub recipients: BTreeMap<u64, CountryInstance>,
    pub delayed: BTreeMap<u64, CountryInstance>,
}
impl Default for RevolutionHistory {
    fn default() -> Self {
        Self::new(0)
    }
}
impl RevolutionHistory {
    fn new(seed: u64) -> Self {
        Self {
            center: CenterChain::new(CenterTiming {
                successor_days: 9125,
                target_successor_days: 18250,
                idle_days: 7300,
                after_dismantle_days: 7300,
                without_dismantle_days: 10950,
            }),
            spread: spread::Spread::new(RandomStream::seeded(seed)),
            target: Default::default(),
            authorities: Default::default(),
            dormant_absolutism: Default::default(),
            courts: Default::default(),
            ideas: Default::default(),
            pulses: Default::default(),
            action_sequences: Default::default(),
            last_day: None,
            recipients: Default::default(),
            delayed: Default::default(),
        }
    }
}

#[derive(Clone, Debug, serde::Serialize)]
pub(crate) struct RevolutionState {
    pub(crate) rules: Option<RevolutionRules>,
    weights: WeightSpec,
    #[serde(skip)]
    weight_facts: BTreeMap<usize, weights::ProvinceCondition>,
    #[serde(skip)]
    pub(crate) history: RevolutionHistory,
    #[serde(skip)]
    in_transition: bool,
    pub(crate) biennial: Vec<Vec<(u64, String)>>,
    pub(crate) four_year: Vec<Vec<(u64, String)>>,
    timings: BTreeMap<String, (u32, u32)>,
    pub(in crate::world) target_modifiers: Vec<(crate::ModifierKey, crate::ModifierValue)>,
    pub(in crate::world) zeal_modifiers: Vec<(crate::ModifierKey, crate::ModifierValue)>,
    peace_zeal: crate::revolution_types::MilliPoints,
    guard_at_full: i32,
}
impl Default for RevolutionState {
    fn default() -> Self {
        use crate::{ModifierKey, ModifierValue, revolution_types::MilliPoints};
        Self {
            rules: None,
            weights: WeightSpec::default(),
            weight_facts: Default::default(),
            history: RevolutionHistory::new(0),
            in_transition: false,
            biennial: vec![],
            four_year: vec![],
            timings: Default::default(),
            target_modifiers: vec![],
            zeal_modifiers: vec![
                (
                    ModifierKey::AdministrativeEfficiency,
                    ModifierValue::Permille(300),
                ),
                (ModifierKey::Discipline, ModifierValue::Permille(50)),
            ],
            peace_zeal: MilliPoints(0),
            guard_at_full: 500,
        }
    }
}
impl World {
    pub fn with_revolution(
        mut self,
        rules: RevolutionRules,
        weights: WeightSpec,
        seed: u64,
    ) -> Self {
        self.revolution = RevolutionState {
            rules: Some(rules),
            weights,
            history: RevolutionHistory::new(seed),
            ..Default::default()
        }
        .into();
        let tags: Vec<_> = self
            .landed_country_tags()
            .filter(|tag| self.uses_revolutionary_zeal(tag))
            .cloned()
            .collect();
        for tag in tags {
            self.refresh_revolution_authority(&tag);
        }
        self
    }
    pub fn with_revolution_pulses(
        mut self,
        biennial: Vec<Vec<(u64, String)>>,
        timings: BTreeMap<String, (u32, u32)>,
    ) -> Self {
        self.revolution.biennial = biennial;
        self.revolution.timings = timings;
        self
    }
    pub fn with_four_year_tables(mut self, tables: Vec<Vec<(u64, String)>>) -> Self {
        self.revolution.four_year = tables;
        self
    }
    pub fn with_revolution_modifiers(
        mut self,
        target: Vec<(crate::ModifierKey, crate::ModifierValue)>,
        zeal: Vec<(crate::ModifierKey, crate::ModifierValue)>,
        annual: crate::revolution_types::MilliPoints,
        guard_at_full: i32,
    ) -> Self {
        self.revolution.target_modifiers = target;
        self.revolution.zeal_modifiers = zeal;
        self.revolution.peace_zeal = annual;
        self.revolution.guard_at_full = guard_at_full;
        self
    }
    pub fn capture_revolution(&self) -> RevolutionHistory {
        self.revolution.history.clone()
    }
    pub(crate) fn validate_revolution_history(
        &self,
        h: &RevolutionHistory,
        date: GameDate,
    ) -> Result<(), crate::SaveError> {
        let valid = |c: &CountryInstance| {
            self.country(&c.tag).is_some() && self.revolution_instance(&c.tag) == *c
        };
        let future = |day: Option<GameDate>| day.is_some_and(|d| d > date);
        if future(h.last_day)
            || future(h.center.first_revolution_date())
            || future(h.target.last_change())
            || future(h.target.weak_since())
            || future(h.target.last_dismantled())
            || h.center.current().is_some_and(|c| {
                c.spawned_on > date
                    || future(c.last_spread)
                    || self.province_owner(c.province).is_none()
            })
            || h.target.holder().is_some_and(|t| !valid(t))
            || h.authorities
                .keys()
                .chain(h.courts.keys())
                .chain(h.dormant_absolutism.keys())
                .any(|id| !valid(id))
            || h.spread.slots().any(|slot| {
                slot.started > date
                    || slot.source == slot.destination
                    || self.province_owner(slot.destination).is_none()
                    || h.center.current().is_none_or(|c| c.province != slot.source)
            })
            || h.spread
                .occupied()
                .any(|(id, _)| self.province(id).is_none())
            || (!self.revolution_enabled()
                && (h.center.current().is_some()
                    || h.spread.occupied().next().is_some()
                    || !h.authorities.is_empty()))
        {
            return Err(crate::SaveError::InvalidDomain("game.revolution".into()));
        }
        Ok(())
    }
    pub fn restore_revolution(&mut self, history: RevolutionHistory) {
        self.revolution.history = history;
        self.modifier_keys.sources.take();
    }
    pub fn revolution_enabled(&self) -> bool {
        self.revolution.rules.is_some()
            && self.script_catalog.enabled_dlcs.contains("Emperor")
            && self.shadow_target.is_none()
    }
    pub(crate) fn revolution_instance(&self, tag: &str) -> CountryInstance {
        self.great_powers.standings.score(tag).map_or_else(
            || CountryInstance {
                tag: tag.into(),
                generation: 1,
            },
            |s| s.country.clone(),
        )
    }
}

#[cfg(test)]
mod integration;
#[cfg(test)]
mod examples {
    use crate::revolution_types::{CountryInstance, MilliPoints, Progress, RevolutionRules};

    use crate::{
        Command, Country, CourtPerson, Development, GameDate, GovernmentDef, GovernmentPublic,
        Province, ProvinceKind, ReformDef, ReformTier, World,
        script::{
            EventDef, EventOptionDef, ProvinceGeography, ScopeKind, ScriptCatalog, TriggerExpr,
        },
        world::trade::test_fixtures::military_rules,
    };
    pub fn date() -> GameDate {
        GameDate::new(1799, 1, 1).unwrap()
    }
    pub fn world() -> World {
        let mut catalog = ScriptCatalog::default();
        catalog
            .enabled_dlcs
            .extend(["Emperor".into(), "Domination".into()]);
        catalog
            .celestial_rules
            .parameters
            .strengthen_government_cost = Some(100);
        for (kind, names) in [
            ("monarchy", vec!["revolutionary_empire_reform"]),
            (
                "republic",
                vec![
                    "revolutionary_republic_reform",
                    "junior_revolutionary_republic_reform",
                ],
            ),
        ] {
            let mut def = GovernmentDef {
                id: kind.into(),
                ..Default::default()
            };
            def.tiers.push(ReformTier {
                name: "constitution".into(),
                reforms: names.iter().map(|s| s.to_string()).collect(),
            });
            for name in names {
                let reform:ReformDef=serde_json::from_value(serde_json::json!({"id":name,"flags":{"revolutionary":true,"uses_revolutionary_zeal":true}})).unwrap();
                def.reform_tiers.insert(name.into(), 0);
                catalog.government_rules.reforms.insert(name.into(), reform);
            }
            catalog
                .government_rules
                .governments
                .insert(kind.into(), def);
        }
        for (id, n) in [
            ("center_of_revolution.1000", 1),
            ("french_revolution.1", 3),
            ("french_revolution.2", 1),
            ("french_revolution.3", 2),
            ("french_revolution.4", 3),
            ("french_revolution.5", 2),
            ("french_revolution.6", 1),
            ("french_revolution.7", 2),
            ("french_revolution.8", 2),
            ("french_revolution.9", 2),
            ("french_revolution.18", 4),
            ("napoleon.2", 5),
            ("ideagroups.1", 2),
        ] {
            catalog.events.insert(
                id.into(),
                EventDef {
                    id: id.into(),
                    kind: if id.starts_with("center") {
                        ScopeKind::Province
                    } else {
                        ScopeKind::Country
                    },
                    title_key: id.into(),
                    desc_key: id.into(),
                    picture_key: None,
                    trigger: TriggerExpr::Always(true),
                    mtth: None,
                    is_triggered_only: true,
                    fire_only_once: !id.starts_with("napoleon") && id != "ideagroups.1",
                    hidden: false,
                    immediate: vec![],
                    after: vec![],
                    options: (0..n)
                        .map(|_| EventOptionDef {
                            label_key: id.into(),
                            trigger: TriggerExpr::Always(true),
                            ai_chance: Default::default(),
                            effect: vec![],
                        })
                        .collect(),
                },
            );
        }
        let nations = [("FRA", 1), ("BBB", 4)].map(|(t, p)| {
            let mut c = Country::new(t);
            c.capital = Some(p);
            c.monarch_power.mil = 300;
            c.monarch = Some(CourtPerson {
                name: "Alex".into(),
                adm: 1,
                dip: 2,
                mil: 3,
                dynasty: None,
                birth_date: GameDate::new(1750, 1, 1),
                female: false,
            });
            c.government = Some(GovernmentPublic {
                kind: "monarchy".into(),
                base_rank: 1,
                slots: vec![None],
                legacy: None,
            });
            c
        });
        let mut geo = std::collections::BTreeMap::new();
        let provinces = (1..=4)
            .map(|id| {
                let mut p = Province::new(ProvinceKind::Land);
                p.owner = Some(if id == 4 { "BBB" } else { "FRA" }.into());
                p.controller = p.owner.clone();
                p.development = Development {
                    tax: Some(10),
                    production: Some(10),
                    manpower: Some(10),
                };
                if id == 3 {
                    p.cores.insert("FRA".into());
                }
                geo.insert(
                    id,
                    ProvinceGeography {
                        area: Some(if id < 3 { "capital" } else { "bay" }.into()),
                        continent: Some("europe".into()),
                        ..Default::default()
                    },
                );
                (id, p)
            })
            .collect();
        let mut w = World::new(nations, provinces, 1..=4, [], military_rules(), [])
            .unwrap()
            .with_script_geography(geo)
            .with_script_catalog(catalog)
            .with_opening_states()
            .with_great_powers(Default::default(), vec![], date())
            .with_revolution(rules(), Default::default(), 19);
        w.restore_government_history_fallback();
        let quote = w.quote_area_status("FRA", "bay", false, date()).unwrap();
        w.set_area_status("FRA", quote, date()).unwrap();
        w.ages.current_age = "age_of_revolutions".into();
        w.institutions
            .province_progress
            .insert(1, [("enlightenment".into(), 100000)].into());
        w.institutions
            .country_embraced
            .insert("FRA".into(), ["enlightenment".into()].into());
        w
    }
    pub fn choose(w: &mut World, id: &str, index: usize, day: GameDate) {
        let p = w
            .script_state
            .pending_events
            .iter()
            .find(|p| p.event_id == id)
            .unwrap_or_else(|| panic!("missing {id}"))
            .clone();
        w.script_command(
            Command::ResolveEventOption {
                country: p.target_country,
                instance_id: p.instance_id,
                option_index: index,
            },
            day,
            None,
            None,
        )
        .unwrap();
    }
    pub fn embrace(w: &mut World, tag: &str) {
        for p in w.owned_state_provinces(tag).collect::<Vec<_>>() {
            w.set_revolution_in_province(p, true, None);
        }
        w.embrace_revolution(tag, date()).unwrap();
    }
    pub fn disaster(id: &str) -> crate::DisasterDef {
        use crate::script::TriggerExpr::Always;
        crate::DisasterDef {
            id: id.into(),
            potential: Always(true),
            can_start: Always(true),
            can_stop: Always(false),
            can_end: Always(false),
            progress: vec![],
            down_progress: vec![],
            modifiers: vec![],
            on_start_event: None,
            on_end_event: None,
            on_start_effect: vec![],
            on_progress_effect: vec![],
            monthly_events: vec![],
            monthly_random_events: vec![],
            ended_by_rebel_break: false,
            stability_hit_on_war: false,
        }
    }
    pub fn country(tag: &str) -> CountryInstance {
        CountryInstance {
            tag: tag.into(),
            generation: 1,
        }
    }

    pub fn rules() -> RevolutionRules {
        RevolutionRules {
            spread_slots: 3,
            daily_spread: MilliPoints::ONE,
            embrace_min_spread: Progress::COMPLETE,
            embrace_min_development: 0,
            zeal_per_spread_development: MilliPoints(100),
            zeal_per_strengthening: MilliPoints(5000),
            zeal_per_lost_war: MilliPoints(-20000),
            zeal_per_wartime_rebel_development: MilliPoints(50),
            zeal_per_rebel_development: MilliPoints(10),
            claim_min_zeal: MilliPoints(20000),
            claim_cooldown_months: 12,
        }
    }
}
