// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::{
    Command, EventSink, SavedGame, Simulation, World,
    lockstep::{FrameError, Host, Proposal, Seat},
};

fn toggle(actor: &str, subject: &str, enabled: bool) -> Command {
    Command::SetSendOfficers {
        actor: actor.into(),
        subject: subject.into(),
        enabled,
    }
}

fn rate(w: &World, tag: &str, key: ModifierKey) -> i64 {
    w.country_modifier_breakdown(tag, key)
        .unwrap()
        .permille_total
}

fn camp(extra: &str) -> OpeningWorld {
    let (low,_dir)=layer("cadets",&[
        ("common/country_tags/cadets.txt",r#"MOS = "countries/Moss.txt" NOV = "countries/Novus.txt""#),
        ("common/countries/Moss.txt","color = { 50 120 70 }"),
        ("common/countries/Novus.txt","color = { 20 100 110 }"),
        ("history/countries/MOS - Moss.txt","capital = 6 technology_group = belt"),
        ("history/countries/NOV - Novus.txt","technology_group = belt"),
        ("history/provinces/6 - Moss.txt","owner = MOS controller = MOS add_core = MOS base_tax = 8 base_production = 6 base_manpower = 5 trade_goods = reed"),
        ("history/diplomacy/camp.txt","vassal = { first = FRA second = ENG start_date = 1444.11.11 }"),
        ("common/subject_types/camp.txt","default = { send_officers = yes }
          vassal = { copy_from = default relative_power_class = 0 base_liberty_desire = 35 modifier_subject = { modifier = charter } }
          march = { is_march = yes send_officers = no }"),
        ("common/static_modifiers/camp.txt","send_officers = { discipline = 0.04 land_morale = 0.3 } charter = { liberty_desire = 25 }"),
        ("common/defines/camp.lua","NDefines.NCountry.SEND_OFFICERS_MAINTENANCE_MULTIPLIER = 0.5\nNDefines.NCountry.SEND_OFFICERS_LIBERTY = -7\n"),
    ]);
    let (high, _dir2) = layer("revision", &[("common/static_modifiers/zz.txt", extra)]);
    opening(&stack(&[low, high])).unwrap()
}

#[test]
fn officers_require_direct_control_and_follow_the_relation() {
    let game = camp("");
    let mut w = game.state().clone();
    let date = game.start_date();
    let start = w.clone();
    let morale = w.country_morale_milli("ENG");
    let mut sim = Simulation::new(date);
    let seats = [(1, "FRA"), (2, "ENG")].map(|(id, tag)| {
        (
            id,
            Seat {
                country: tag.into(),
                peer: Some(id),
            },
        )
    });
    let mut host = Host::new(&mut w, 1, seats.into(), false, 0).unwrap();
    let proposal = |seat| Proposal {
        generation: 1,
        seat,
        sequence: 1,
        command: toggle("FRA", "ENG", true),
    };
    assert!(matches!(
        host.submit(2, proposal(2)),
        Err(FrameError::Actor(2))
    ));
    host.submit(1, proposal(1)).unwrap();
    host.seal(
        &mut w,
        &mut sim,
        vec![],
        false,
        &mut EventSink::for_commit(),
    )
    .unwrap();
    assert!(w.diplomacy().subject("ENG").unwrap().officers);
    assert_eq!(
        rate(&w, "ENG", ModifierKey::Discipline) - rate(&start, "ENG", ModifierKey::Discipline),
        40
    );
    assert!(w.country_morale_milli("ENG") > morale);
    assert_eq!(
        w.country_morale_milli("FRA"),
        start.country_morale_milli("FRA")
    );
    assert_eq!(
        w.liberty_desire("ENG").unwrap() + 7,
        start.liberty_desire("ENG").unwrap()
    );
    assert_eq!(
        start.liberty_desire("ENG").unwrap(),
        camp("charter = {}").state().liberty_desire("ENG").unwrap() + 25
    );
    assert!(w.execute(toggle("ENG", "FRA", true), date).is_err());
    assert!(w.execute(toggle("FRA", "ENG", true), date).is_err());
    let (mut copy, mut clock, mut replica) = host
        .checkpoint(&w, &sim)
        .unwrap()
        .restore(game.state(), 4)
        .unwrap();
    assert_eq!(
        copy.country_morale_milli("ENG"),
        w.country_morale_milli("ENG")
    );

    // 旧格式顶层必需的两个字段。未派遣时仍是普通行。
    #[derive(serde::Deserialize)]
    struct OldRelation {
        overlord: String,
        kind: augustus_core::SubjectKind,
    }
    let old: OldRelation = serde_json::from_value(
        serde_json::to_value(start.diplomacy().subject("ENG").unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(old.overlord, "FRA");
    assert_eq!(old.kind, start.diplomacy().subject("ENG").unwrap().kind);
    assert!(
        serde_json::from_value::<OldRelation>(
            serde_json::to_value(copy.diplomacy().subject("ENG").unwrap()).unwrap()
        )
        .is_err()
    );
    let mut data = serde_json::to_value(SavedGame::capture(&copy, &sim, "FRA")).unwrap();
    let tie = &mut data["diplomacy"]["subjects"]["ENG"];
    assert!(tie.get("overlord").is_none());
    let tie = &mut tie["with_officers"];
    assert_eq!(tie["overlord"], "FRA");
    tie["type_id"] = "march".into();
    tie["kind"] = serde_json::to_value(augustus_core::SubjectKind::March).unwrap();
    assert!(
        serde_json::from_value::<SavedGame>(data)
            .unwrap()
            .restore(game.state())
            .is_err()
    );
    let mut ai = copy.clone();
    let mut ai_sim = sim.clone();
    ai_sim.advance_days(&mut ai, 20, Some("FRA"));
    assert!(ai.diplomacy().subject("ENG").unwrap().officers);
    assert!(
        ai.country("FRA")
            .unwrap()
            .finances
            .last_settlement()
            .is_some()
    );
    let mut released = copy.clone();
    released
        .execute(
            Command::ReleaseSubject {
                actor: "FRA".into(),
                target: "ENG".into(),
            },
            date,
        )
        .unwrap();
    assert_eq!(released.country_morale_milli("ENG"), morale);
    assert_eq!(released.liberty_desire("ENG"), None);
    let mut inherited = copy.clone();
    inherited
        .absorb_country_provinces(
            "MOS",
            "FRA",
            augustus_core::AbsorptionCause::Inheritance,
            date,
        )
        .unwrap();
    let new_tie = inherited.diplomacy().subject("ENG").unwrap();
    assert_eq!(new_tie.overlord, "MOS");
    assert!(!new_tie.officers);
    assert_eq!(inherited.country_morale_milli("ENG"), morale);
    assert!(inherited.execute(toggle("FRA", "ENG", true), date).is_err());
    inherited.execute(toggle("MOS", "ENG", true), date).unwrap();
    let mut renamed = copy.clone();
    renamed.change_tag_atomic("ENG", "NOV", date).unwrap();
    assert!(renamed.diplomacy().subject("NOV").unwrap().officers);
    assert_eq!(
        renamed.country_morale_milli("NOV"),
        w.country_morale_milli("ENG")
    );
    let mut switched = copy.diplomacy().clone();
    switched.add_subject("FRA", "ENG", augustus_core::SubjectKind::March);
    let mut changed = copy.with_diplomacy(switched);
    assert!(changed.execute(toggle("FRA", "ENG", true), date).is_err());
    assert_eq!(changed.country_morale_milli("ENG"), morale);
    let mut sink = EventSink::for_commit();
    let (transfer, _) = host
        .seal(
            &mut w,
            &mut sim,
            vec![augustus_core::lockstep::Control::Assign {
                seat: 1,
                peer: Some(3),
            }],
            false,
            &mut sink,
        )
        .unwrap();
    let revoke = Proposal {
        sequence: 2,
        command: toggle("FRA", "ENG", false),
        ..proposal(1)
    };
    assert!(host.submit(1, revoke.clone()).is_err());
    host.submit(3, revoke).unwrap();
    let (recall, outcome) = host
        .seal(&mut w, &mut sim, vec![], false, &mut sink)
        .unwrap();
    assert!(outcome.receipts[0].result.is_ok());
    for frame in [transfer, recall] {
        replica.insert(frame).unwrap();
        replica
            .apply_next(&mut copy, &mut clock, &mut sink)
            .unwrap()
            .unwrap();
    }
    assert_eq!(replica.seat_for_peer(3), Some(1));
    assert!(!copy.diplomacy().subject("ENG").unwrap().officers);
    assert_eq!(copy.country_morale_milli("ENG"), morale);
    assert_eq!(w.country_morale_milli("ENG"), morale);
    assert_eq!(w.liberty_desire("ENG"), start.liberty_desire("ENG"));
}

#[test]
fn officer_layers_replace_or_clear_the_entire_bonus() {
    for (block, delta) in [
        ("send_officers = { discipline = 0.09 }", 90),
        ("send_officers = {}", 0),
    ] {
        let game = camp(block);
        let mut w = game.state().clone();
        w.execute(toggle("FRA", "ENG", true), game.start_date())
            .unwrap();
        assert_eq!(
            rate(&w, "ENG", ModifierKey::Discipline)
                - rate(game.state(), "ENG", ModifierKey::Discipline),
            delta
        );
        assert_eq!(
            w.country_morale_milli("ENG"),
            game.state().country_morale_milli("ENG")
        );
    }
}

#[test]
#[ignore = "requires local EU4 1.37.5 runtime"]
fn real_officers_and_trade_payday() {
    use augustus_eu4::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let content = assemble_rules(
        &root,
        &ModCatalog::default(),
        RulesPreset::Base1375Free.selection(),
    )
    .unwrap();
    let game = OpeningWorld::load_requested(&content.stack, Some("1448.1.31"), None, None)
        .unwrap()
        .0;
    let date = game.start_date();
    let mut w = game.state().clone();
    let mut off = w.clone();
    let cash = |w: &World, tag| w.country(tag).unwrap().finances.treasury();
    let upkeep = |w: &World, tag| w.country_monthly_budget(tag).unwrap().army_maintenance;
    let before = cash(&w, "POL");
    let stock = |w: &World| {
        w.armies()
            .values()
            .filter(|a| a.country == "MOL")
            .flat_map(|a| a.regiments.iter().map(|r| r.morale))
            .collect::<Vec<_>>()
    };
    w.execute(toggle("POL", "MOL", true), date).unwrap();
    assert!(!stock(&w).is_empty());
    assert_eq!(stock(&w), stock(&off));
    assert_eq!(
        rate(&w, "MOL", ModifierKey::Discipline) - rate(&off, "MOL", ModifierKey::Discipline),
        50
    );
    assert_eq!(
        rate(&w, "MOL", ModifierKey::LandMoraleModifier)
            - rate(&off, "MOL", ModifierKey::LandMoraleModifier),
        200
    );
    assert_eq!(
        rate(&w, "POL", ModifierKey::Discipline),
        rate(&off, "POL", ModifierKey::Discipline)
    );
    assert_eq!(cash(&w, "POL"), before);
    let fee = upkeep(&w, "POL") - upkeep(&off, "POL");
    eprintln!(
        "MOL upkeep={} fee={fee} morale={} -> {}",
        upkeep(&w, "MOL"),
        off.country_morale_milli("MOL"),
        w.country_morale_milli("MOL")
    );
    assert_eq!(fee, upkeep(&w, "MOL") * Money::new(33, 2));
    assert_eq!(fee, Money::new(4125, 4));
    assert_eq!(upkeep(&w, "MOL"), upkeep(&off, "MOL"));
    let mut league_only = off.clone();
    let mut officers_only = w.clone();
    assert!(officers_only.leave_trade_league("HSA"));
    assert!(off.leave_trade_league("HSA"));
    for control in [&mut league_only, &mut officers_only] {
        Simulation::new(date).advance_days(control, 1, None);
    }
    let mut sim = Simulation::new(date);
    sim.advance_days(&mut w, 1, None);
    Simulation::new(date).advance_days(&mut off, 1, None);
    let settled = |w: &World, tag| {
        w.country(tag)
            .unwrap()
            .finances
            .last_settlement()
            .unwrap()
            .clone()
    };
    for tag in ["HSA", "RIG"] {
        assert_eq!(settled(&league_only, tag), settled(&w, tag));
        assert_eq!(settled(&officers_only, tag), settled(&off, tag));
    }
    for tag in ["POL", "MOL"] {
        assert_eq!(settled(&league_only, tag), settled(&off, tag));
        assert_eq!(settled(&officers_only, tag), settled(&w, tag));
    }
    drop(officers_only);
    for tag in ["HSA", "RIG", "POL", "MOL"] {
        eprintln!(
            "{tag} active {:?} inactive {:?}",
            settled(&w, tag),
            settled(&off, tag)
        );
    }
    assert_eq!(cash(&w, "POL") - before, settled(&w, "POL").balance());
    assert_eq!(cash(&off, "POL") - cash(&w, "POL"), Money::new(412, 3));
    assert_eq!(settled(&w, "MOL").army_maintenance, Money::new(1250, 3));
    assert_eq!(
        settled(&w, "MOL").army_maintenance,
        settled(&off, "MOL").army_maintenance
    );
    assert_eq!(settled(&w, "HSA").trade, Money::new(2870, 3));
    assert_eq!(settled(&off, "HSA").trade, Money::new(1011, 3));
    assert_eq!(settled(&w, "RIG").production, Money::new(189, 3));
    assert_eq!(settled(&off, "RIG").production, Money::new(170, 3));
    assert_eq!(settled(&w, "HSA").army_maintenance, Money::new(2187, 3));
    assert_eq!(settled(&off, "HSA").army_maintenance, Money::new(3437, 3));
    assert_eq!(settled(&w, "RIG").trade, Money::new(701, 3));
    assert_eq!(settled(&off, "RIG").trade, Money::new(1263, 3));
    assert_eq!(settled(&w, "POL").army_maintenance, Money::new(6662, 3));
    assert_eq!(settled(&off, "POL").army_maintenance, Money::new(6250, 3));
    let mut resumed = SavedGame::capture(&w, &sim, "POL")
        .restore(game.state())
        .unwrap();
    assert_eq!(upkeep(&resumed.world, "POL"), upkeep(&w, "POL"));
    let mut control_clock = Simulation::new(sim.clock().date());
    control_clock.advance_days(&mut league_only, 28, None);
    resumed
        .simulation
        .advance_days(&mut resumed.world, 28, None);
    assert_eq!(
        cash(&league_only, "POL") - cash(&resumed.world, "POL"),
        Money::new(825, 3)
    );
    assert_eq!(
        settled(&resumed.world, "POL").army_maintenance
            - settled(&league_only, "POL").army_maintenance,
        Money::new(413, 3)
    );
    let recall_date = resumed.simulation.clock().date();
    resumed
        .world
        .execute(toggle("POL", "MOL", false), recall_date)
        .unwrap();
    assert_eq!(upkeep(&resumed.world, "POL"), upkeep(&league_only, "POL"));
    assert_eq!(
        resumed.world.country_morale_milli("MOL"),
        league_only.country_morale_milli("MOL")
    );
    control_clock.advance_days(&mut league_only, 31, None);
    resumed
        .simulation
        .advance_days(&mut resumed.world, 31, None);
    assert_eq!(
        cash(&league_only, "POL") - cash(&resumed.world, "POL"),
        Money::new(825, 3)
    );
    assert_eq!(
        settled(&resumed.world, "POL").army_maintenance,
        settled(&league_only, "POL").army_maintenance
    );
}
