// SPDX-License-Identifier: GPL-3.0-only

use super::{ModifierKey, World};

// 复用原来的一个字节，同一键可以由多类时代规则共同提供。
pub(super) mod age {
    pub const GOLDEN: u8 = 1;
    pub const ABILITY: u8 = 1 << 1;
    pub const AUTHORITY: u8 = 1 << 2;
    pub const TARGET: u8 = 1 << 3;
    pub const DISASTER: u8 = 1 << 4;
}

pub(super) mod political {
    pub const GENERAL: u8 = 1;
    pub const EXHAUSTION: u8 = 1 << 1;
    pub const OVEREXTENSION: u8 = 1 << 2;
}

/// 按修正键查找需要访问的规则表。只登记规则能提供哪些键，数值仍取自本次查询。
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Sources {
    pub age: u8,
    pub league: bool,
    pub campaign: bool,
    pub institution: bool,
    pub center_province: bool,
    pub center_area: bool,
    pub center_country: bool,
    pub idea: bool,
    pub tradition: bool,
    pub advisor: bool,
    pub ruler_trait: bool,
    pub timed: bool,
    pub politics: u8,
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
        // 特质和限时修正来自不同目录。只登记能输出的键，不索引在任者或生效期。
        for def in self.script_catalog.ruler_personalities.entries.values() {
            for &key in def.modifiers.keys() {
                include(key, |s| s.ruler_trait = true);
            }
        }
        for def in self.script_catalog.modifiers.values() {
            for &key in def.values.keys() {
                include(key, |s| s.timed = true);
            }
        }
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
        let rules = &self.age_rules;
        for &(key, _) in &rules.golden_era_modifiers {
            include(key, |s| s.age |= age::GOLDEN);
        }
        for &(key, _) in rules
            .definitions
            .iter()
            .flat_map(|a| &a.abilities)
            .flat_map(|a| &a.modifiers)
        {
            include(key, |s| s.age |= age::ABILITY);
        }
        for &(key, _) in rules
            .absolutism_modifiers
            .iter()
            .chain(&self.revolution.zeal_modifiers)
        {
            include(key, |s| s.age |= age::AUTHORITY);
        }
        for &(key, _) in &self.revolution.target_modifiers {
            include(key, |s| s.age |= age::TARGET);
        }
        for &(key, _) in self
            .disaster_rules
            .definitions
            .iter()
            .flat_map(|d| &d.modifiers)
        {
            include(key, |s| s.age |= age::DISASTER);
        }
        for &(key, _) in self
            .institution_rules
            .definitions
            .iter()
            .flat_map(|d| &d.bonus)
        {
            include(key, |s| s.institution = true);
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
        if let Some(catalog) = &self.advisors.catalog {
            for key in catalog.modifier_keys() {
                include(key, |s| s.advisor = true);
            }
        }
        let ideas = &self.idea_rules;
        let selected = self
            .idea_selector
            .iter()
            .flat_map(|s| s.definitions().values());
        for national in ideas.national.values().chain(selected) {
            for effect in &national.traditions {
                include(effect.key, |s| s.tradition = true);
            }
            for effect in national
                .ideas
                .iter()
                .chain([&national.ambition])
                .flat_map(|i| &i.effects)
            {
                include(effect.key, |s| s.idea = true);
            }
        }
        for effect in ideas
            .groups
            .values()
            .flat_map(|g| g.ideas.iter().chain([&g.bonus]))
            .flat_map(|i| &i.effects)
        {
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
            include(key, |s| s.politics |= political::GENERAL);
        }
        if rules.siege_goods_permille.is_some()
            || rules.devastation_goods_permille.is_some()
            || rules.prosperity_goods_permille.is_some()
        {
            include(GoodsProducedModifier, |s| s.land_goods = true);
        }
        for &key in rules.war_exhaustion_permille.keys() {
            include(key, |s| s.politics |= political::EXHAUSTION);
        }
        for &key in rules.overextension_modifiers.keys() {
            include(key, |s| s.politics |= political::OVEREXTENSION);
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

#[cfg(test)]
#[path = "../../tests/unit/world/sources.rs"]
mod tests;
