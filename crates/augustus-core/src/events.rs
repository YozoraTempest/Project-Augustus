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
    MonarchDied {
        country: String,
        old_ruler: String,
        new_ruler: String,
    },
    EmperorElected {
        previous: Option<String>,
        emperor: String,
    },
    ImperialReformEnacted {
        emperor: String,
        reform_id: String,
    },
    HreMembershipChanged {
        country: String,
        joined: bool,
    },
    HreDismantled {
        dismantler: String,
    },
    ElectorateChanged {
        target: String,
        granted: bool,
    },
    FreeCityChanged {
        target: String,
        granted: bool,
    },
    CuriaControllerChanged {
        previous: Option<String>,
        controller: String,
    },
    PapalActionUsed {
        country: String,
        action_id: String,
    },
    GoldenBullPicked {
        controller: String,
        bull_id: String,
    },
    ExcommunicationChanged {
        target: String,
        excommunicated: bool,
    },
    ReformationStarted {
        religion: String,
        origin_province: u32,
    },

    AgeTransitionStarted {
        age_id: String,
    },
    AgeChanged {
        age_id: String,
    },
    AgeAbilityUnlocked {
        country: String,
        ability_id: String,
    },
    GoldenAgeStarted {
        country: String,
    },
    DisasterStarted {
        country: String,
        disaster_id: String,
    },
    CultureDemoted {
        country: String,
        culture: String,
    },
    CulturePromoted {
        country: String,
        culture: String,
    },
    FleetMissionChanged {
        country: String,
        fleet_id: u32,
        node_id: Option<String>,
    },
    EstateAgendaResolved {
        country: String,
        estate_id: String,
        agenda_id: String,
        succeeded: bool,
    },
    EstateAgendaStarted {
        country: String,
        estate_id: String,
        agenda_id: String,
    },
    CrownLandInteractionUsed {
        country: String,
        interaction_id: String,
        crown_land_milli: u32,
    },
    EstatePrivilegeRevoked {
        country: String,
        estate_id: String,
        privilege_id: String,
    },
    EstatePrivilegeGranted {
        country: String,
        estate_id: String,
        privilege_id: String,
    },
    DisasterEnded {
        country: String,
        disaster_id: String,
    },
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
    ChurchChanged {
        country: String,
    },
    DynastyChanged {
        actor: String,
        target: String,
    },
    ForcesChanged {
        country: String,
    },
    RivalryChanged {
        actor: String,
        target: String,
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
    AnnexationStarted {
        overlord: String,
        subject: String,
        total_dip_milli: u32,
    },
    AnnexationCancelled {
        overlord: String,
        subject: String,
        reason: crate::AnnexationCancelReason,
    },
    AnnexationCompleted {
        overlord: String,
        subject: String,
        provinces: u32,
    },
    ColonialNationFormed {
        overlord: String,
        colony: String,
        region: String,
        capital: u32,
        provinces: u32,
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
        conclusion: Box<crate::WarConclusion>,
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
    /// 同一政体内某层槽位的一次增删或替换。
    GovernmentReformChanged {
        country: String,
        tier_id: String,
        previous: Option<String>,
        current: Option<String>,
    },
    /// 一次完整政体切换；保留与丢失项由本国前后状态对比得出。
    GovernmentChanged {
        country: String,
        previous: String,
        current: String,
    },
    /// 一次已成功提交的政府机制交互；只公布国家与动作名称，不携带账本或费用。
    GovernmentInteractionUsed {
        country: String,
        mechanic_id: String,
        interaction_id: String,
    },
    /// 一次真实生效的热忱焦点启停；仅目标本国可见，不携带余额或价格。
    FervorFocusChanged {
        country: String,
        focus_id: String,
        active: bool,
        reason: FervorFocusChangeReason,
    },
    /// 一次真实生效的国家政策启停；仅目标本国可见，不携带余额、费用或账本。
    PolicyChanged {
        country: String,
        policy_id: String,
        active: bool,
        reason: crate::PolicyChangeReason,
    },
    ParliamentDebateChanged {
        country: String,
        issue_id: String,
        reason: crate::DebateChangeReason,
        province: Option<u32>,
    },
    ParliamentSeatChanged {
        country: String,
        province: u32,
        seated: bool,
        reason: crate::SeatChangeReason,
    },
}

/// 热忱焦点启停的稳定原因码。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FervorFocusChangeReason {
    Manual,
    Insufficient,
    EligibilityLost,
    Converted,
}

impl FervorFocusChangeReason {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Insufficient => "insufficient",
            Self::EligibilityLost => "eligibility_lost",
            Self::Converted => "converted",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventType {
    MonarchDied,
    EmperorElected,
    ImperialReformEnacted,
    HreMembershipChanged,
    HreDismantled,
    ElectorateChanged,
    FreeCityChanged,
    CuriaControllerChanged,
    PapalActionUsed,
    GoldenBullPicked,
    ExcommunicationChanged,
    ReformationStarted,
    AgeTransitionStarted,
    AgeChanged,
    AgeAbilityUnlocked,
    GoldenAgeStarted,
    DisasterStarted,
    CultureDemoted,
    CulturePromoted,
    FleetMissionChanged,
    EstateAgendaResolved,
    EstateAgendaStarted,
    CrownLandInteractionUsed,
    EstatePrivilegeRevoked,
    EstatePrivilegeGranted,
    DisasterEnded,
    DecisionEnacted,
    ScriptEventFired,
    EventOptionResolved,
    CustomGuiTriggered,
    AllianceFormed,
    AllianceBroken,
    MilitaryAccessGranted,
    MilitaryAccessCanceled,
    AnnexationStarted,
    AnnexationCancelled,
    AnnexationCompleted,
    ColonialNationFormed,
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
    GovernmentReformChanged,
    GovernmentChanged,
    GovernmentInteractionUsed,
    FervorFocusChanged,
    PolicyChanged,
    ParliamentSeatChanged,
    ParliamentDebateChanged,
    RivalryChanged,
    ChurchChanged,
    DynastyChanged,
    ForcesChanged,
}

impl EventKind {
    pub fn event_type(&self) -> EventType {
        match self {
            Self::AgeTransitionStarted { .. } => EventType::AgeTransitionStarted,
            Self::AgeChanged { .. } => EventType::AgeChanged,
            Self::AgeAbilityUnlocked { .. } => EventType::AgeAbilityUnlocked,
            Self::GoldenAgeStarted { .. } => EventType::GoldenAgeStarted,
            Self::DisasterStarted { .. } => EventType::DisasterStarted,
            Self::MonarchDied { .. } => EventType::MonarchDied,
            Self::EmperorElected { .. } => EventType::EmperorElected,
            Self::ImperialReformEnacted { .. } => EventType::ImperialReformEnacted,
            Self::HreMembershipChanged { .. } => EventType::HreMembershipChanged,
            Self::HreDismantled { .. } => EventType::HreDismantled,
            Self::ElectorateChanged { .. } => EventType::ElectorateChanged,
            Self::FreeCityChanged { .. } => EventType::FreeCityChanged,
            Self::CuriaControllerChanged { .. } => EventType::CuriaControllerChanged,
            Self::PapalActionUsed { .. } => EventType::PapalActionUsed,
            Self::GoldenBullPicked { .. } => EventType::GoldenBullPicked,
            Self::ExcommunicationChanged { .. } => EventType::ExcommunicationChanged,
            Self::ReformationStarted { .. } => EventType::ReformationStarted,
            Self::CultureDemoted { .. } => EventType::CultureDemoted,
            Self::CulturePromoted { .. } => EventType::CulturePromoted,
            Self::FleetMissionChanged { .. } => EventType::FleetMissionChanged,
            Self::EstateAgendaResolved { .. } => EventType::EstateAgendaResolved,
            Self::EstateAgendaStarted { .. } => EventType::EstateAgendaStarted,
            Self::CrownLandInteractionUsed { .. } => EventType::CrownLandInteractionUsed,
            Self::EstatePrivilegeRevoked { .. } => EventType::EstatePrivilegeRevoked,
            Self::EstatePrivilegeGranted { .. } => EventType::EstatePrivilegeGranted,
            Self::DisasterEnded { .. } => EventType::DisasterEnded,
            Self::DecisionEnacted { .. } => EventType::DecisionEnacted,
            Self::ScriptEventFired { .. } => EventType::ScriptEventFired,
            Self::EventOptionResolved { .. } => EventType::EventOptionResolved,
            Self::CustomGuiTriggered { .. } => EventType::CustomGuiTriggered,
            Self::ChurchChanged { .. } => EventType::ChurchChanged,
            Self::DynastyChanged { .. } => EventType::DynastyChanged,
            Self::ForcesChanged { .. } => EventType::ForcesChanged,
            Self::RivalryChanged { .. } => EventType::RivalryChanged,
            Self::AllianceFormed { .. } => EventType::AllianceFormed,
            Self::AllianceBroken { .. } => EventType::AllianceBroken,
            Self::MilitaryAccessGranted { .. } => EventType::MilitaryAccessGranted,
            Self::MilitaryAccessCanceled { .. } => EventType::MilitaryAccessCanceled,
            Self::AnnexationStarted { .. } => EventType::AnnexationStarted,
            Self::AnnexationCancelled { .. } => EventType::AnnexationCancelled,
            Self::AnnexationCompleted { .. } => EventType::AnnexationCompleted,
            Self::ColonialNationFormed { .. } => EventType::ColonialNationFormed,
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
            Self::GovernmentReformChanged { .. } => EventType::GovernmentReformChanged,
            Self::GovernmentChanged { .. } => EventType::GovernmentChanged,
            Self::GovernmentInteractionUsed { .. } => EventType::GovernmentInteractionUsed,
            Self::FervorFocusChanged { .. } => EventType::FervorFocusChanged,
            Self::ParliamentDebateChanged { .. } => EventType::ParliamentDebateChanged,
            Self::ParliamentSeatChanged { .. } => EventType::ParliamentSeatChanged,
            Self::PolicyChanged { .. } => EventType::PolicyChanged,
        }
    }

    fn involves(&self, tag: &str) -> bool {
        match self {
            Self::MonarchDied { country, .. }
            | Self::HreMembershipChanged { country, .. }
            | Self::PapalActionUsed { country, .. } => country == tag,
            Self::ElectorateChanged { target, .. }
            | Self::FreeCityChanged { target, .. }
            | Self::ExcommunicationChanged { target, .. } => target == tag,
            Self::EmperorElected {
                previous,
                emperor: current,
            }
            | Self::CuriaControllerChanged {
                previous,
                controller: current,
            } => current == tag || previous.as_deref() == Some(tag),
            Self::ImperialReformEnacted {
                emperor: country, ..
            }
            | Self::HreDismantled {
                dismantler: country,
            }
            | Self::GoldenBullPicked {
                controller: country,
                ..
            } => country == tag,
            Self::ReformationStarted { .. }
            | Self::AgeTransitionStarted { .. }
            | Self::AgeChanged { .. } => true,
            Self::AgeAbilityUnlocked { country, .. }
            | Self::GoldenAgeStarted { country, .. }
            | Self::DisasterStarted { country, .. }
            | Self::CultureDemoted { country, .. }
            | Self::CulturePromoted { country, .. }
            | Self::FleetMissionChanged { country, .. }
            | Self::EstateAgendaResolved { country, .. }
            | Self::EstateAgendaStarted { country, .. }
            | Self::CrownLandInteractionUsed { country, .. }
            | Self::EstatePrivilegeRevoked { country, .. }
            | Self::EstatePrivilegeGranted { country, .. }
            | Self::DisasterEnded { country, .. }
            | Self::DecisionEnacted { country, .. }
            | Self::ScriptEventFired { country, .. }
            | Self::EventOptionResolved { country, .. }
            | Self::CustomGuiTriggered { country, .. } => country == tag,
            Self::ChurchChanged { country } | Self::ForcesChanged { country } => country == tag,
            Self::DynastyChanged { actor, target }
            | Self::RivalryChanged { actor, target }
            | Self::AllianceFormed { actor, target }
            | Self::AllianceBroken { actor, target } => tag == actor || tag == target,
            Self::MilitaryAccessGranted { grantee, grantor }
            | Self::MilitaryAccessCanceled { grantee, grantor } => tag == grantee || tag == grantor,
            Self::CoalitionJoined { country, target } | Self::CoalitionLeft { country, target } => {
                tag == country || tag == target
            }
            Self::AnnexationStarted {
                overlord, subject, ..
            }
            | Self::AnnexationCancelled {
                overlord, subject, ..
            }
            | Self::AnnexationCompleted {
                overlord, subject, ..
            }
            | Self::ColonialNationFormed {
                overlord,
                colony: subject,
                ..
            }
            | Self::SubjectChanged {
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
            | Self::StabilityChanged { country, .. }
            | Self::GovernmentReformChanged { country, .. }
            | Self::GovernmentChanged { country, .. }
            | Self::GovernmentInteractionUsed { country, .. }
            | Self::FervorFocusChanged { country, .. }
            | Self::ParliamentDebateChanged { country, .. }
            | Self::ParliamentSeatChanged { country, .. }
            | Self::PolicyChanged { country, .. } => country == tag,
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
