// SPDX-License-Identifier: GPL-3.0-only

//! 报价保留在签发席位。客户端只回传动作和 expected，确认时使用服务端当前上下文。

use crate::{
    CourtPerson, World,
    query::{great_powers::Field, revolution::RevolutionQuote},
    revolution_types::{CountryInstance, RevolutionBlock as Block, RevolutionExpectation},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RevolutionOffer {
    EmbraceRevolutionQuote(Quote),
    ClaimRevolutionTargetQuote(Quote),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quote {
    expected: RevolutionExpectation,
    visible_version: u64,
    incumbent: Option<CountryInstance>,
    ruler: Option<CourtPerson>,
    heir: Option<CourtPerson>,
    details: RevolutionQuote,
}

impl World {
    pub fn quote_embrace_revolution(
        &self,
        expected: RevolutionExpectation,
        visible_version: u64,
    ) -> RevolutionOffer {
        RevolutionOffer::EmbraceRevolutionQuote(self.revolution_quote(
            expected,
            visible_version,
            |next, e| next.embrace_revolution(&e.actor.tag, e.date),
        ))
    }

    pub fn quote_claim_revolution_target(
        &self,
        expected: RevolutionExpectation,
        visible_version: u64,
    ) -> RevolutionOffer {
        RevolutionOffer::ClaimRevolutionTargetQuote(self.revolution_quote(
            expected,
            visible_version,
            |next, e| {
                let holder = next
                    .revolution_target()
                    .cloned()
                    .ok_or(Block::StaleTarget)?;
                next.claim_revolution_target(&holder, std::slice::from_ref(&e.actor), e.date)?;
                Ok(())
            },
        ))
    }

    fn revolution_quote(
        &self,
        expected: RevolutionExpectation,
        visible_version: u64,
        apply: impl FnOnce(&mut World, &RevolutionExpectation) -> Result<(), Block>,
    ) -> Quote {
        let tag = &expected.actor.tag;
        let before = self.country(tag);
        let mut candidate = self.clone();
        let result = if before.is_none() || self.revolution_instance(tag) != expected.actor {
            Err(Block::StaleCountry)
        } else if !self.revolution_enabled() {
            Err(Block::Unavailable)
        } else {
            apply(&mut candidate, &expected)
        };
        let mut details = RevolutionQuote {
            executable: result.is_ok(),
            blocked_by: Field::Known(result.err()),
            military_power_cost: Field::Unknown,
            military_power_balance: Field::Unknown,
            reform_changes: Field::Unknown,
            alliance_changes: Field::Unknown,
            consequences: Vec::new(),
            // 领域只公开是否冷却，不能拿最近一次普通换位日期冒充争夺日。
            cooldown_until: if result == Err(Block::ClaimCooldown) {
                Field::Unknown
            } else {
                Field::Known(None)
            },
            expected: result.is_ok().then(|| expected.clone()),
        };
        if result.is_ok() {
            let old = &self.countries[tag];
            let new = &candidate.countries[tag];
            details.military_power_balance = Field::Known(old.monarch_power.mil);
            details.military_power_cost =
                Field::Known(old.monarch_power.mil.saturating_sub(new.monarch_power.mil));
            let old_reforms = self
                .government(tag)
                .map(|g| g.selected_reforms())
                .unwrap_or_default();
            let new_reforms = candidate
                .government(tag)
                .map(|g| g.selected_reforms())
                .unwrap_or_default();
            let mut reforms = Vec::new();
            for (from, to, sign) in [
                (&old_reforms, &new_reforms, "-"),
                (&new_reforms, &old_reforms, "+"),
            ] {
                for key in from.iter().filter(|key| !to.contains(key)) {
                    reforms.push(format!("{sign}{key}"));
                }
            }
            details.reform_changes = Field::Known(reforms);
            let broken: Vec<_> = self
                .diplomacy()
                .allies_of(tag)
                .filter(|ally| !candidate.diplomacy().allied(tag, ally))
                .map(|ally| self.revolution_instance(ally))
                .collect();
            if !broken.is_empty() {
                details
                    .consequences
                    .push("revolution.break_alliances".into());
            }
            details.alliance_changes = Field::Known(broken);
            if old.monarch.is_some() && new.monarch.is_none() {
                details.consequences.push("revolution.execute_ruler".into());
            }
            if old.heir != new.heir {
                details
                    .consequences
                    .push("revolution.succession_changed".into());
            }
            if candidate.is_revolution_target(tag) {
                details.consequences.push("revolution.become_target".into());
            }
            details.consequences.push("revolution.irreversible".into());
        }
        Quote {
            ruler: before.and_then(|c| c.monarch.clone()),
            heir: before.and_then(|c| c.heir.clone()),
            incumbent: self.revolution_target().cloned(),
            expected,
            visible_version,
            details,
        }
    }
}

impl RevolutionOffer {
    fn parts(&self) -> (&'static str, &Quote) {
        match self {
            Self::EmbraceRevolutionQuote(q) => ("embrace", q),
            Self::ClaimRevolutionTargetQuote(q) => ("claim", q),
        }
    }

    /// 同一席位的已授权行动。盟约中任一成员不可见时只保留后果类别。
    pub fn project(
        &self,
        visible: impl Fn(&CountryInstance) -> bool,
    ) -> (&'static str, u64, RevolutionQuote) {
        let (action, quote) = self.parts();
        let mut view = quote.details.clone();
        if let Field::Known(changes) = &view.alliance_changes
            && !changes.iter().all(visible)
        {
            view.alliance_changes = Field::Hidden;
        }
        (action, quote.visible_version, view)
    }

    /// 返回可交给原事务执行的授权，多个争夺者仍可由调用方按同批合并。
    pub fn validate(
        &self,
        world: &World,
        action: &str,
        submitted: &RevolutionExpectation,
        current: &RevolutionExpectation,
        visible_version: u64,
    ) -> Result<(), Block> {
        let (kind, quote) = self.parts();
        quote.expected.validate(submitted)?;
        quote.expected.validate(current)?;
        if kind != action || visible_version != quote.visible_version {
            return Err(Block::StaleQuote);
        }
        if world.revolution_instance(&current.actor.tag) != current.actor {
            return Err(Block::StaleCountry);
        }
        if world.revolution_target() != quote.incumbent.as_ref() {
            return Err(Block::StaleTarget);
        }
        if let Field::Known(Some(reason)) = quote.details.blocked_by {
            return Err(reason);
        }
        let live = match self {
            Self::EmbraceRevolutionQuote(_) => {
                world.quote_embrace_revolution(current.clone(), visible_version)
            }
            Self::ClaimRevolutionTargetQuote(_) => {
                world.quote_claim_revolution_target(current.clone(), visible_version)
            }
        };
        if self != &live {
            return Err(Block::StaleQuote);
        }
        Ok(())
    }
}

#[cfg(test)]
mod f26_stale {
    use super::super::examples::*;
    use super::*;
    use crate::revolution_types::MilliPoints;

    fn seat() -> RevolutionExpectation {
        RevolutionExpectation {
            actor: country("FRA"),
            seat_generation: 2,
            date: date(),
            scenario_version: 3,
            action_sequence: 4,
            quote_token: 5,
        }
    }

    #[test]
    fn embrace_binds_seat_action_versions_and_actual_consequences() {
        let mut w = world();
        w.diplomacy.add_alliance("FRA", "BBB");
        for p in w.owned_state_provinces("FRA").collect::<Vec<_>>() {
            w.set_revolution_in_province(p, true, None);
        }
        let e = seat();
        let offer = w.quote_embrace_revolution(e.clone(), 8);
        let (action, _, view) = offer.project(|_| true);
        assert_eq!(action, "embrace");
        assert_eq!(view.military_power_balance, Field::Known(300));
        assert_eq!(view.alliance_changes, Field::Known(vec![country("BBB")]));
        assert_eq!(offer.project(|_| false).2.alliance_changes, Field::Hidden);
        assert!(
            view.consequences
                .iter()
                .any(|k| k == "revolution.execute_ruler")
        );
        assert!(w.diplomacy().allied("FRA", "BBB"));
        assert!(w.revolution_target().is_none());
        assert_eq!(offer.validate(&w, action, &e, &e, 8), Ok(()));
        let mut current = e.clone();
        current.seat_generation += 1;
        assert_eq!(
            offer.validate(&w, action, &e, &current, 8),
            Err(Block::StaleSeat)
        );
        current = e.clone();
        current.actor.generation += 1;
        assert_eq!(
            offer.validate(&w, action, &e, &current, 8),
            Err(Block::StaleCountry)
        );
        current = e.clone();
        current.date = date().checked_add_days(1).unwrap();
        assert_eq!(
            offer.validate(&w, action, &e, &current, 8),
            Err(Block::StaleQuote)
        );
        assert_eq!(
            offer.validate(&w, action, &e, &e, 9),
            Err(Block::StaleQuote)
        );
        w.countries.get_mut("FRA").unwrap().monarch_power.mil -= 1;
        assert_eq!(
            offer.validate(&w, action, &e, &e, 8),
            Err(Block::StaleQuote)
        );
    }

    #[test]
    fn claim_requires_its_own_action_and_original_incumbent() {
        let mut w = world();
        embrace(&mut w, "BBB");
        embrace(&mut w, "FRA");
        w.add_revolutionary_zeal("FRA", MilliPoints(25000));
        let e = seat();
        let offer = w.quote_claim_revolution_target(e.clone(), 8);
        assert_eq!(offer.project(|_| true).0, "claim");
        assert_eq!(offer.validate(&w, "claim", &e, &e, 8), Ok(()));
        assert_eq!(
            offer.validate(&w, "embrace", &e, &e, 8),
            Err(Block::StaleQuote)
        );
        w.claim_revolution_target(&country("BBB"), &[country("FRA")], date())
            .unwrap();
        assert_eq!(
            offer.validate(&w, "claim", &e, &e, 8),
            Err(Block::StaleTarget)
        );
    }
}
