// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{
    ModifierAccumulator, ModifierEntry, ModifierKey, ModifierScope, ModifierSource, ModifierValue,
    MonarchPowerKind, World,
};

#[derive(Debug, Clone, Default)]
pub struct IdeaRules {
    pub cost: u32,
    pub refund_rate: Option<crate::Money>,
    pub groups: BTreeMap<String, IdeaGroup>,
    pub national: BTreeMap<String, NationalIdeaRules>,
}

#[derive(Debug, Clone)]
pub struct IdeaGroup {
    pub branch: MonarchPowerKind,
    pub ideas: Vec<Idea>,
    pub bonus: Idea,
}

#[derive(Debug, Clone, Default)]
pub struct NationalIdeaRules {
    pub id: String,
    pub traditions: Vec<IdeaEffect>,
    pub ideas: Vec<Idea>,
    pub ambition: Idea,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Idea {
    pub id: String,
    pub icon: String,
    pub effects: Vec<IdeaEffect>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct IdeaEffect {
    pub key: ModifierKey,
    pub script_key: String,
    pub value: ModifierValue,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IdeaGroupProgress {
    pub group: String,
    pub purchased: usize,
    /// Old saves have no receipts. Only the missing prefix uses the standard price.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paid: Vec<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct IdeaQuote {
    pub branch: MonarchPowerKind,
    pub cost: u32,
    pub available: u32,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum IdeaError {
    #[error("Art of War is disabled")]
    AbandonDisabled,
    #[error("idea abandonment quote changed")]
    AbandonChanged,
    #[error("unknown country")]
    UnknownCountry,
    #[error("idea group is unavailable")]
    UnknownGroup,
    #[error("idea group already selected")]
    DuplicateGroup,
    #[error("no available idea group slots")]
    NoSlots,
    #[error("idea group is not selected")]
    NotSelected,
    #[error("only the next idea can be purchased")]
    NotNext,
    #[error("idea group is complete")]
    Complete,
    #[error("idea price changed from {quoted} to {actual}")]
    PriceChanged { quoted: u32, actual: u32 },
    #[error("idea requires {required} points, but only {available} are available")]
    InsufficientPower { required: u32, available: u32 },
}

impl IdeaError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::AbandonDisabled => "art_of_war_disabled",
            Self::AbandonChanged => "abandon_quote_changed",
            Self::UnknownCountry => "unknown_country",
            Self::UnknownGroup => "idea_group_unavailable",
            Self::DuplicateGroup => "duplicate_idea_group",
            Self::NoSlots => "no_idea_group_slots",
            Self::NotSelected => "idea_group_not_selected",
            Self::NotNext => "not_next_idea",
            Self::Complete => "idea_group_complete",
            Self::PriceChanged { .. } => "idea_price_changed",
            Self::InsufficientPower { .. } => "insufficient_monarch_power",
        }
    }
}

impl World {
    pub fn with_idea_rules(mut self, rules: IdeaRules) -> Self {
        self.idea_rules = rules.into();
        self.modifier_keys.sources.take();
        self
    }

    pub fn idea_rules(&self) -> &IdeaRules {
        &self.idea_rules
    }

    pub fn with_national_idea_selector(
        mut self,
        selector: std::sync::Arc<dyn NationalIdeaSelector>,
    ) -> Self {
        self.idea_selector = Some(selector);
        self.modifier_keys.sources.take();
        self
    }
    pub(super) fn national_definition(&self, id: &str) -> Option<&NationalIdeaRules> {
        self.idea_selector
            .as_ref()
            .and_then(|s| s.definitions().get(id))
            .or_else(|| self.idea_rules.national.values().find(|n| n.id == id))
    }
    pub(crate) fn restore_implicit_ideas(
        &self,
        lineage: &mut crate::identity::IdentitySyncSnapshot,
    ) {
        let Some(selector) = &self.idea_selector else {
            return;
        };
        for tag in self.country_tags() {
            if lineage
                .countries
                .get(tag)
                .is_some_and(|c| c.definition_id.is_some())
            {
                continue;
            }
            let old = selector.legacy_opening(tag);
            if old != self.idea_rules.national.get(tag).map(|g| g.id.as_str()) {
                let identity = lineage.countries.entry(tag.clone()).or_default();
                identity.definition_id = old.map(str::to_owned);
                identity.no_national_ideas = old.is_none();
            }
        }
    }

    pub fn effective_national_ideas(&self, tag: &str) -> Option<&NationalIdeaRules> {
        if self.has_revolutionary_ideas(tag) {
            return self.national_definition("FRA_ideas_2");
        }
        if self
            .country_identity(tag)
            .is_some_and(|c| c.no_national_ideas)
        {
            return None;
        }
        if let Some(id) = self
            .country_identity(tag)
            .and_then(|c| c.definition_id.as_deref())
        {
            return self.national_definition(id);
        }
        self.idea_rules.national.get(tag)
    }
    pub fn swap_free_idea_group(&mut self, tag: &str) {
        self.swap_free_idea_group_at(tag, self.government_eval_date());
    }
    pub(crate) fn swap_free_idea_group_at(&mut self, tag: &str, date: crate::GameDate) {
        use crate::DirtyDomains as D;
        if !self.owned_land.contains_key(tag) {
            return;
        }
        if self.french_idea_event(tag, "ideagroups.1") {
            let _ = self.choose_revolution_ideas(tag, true);
            return;
        }
        let selected = match &self.idea_selector {
            Some(selector) => selector.select(self, tag, date),
            None => self.idea_rules.national.get(tag).map(|n| n.id.as_str()),
        };
        let Some(id) = selected.map(str::to_owned) else {
            return;
        };
        let instance = self.country_instance(tag);
        self.revolution.history.ideas.remove(&instance);
        let identity = self.lineage.countries.entry(tag.into()).or_default();
        identity.definition_id = Some(id);
        identity.no_national_ideas = false;
        self.modifier_keys.sources.take();
        self.clamp_country_army_morale(tag);
        self.change_log.country(
            D::IDENTITY | D::MODIFIERS | D::SCRIPT | D::POLICIES | D::MILITARY | D::TRADE,
            tag,
        );
    }
    pub fn national_idea_progress(&self, tag: &str) -> Option<(usize, bool)> {
        let country = self.country(tag)?;
        let national = self.effective_national_ideas(tag)?;
        Some(national.progress(country.idea_groups()))
    }

    pub fn quote_idea_group(&self, tag: &str, group: &str) -> Result<(), IdeaError> {
        let country = self.country(tag).ok_or(IdeaError::UnknownCountry)?;
        if !self.idea_rules.groups.contains_key(group) {
            return Err(IdeaError::UnknownGroup);
        }
        if country.idea_groups().iter().any(|slot| slot.group == group) {
            return Err(IdeaError::DuplicateGroup);
        }
        if country.idea_groups().len() >= self.idea_group_slots(tag).unwrap_or(0) as usize {
            return Err(IdeaError::NoSlots);
        }
        Ok(())
    }

    pub(crate) fn select_idea_group(&mut self, tag: &str, group: String) -> Result<(), IdeaError> {
        self.quote_idea_group(tag, &group)?;
        self.country_mut(tag)
            .unwrap()
            .idea_groups
            .push(IdeaGroupProgress {
                group,
                purchased: 0,
                paid: Vec::new(),
            });
        Ok(())
    }

    pub fn idea_cost(&self, tag: &str) -> u32 {
        self.country_points(tag, ModifierKey::IdeaCost, self.idea_rules.cost)
    }
    pub fn quote_idea(&self, tag: &str, group: &str, idea: &str) -> Result<IdeaQuote, IdeaError> {
        let country = self.country(tag).ok_or(IdeaError::UnknownCountry)?;
        let definition = self
            .idea_rules
            .groups
            .get(group)
            .ok_or(IdeaError::UnknownGroup)?;
        let progress = country
            .idea_groups()
            .iter()
            .find(|slot| slot.group == group)
            .ok_or(IdeaError::NotSelected)?;
        let next = definition
            .ideas
            .get(progress.purchased)
            .ok_or(IdeaError::Complete)?;
        if next.id != idea {
            return Err(IdeaError::NotNext);
        }
        let branch = definition.branch;
        let available = match branch {
            MonarchPowerKind::Adm => country.monarch_power.adm,
            MonarchPowerKind::Dip => country.monarch_power.dip,
            MonarchPowerKind::Mil => country.monarch_power.mil,
        };
        Ok(IdeaQuote {
            branch,
            cost: self.idea_cost(tag),
            available,
        })
    }

    pub(crate) fn buy_idea(
        &mut self,
        tag: &str,
        group: &str,
        idea: &str,
        quoted_cost: u32,
    ) -> Result<IdeaQuote, IdeaError> {
        let quote = self.quote_idea(tag, group, idea)?;
        if quoted_cost != quote.cost {
            return Err(IdeaError::PriceChanged {
                quoted: quoted_cost,
                actual: quote.cost,
            });
        }
        let morale_before = self.country_morale_milli(tag);
        let country = self.country_mut(tag).unwrap();
        country
            .monarch_power
            .spend(quote.branch, quote.cost)
            .map_err(|_| IdeaError::InsufficientPower {
                required: quote.cost,
                available: quote.available,
            })?;
        let slot = country
            .idea_groups
            .iter_mut()
            .find(|slot| slot.group == group)
            .unwrap();
        slot.purchased += 1;
        slot.paid.push(quote.cost);
        if self.country_morale_milli(tag) < morale_before {
            self.clamp_country_army_morale(tag);
        }
        Ok(quote)
    }

    pub(super) fn collect_idea_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        into: &mut ModifierAccumulator,
    ) {
        let mut add = |effects: &[IdeaEffect], source: &dyn Fn() -> ModifierSource| {
            for effect in effects.iter().filter(|effect| effect.key == key) {
                into.push(ModifierEntry {
                    scope: ModifierScope::Country,
                    source: source(),
                    value: effect.value,
                });
            }
        };
        let groups = self.countries[tag].idea_groups();
        if let Some(national) = self.effective_national_ideas(tag) {
            add(&national.traditions, &|| {
                ModifierSource::NationalTraditions {
                    id: national.id.clone(),
                }
            });
            if !groups.is_empty() {
                let (unlocked, ambition) = national.progress(groups);
                for idea in national.ideas.iter().take(unlocked) {
                    add(&idea.effects, &|| ModifierSource::NationalIdea {
                        group: national.id.clone(),
                        idea: idea.id.clone(),
                    });
                }
                if ambition {
                    add(&national.ambition.effects, &|| {
                        ModifierSource::NationalAmbition {
                            id: national.id.clone(),
                        }
                    });
                }
            }
        }
        for slot in groups {
            let Some(group) = self.idea_rules.groups.get(&slot.group) else {
                continue;
            };
            for idea in group.ideas.iter().take(slot.purchased) {
                add(&idea.effects, &|| ModifierSource::Idea {
                    group: slot.group.clone(),
                    idea: idea.id.clone(),
                });
            }
            if slot.purchased == group.ideas.len() {
                add(&group.bonus.effects, &|| ModifierSource::IdeaGroupBonus {
                    id: slot.group.clone(),
                });
            }
        }
    }
}

impl NationalIdeaRules {
    pub(crate) fn progress(&self, groups: &[IdeaGroupProgress]) -> (usize, bool) {
        let purchased: usize = groups.iter().map(|group| group.purchased).sum();
        let unlocked = (purchased / 3).min(self.ideas.len());
        (unlocked, unlocked > 0 && unlocked == self.ideas.len())
    }
}

/// Content adapter for evaluating free group triggers in declaration order.
pub trait NationalIdeaSelector: std::fmt::Debug + Send + Sync {
    fn definitions(&self) -> &BTreeMap<String, NationalIdeaRules>;
    fn select(&self, world: &World, tag: &str, date: crate::GameDate) -> Option<&str>;
    fn legacy_opening(&self, tag: &str) -> Option<&str>;
}
