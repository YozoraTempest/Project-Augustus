// SPDX-License-Identifier: GPL-3.0-only
use crate::revolution::{
    coverage::{Administration, LandFact},
    treaty::*,
    war::*,
};
use crate::revolution_types::Progress;
use crate::{
    CasusBelli, Command, DirtyDomains as D, GameDate, MonarchPowerKind as Power, PeaceError,
    PeaceTerms, War, World, query::OwnedPeaceTerms,
};
use PeaceError::InvalidRevolutionTreaty as Invalid;

impl World {
    pub(in crate::world) fn belligerent(&self, tag: &str) -> Belligerent {
        Belligerent {
            country: self.revolution_instance(tag),
            revolutionary: self.is_revolutionary(tag) == Some(true),
            revision: self
                .revolution
                .history
                .action_sequences
                .get(tag)
                .copied()
                .unwrap_or_default(),
        }
    }
    pub(super) fn price_revolution(
        &self,
        war: &War,
        actor: &str,
        target: &str,
        terms: PeaceTerms<'_>,
        other: i64,
    ) -> Result<Option<TermQuote>, PeaceError> {
        let CasusBelli::Revolution(cb) = war.casus_belli() else {
            return if terms.revolution.is_some() {
                Err(Invalid)
            } else {
                Ok(None)
            };
        };
        if terms.revolution.is_none() {
            if !terms.provinces.is_empty() && cb == RevolutionCb::Crush {
                return Err(Invalid);
            }
            return Ok(None);
        }
        if !self.revolution_enabled() || !terms.covert.is_empty() {
            return Err(Invalid);
        }
        let attacker = self.belligerent(war.attacker());
        let defender = self.belligerent(war.defender());
        let active = RevolutionWar {
            war_id: war.id(),
            cb,
            attacker: attacker.country.clone(),
            defender: defender.country.clone(),
        };
        let leaders = Leaders {
            attacker: &attacker,
            defender: &defender,
        };
        let payer = if terms.offer { actor } else { target };
        let owner = self.revolution_instance(payer);
        let land = self
            .owned_land_provinces(payer)
            .filter(|id| {
                !terms.provinces.contains(id) && !terms.return_cores.iter().any(|(p, _)| p == id)
            })
            .map(|id| {
                (
                    id,
                    LandFact {
                        owner: owner.clone(),
                        development: self.provinces[&id].development.total().unwrap_or_default(),
                        progress: self.revolution_progress(id),
                        administration: Administration::Unknown,
                    },
                )
            })
            .collect();
        let context = TreatyContext {
            active_war: Some(&active),
            leaders,
            revolution_target: self.revolution_target(),
            land: &land,
        };
        let proposal = Proposal {
            proposer: &self.revolution_instance(actor),
            opponent: &self.revolution_instance(target),
            terms,
            revolution: terms.revolution,
            white_peace: false,
            is_make_subject: false,
            other_cost_milli: other,
        };
        let rules = TreatyRules {
            total_cap_milli: self.peace_cost_cap_milli(),
            ..Default::default()
        };
        Ok(context
            .quote(proposal, &rules)
            .map_err(|_| Invalid)?
            .revolution)
    }
    pub(super) fn apply_revolution_term(
        &mut self,
        recipient: &str,
        payer: &str,
        q: TermQuote,
        date: GameDate,
    ) -> Result<(), PeaceError> {
        match q.effect {
            Effect::SetProgress { provinces, value } => {
                for id in provinces {
                    if self.province_owner(id).is_none_or(|c| c.tag() != payer)
                        || !self.set_revolution_in_province(id, value == Progress::COMPLETE, None)
                    {
                        return Err(Invalid);
                    }
                }
            }
            Effect::Dismantle { .. } => self
                .dismantle_revolution(payer, date)
                .map_err(|_| Invalid)?,
        }
        for (tag, delta) in [(recipient, q.beneficiary_power), (payer, q.subject_power)] {
            let pool = &mut self.countries.get_mut(tag).ok_or(Invalid)?.monarch_power;
            for (kind, n) in [Power::Adm, Power::Dip, Power::Mil].into_iter().zip(delta) {
                if n > 0 {
                    pool.gain(kind, n as u32)
                } else {
                    let p = pool.points_mut(kind);
                    *p = p.saturating_sub(n.unsigned_abs() as u32);
                }
            }
            self.change_log.country(D::MONARCH_PWR | D::REVOLUTION, tag);
        }
        Ok(())
    }
    pub fn revolution_peace_actions(
        &self,
        id: u32,
        actor: &str,
        target: &str,
        offer: bool,
        date: GameDate,
    ) -> Vec<Command> {
        let Some(war) = self.war(id) else {
            return vec![];
        };
        let CasusBelli::Revolution(cb) = war.casus_belli() else {
            return vec![];
        };
        let Some(side) = war.side_of(if offer { target } else { actor }) else {
            return vec![];
        };
        cb.terms(side)
            .iter()
            .filter_map(|term| {
                let terms = OwnedPeaceTerms {
                    offer,
                    revolution: Some(*term),
                    ..Default::default()
                };
                let q = self
                    .quote_peace_treaty_in_war(id, actor, target, terms.as_terms(), date)
                    .ok()?;
                Some(Command::ConcludeRevolutionPeace {
                    proposer: actor.into(),
                    target: target.into(),
                    war_id: id,
                    terms: Box::new(terms),
                    date,
                    cost_milli: q.cost_milli,
                })
            })
            .collect()
    }
}
