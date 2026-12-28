// SPDX-License-Identifier: GPL-3.0-only

use super::{
    Reader, Record, Writer,
    extensions::{Value, name, read_name},
    invalid,
};
use augustus_core::EventKind;
use std::io::Result;

// Stable wire tags, independent of Rust discriminants and serde names.
macro_rules! events {
    ($($id:literal => $kind:ident { $($key:ident),+ }),+) => {
        impl Record for EventKind {
            fn encode(&self, w: &mut Writer) -> Result<()> {
                match self {
                    $(Self::$kind { $($key),+ } => {
                        w.bytes.push($id);
                        $(w.field($key)?;)+
                    })+
                }
                Ok(())
            }

            fn decode(r: &mut Reader) -> Result<Self> {
                match r.byte()? {
                    $($id => Ok(Self::$kind { $($key: r.field()?),+ }),)+
                    _ => Err(invalid()),
                }
            }
        }
    }
}

events!(
    0 => DecisionEnacted { country, decision_id },
    1 => ScriptEventFired { country, event_id, instance_id, province },
    2 => EventOptionResolved { country, event_id, instance_id, option_index },
    3 => CustomGuiTriggered { country, widget_name },
    4 => AllianceFormed { actor, target },
    5 => AllianceBroken { actor, target },
    6 => MilitaryAccessGranted { grantee, grantor },
    7 => MilitaryAccessCanceled { grantee, grantor },
    8 => SubjectChanged { overlord, subject, kind },
    9 => WarDeclared { war_id, attacker, defender },
    10 => WarJoined { war_id, country, side, role, leader, opposing_leader },
    11 => ClaimFabricated { country, province },
    12 => PeaceSigned { war_id, proposer, target, ceded, ducats, offered, conclusion, returned_cores, annulled_alliances },
    13 => CoalitionJoined { country, target },
    14 => CoalitionLeft { country, target },
    15 => SeparatePeaceSigned { war_id, proposer, target, withdrawn, ceded, ducats, offered, returned_cores, annulled_alliances },
    16 => BattleStarted { battle_id, province, countries },
    17 => BattleEnded { battle_id, province, countries, side_countries, winner_side, losses },
    18 => SiegeCompleted { province, occupier, previous_controller },
    19 => CoreCompleted { country, province },
    20 => BuildingCompleted { country, province, building },
    21 => RecruitmentCompleted { country, province, kind },
    22 => LoanTaken { country, loan_id, auto },
    23 => LoanRepaid { country, loan_id },
    24 => BankruptcyDeclared { country, until, forced },
    25 => StabilityChanged { country, from, to },
    26 => AgeTransitionStarted { age_id },
    27 => AgeChanged { age_id },
    28 => AgeAbilityUnlocked { country, ability_id },
    29 => GoldenAgeStarted { country },
    30 => DisasterStarted { country, disaster_id },
    31 => DisasterEnded { country, disaster_id },
    32 => EstatePrivilegeGranted { country, estate_id, privilege_id },
    33 => EstatePrivilegeRevoked { country, estate_id, privilege_id },
    34 => CrownLandInteractionUsed { country, interaction_id, crown_land_milli },
    35 => EstateAgendaStarted { country, estate_id, agenda_id },
    36 => EstateAgendaResolved { country, estate_id, agenda_id, succeeded },
    37 => FleetMissionChanged { country, fleet_id, node_id },
    38 => CulturePromoted { country, culture },
    39 => CultureDemoted { country, culture },
    40 => MonarchDied { country, old_ruler, new_ruler },
    41 => EmperorElected { previous, emperor },
    42 => ImperialReformEnacted { emperor, reform_id },
    43 => HreMembershipChanged { country, joined },
    44 => HreDismantled { dismantler },
    45 => ElectorateChanged { target, granted },
    46 => FreeCityChanged { target, granted },
    47 => CuriaControllerChanged { previous, controller },
    48 => PapalActionUsed { country, action_id },
    49 => GoldenBullPicked { controller, bull_id },
    50 => ExcommunicationChanged { target, excommunicated },
    51 => ReformationStarted { religion, origin_province },
    52 => AnnexationStarted { overlord, subject, total_dip_milli },
    53 => AnnexationCancelled { overlord, subject, reason },
    54 => AnnexationCompleted { overlord, subject, provinces },
    55 => ColonialNationFormed { overlord, colony, region, capital, provinces },
    56 => GovernmentReformChanged { country, tier_id, previous, current },
    57 => GovernmentChanged { country, previous, current },
    58 => GovernmentInteractionUsed { country, mechanic_id, interaction_id },
    59 => FervorFocusChanged { country, focus_id, active, reason },
    60 => PolicyChanged { country, policy_id, active, reason },
    61 => ParliamentSeatChanged { country, province, seated, reason },
    62 => ParliamentDebateChanged { country, issue_id, reason, province },
    63 => RivalryChanged {actor,target},
    64 => ForcesChanged {country},
    65 => DynastyChanged {actor,target},
    66 => ChurchChanged {country}
);

#[cfg(test)]
#[path = "../../../tests/unit/v4/codec/events.rs"]
mod tests;

// G10.1 is an authorized change of identity, carried in the extension rows.
// No global EventKind is emitted for an endpoint hidden from a seat.
impl Value for (String, u64) {
    fn put(&self, w: &mut Writer) -> Result<()> {
        if !(2..u64::MAX).contains(&self.1) {
            return Err(invalid());
        }
        name(w, &self.0, &w.dict.domains().countries)?;
        self.1.put(w)
    }
    fn get(r: &mut Reader) -> Result<Self> {
        let country = read_name(r, &r.dict.domains().countries)?;
        let generation = u64::get(r)?;
        if !(2..u64::MAX).contains(&generation) {
            return Err(invalid());
        }
        Ok((country, generation))
    }
}
