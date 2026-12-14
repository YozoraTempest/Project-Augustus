// SPDX-License-Identifier: GPL-3.0-only

//! Bounded, session-owned observations of completed simulation transitions.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::{GameDate, Money, UnitKind};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimulationEvent {
    pub seq: u64,
    pub date: GameDate,
    pub kind: EventKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EventKind {
    DecisionEnacted {
        country: String,
        decision_id: String,
    },
    ScriptEventFired {
        country: String,
        event_id: String,
        instance_id: u64,
        province: Option<u32>,
    },
    EventOptionResolved {
        country: String,
        event_id: String,
        instance_id: u64,
        option_index: usize,
    },
    CustomGuiTriggered {
        country: String,
        widget_name: String,
    },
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
        role: crate::WarRole,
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
        conclusion: crate::WarConclusion,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        returned_cores: Vec<(u32, String)>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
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
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        returned_cores: Vec<(u32, String)>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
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
        /// 国家按战斗内的侧编号分组：防守方为 0，进攻方为 1。
        side_countries: [Vec<String>; 2],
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
    AgeTransitionStarted,
    AgeChanged {
        from: String,
        to: String,
    },
    AgeAbilityUnlocked {
        country: String,
        ability_id: String,
    },
    GoldenAgeStarted {
        country: String,
        until: GameDate,
    },
    DisasterStarted {
        country: String,
        disaster_id: String,
    },
    DisasterEnded {
        country: String,
        disaster_id: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventType {
    DecisionEnacted,
    ScriptEventFired,
    EventOptionResolved,
    CustomGuiTriggered,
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
    AgeTransitionStarted,
    AgeChanged,
    AgeAbilityUnlocked,
    GoldenAgeStarted,
    DisasterStarted,
    DisasterEnded,
}

impl EventKind {
    pub fn event_type(&self) -> EventType {
        match self {
            Self::DecisionEnacted { .. } => EventType::DecisionEnacted,
            Self::ScriptEventFired { .. } => EventType::ScriptEventFired,
            Self::EventOptionResolved { .. } => EventType::EventOptionResolved,
            Self::CustomGuiTriggered { .. } => EventType::CustomGuiTriggered,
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
            Self::AgeTransitionStarted { .. } => EventType::AgeTransitionStarted,
            Self::AgeChanged { .. } => EventType::AgeChanged,
            Self::AgeAbilityUnlocked { .. } => EventType::AgeAbilityUnlocked,
            Self::GoldenAgeStarted { .. } => EventType::GoldenAgeStarted,
            Self::DisasterStarted { .. } => EventType::DisasterStarted,
            Self::DisasterEnded { .. } => EventType::DisasterEnded,
        }
    }

    fn involves(&self, tag: &str) -> bool {
        match self {
            Self::DecisionEnacted { country, .. }
            | Self::ScriptEventFired { country, .. }
            | Self::EventOptionResolved { country, .. }
            | Self::CustomGuiTriggered { country, .. } => country == tag,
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
            Self::PeaceSigned { conclusion, .. } => conclusion
                .sides
                .iter()
                .flatten()
                .any(|country| country == tag),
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
            Self::AgeTransitionStarted => false,
            Self::AgeChanged { .. } => false,
            Self::AgeAbilityUnlocked { country, .. }
            | Self::GoldenAgeStarted { country, .. }
            | Self::DisasterStarted { country, .. }
            | Self::DisasterEnded { country, .. } => country == tag,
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
