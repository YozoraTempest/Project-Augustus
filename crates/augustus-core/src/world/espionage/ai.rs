// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    EventSink, GameDate, World,
    espionage::{CovertKind as K, CovertOrder, CovertSelection as S, NetworkKey},
};
use std::collections::BTreeSet;

impl World {
    /// The caller passes the same roster as the other monthly AI systems. None disables orders.
    pub fn plan_covert_ai(
        &self,
        actor: &str,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Option<CovertOrder> {
        if humans?.contains(&actor) {
            return None;
        }
        let sight = self.visibility_for(Some(actor));
        let mut choices = BTreeSet::new();
        // War participants are public, but postings still require an explored contact.
        for war in self.wars_of(actor) {
            for enemy in war.participants(war.side_of(actor)?.opposite()).keys() {
                if !self
                    .owned_land_provinces(enemy)
                    .any(|p| sight[p as usize] > 0)
                {
                    continue;
                }
                choices.insert((
                    std::cmp::Reverse(30),
                    enemy.clone(),
                    K::StartNetwork,
                    S::None,
                ));
                choices.insert((
                    std::cmp::Reverse(25),
                    enemy.clone(),
                    K::StartCounterespionage,
                    S::None,
                ));
            }
        }
        for (key, network) in self
            .espionage
            .networks
            .range(NetworkKey::new(actor, "")..)
            .take_while(|(k, _)| k.actor == actor)
        {
            if network.balance_milli == 0 {
                continue;
            }
            let host = &key.host;
            let visible = |tag: &str| {
                self.owned_land_provinces(tag)
                    .any(|p| sight.get(p as usize).is_some_and(|&v| v > 0))
            };
            if !visible(host) {
                continue;
            }
            let war = self.at_war(actor, host);
            let mut add = |priority: i32, target: &str, k: K, s: S| {
                choices.insert((std::cmp::Reverse(priority), target.to_owned(), k, s));
            };
            if network.balance_milli == crate::espionage::MAX_NETWORK_MILLI {
                add(35, host, K::RecallNetwork, S::None);
            }
            if war {
                add(100, host, K::InfiltrateAdministration, S::None);
            }
            for p in self
                .owned_land_provinces(host)
                .filter(|&p| sight[p as usize] > 0)
            {
                if self.claimable(actor, host, p, &sight) {
                    add(
                        85,
                        host,
                        K::FabricateClaim,
                        S::Province {
                            province: p,
                            beneficiary: actor.into(),
                        },
                    );
                    if let Some(area) = self.script_geography.get(&p).and_then(|g| g.area.as_ref())
                    {
                        add(
                            90,
                            host,
                            K::ClaimState,
                            S::Area {
                                area: area.clone(),
                                beneficiary: actor.into(),
                            },
                        );
                    }
                }
                if let Some(region) = self
                    .script_geography
                    .get(&p)
                    .and_then(|g| g.region.as_ref())
                {
                    add(50, host, K::StealMaps, S::Region(region.clone()));
                }
            }
            for (tag, tie) in &self.diplomacy.subjects {
                if tie.overlord == *host && visible(tag) {
                    add(65, tag, K::AgitateForLiberty, S::None);
                }
            }
            for node in self.countries[actor].merchants.keys() {
                add(55, host, K::JustifyTradeConflict, S::Node(node.clone()));
            }
            for (id, f) in &self.rebels.factions {
                if f.owner_country == *host
                    && f.provinces
                        .iter()
                        .any(|&p| sight.get(p as usize) == Some(&2))
                {
                    add(60, host, K::SupportRebels, S::Faction(*id));
                }
            }
            for id in self.espionage.scripts.keys() {
                if self.covert_ai_script(id, key, host, date) {
                    add(80, host, K::Scripted(id.clone()), S::None);
                }
            }
            for kind in [
                K::SabotageRecruitment,
                K::CorruptOfficials,
                K::SabotageReputation,
                K::SlanderMerchants,
                K::SowDiscontent,
            ] {
                add(if war { 70 } else { 40 }, host, kind, S::None);
            }
        }
        let mut best = None;
        let mut score = 0;
        for (std::cmp::Reverse(priority), target, kind, selection) in choices {
            if priority <= score {
                break;
            }
            let Ok(order) =
                self.quote_visible_covert(actor, &target, kind, selection, date, &sight)
            else {
                continue;
            };
            let host = &order.expected.host;
            let balance = i64::from(order.expected.network.balance_milli).max(1);
            let research = crate::TECHNOLOGY_BRANCHES
                .into_iter()
                .filter_map(|b| self.study_technology(actor, b))
                .filter(|(tag, _)| *tag == host)
                .map(|(_, discount)| discount)
                .max()
                .unwrap_or_default();
            let siege = if self.at_war(actor, host) {
                self.spy_siege_bonus(actor, host)
            } else {
                0
            };
            let expansion = (100_000_000 - self.spy_ae_factor(actor, host)) as i64 / 100_000;
            let loss =
                (research + siege + expansion) * i64::from(order.quote().network_milli) / balance;
            let value = priority - (loss / 10) as i32;
            if value > score {
                score = value;
                best = Some(order);
            }
        }
        best
    }

    pub(in crate::world) fn run_covert_ai(
        &mut self,
        date: GameDate,
        humans: &[&str],
        mut sink: Option<&mut EventSink>,
    ) {
        let mut actors: BTreeSet<_> = self
            .espionage
            .networks
            .keys()
            .map(|k| k.actor.clone())
            .collect();
        // Enabling an effective catalog also enables proactive wartime postings.
        if !self.espionage.scripts.is_empty() {
            actors.extend(self.war_state.by_country.keys().cloned());
        }
        for actor in actors {
            if let Some(order) = self.plan_covert_ai(&actor, date, Some(humans)) {
                let _ = self.execute_covert(&actor, &order, date, sink.as_deref_mut());
            }
        }
    }
}
