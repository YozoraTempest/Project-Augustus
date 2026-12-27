// SPDX-License-Identifier: GPL-3.0-only

use super::{Reader, Record, Writer, invalid};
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
mod tests {
    use super::super::{Reader, WireDictionary, Writer};
    use super::*;
    use std::collections::HashMap;

    fn event_dictionary() -> WireDictionary {
        let names = vec![
            "FRA".to_owned(),
            "crown_mechanics".to_owned(),
            "spend_authority".to_owned(),
        ];
        let index: HashMap<String, u16> = names
            .iter()
            .enumerate()
            .map(|(id, name)| (name.clone(), id as u16))
            .collect();
        WireDictionary {
            names,
            index,
            parliament: Default::default(),
        }
    }

    #[test]
    fn government_interaction_used_keeps_stable_wire_tag_58() {
        let dict = event_dictionary();
        let kind = EventKind::GovernmentInteractionUsed {
            country: "FRA".into(),
            mechanic_id: "crown_mechanics".into(),
            interaction_id: "spend_authority".into(),
        };
        let mut writer = Writer::new(&dict);
        kind.encode(&mut writer).unwrap();
        assert_eq!(writer.bytes[0], 58);
        assert_eq!(
            writer.bytes.len(),
            1 + 3 * 3,
            "event payload carries only the three dictionary names"
        );
        let mut reader = Reader::new(&dict, &writer.bytes);
        assert_eq!(EventKind::decode(&mut reader).unwrap(), kind);
        assert!(reader.bytes.is_empty());

        for bad in [
            vec![58, 5, 0, 0, 5, 1, 0],
            vec![58, 5, 0, 0, 5, 9, 0, 5, 2, 0],
            vec![58, 0, 0, 0, 0, 1, 0, 0, 2, 0],
        ] {
            assert!(
                EventKind::decode(&mut Reader::new(&dict, &bad)).is_err(),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn fervor_focus_changed_keeps_stable_wire_tag_59_and_rejects_unknown_reason() {
        let names = vec![
            "FRA".to_owned(),
            "fervor_trade".to_owned(),
            "manual".to_owned(),
        ];
        let index: HashMap<String, u16> = names
            .iter()
            .enumerate()
            .map(|(id, name)| (name.clone(), id as u16))
            .collect();
        let dict = WireDictionary {
            names,
            index,
            parliament: Default::default(),
        };
        let kind = EventKind::FervorFocusChanged {
            country: "FRA".into(),
            focus_id: "fervor_trade".into(),
            active: true,
            reason: augustus_core::FervorFocusChangeReason::Manual,
        };
        let mut writer = Writer::new(&dict);
        kind.encode(&mut writer).unwrap();
        assert_eq!(writer.bytes[0], 59);
        assert_eq!(
            writer.bytes.len(),
            1 + 3 + 3 + 1 + 3,
            "tag, country name, focus name, bool value, reason name"
        );
        let mut reader = Reader::new(&dict, &writer.bytes);
        assert_eq!(EventKind::decode(&mut reader).unwrap(), kind);
        assert!(reader.bytes.is_empty());

        // 未知原因码必须拒绝。
        let mut unknown = Writer::new(&dict);
        unknown.bytes.push(59);
        unknown.field(&"FRA").unwrap();
        unknown.field(&"fervor_trade").unwrap();
        unknown.field(&true).unwrap();
        unknown.field(&"bogus_reason").unwrap();
        assert!(EventKind::decode(&mut Reader::new(&dict, &unknown.bytes)).is_err());

        // 尾字节与截断拒绝。
        let mut trailing = writer.bytes.clone();
        trailing.push(0);
        let mut reader = Reader::new(&dict, &trailing);
        assert!(EventKind::decode(&mut reader).is_ok());
        assert!(!reader.bytes.is_empty());
        assert!(EventKind::decode(&mut Reader::new(&dict, &writer.bytes[..5])).is_err());
    }

    #[test]
    fn parliament_seat_event_keeps_wire_tag_and_rejects_unknown_reason() {
        let dict = event_dictionary();
        let kind = EventKind::ParliamentSeatChanged {
            country: "FRA".into(),
            province: 4,
            seated: false,
            reason: augustus_core::SeatChangeReason::ProvinceLost,
        };
        let mut writer = Writer::new(&dict);
        kind.encode(&mut writer).unwrap();
        assert_eq!(writer.bytes[0], 61);
        assert_eq!(
            EventKind::decode(&mut Reader::new(&dict, &writer.bytes)).unwrap(),
            kind
        );
        assert_eq!(*writer.bytes.last().unwrap(), 3);
        *writer.bytes.last_mut().unwrap() = 0;
        assert!(EventKind::decode(&mut Reader::new(&dict, &writer.bytes)).is_err());
    }

    #[test]
    fn debate_events_keep_wire_tag_and_reject_unknown_reasons() {
        let dict = event_dictionary();
        let kind = EventKind::ParliamentDebateChanged {
            country: "FRA".into(),
            issue_id: "roads".into(),
            reason: augustus_core::DebateChangeReason::Conceded,
            province: Some(4),
        };
        let mut writer = Writer::new(&dict);
        kind.encode(&mut writer).unwrap();
        assert_eq!(writer.bytes[0], 62);
        assert_eq!(
            EventKind::decode(&mut Reader::new(&dict, &writer.bytes)).unwrap(),
            kind
        );
        let mut bad = Writer::new(&dict);
        bad.bytes.push(62);
        bad.field(&"FRA").unwrap();
        bad.field(&"roads").unwrap();
        bad.field(&7u8).unwrap();
        bad.field(&Some(4u32)).unwrap();
        assert!(EventKind::decode(&mut Reader::new(&dict, &bad.bytes)).is_err());
    }

    #[test]
    fn policy_changed_keeps_stable_wire_tag_60_and_rejects_unknown_reason() {
        use augustus_core::PolicyChangeReason;
        let names = vec![
            "FRA".to_owned(),
            "the_dissolution_act".to_owned(),
            "manual".to_owned(),
        ];
        let index: HashMap<String, u16> = names
            .iter()
            .enumerate()
            .map(|(id, name)| (name.clone(), id as u16))
            .collect();
        let dict = WireDictionary {
            names,
            index,
            parliament: Default::default(),
        };
        let kind = EventKind::PolicyChanged {
            country: "FRA".into(),
            policy_id: "the_dissolution_act".into(),
            active: true,
            reason: PolicyChangeReason::Manual,
        };
        let mut writer = Writer::new(&dict);
        kind.encode(&mut writer).unwrap();
        assert_eq!(writer.bytes[0], 60);
        assert_eq!(
            writer.bytes.len(),
            1 + 3 + 3 + 1 + 3,
            "tag, country name, policy name, bool value, reason name"
        );
        let mut reader = Reader::new(&dict, &writer.bytes);
        assert_eq!(EventKind::decode(&mut reader).unwrap(), kind);
        assert!(reader.bytes.is_empty());

        for reason in [
            PolicyChangeReason::Manual,
            PolicyChangeReason::Insufficient,
            PolicyChangeReason::Ineligible,
            PolicyChangeReason::CapacityLost,
            PolicyChangeReason::Removed,
        ] {
            for active in [true, false] {
                let value = EventKind::PolicyChanged {
                    country: "FRA".into(),
                    policy_id: "the_dissolution_act".into(),
                    active,
                    reason,
                };
                let mut writer = Writer::new(&dict);
                value.encode(&mut writer).unwrap();
                assert_eq!(
                    EventKind::decode(&mut Reader::new(&dict, &writer.bytes)).unwrap(),
                    value
                );
                // Reason is carried as its stable snake_case wire name.
                assert_eq!(reason.as_str(), serde_json::to_value(reason).unwrap());
            }
        }

        // 未知原因码必须拒绝。
        let mut unknown = Writer::new(&dict);
        unknown.bytes.push(60);
        unknown.field(&"FRA").unwrap();
        unknown.field(&"the_dissolution_act").unwrap();
        unknown.field(&true).unwrap();
        unknown.field(&"bogus_reason").unwrap();
        assert!(EventKind::decode(&mut Reader::new(&dict, &unknown.bytes)).is_err());

        // 尾字节与截断拒绝。
        let mut trailing = writer.bytes.clone();
        trailing.push(0);
        let mut reader = Reader::new(&dict, &trailing);
        assert!(EventKind::decode(&mut reader).is_ok());
        assert!(!reader.bytes.is_empty());
        assert!(EventKind::decode(&mut Reader::new(&dict, &writer.bytes[..5])).is_err());
    }

    #[test]
    fn fervor_focus_changed_roundtrips_all_reason_codes_and_is_own_scoped() {
        use augustus_core::{
            FervorFocusChangeReason, SimulationEvent,
            sync::{SeatFrame, SeatSyncTarget},
        };
        let names = vec!["FRA".to_owned(), "fervor_trade".to_owned()];
        let index = names
            .iter()
            .enumerate()
            .map(|(id, name)| (name.clone(), id as u16))
            .collect();
        let dict = WireDictionary {
            names,
            index,
            parliament: Default::default(),
        };
        for reason in [
            FervorFocusChangeReason::Manual,
            FervorFocusChangeReason::Insufficient,
            FervorFocusChangeReason::EligibilityLost,
            FervorFocusChangeReason::Converted,
        ] {
            for active in [true, false] {
                let kind = EventKind::FervorFocusChanged {
                    country: "FRA".into(),
                    focus_id: "fervor_trade".into(),
                    active,
                    reason,
                };
                let mut writer = Writer::new(&dict);
                kind.encode(&mut writer).unwrap();
                assert_eq!(writer.bytes[0], 59);
                let mut reader = Reader::new(&dict, &writer.bytes);
                assert_eq!(EventKind::decode(&mut reader).unwrap(), kind);
                assert!(reader.bytes.is_empty());
                // 原因码以稳定 snake_case 写入载荷，不得退化为 Rust 判别值。
                assert_eq!(reason.as_str(), serde_json::to_value(reason).unwrap());
                assert!(
                    writer
                        .bytes
                        .windows(reason.as_str().len())
                        .any(|window| window == reason.as_str().as_bytes())
                );
            }
        }

        // 事件 59 只进入目标本国席位（或聚焦该国的观察焦点），不进入已知他国或无焦点观察者。
        let opening = augustus_eu4::world::OpeningWorld::load(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/mini_eu4"
        ))
        .unwrap();
        let date = opening.start_date();
        let world = opening.state().clone();
        let event = SimulationEvent {
            date,
            seq: 7,
            kind: EventKind::FervorFocusChanged {
                country: "FRA".into(),
                focus_id: "fervor_trade".into(),
                active: true,
                reason: FervorFocusChangeReason::Manual,
            },
        };
        let humans = ["FRA", "ENG"];
        let frame = || SeatFrame {
            date,
            humans: &humans,
            events: std::slice::from_ref(&event),
        };
        let sight = vec![2u8; world.visibility_for(Some("FRA")).len()];
        let wire_dict = WireDictionary::new(&world).unwrap();
        for (target, expected) in [
            (SeatSyncTarget::Country("FRA".into()), true),
            (SeatSyncTarget::Country("ENG".into()), false),
            (
                SeatSyncTarget::Observer {
                    focus: Some("FRA".into()),
                },
                true,
            ),
            (
                SeatSyncTarget::Observer {
                    focus: Some("ENG".into()),
                },
                false,
            ),
            (SeatSyncTarget::Observer { focus: None }, false),
        ] {
            let (_, mut cursor) = world.extract_seat_baseline(target.clone(), &sight, frame());
            let delta = world.extract_seat_delta(&mut cursor, frame(), &Default::default(), None);
            assert_eq!(!delta.events.is_empty(), expected, "{target:?}");
            let wire = super::super::encode_delta(&wire_dict, &delta).unwrap();
            let decoded = super::super::decode_delta(&wire_dict, &wire).unwrap();
            assert_eq!(decoded.events, delta.events, "{target:?}");
        }
    }
}
