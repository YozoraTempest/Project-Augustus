// SPDX-License-Identifier: GPL-3.0-only

use super::{QueryError, QueryResponse, View};
use crate::{
    Command, World,
    rivalry::{Action, Term},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Default, Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RivalrySyncSnapshot {
    pub rivals: Vec<String>,
    pub embargoes: Vec<String>,
    pub power: u8,
    pub leader: bool,
    pub mana: bool,
}
#[derive(Default, Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RivalryView {
    pub own: RivalrySyncSnapshot,
    pub incoming: Vec<String>,
    pub ledger: BTreeMap<String, i64>,
    pub orders: Vec<Command>,
}
impl Command {
    pub fn rivalry_targets_visible(&self, known: impl Fn(&str) -> bool) -> bool {
        match self {
            Self::Rivalry { expected, .. } => {
                known(&expected.target.tag)
                    && !matches!(&expected.action,Action::Select{replace:Some(old)} if !known(&old.tag))
            }
            Self::ConcludeRivalryPeace { treaty, .. } => {
                known(&treaty.loser.tag) && !matches!(&treaty.term,Term::End(x) if !known(&x.tag))
            }
            _ => true,
        }
    }
}
impl World {
    pub fn rivalry_sync_snapshot(
        &self,
        a: &str,
        known: impl Fn(&str) -> bool,
    ) -> Option<RivalrySyncSnapshot> {
        if !known(a) {
            return None;
        }
        let power = self.power_projection(a);
        let r = self.rival_account(a);
        Some(RivalrySyncSnapshot {
            power,
            leader: power >= 25,
            mana: power >= 50,
            rivals: r
                .into_iter()
                .flat_map(|r| &r.slots)
                .filter(|s| known(&s.target.tag))
                .map(|s| s.target.tag.clone())
                .collect(),
            embargoes: r
                .into_iter()
                .flat_map(|r| &r.embargoes)
                .filter(|e| known(&e.to.tag))
                .map(|e| e.to.tag.clone())
                .collect(),
        })
    }
}
impl View<'_> {
    pub(super) fn rivalry_view(&self, target: Option<&str>) -> Result<QueryResponse, QueryError> {
        let a = self.actor()?;
        if self.viewer.observer() || self.humans.is_some_and(|h| !h.contains(&a)) {
            return Err(QueryError::NoCountry);
        }
        let w = self.world;
        let own = w
            .rivalry_sync_snapshot(a, |t| self.known(t))
            .ok_or(QueryError::NoCountry)?;
        let mut orders = vec![];
        if let Some(b) = target {
            if !self.known(b) {
                return Err(QueryError::UnavailableTarget);
            }
            for action in [
                Action::Embargo(!w.embargoes(a, b)),
                Action::Select { replace: None },
            ]
            .into_iter()
            .chain(own.rivals.iter().map(|old| Action::Select {
                replace: Some(w.country_instance(old)),
            })) {
                if let Some(expected) = w.quote_rivalry(a, b, action, self.date) {
                    orders.push(Command::Rivalry {
                        country: a.into(),
                        expected,
                    })
                }
            }
            if let Some(war) = w.war_between(a, b) {
                orders.extend(
                    w.rivalry_peace_actions(war.id(), a, b, self.date)
                        .into_iter()
                        .filter(|c| c.rivalry_targets_visible(|t| self.known(t))),
                );
            }
        }
        let incoming = w
            .country_tags()
            .filter(|t| self.known(t) && w.embargoes(t, a))
            .cloned()
            .collect();
        let ledger = w
            .rival_account(a)
            .map(|r| r.ledger.clone())
            .unwrap_or_default();
        Ok(QueryResponse::Rivalry(Box::new(RivalryView {
            own,
            incoming,
            ledger,
            orders,
        })))
    }
}
