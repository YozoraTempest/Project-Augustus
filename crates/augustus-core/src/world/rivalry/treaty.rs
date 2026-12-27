// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{CasusBelli, Command, MonarchPowerKind::*, PeaceError, PeaceTerms, War, WarSide};
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Term {
    Humiliate,
    ShowStrength,
    End(Id),
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Treaty {
    pub winner: Id,
    pub loser: Id,
    pub term: Term,
}
impl World {
    pub(in crate::world) fn rival_price(
        &self,
        war: &War,
        a: &str,
        b: &str,
        t: PeaceTerms<'_>,
        date: GameDate,
    ) -> Result<i64, PeaceError> {
        let invalid = PeaceError::InvalidRivalry;
        let dedicated = war.casus_belli() == CasusBelli::HumiliateRival;
        if (dedicated || war.casus_belli() == CasusBelli::TradeWar)
            && war.side_of(a) == Some(WarSide::Attacker)
            && (!t.provinces.is_empty()
                || !t.return_cores.is_empty()
                || !t.covert.is_empty()
                || t.independence
                || t.take_mandate
                || t.revolution.is_some())
        {
            return Err(invalid);
        }
        let Some(q) = t.rivalry else { return Ok(0) };
        if self.rivalry.rules.slots == 0
            || q.winner != self.country_instance(a)
            || q.loser != self.country_instance(b)
            || !self.active_instance(&q.winner)
            || !self.active_instance(&q.loser)
            || t.offer
            || !t.special_terms.is_empty()
            || !t.covert.is_empty()
            || t.revolution.is_some()
            || t.independence
            || t.take_mandate
            || !t.provinces.is_empty()
            || !t.return_cores.is_empty()
            || !t.annul_alliances.is_empty()
            || t.ducats_loans != 0
            || !((war.attacker() == a && war.defender() == b)
                || (!dedicated && war.attacker() == b && war.defender() == a))
        {
            return Err(invalid);
        }
        let rules = &self.rivalry.rules;
        match &q.term {
            Term::Humiliate if self.is_rival(a, b) => Ok(rules.humiliation_cost),
            Term::ShowStrength if dedicated && self.is_rival(a, b) => Ok(100000),
            Term::End(x)
                if self.active_instance(x)
                    && self.is_rival(b, &x.tag)
                    && date.checked_add_months(12 * rules.forced_years).is_some() =>
            {
                Ok(rules.end_cost)
            }
            _ => Err(invalid),
        }
    }
    pub(in crate::world) fn humiliate_rival(&mut self, a: &str, b: &str, date: GameDate) {
        self.script_country_change(
            a,
            &crate::script::EffectStmt::SetCountryFlag("humiliated_rival".into()),
            date,
        );
        self.rival_event(a, "humiliated_rival");
        self.rival_event(b, "humiliated_by_rival");
    }

    pub(in crate::world) fn apply_rival_treaty(&mut self, t: &Treaty, date: GameDate) {
        let (a, b) = (&t.winner.tag, &t.loser.tag);
        let r = self.rivalry.rules.clone();
        match &t.term {
            Term::End(x) => self.force_end_rivalry_until(
                b,
                &x.tag,
                date.checked_add_months(12 * r.forced_years).unwrap(),
            ),
            Term::Humiliate => self.humiliate_rival(a, b, date),
            Term::ShowStrength => {
                for k in [Adm, Dip, Mil] {
                    self.country_mut(a).unwrap().monarch_power.gain(k, r.gain);
                }
                self.country_mut(b)
                    .unwrap()
                    .add_prestige_milli(-1000 * r.hit);
                self.change_log.country(D::MONARCH_PWR, a);
                self.mark_rivals(b);
            }
        }
    }
    pub fn rivalry_peace_actions(&self, id: u32, a: &str, b: &str, date: GameDate) -> Vec<Command> {
        [Term::ShowStrength, Term::Humiliate]
            .into_iter()
            .chain(
                self.rival_account(b)
                    .into_iter()
                    .flat_map(|r| r.slots.iter().map(|s| Term::End(s.target.clone()))),
            )
            .filter_map(|term| {
                let treaty = Treaty {
                    winner: self.country_instance(a),
                    loser: self.country_instance(b),
                    term,
                };
                let q = self
                    .quote_peace_treaty_in_war(
                        id,
                        a,
                        b,
                        PeaceTerms {
                            rivalry: Some(&treaty),
                            ..Default::default()
                        },
                        date,
                    )
                    .ok()?;
                q.accepted.then(|| Command::ConcludeRivalryPeace {
                    proposer: a.into(),
                    war_id: id,
                    treaty,
                    date,
                })
            })
            .collect()
    }
}
