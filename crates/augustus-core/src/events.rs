// SPDX-License-Identifier: GPL-3.0-only

//! Bounded, session-owned observations of completed simulation transitions.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::{GameDate, Money, UnitKind};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SimulationEvent {
    pub seq: u64,
    pub date: GameDate,
    pub kind: EventKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EventKind {
    AllianceFormed {
        actor: String,
        target: String,
    },
    AllianceBroken {
        actor: String,
        target: String,
    },
    MilitaryAccessGranted {
        grantee: String,
        grantor: String,
    },
    MilitaryAccessCanceled {
        grantee: String,
        grantor: String,
    },
    SubjectChanged {
        overlord: String,
        subject: String,
        kind: Option<crate::SubjectKind>,
    },
    WarDeclared {
        war_id: u32,
        attacker: String,
        defender: String,
    },
    WarJoined {
        war_id: u32,
        country: String,
        side: crate::WarSide,
        leader: String,
        opposing_leader: String,
    },
    ClaimFabricated {
        country: String,
        province: u32,
    },
    PeaceSigned {
        war_id: u32,
        proposer: String,
        target: String,
        ceded: Vec<u32>,
        ducats: Money,
        offered: bool,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        returned_cores: Vec<(u32, String)>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        annulled_alliances: Vec<String>,
    },
    CoalitionJoined {
        country: String,
        target: String,
    },
    CoalitionLeft {
        country: String,
        target: String,
    },
    SeparatePeaceSigned {
        war_id: u32,
        proposer: String,
        target: String,
        withdrawn: Vec<String>,
        ceded: Vec<u32>,
        ducats: Money,
        offered: bool,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        returned_cores: Vec<(u32, String)>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        annulled_alliances: Vec<String>,
    },
    BattleStarted {
        battle_id: u32,
        province: u32,
        countries: Vec<String>,
    },
    BattleEnded {
        battle_id: u32,
        province: u32,
        countries: Vec<String>,
        winner_side: Option<u8>,
        losses: [u64; 2],
    },
    SiegeCompleted {
        province: u32,
        occupier: String,
        previous_controller: String,
    },
    CoreCompleted {
        country: String,
        province: u32,
    },
    BuildingCompleted {
        country: String,
        province: u32,
        building: String,
    },
    RecruitmentCompleted {
        country: String,
        province: u32,
        kind: UnitKind,
    },
    LoanTaken {
        country: String,
        loan_id: u32,
        auto: bool,
    },
    LoanRepaid {
        country: String,
        loan_id: u32,
    },
    BankruptcyDeclared {
        country: String,
        until: GameDate,
        forced: bool,
    },
    StabilityChanged {
        country: String,
        from: i8,
        to: i8,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventType {
    AllianceFormed,
    AllianceBroken,
    MilitaryAccessGranted,
    MilitaryAccessCanceled,
    SubjectChanged,
    WarDeclared,
    WarJoined,
    ClaimFabricated,
    PeaceSigned,
    SeparatePeaceSigned,
    CoalitionJoined,
    CoalitionLeft,
    BattleStarted,
    BattleEnded,
    SiegeCompleted,
    CoreCompleted,
    BuildingCompleted,
    RecruitmentCompleted,
    LoanTaken,
    LoanRepaid,
    BankruptcyDeclared,
    StabilityChanged,
}

impl EventKind {
    pub fn event_type(&self) -> EventType {
        match self {
            Self::AllianceFormed { .. } => EventType::AllianceFormed,
            Self::AllianceBroken { .. } => EventType::AllianceBroken,
            Self::MilitaryAccessGranted { .. } => EventType::MilitaryAccessGranted,
            Self::MilitaryAccessCanceled { .. } => EventType::MilitaryAccessCanceled,
            Self::SubjectChanged { .. } => EventType::SubjectChanged,
            Self::WarDeclared { .. } => EventType::WarDeclared,
            Self::WarJoined { .. } => EventType::WarJoined,
            Self::ClaimFabricated { .. } => EventType::ClaimFabricated,
            Self::PeaceSigned { .. } => EventType::PeaceSigned,
            Self::SeparatePeaceSigned { .. } => EventType::SeparatePeaceSigned,
            Self::CoalitionJoined { .. } => EventType::CoalitionJoined,
            Self::CoalitionLeft { .. } => EventType::CoalitionLeft,
            Self::BattleStarted { .. } => EventType::BattleStarted,
            Self::BattleEnded { .. } => EventType::BattleEnded,
            Self::SiegeCompleted { .. } => EventType::SiegeCompleted,
            Self::CoreCompleted { .. } => EventType::CoreCompleted,
            Self::BuildingCompleted { .. } => EventType::BuildingCompleted,
            Self::RecruitmentCompleted { .. } => EventType::RecruitmentCompleted,
            Self::LoanTaken { .. } => EventType::LoanTaken,
            Self::LoanRepaid { .. } => EventType::LoanRepaid,
            Self::BankruptcyDeclared { .. } => EventType::BankruptcyDeclared,
            Self::StabilityChanged { .. } => EventType::StabilityChanged,
        }
    }

    fn involves(&self, tag: &str) -> bool {
        match self {
            Self::AllianceFormed { actor, target } | Self::AllianceBroken { actor, target } => {
                tag == actor || tag == target
            }
            Self::MilitaryAccessGranted { grantee, grantor }
            | Self::MilitaryAccessCanceled { grantee, grantor } => tag == grantee || tag == grantor,
            Self::CoalitionJoined { country, target } | Self::CoalitionLeft { country, target } => {
                tag == country || tag == target
            }
            Self::SubjectChanged {
                overlord, subject, ..
            } => tag == overlord || tag == subject,
            Self::WarJoined { country, .. } | Self::ClaimFabricated { country, .. } => {
                country == tag
            }
            Self::WarDeclared {
                attacker, defender, ..
            } => tag == attacker || tag == defender,
            Self::PeaceSigned {
                proposer, target, ..
            } => tag == proposer || tag == target,
            Self::SeparatePeaceSigned {
                proposer,
                target,
                withdrawn,
                ..
            } => tag == proposer || tag == target || withdrawn.iter().any(|country| country == tag),
            Self::BattleStarted { countries, .. } | Self::BattleEnded { countries, .. } => {
                countries.iter().any(|country| country == tag)
            }
            Self::SiegeCompleted {
                occupier,
                previous_controller,
                ..
            } => tag == occupier || tag == previous_controller,
            Self::CoreCompleted { country, .. }
            | Self::BuildingCompleted { country, .. }
            | Self::RecruitmentCompleted { country, .. }
            | Self::LoanTaken { country, .. }
            | Self::LoanRepaid { country, .. }
            | Self::BankruptcyDeclared { country, .. }
            | Self::StabilityChanged { country, .. } => country == tag,
        }
    }
}

#[derive(Debug, Clone)]
pub struct EventSink {
    capacity: usize,
    latest_seq: u64,
    events: VecDeque<SimulationEvent>,
}

impl Default for EventSink {
    fn default() -> Self {
        Self::new(512)
    }
}

impl EventSink {
    /// A zero-capacity sink counts events without retaining them.
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            latest_seq: 0,
            events: VecDeque::with_capacity(capacity),
        }
    }

    /// 收集一个日结或命令的全部事件，提交后由调用方取出。
    pub fn for_commit() -> Self {
        Self {
            capacity: usize::MAX,
            latest_seq: 0,
            events: VecDeque::new(),
        }
    }

    /// 按产生顺序移交已收集的事件。
    pub fn drain(&mut self) -> impl Iterator<Item = SimulationEvent> + '_ {
        self.events.drain(..)
    }

    pub(crate) fn into_events(self) -> Vec<SimulationEvent> {
        self.events.into()
    }

    pub fn latest_seq(&self) -> u64 {
        self.latest_seq
    }

    pub fn push(&mut self, date: GameDate, kind: EventKind) {
        self.latest_seq += 1;
        if self.capacity == 0 {
            return;
        }
        if self.events.len() == self.capacity {
            self.events.pop_front();
        }
        self.events.push_back(SimulationEvent {
            seq: self.latest_seq,
            date,
            kind,
        });
    }

    /// Returns retained events in sequence order, strictly after the supplied cursor.
    pub fn query<'a>(
        &'a self,
        since_seq: u64,
        country: Option<&'a str>,
        kind: Option<EventType>,
    ) -> impl Iterator<Item = &'a SimulationEvent> + 'a {
        self.events.iter().filter(move |event| {
            event.seq > since_seq
                && country.is_none_or(|tag| event.kind.involves(tag))
                && kind.is_none_or(|kind| event.kind.event_type() == kind)
        })
    }
}

/// Keeps event payload construction behind the optional observer.
#[inline]
pub(crate) fn emit(sink: Option<&mut EventSink>, date: GameDate, kind: impl FnOnce() -> EventKind) {
    if let Some(sink) = sink {
        sink.push(date, kind());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::debug::tests::{Game, date};
    use crate::{Command, SavedGame, Simulation};
    use std::time::Duration;

    fn aaa() -> String {
        "AAA".into()
    }
    fn bbb() -> String {
        "BBB".into()
    }

    #[test]
    fn buffer_evicts_oldest_and_filters_exclusive_cursor_country_and_type() {
        let mut sink = EventSink::new(2);
        let date = date();
        sink.push(
            date,
            EventKind::LoanRepaid {
                country: aaa(),
                loan_id: 1,
            },
        );
        sink.push(
            date,
            EventKind::WarDeclared {
                war_id: 1,
                attacker: aaa(),
                defender: bbb(),
            },
        );
        sink.push(
            date,
            EventKind::LoanTaken {
                country: aaa(),
                loan_id: 2,
                auto: true,
            },
        );
        assert_eq!(sink.latest_seq(), 3);
        assert_eq!(
            sink.query(0, None, None).map(|e| e.seq).collect::<Vec<_>>(),
            [2, 3]
        );
        assert_eq!(
            sink.query(1, Some("BBB"), Some(EventType::WarDeclared))
                .next()
                .unwrap()
                .seq,
            2
        );
        assert_eq!(sink.query(2, Some("BBB"), None).count(), 0);
        assert_eq!(sink.query(3, None, None).count(), 0);
    }

    #[test]
    fn war_and_peace_reuse_war_id_and_publish_only_applied_commands() {
        let mut game = Game::new();
        let mut sink = EventSink::default();
        let war = Command::DeclareWar {
            attacker: aaa(),
            defender: bbb(),
        };
        game.world
            .execute_with_events(war.clone(), date(), Some(&mut sink))
            .unwrap();
        assert!(
            game.world
                .execute_with_events(war, date(), Some(&mut sink))
                .is_err()
        );
        let id = game.world.war_between("AAA", "BBB").unwrap().id();
        game.world
            .execute_with_events(
                Command::MakePeace {
                    proposer: bbb(),
                    target: aaa(),
                    provinces: vec![],
                },
                date(),
                Some(&mut sink),
            )
            .unwrap();
        let events: Vec<_> = sink
            .query(0, Some("AAA"), None)
            .map(|e| e.kind.clone())
            .collect();
        assert_eq!(
            events,
            [
                EventKind::WarDeclared {
                    war_id: id,
                    attacker: aaa(),
                    defender: bbb()
                },
                EventKind::StabilityChanged {
                    country: aaa(),
                    from: 0,
                    to: -2
                },
                EventKind::PeaceSigned {
                    war_id: id,
                    proposer: bbb(),
                    target: aaa(),
                    ceded: vec![],
                    ducats: Money::ZERO,
                    offered: false,
                    returned_cores: vec![],
                    annulled_alliances: vec![],
                }
            ]
        );
        assert_eq!(
            serde_json::to_value(&events[0]).unwrap()["type"],
            "war_declared"
        );
    }

    #[test]
    fn loan_commands_report_manual_issue_and_repayment() {
        let mut game = Game::new();
        let mut sink = EventSink::default();
        game.world
            .execute_with_events(
                Command::TakeLoan { country: aaa() },
                date(),
                Some(&mut sink),
            )
            .unwrap();
        let loan_id = game.world.country("AAA").unwrap().finances.loans()[0].id;
        game.world
            .execute_with_events(
                Command::RepayLoan {
                    country: aaa(),
                    loan_id,
                },
                date(),
                Some(&mut sink),
            )
            .unwrap();
        assert_eq!(
            sink.query(0, None, None)
                .map(|e| e.kind.clone())
                .collect::<Vec<_>>(),
            [
                EventKind::LoanTaken {
                    country: aaa(),
                    loan_id,
                    auto: false
                },
                EventKind::LoanRepaid {
                    country: aaa(),
                    loan_id
                },
            ]
        );
    }

    #[test]
    fn bankruptcy_reports_expiry_and_stability_change() {
        let mut game = Game::new();
        let mut sink = EventSink::default();
        game.world.take_loan("AAA", date()).unwrap();
        game.world
            .execute_with_events(
                Command::DeclareBankruptcy { country: aaa() },
                date(),
                Some(&mut sink),
            )
            .unwrap();
        let until = game
            .world
            .country("AAA")
            .unwrap()
            .finances
            .bankrupt_until()
            .unwrap();
        assert_eq!(
            sink.query(0, None, None)
                .map(|e| e.kind.clone())
                .collect::<Vec<_>>(),
            [
                EventKind::BankruptcyDeclared {
                    country: aaa(),
                    until,
                    forced: false
                },
                EventKind::StabilityChanged {
                    country: aaa(),
                    from: 0,
                    to: -3
                },
            ]
        );
    }

    #[test]
    fn boost_stability_reports_both_values() {
        let mut game = Game::new();
        let mut sink = EventSink::default();
        game.world
            .execute_with_events(
                Command::BoostStability { country: aaa() },
                date(),
                Some(&mut sink),
            )
            .unwrap();
        assert_eq!(
            sink.query(0, None, Some(EventType::StabilityChanged))
                .next()
                .unwrap()
                .kind,
            EventKind::StabilityChanged {
                country: aaa(),
                from: 0,
                to: 1
            }
        );
    }

    #[test]
    fn debt_settlement_reports_automatic_loans_and_bankruptcy() {
        let mut game = Game::new();
        game.exec("cash -500000").unwrap();
        let mut sink = EventSink::default();
        game.sim
            .advance_days_with_events(&mut game.world, 20, None, Some(&mut sink));
        assert!(
            sink.query(0, Some("AAA"), Some(EventType::LoanTaken))
                .any(|e| matches!(e.kind, EventKind::LoanTaken { auto: true, .. }))
        );
        assert!(
            sink.query(0, Some("AAA"), Some(EventType::BankruptcyDeclared))
                .any(|e| matches!(e.kind, EventKind::BankruptcyDeclared { forced: true, .. }))
        );
    }

    #[test]
    fn completes_buildings_on_their_due_date() {
        let mut game = Game::new();
        game.exec("core 1").unwrap();
        let quote = game
            .world
            .quote_construction("AAA", 1, "workshop", date())
            .unwrap();
        game.world
            .start_construction("AAA", 1, "workshop", date())
            .unwrap();
        let mut sink = EventSink::default();
        let days = date().days_until(quote.completes_on) as u32;
        game.sim
            .advance_days_with_events(&mut game.world, days, None, Some(&mut sink));
        let event = sink
            .query(0, None, Some(EventType::BuildingCompleted))
            .next()
            .unwrap();
        assert_eq!(event.date, quote.completes_on);
        assert_eq!(
            event.kind,
            EventKind::BuildingCompleted {
                country: aaa(),
                province: 1,
                building: "workshop".into()
            }
        );
    }

    #[test]
    fn completes_cores_on_their_due_date() {
        let mut game = Game::new();
        let quote = game.world.quote_coring("AAA", 4, date()).unwrap();
        game.world.start_coring("AAA", 4, date()).unwrap();
        let mut sink = EventSink::default();
        let completes_on = quote.task.completes_on;
        game.sim.advance_days_with_events(
            &mut game.world,
            date().days_until(completes_on) as u32,
            None,
            Some(&mut sink),
        );
        let event = sink
            .query(0, None, Some(EventType::CoreCompleted))
            .next()
            .unwrap();
        assert_eq!(event.date, completes_on);
        assert_eq!(
            event.kind,
            EventKind::CoreCompleted {
                country: aaa(),
                province: 4
            }
        );
    }

    #[test]
    fn completes_recruitment_on_its_due_date_once() {
        let mut game = Game::new();
        game.world
            .start_recruitment("AAA", 1, UnitKind::Infantry, date())
            .unwrap();
        let completes_on = game.world.recruitment_queue(1)[0].completes_on;
        let mut sink = EventSink::default();
        game.sim.advance_days_with_events(
            &mut game.world,
            date().days_until(completes_on) as u32 + 1,
            None,
            Some(&mut sink),
        );
        let events: Vec<_> = sink
            .query(0, None, Some(EventType::RecruitmentCompleted))
            .collect();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].date, completes_on);
        assert_eq!(
            events[0].kind,
            EventKind::RecruitmentCompleted {
                country: aaa(),
                province: 1,
                kind: UnitKind::Infantry
            }
        );
    }

    #[test]
    fn ai_orders_use_the_same_observed_dispatcher() {
        let mut game = Game::new();
        game.exec("stab -1").unwrap();
        game.exec("core 1").unwrap();
        game.exec("core 4").unwrap();
        let mut sink = EventSink::default();
        game.sim
            .advance_days_with_events(&mut game.world, 20, Some("BBB"), Some(&mut sink));
        assert!(
            sink.query(0, Some("AAA"), Some(EventType::StabilityChanged))
                .any(|e| matches!(
                    e.kind,
                    EventKind::StabilityChanged {
                        from: -1,
                        to: 0,
                        ..
                    }
                ))
        );
    }

    #[test]
    fn observing_does_not_change_game_state_and_legacy_none_advances_identically() {
        let mut plain = Game::new();
        let mut explicit = Game::new();
        let mut observed = Game::new();
        let mut sink = EventSink::default();
        for game in [&mut plain, &mut explicit, &mut observed] {
            game.sim.set_paused(false);
        }
        let order = Command::DeclareWar {
            attacker: aaa(),
            defender: bbb(),
        };
        plain.world.execute(order.clone(), date()).unwrap();
        explicit
            .world
            .execute_with_events(order.clone(), date(), None)
            .unwrap();
        observed
            .world
            .execute_with_events(order, date(), Some(&mut sink))
            .unwrap();
        assert_eq!(
            plain
                .sim
                .advance_for(&mut plain.world, Duration::from_secs(25), Some("AAA")),
            25
        );
        assert_eq!(
            explicit.sim.advance_for_with_events(
                &mut explicit.world,
                Duration::from_secs(25),
                Some("AAA"),
                None
            ),
            25
        );
        assert_eq!(
            observed.sim.advance_for_with_events(
                &mut observed.world,
                Duration::from_secs(25),
                Some("AAA"),
                Some(&mut sink)
            ),
            25
        );
        assert_eq!(
            plain
                .sim
                .advance_one_day_for(&mut plain.world, Duration::from_secs(1), Some("AAA")),
            1
        );
        assert_eq!(
            explicit.sim.advance_one_day_for_with_events(
                &mut explicit.world,
                Duration::from_secs(1),
                Some("AAA"),
                None
            ),
            1
        );
        assert_eq!(
            observed.sim.advance_one_day_for_with_events(
                &mut observed.world,
                Duration::from_secs(1),
                Some("AAA"),
                Some(&mut sink)
            ),
            1
        );
        let saved = |world, sim: &Simulation| {
            serde_json::to_value(SavedGame::capture(world, sim, "AAA")).unwrap()
        };
        assert_eq!(
            saved(&plain.world, &plain.sim),
            saved(&explicit.world, &explicit.sim)
        );
        assert_eq!(
            saved(&plain.world, &plain.sim),
            saved(&observed.world, &observed.sim)
        );
    }
}
