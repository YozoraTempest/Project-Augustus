// SPDX-License-Identifier: GPL-3.0-only
use super::{
    break_alliance::{BreakOutcome, BreakQuote, Demand},
    influence_debt::*,
};
use crate::{DirtyDomains as D, GameDate, OpinionModifier, OpinionModifierKind, World};

impl World {
    pub fn great_power_actions(
        &self,
        actor: &str,
        target: &str,
        date: GameDate,
        known: impl Fn(&str) -> bool,
    ) -> Vec<crate::Command> {
        use crate::Command::*;
        let mut commands = vec![];
        if !known(target) || self.is_great_power(actor) != Some(true) {
            return commands;
        }
        if let Ok(q) = self.debt_offer(actor, target, date) {
            commands.push(GreatPowerTakeOnDebt {
                country: actor.into(),
                expected: Box::new(q),
            })
        }
        if let Ok(q) = self.influence_offer(actor, target, date) {
            commands.push(GreatPowerInfluenceNation {
                country: actor.into(),
                expected: Box::new(q),
            })
        }
        for ally in self.diplomacy.allies_of(target).filter(|t| known(t)) {
            if let Ok(q) = self.break_offer(actor, target, ally, date) {
                commands.push(GreatPowerBreakAlliance {
                    country: actor.into(),
                    expected: Box::new(q),
                })
            }
        }
        for war in self.wars_of(target) {
            if let Ok(q) = self.quote_intervene_in_war(actor, target, war.id(), date)
                && q.joining
                    .participants
                    .keys()
                    .chain(q.opposing.participants.keys())
                    .chain(q.reinforcements.keys())
                    .all(|c| known(&c.tag))
            {
                commands.push(GreatPowerInterveneInWar {
                    country: actor.into(),
                    expected: Box::new(q),
                })
            }
        }
        commands
    }

    pub fn debt_offer(
        &self,
        actor: &str,
        target: &str,
        date: GameDate,
    ) -> Result<DebtQuote, ActionError> {
        self.quote_take_on_debt(actor, target, date, DebtTerms::default())
    }
    pub fn influence_offer(
        &self,
        actor: &str,
        target: &str,
        date: GameDate,
    ) -> Result<InfluenceQuote, ActionError> {
        self.great_powers.influences.quote_influence_nation(
            self,
            actor,
            target,
            date,
            InfluenceRules::default(),
        )
    }
    fn demand(&self, actor: &str, target: &str, ally: &str) -> Demand {
        let regard = |tag| self.opinion_milli(target, tag).unwrap_or_default() / 1000;
        Demand::GreatPower {
            alliance_version: self.great_powers.alliance_version,
            acceptance: regard(actor) - regard(ally)
                + self.country(actor).map_or(0, |c| c.prestige_milli / 1000),
        }
    }
    pub fn break_offer(
        &self,
        actor: &str,
        target: &str,
        ally: &str,
        date: GameDate,
    ) -> Result<BreakQuote, ActionError> {
        self.quote_break_alliance(actor, target, ally, date, self.demand(actor, target, ally))
    }
    fn power_relation(
        &mut self,
        observer: &crate::revolution_types::CountryInstance,
        m: &Mission,
        gain: RelationGain,
    ) {
        self.diplomacy.add_opinion_modifier(
            &observer.tag,
            &m.actor.tag,
            OpinionModifier {
                kind: OpinionModifierKind::GreatPower,
                value_milli: gain.opinion * 1000,
                yearly_decay_milli: 1000,
                max_abs_milli: 200000,
            },
        );
        let trust = self
            .great_powers
            .influences
            .trust
            .entry((observer.clone(), m.actor.clone()))
            .or_default();
        *trust = (*trust + gain.trust).clamp(-100, 100);
        self.change_log.country(D::DIPLOMACY, &observer.tag);
    }
    pub(crate) fn pay_power_debt(
        &mut self,
        q: &DebtQuote,
        date: GameDate,
    ) -> Result<(), ActionError> {
        self.take_on_debt(q, date, DebtTerms::default())?;
        self.power_relation(&q.mission.target, &q.mission, q.gain);
        Ok(())
    }
    pub(crate) fn pay_power_influence(
        &mut self,
        q: &InfluenceQuote,
        date: GameDate,
    ) -> Result<(), ActionError> {
        let mut effects = self.great_powers.influences.clone();
        effects.influence_nation(self, q, date, InfluenceRules::default())?;
        self.great_powers.influences = effects;
        self.power_relation(&q.mission.target, &q.mission, q.rules.gain);
        Ok(())
    }
    pub(crate) fn settle_influences(&mut self, date: GameDate) {
        if !self.great_powers_enabled() {
            return;
        }
        let mut effects = std::mem::take(&mut self.great_powers.influences);
        effects.settle_month(self, date);
        self.great_powers.influences = effects;
    }
    pub(crate) fn demand_break(
        &mut self,
        q: &BreakQuote,
        date: GameDate,
    ) -> Result<(), ActionError> {
        let m = &q.mission;
        let actor = &m.actor.tag;
        let target = &m.target.tag;
        let outcome = self.break_alliance(q, date, self.demand(actor, target, &q.ally.tag))?;
        self.dispatch_power_diplomat(m);
        match outcome {
            BreakOutcome::Refused { prestige_milli, .. } => {
                let c = self.countries.get_mut(actor).unwrap();
                c.prestige_milli = (c.prestige_milli + prestige_milli).max(-100000);
            }
            BreakOutcome::Accepted {
                opinion_each,
                target_trust,
                truce,
                forced_break_cb: [claimant, against],
                ..
            } => {
                self.annul_power_alliance(target, &q.ally.tag);
                self.settle_armies_after_passage_loss([target.as_str(), q.ally.tag.as_str()], date);
                self.great_powers
                    .influences
                    .forced_break
                    .insert((claimant, against), truce.until());
                self.upsert_truce(actor, target, truce.until());
                self.power_relation(
                    &m.target,
                    m,
                    RelationGain {
                        opinion: opinion_each,
                        trust: target_trust,
                    },
                );
                self.power_relation(
                    &q.ally,
                    m,
                    RelationGain {
                        opinion: opinion_each,
                        trust: 0,
                    },
                );
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod integration {
    use super::super::influence_debt::examples::*;
    use crate::{CasusBelli, Command, OpeningWarSpec, WarSide};
    #[test]
    fn f43_debt_binds_loan_set_and_credits_the_debtor() {
        let mut w = world();
        w.take_loan("EEE", date()).unwrap();
        let cmd = |w: &crate::World| Command::GreatPowerTakeOnDebt {
            country: "AAA".into(),
            expected: Box::new(w.debt_offer("AAA", "EEE", date()).unwrap()),
        };
        let stale = cmd(&w);
        let extra = w.take_loan("EEE", date()).unwrap();
        w.repay_loan("EEE", extra).unwrap();
        assert!(w.execute(stale, date()).is_err());
        let previous = w.opinion_milli("EEE", "AAA").unwrap();
        w.execute(cmd(&w), date()).unwrap();
        assert!(w.country("EEE").unwrap().finances.loans().is_empty());
        assert!(w.opinion_milli("EEE", "AAA").unwrap() > previous);
    }
    #[test]
    fn f44_break_only_dissolves_the_confirmed_alliance() {
        let mut w = world();
        w.country_mut("AAA").unwrap().prestige_milli = 100000;
        w.diplomacy.add_alliance("EEE", "FFF");
        w.diplomacy.add_alliance("EEE", "AAA");
        let q = w.break_offer("AAA", "EEE", "FFF", date()).unwrap();
        assert!(q.acceptance > 0);
        w.execute(
            Command::GreatPowerBreakAlliance {
                country: "AAA".into(),
                expected: Box::new(q),
            },
            date(),
        )
        .unwrap();
        assert!(!w.diplomacy.allied("EEE", "FFF"));
        assert!(w.diplomacy.allied("AAA", "EEE"));
        assert!(w.truce_between("AAA", "EEE").is_some());
        assert!(
            w.available_casus_belli("FFF", "AAA")
                .contains(&CasusBelli::ForcedBreakAlliance)
        );
        assert!(
            !w.available_casus_belli("EEE", "AAA")
                .contains(&CasusBelli::ForcedBreakAlliance)
        );
        let history =
            serde_json::from_value(serde_json::to_value(w.capture_great_powers()).unwrap())
                .unwrap();
        w.restore_great_powers(date(), history).unwrap();
        assert!(
            w.available_casus_belli("FFF", "AAA")
                .contains(&CasusBelli::ForcedBreakAlliance)
        );
        w.settle_influences(date().checked_add_months(120).unwrap());
        assert!(
            !w.available_casus_belli("FFF", "AAA")
                .contains(&CasusBelli::ForcedBreakAlliance)
        );
    }
    #[test]
    fn f45_intervene_preserves_identity_and_leader() {
        let mut w = world().with_opening_wars(
            vec![OpeningWarSpec {
                started_on: date(),
                casus_belli: CasusBelli::NoCb,
                attackers: vec![("BBB".into(), date()), ("CCC".into(), date())],
                defenders: vec![("DDD".into(), date()), ("EEE".into(), date())],
            }],
            vec![],
        );
        assert!(w.quote_intervene_in_war("AAA", "BBB", 1, date()).is_err());
        let cmd = w
            .great_power_actions("AAA", "DDD", date(), |_| true)
            .into_iter()
            .find(|c| matches!(c, Command::GreatPowerInterveneInWar { .. }))
            .unwrap();
        w.execute(cmd.clone(), date()).unwrap();
        assert!(w.at_war("AAA", "BBB") && w.war_allies("AAA", "DDD"));
        assert_eq!(w.war_leader(1, WarSide::Defender), Some("DDD"));
        assert!(w.execute(cmd, date()).is_err());
    }
}
