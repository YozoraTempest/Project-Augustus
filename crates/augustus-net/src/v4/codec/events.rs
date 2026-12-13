// SPDX-License-Identifier: GPL-3.0-only

use super::{Reader, Record, Writer, invalid};
use augustus_core::EventKind;
use std::io::Result;

// Stable wire tags, independent of Rust discriminants and serde names.
// Fielded variants go through `events`; the empty `AgeTransitionStarted`
// variant is matched explicitly so no macro has to carry an empty body.
macro_rules! events {
    ($($id:literal => $kind:ident { $($key:ident),+ }),+) => {
        impl Record for EventKind {
            fn encode(&self, w: &mut Writer) -> Result<()> {
                match self {
                    $(Self::$kind { $($key),+ } => {
                        w.bytes.push($id);
                        $(w.field($key)?;)+
                    })+
                    Self::AgeTransitionStarted => w.bytes.push(26),
                }
                Ok(())
            }

            fn decode(r: &mut Reader) -> Result<Self> {
                match r.byte()? {
                    $($id => Ok(Self::$kind { $($key: r.field()?),+ }),)+
                    26 => Ok(Self::AgeTransitionStarted),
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
    // Age and disaster events. Wire tags are stable across Rust versions.
    27 => AgeChanged { from, to },
    28 => AgeAbilityUnlocked { country, ability_id },
    29 => GoldenAgeStarted { country, until },
    30 => DisasterStarted { country, disaster_id },
    31 => DisasterEnded { country, disaster_id }
);
