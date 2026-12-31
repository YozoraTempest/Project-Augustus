// SPDX-License-Identifier: GPL-3.0-only

//! Opening rules are immutable content. Only control and the one-time draw travel with a save.
use super::*;
use crate::{
    ModifierEntry, ModifierScope, ModifierSource, ModifierValue, SaveError,
    identity::CountryInstance,
};
use augustus_engine::rng::RandomStream;
use serde::{Deserialize, Serialize};

const LIMIT: usize = 8;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Difficulty {
    VeryEasy,
    Easy,
    #[default]
    Normal,
    Hard,
    VeryHard,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LuckyNations {
    #[default]
    Off,
    Historical,
    Random(u64),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CampaignOptions {
    pub difficulty: Difficulty,
    pub luck: LuckyNations,
}

impl CampaignOptions {
    pub fn parse(difficulty: &str, luck: &str, seed: Option<u64>) -> Result<Self, &'static str> {
        let difficulty = match difficulty {
            "very_easy" => Difficulty::VeryEasy,
            "easy" => Difficulty::Easy,
            "normal" => Difficulty::Normal,
            "hard" => Difficulty::Hard,
            "very_hard" => Difficulty::VeryHard,
            _ => return Err("invalid difficulty"),
        };
        let luck = match (luck, seed) {
            ("off", None) => LuckyNations::Off,
            ("historical", None) => LuckyNations::Historical,
            ("random", s) => LuckyNations::Random(s.unwrap_or(1)),
            _ => return Err("invalid lucky nations mode or seed"),
        };
        Ok(Self { difficulty, luck })
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct CampaignRules {
    pub modifiers: BTreeMap<String, BTreeMap<ModifierKey, ModifierValue>>,
    pub historical: Vec<String>,
    pub weights: [u32; 3],
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ControlRoster {
    ai: bool,
    players: Vec<CountryInstance>,
    reserved: Vec<CountryInstance>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Campaign {
    options: CampaignOptions,
    // Explicit null denotes an unassigned opening. A missing field is incomplete.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    control: Option<ControlRoster>,
    lucky: Vec<CountryInstance>,
}

impl Campaign {
    pub(super) fn migrate(&mut self, m: &identity::Move) {
        for instance in &mut self.lucky {
            m.instance(instance)
        }
        if let Some(c) = &mut self.control {
            for instance in c.players.iter_mut().chain(&mut c.reserved) {
                m.instance(instance)
            }
        }
    }
    pub(super) fn retire(&mut self, tag: &str) {
        self.lucky.retain(|i| i.tag != tag);
        if let Some(c) = &mut self.control {
            c.players.retain(|i| i.tag != tag);
            c.reserved.retain(|i| i.tag != tag);
        }
    }
}

impl World {
    pub fn with_campaign_rules(mut self, rules: CampaignRules) -> Self {
        self.modifier_keys.sources.take();
        self.campaign_rules = std::sync::Arc::new(rules);
        self
    }
    pub fn configure_campaign(&mut self, options: CampaignOptions) -> Result<(), &'static str> {
        if self.campaign.control.is_some() {
            return Err("campaign has already started");
        }
        self.campaign.options = options;
        Ok(())
    }
    pub fn campaign_control_assigned(&self) -> bool {
        self.campaign.control.is_some()
    }

    pub fn campaign_options(&self) -> CampaignOptions {
        self.campaign.options
    }

    pub(crate) fn control_roster<'a>(
        &self,
        ai: bool,
        seats: impl Iterator<Item = (&'a str, bool)>,
    ) -> ControlRoster {
        let mut roster = ControlRoster {
            ai,
            ..Default::default()
        };
        for (tag, active) in seats {
            if self.is_playable_country(tag) {
                let tags = if active {
                    &mut roster.players
                } else {
                    &mut roster.reserved
                };
                tags.push(self.country_instance(tag));
            }
        }
        roster
    }

    /// None is an explicit observer session. An unassigned opening has no control roster.
    pub fn set_local_control(&mut self, player: Option<&str>) {
        if self.campaign.control.as_ref().is_some_and(|c| {
            c.ai && c.reserved.is_empty() && c.players.iter().map(|i| i.tag.as_str()).eq(player)
        }) {
            return;
        }
        let roster = self.control_roster(true, player.into_iter().map(|tag| (tag, true)));
        self.apply_control(roster);
    }

    pub(crate) fn has_control(&self, c: &ControlRoster) -> bool {
        self.campaign.control.as_ref() == Some(c)
    }

    pub(crate) fn apply_control(&mut self, c: ControlRoster) {
        if self.has_control(&c) {
            return;
        }
        if self.campaign.control.is_none() {
            self.campaign.lucky = self.select_lucky(&c);
        }
        self.campaign.control = Some(c);
        self.change_log.mark(
            DirtyDomains::MODIFIERS
                | DirtyDomains::MANPOWER
                | DirtyDomains::DIPLOMACY
                | DirtyDomains::MILITARY
                | DirtyDomains::PROVINCE_ECO,
        );
    }

    fn select_lucky(&self, c: &ControlRoster) -> Vec<CountryInstance> {
        let eligible = |tag: &str| {
            self.is_playable_country(tag)
                && !c.players.iter().chain(&c.reserved).any(|i| i.tag == tag)
        };
        let mut result = Vec::new();
        match self.campaign.options.luck {
            LuckyNations::Off => {}
            LuckyNations::Historical => {
                for tag in &self.campaign_rules.historical {
                    if eligible(tag) && !result.contains(&self.country_instance(tag)) {
                        result.push(self.country_instance(tag));
                        if result.len() == LIMIT {
                            break;
                        }
                    }
                }
            }
            LuckyNations::Random(seed) => {
                let mut rng = RandomStream::seeded(seed);
                let [base, development, factor] = self.campaign_rules.weights.map(u64::from);
                let mut pool = self
                    .landed_country_tags()
                    .filter(|tag| eligible(tag))
                    .map(|tag| {
                        let dev = self
                            .owned_land_provinces(tag)
                            .filter_map(|id| self.provinces[&id].development.total())
                            .sum::<u64>();
                        let mut weight = base.saturating_add(development.saturating_mul(dev));
                        if let Some(embraced) = self.institutions.country_embraced.get(tag) {
                            for _ in embraced {
                                weight = weight.saturating_mul(factor) / 1000
                            }
                        }
                        (tag, weight.min(u64::from(u32::MAX)))
                    })
                    .collect::<Vec<_>>();
                while result.len() < LIMIT {
                    let total = pool.iter().map(|(_, w)| w).sum::<u64>();
                    if total == 0 {
                        break;
                    }
                    let mut roll = rng.next_bounded(total);
                    let index = pool
                        .iter()
                        .position(|(_, w)| {
                            if roll < *w {
                                return true;
                            }
                            roll -= w;
                            false
                        })
                        .unwrap();
                    result.push(self.country_instance(pool.remove(index).0));
                }
            }
        }
        result
    }

    pub(super) fn restore_campaign(&mut self, campaign: Campaign) -> Result<(), SaveError> {
        let invalid = || SaveError::InvalidDomain("game.campaign".into());
        let valid = |i: &CountryInstance| {
            self.is_playable_country(&i.tag) && self.country_instance(&i.tag) == *i
        };
        if campaign.lucky.len() > LIMIT
            || (!campaign.lucky.is_empty()
                && (campaign.options.luck == LuckyNations::Off || campaign.control.is_none()))
            || campaign.lucky.iter().collect::<BTreeSet<_>>().len() != campaign.lucky.len()
            || !campaign.lucky.iter().all(valid)
        {
            return Err(invalid());
        }
        if let Some(c) = &campaign.control {
            let mut seen = BTreeSet::new();
            for i in c.players.iter().chain(&c.reserved) {
                if !valid(i) || !seen.insert(i) {
                    return Err(invalid());
                }
            }
        }
        self.campaign = campaign;
        Ok(())
    }

    pub(super) fn collect_campaign(
        &self,
        tag: &str,
        key: ModifierKey,
        out: &mut ModifierAccumulator,
    ) {
        let Some(c) = &self.campaign.control else {
            return;
        };
        if tag == crate::REBEL_TAG || !self.owned_land.contains_key(tag) {
            return;
        }
        let player = c.players.iter().any(|i| i.tag == tag);
        // A vacant reserved seat receives neither permanent AI bonuses nor player handicap.
        if !player && (!c.ai || c.reserved.iter().any(|i| i.tag == tag)) {
            return;
        }
        let mut add = |block: &str| {
            if let Some(value) = self
                .campaign_rules
                .modifiers
                .get(block)
                .and_then(|m| m.get(&key))
            {
                out.push(ModifierEntry {
                    scope: ModifierScope::Country,
                    source: ModifierSource::Campaign {
                        block: block.into(),
                    },
                    value: *value,
                });
            }
        };
        use Difficulty::*;
        let difficulty = match (self.campaign.options.difficulty, player) {
            (VeryEasy, true) => "difficulty_very_easy_player",
            (Easy, true) => "difficulty_easy_player",
            (Normal, true) => "difficulty_normal_player",
            (Hard, true) => "difficulty_hard_player",
            (VeryHard, true) => "difficulty_very_hard_player",
            (VeryEasy, false) => "difficulty_very_easy_ai",
            (Easy, false) => "difficulty_easy_ai",
            (Normal, false) => "difficulty_normal_ai",
            (Hard, false) => "difficulty_hard_ai",
            (VeryHard, false) => "difficulty_very_hard_ai",
        };
        add(difficulty);
        if !player {
            add("ai_nation");
            if self.campaign.lucky.iter().any(|i| i.tag == tag) {
                add("luck")
            }
        }
    }
}
