// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    ModifierAccumulator, ModifierEntry, ModifierKey, ModifierScope, ModifierSource, ModifierValue,
    Money, World,
};

impl World {
    /// Script scope is the inviting country. Historical alliances can predate
    /// the one-province admission rule and are loaded separately.
    pub fn join_trade_league(&mut self, leader: &str, member: &str) -> bool {
        if self.shadow_target.is_some()
            || !self.is_playable_country(leader)
            || self.owned_land_provinces(member).count() != 1
            || self.diplomacy.subject(member).is_some()
            || self.diplomacy.trade_league_leader(member).is_some()
            || (self.diplomacy.trade_league_leader(leader).is_none()
                && self.has_attribute(leader, "can_form_trade_league") != Some(true))
            || !self
                .diplomacy
                .add_opening_trade_league_member(leader, member)
        {
            return false;
        }
        self.league_changed(leader);
        self.league_changed(member);
        true
    }

    pub fn leave_trade_league(&mut self, tag: &str) -> bool {
        if self.shadow_target.is_some() || self.diplomacy.trade_league_leader(tag).is_none() {
            return false;
        }
        let affected: Vec<_> = self
            .diplomacy
            .trade_league_defenders(tag)
            .map(str::to_owned)
            .collect();
        self.diplomacy.leave_trade_league(tag);
        for other in affected {
            self.league_changed(&other);
        }
        self.league_changed(tag);
        true
    }

    pub(in crate::world) fn reconcile_league_land(&mut self, tag: &str) {
        if let Some(leader) = self.diplomacy.trade_league_leader(tag) {
            let count = self.owned_land_provinces(tag).count();
            if count == 0 || (tag != leader && count > 1) {
                self.leave_trade_league(tag);
            }
        }
    }

    fn league_changed(&mut self, tag: &str) {
        use crate::DirtyDomains as D;
        self.reconcile_sailors(tag);
        self.change_log.country(
            D::DIPLOMACY
                | D::MODIFIERS
                | D::TRADE
                | D::MILITARY
                | D::MANPOWER
                | D::PROVINCE_ECO
                | D::GOVERNMENT_MECHANICS,
            tag,
        );
    }

    pub(in crate::world) fn collect_league_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        out: &mut ModifierAccumulator,
    ) {
        let rules = &self.economy_rules;
        let (source, value) = if let Some(leader) = self.diplomacy.trade_league_leaders.get(tag) {
            let Some(&value) = rules.league_member.get(&key) else {
                return;
            };
            (
                ModifierSource::TradeLeagueMember {
                    leader: leader.clone(),
                },
                value,
            )
        } else {
            let Some(&base) = rules.league_leader.get(&key) else {
                return;
            };
            let members = self.diplomacy.trade_league_members(tag).count();
            if members == 0 {
                return;
            }
            let value = match base {
                ModifierValue::Flat(n) => ModifierValue::Flat(n * Money::from(members)),
                ModifierValue::Permille(n) => {
                    ModifierValue::Permille(n.saturating_mul(members as i64))
                }
            };
            (ModifierSource::TradeLeagueLeader { members }, value)
        };
        out.push(ModifierEntry {
            scope: ModifierScope::Country,
            source,
            value,
        });
    }

    pub(in crate::world) fn collect_league_goods(
        &self,
        id: u32,
        owner: &str,
        out: &mut ModifierAccumulator,
    ) {
        let rate = self.economy_rules.league_goods_permille;
        if rate == 0 || self.colonies.active_colonies.contains_key(&id) {
            return;
        }
        let Some(leader) = self.diplomacy.trade_league_leaders.get(owner) else {
            return;
        };
        if self.has_attribute(leader, "is_merchant_republic") != Some(true) {
            return;
        }
        // Only read power, never node value (which itself needs goods produced).
        let Some((share, _)) = self.node_power(id, leader) else {
            return;
        };
        let amount = (i128::from(rate) * i128::from(share) / 1000) as i64;
        if amount != 0 {
            out.push(ModifierEntry {
                scope: ModifierScope::Province,
                source: ModifierSource::TradeLeagueMember {
                    leader: leader.clone(),
                },
                value: ModifierValue::Permille(amount),
            });
        }
    }
}
