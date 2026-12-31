// SPDX-License-Identifier: GPL-3.0-only

use super::{ModifierKey, World};

/// 按修正键查找需要访问的规则表。只登记规则能提供哪些键，数值仍取自本次查询。
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Sources {
    pub age: bool,
    pub league: bool,
    pub campaign: bool,
    pub institution: bool,
    pub center_province: bool,
    pub center_area: bool,
    pub center_country: bool,
    pub idea: bool,
    pub politics: bool,
    pub economy: bool,
    pub under_siege: bool,
    pub occupied: bool,
    pub prosperity: bool,
    pub devastation: bool,
    pub land_goods: bool,
    pub religion: bool,
    pub technology: bool,
    pub colony: bool,
    pub subject_overlord: bool,
    pub subject: bool,
}

impl World {
    /// 同一套规则只建立一次索引。枚举序号只用于本进程内的数组下标。
    pub(super) fn modifier_sources(&self, key: ModifierKey) -> Sources {
        self.modifier_keys
            .sources
            .get_or_init(|| self.index_sources())
            .get(key as usize)
            .copied()
            .unwrap_or_default()
    }

    fn index_sources(&self) -> Vec<Sources> {
        use ModifierKey::*;
        let mut entries = Vec::new();
        let mut include = |key: ModifierKey, mark: fn(&mut Sources)| {
            let i = key as usize;
            if entries.len() <= i {
                entries.resize(i + 1, Sources::default());
            }
            mark(&mut entries[i]);
        };
        for &key in self
            .economy_rules
            .league_leader
            .keys()
            .chain(self.economy_rules.league_member.keys())
        {
            include(key, |s| s.league = true);
        }
        for values in self.campaign_rules.modifiers.values() {
            for &key in values.keys() {
                include(key, |s| s.campaign = true)
            }
        }
        let age = &self.age_rules;
        for &(key, _) in age
            .golden_era_modifiers
            .iter()
            .chain(&age.absolutism_modifiers)
            .chain(&self.revolution.zeal_modifiers)
            .chain(&self.revolution.target_modifiers)
            .chain(
                age.definitions
                    .iter()
                    .flat_map(|a| &a.abilities)
                    .flat_map(|a| &a.modifiers),
            )
            .chain(
                self.disaster_rules
                    .definitions
                    .iter()
                    .flat_map(|d| &d.modifiers),
            )
        {
            include(key, |s| s.age = true);
        }
        for &(key, _) in self
            .institution_rules
            .definitions
            .iter()
            .flat_map(|d| &d.bonus)
        {
            include(key, |s| s.institution = true);
        }
        if let Some(selector) = &self.idea_selector {
            for n in selector.definitions().values() {
                for e in n
                    .traditions
                    .iter()
                    .chain(n.ideas.iter().chain([&n.ambition]).flat_map(|i| &i.effects))
                {
                    include(e.key, |s| s.idea = true)
                }
            }
        }
        for tier in &self.institution_rules.trade_center_tiers {
            for (key, _) in tier.province.iter().filter_map(|m| m.effect) {
                include(key, |s| s.center_province = true);
            }
            for (key, _) in tier.area.iter().filter_map(|m| m.effect) {
                include(key, |s| s.center_area = true);
            }
            for (key, _) in tier.country.iter().filter_map(|m| m.effect) {
                include(key, |s| s.center_country = true);
            }
        }
        for &(key, _) in self
            .diplomacy_rules
            .subject_types
            .values()
            .flat_map(|r| &r.modifier_overlord)
        {
            include(key, |s| s.subject_overlord = true);
        }
        for &key in self.economy_rules.officers.keys() {
            include(key, |s| s.subject = true);
        }
        for pair in self.economy_rules.subject_benefits.values() {
            for &key in pair.subject.values().flat_map(|b| b.values.keys()) {
                include(key, |s| s.subject = true);
            }
            for &key in pair.overlord.values().flat_map(|b| b.values.keys()) {
                include(key, |s| s.subject_overlord = true);
            }
        }
        let ideas = &self.idea_rules;
        for effect in ideas.national.values().flat_map(|n| &n.traditions).chain(
            ideas
                .national
                .values()
                .flat_map(|n| n.ideas.iter().chain([&n.ambition]))
                .chain(
                    ideas
                        .groups
                        .values()
                        .flat_map(|g| g.ideas.iter().chain([&g.bonus])),
                )
                .flat_map(|idea| &idea.effects),
        ) {
            include(effect.key, |s| s.idea = true);
        }
        let rules = &self.economy_rules;
        let religions = &self.religion_rules;
        for key in [
            ToleranceOwn,
            ToleranceHeretic,
            ToleranceHeathen,
            GlobalMissionaryStrength,
        ]
        .into_iter()
        .chain(
            religions
                .faiths
                .values()
                .flat_map(|f| f.modifiers.keys().copied()),
        )
        .chain(
            religions
                .schools
                .values()
                .flat_map(|s| s.modifiers.keys().copied()),
        ) {
            include(key, |s| s.religion = true);
        }
        for key in [GlobalAutonomy, GlobalUnrest].into_iter().chain(
            [
                &rules.overextension_modifiers,
                &rules.prestige_modifiers,
                &rules.legitimacy_modifiers,
                &rules.stability_modifiers,
                &rules.positive_stability_modifiers,
                &rules.negative_stability_modifiers,
                &rules.peace_modifiers,
                &rules.mercantilism_modifiers,
            ]
            .into_iter()
            .flat_map(|m| m.keys().copied()),
        ) {
            include(key, |s| s.politics = true);
        }
        if rules.siege_goods_permille.is_some()
            || rules.devastation_goods_permille.is_some()
            || rules.prosperity_goods_permille.is_some()
        {
            include(GoodsProducedModifier, |s| s.land_goods = true);
        }
        for &key in rules.war_exhaustion_permille.keys() {
            include(key, |s| s.politics = true);
        }
        for &key in rules.prosperity_modifiers.keys() {
            include(key, |s| s.prosperity = true);
        }
        for &key in rules.devastation_permille.keys() {
            include(key, |s| s.devastation = true);
        }
        if rules.siege_trade_power_permille.is_some() {
            include(ProvinceTradePowerModifier, |s| s.under_siege = true);
        }
        if rules.siege_institution_spread_permille.is_some() {
            include(LocalInstitutionSpread, |s| s.under_siege = true);
        }
        for &key in rules.occupied_modifiers.keys() {
            include(key, |s| s.occupied = true);
        }
        for &key in rules
            .unit_cost_per_inflation
            .keys()
            .chain(rules.fee_per_inflation.keys())
        {
            include(key, |s| s.economy = true);
        }
        if rules.all_nations_tax.is_some() {
            include(GlobalTaxIncome, |s| s.economy = true);
        }
        if rules.colony_cost_per_inflation.is_some() {
            include(ColonyCostModifier, |s| s.economy = true);
        }
        for key in [AdvisorCost, NumOfPronoiars, NumOfSoyurghals]
            .into_iter()
            .chain(rules.bankruptcy_modifiers.keys().copied())
            .chain(rules.base_modifiers.keys().copied())
            .chain(
                rules
                    .opening_modifiers
                    .values()
                    .flatten()
                    .map(|entry| entry.0),
            )
        {
            include(key, |s| s.economy = true);
        }
        for &key in self
            .technology_rules
            .levels
            .iter()
            .flatten()
            .flat_map(|l| l.modifiers.keys())
        {
            include(key, |s| s.technology = true);
        }
        for key in [DiplomaticReputation].into_iter().chain(
            self.colony_rules
                .subject_nation_modifiers
                .iter()
                .chain(&self.colony_rules.large_colonial_modifiers)
                .map(|v| v.0),
        ) {
            include(key, |s| s.colony = true);
        }
        entries
    }
}
