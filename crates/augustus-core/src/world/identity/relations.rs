// SPDX-License-Identifier: GPL-3.0-only
use super::Move;
use crate::{
    DiplomatTask, DirtyDomains, World,
    espionage::{CovertEffect, NetworkKey},
};
use std::collections::{BTreeMap, BTreeSet};
type Pair = (String, String);
impl Move<'_> {
    fn edge(&self, (mut a, mut b): Pair) -> Option<Pair> {
        if a == self.new.tag || b == self.new.tag {
            return None;
        }
        self.tag(&mut a);
        self.tag(&mut b);
        Some((a, b))
    }
    fn edges(&self, set: &mut BTreeSet<Pair>, symmetric: bool) {
        *set = std::mem::take(set)
            .into_iter()
            .filter_map(|p| {
                let (a, b) = self.edge(p)?;
                Some(if symmetric && a > b { (b, a) } else { (a, b) })
            })
            .collect()
    }
    fn directed<T>(&self, map: &mut BTreeMap<Pair, T>) {
        *map = std::mem::take(map)
            .into_iter()
            .filter_map(|(p, v)| Some((self.edge(p)?, v)))
            .collect()
    }
    fn symmetric<T>(&self, map: &mut BTreeMap<Pair, T>, mut update: impl FnMut(&mut T, bool)) {
        *map = std::mem::take(map)
            .into_iter()
            .filter_map(|(p, mut v)| {
                let (a, b) = self.edge(p)?;
                update(&mut v, a > b);
                Some((if a > b { (b, a) } else { (a, b) }, v))
            })
            .collect()
    }
    pub(super) fn networks<T>(&self, map: &mut BTreeMap<NetworkKey, T>) {
        *map = std::mem::take(map)
            .into_iter()
            .filter_map(|(k, v)| {
                let (actor, host) = self.edge((k.actor, k.host))?;
                Some((NetworkKey { actor, host }, v))
            })
            .collect()
    }
}
impl World {
    pub(super) fn migrate_relations(&mut self, m: &Move) {
        let d = &mut *self.diplomacy;
        m.edges(&mut d.alliances, true);
        m.edges(&mut d.guarantees, false);
        m.directed(&mut d.favors_milli);
        m.directed(&mut d.scripted_trust_milli);
        m.account(&mut d.knowledge_sharing);
        d.knowledge_sharing.retain(|_, row| row.sender != m.new.tag);
        for row in d.knowledge_sharing.values_mut() {
            m.tag(&mut row.sender);
        }
        m.account(&mut d.trade_league_leaders);
        d.trade_league_leaders
            .retain(|_, owner| owner != &m.new.tag);
        for owner in d.trade_league_leaders.values_mut() {
            m.tag(owner);
        }
        d.diplomatic_offers
            .retain(|_, offer| offer.actor != m.new.tag && offer.target != m.new.tag);
        for offer in d.diplomatic_offers.values_mut() {
            m.tag(&mut offer.actor);
            m.tag(&mut offer.target);
        }
        m.edges(&mut d.military_access, false);
        m.edges(&mut d.historical_friends, false);
        m.edges(&mut d.historical_rivals, false);
        m.symmetric(&mut d.alliance_cooldowns, |_, _| {});
        m.directed(&mut d.opinions);
        m.directed(&mut d.rivals);
        m.directed(&mut d.rival_bans);
        m.directed(&mut d.insult_cbs);
        m.directed(&mut d.insult_opinion_expirations);
        m.directed(&mut d.tributary_trust);
        m.directed(&mut self.improve_relation_bonuses);
        m.account(&mut d.claims);
        m.account(&mut d.permanent_claims);
        m.account(&mut d.coalitions);
        for members in d.coalitions.values_mut() {
            m.set(members)
        }
        // 先按迁移前的宗属关系结清被替换国的煽动，迁入国的行动随后随身份改号。
        self.espionage.operations.retain(|_, o| {
            if o.actor == m.new.tag {
                if let CovertEffect::Agitation { amount, .. } = &o.effect
                    && *amount > 0
                    && let Some(tie) = d.subjects.get_mut(&o.target)
                    && tie.overlord == o.host
                {
                    tie.adjust_liberty_delta(-i16::from(*amount));
                    self.change_log.country(DirtyDomains::DIPLOMACY, &o.target);
                }
                return false;
            }
            o.target != m.new.tag
                && o.host != m.new.tag
                && !matches!(&o.effect, CovertEffect::Claims { beneficiary, .. } if beneficiary == &m.new.tag)
        });
        m.account(&mut d.subjects);
        d.subjects.retain(|_, s| s.overlord != m.new.tag);
        for s in d.subjects.values_mut() {
            m.tag(&mut s.overlord)
        }
        m.account(&mut d.annexations);
        d.annexations.retain(|_, s| s.overlord != m.new.tag);
        for s in d.annexations.values_mut() {
            m.tag(&mut s.overlord)
        }
        m.account(&mut d.annexed_subject_penalties);
        m.account(&mut d.tributary_overlords);
        d.tributary_overlords.retain(|_, s| s != &m.new.tag);
        for t in d.tributary_overlords.values_mut() {
            m.tag(t)
        }
        d.tributary_offers
            .retain(|o| o.actor != m.new.tag && o.target != m.new.tag);
        for o in &mut d.tributary_offers {
            m.tag(&mut o.actor);
            m.tag(&mut o.target)
        }
        m.account(&mut d.diplomats);
        for p in d.diplomats.values_mut() {
            for task in &mut p.tasks {
                match task {
                    DiplomatTask::AnnexingSubject { subject: t }
                    | DiplomatTask::ImprovingRelations { target: t }
                    | DiplomatTask::FabricatingClaim {
                        target_country: t, ..
                    } => {
                        if t == &m.new.tag {
                            *task = DiplomatTask::Idle
                        } else {
                            m.tag(t)
                        }
                    }
                    _ => {}
                }
            }
            p.spy_tasks.retain(|_, s| s.target != m.new.tag);
            for s in p.spy_tasks.values_mut() {
                m.tag(&mut s.target)
            }
        }
        let s = &mut d.succession;
        m.symmetric(&mut s.marriages, |marriage, flip| {
            m.tag(&mut marriage.proposer);
            if flip {
                marriage.monarchs.swap(0, 1)
            }
        });
        m.directed(&mut s.claims);
        m.directed(&mut s.trust);
        m.directed(&mut s.restoration);
        m.set(&mut s.weak_heirs);
        m.account(&mut s.pending);
        for dispute in s.pending.values_mut().chain(s.wars.values_mut()) {
            dispute.migrate(m)
        }
        self.court.migrate(m);
        let e = &mut *self.espionage;
        m.account(&mut e.revisions);
        m.account(&mut e.privileges);
        m.networks(&mut e.modifiers);
        m.networks(&mut e.networks);
        for o in e.operations.values_mut() {
            m.tag(&mut o.actor);
            m.tag(&mut o.target);
            m.tag(&mut o.host);
            if let CovertEffect::Claims { beneficiary, .. } = &mut o.effect {
                m.tag(beneficiary)
            }
        }
        m.instances(&mut self.rivalry.accounts);
        for a in self.rivalry.accounts.values_mut() {
            for s in &mut a.slots {
                m.instance(&mut s.target)
            }
            for (t, _) in &mut a.forced {
                m.instance(t)
            }
            for x in &mut a.embargoes {
                m.instance(&mut x.from);
                m.instance(&mut x.to)
            }
        }
        self.great_powers.migrate(m);
    }
}
