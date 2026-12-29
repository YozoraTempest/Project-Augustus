// SPDX-License-Identifier: GPL-3.0-only

use super::*;

fn capacity_opening(base: &str, count: u32, faith: &str) -> OpeningWorld {
    capacity_rules(
        &format!("base_values = {{ global_missionary_strength = 0.04 {base} }}"),
        count,
        faith,
    )
}

fn capacity_rules(statics: &str, count: u32, faith: &str) -> OpeningWorld {
    assembly_overlay(2, "", "", "", |write| {
        write("common/static_modifiers/zz_capacity.txt", statics);
        write(
            "common/religions/faith.txt",
            &format!(
                "sky = {{ dawn = {{ icon = 1 country = {{ {faith} }} }} dusk = {{ icon = 2 }} }}"
            ),
        );
        write(
            "history/countries/FRA - Fen.txt",
            "government = monarchy\ntechnology_group = belt\ncapital = 2\nadd_government_reform = alpha_reform\nadd_government_reform = gamma_reform\nreligion = dawn\n",
        );
        for file in ["1 - Dawn", "2 - Lark", "3 - Gale"] {
            let path = format!("history/provinces/{file}.txt");
            write(
                &path,
                &(fs::read_to_string(Path::new(ROOT).join(&path)).unwrap() + "\nreligion = dusk\n"),
            );
        }
        let mut issues = (0..count)
            .map(|n| {
                format!(
                    "proposal_{n} = {{ category = 2 allow = {{}} effect = {{ add_dip_power = 7 }}
              modifier = {{ development_cost = -0.08 }} }}\n"
                )
            })
            .collect::<String>();
        issues.push_str(
            "blocked = { category = 2 chance = { factor = 0 } allow = {}
            effect = { add_dip_power = 7 } modifier = { development_cost = -0.08 } }",
        );
        write("common/parliament_issues/motions.txt", &issues);
    })
}

fn capacity_save(w: &World, sim: &Simulation, d: GameDate) -> SaveEnvelope {
    SaveEnvelope {
        rules_selection: Default::default(),
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "eu4".into(),
        content_root: "mini".into(),
        debug_tainted: false,
        opening_date: d,
        game: SavedGame::capture(w, sim, PLAYER),
    }
}

fn check_missionaries(w: &World, sim: &Simulation, capacity: u32, used: u32) {
    use augustus_core::script::{CompareOp, Evaluator, Metric, ScopeContext, TriggerExpr};
    assert_eq!(w.missionaries(PLAYER), Some((capacity, used)));
    let view = faith_view(&session_read(w, sim, Some(PLAYER)));
    assert_eq!(view.missionaries, Some((capacity, used)));
    assert_eq!(
        view.conversions
            .iter()
            .filter(|c| c.progress.is_some())
            .count(),
        used as usize
    );
    assert!(Evaluator::new(w, sim.clock().date(), None).eval_bool(
        &ScopeContext::country(PLAYER),
        &TriggerExpr::Compare(Metric::NumOfMissionaries, CompareOp::Eq, capacity.into())
    ));
}

#[test]
fn missionary_capacity_applies_to_quotes_dispatch_and_private_queries() {
    for (base, expected) in [
        ("missionaries = 1", 1),
        ("missionaries = 2", 2),
        ("missionaries = 0", 0),
        ("", 1),
    ] {
        let o = capacity_opening(base, 4, "");
        let d = o.start_date();
        let sim = Simulation::new(d);
        let mut w = o.state().clone();
        let auto = |count| Command::SetAutomaticMissionaries {
            country: PLAYER.into(),
            count,
        };
        let manual = |province| Command::StartConversion {
            country: PLAYER.into(),
            province,
        };
        check_missionaries(&w, &sim, expected, 0);
        assert_eq!(
            w.execute(auto(expected + 1), d),
            Err(augustus_core::CommandError::Conversion(
                augustus_core::ConversionError::Capacity
            ))
        );
        if expected > 0 {
            w.quote_conversion(PLAYER, 1, d).unwrap();
            w.execute(manual(1), d).unwrap();
        }
        w.execute(auto(expected), d).unwrap();
        check_missionaries(&w, &sim, expected, expected);
        assert_eq!(
            w.quote_conversion(PLAYER, 3, d),
            Err(augustus_core::ConversionError::Capacity)
        );
        assert_eq!(
            w.execute(manual(3), d),
            Err(augustus_core::CommandError::Conversion(
                augustus_core::ConversionError::Capacity
            ))
        );
    }
}

#[test]
fn missionary_faith_and_peace_follow_the_current_country() {
    use augustus_core::{FaithChangeOrigin, OpeningWarSpec};
    for (faith, peace, capacity) in [(2, 4, 9), (0, 4, 7), (2, 0, 5), (2, -2, 3)] {
        let o = capacity_rules(
            &format!("base_values = {{ missionaries = 3 }} peace = {{ missionaries = {peace} }}"),
            4,
            &format!("missionaries = {faith}"),
        );
        let mut w = o.state().clone();
        let d = o.start_date();
        let sim = Simulation::new(d);
        let flat = |w: &World| {
            w.country_modifier_breakdown(PLAYER, ModifierKey::Missionaries)
                .unwrap()
                .flat_total
        };
        check_missionaries(&w, &sim, capacity, 0);
        assert_eq!(flat(&w), Money::from(peace + faith));
        w.change_state_religion(PLAYER, "dusk", d, FaithChangeOrigin::Script, None)
            .unwrap();
        check_missionaries(&w, &sim, (3 + peace) as u32, 0);
        assert_eq!(flat(&w), Money::from(peace));
        w.change_state_religion(PLAYER, "dawn", d, FaithChangeOrigin::Script, None)
            .unwrap();
        let mut war = w.with_opening_wars(
            vec![OpeningWarSpec {
                started_on: d,
                casus_belli: Default::default(),
                attackers: vec![(PLAYER.into(), d)],
                defenders: vec![("ENG".into(), d)],
            }],
            vec![],
        );
        check_missionaries(&war, &sim, 3 + faith as u32, 0);
        assert_eq!(flat(&war), Money::from(faith));
        war.make_peace(PLAYER, "ENG", &[], d).unwrap();
        check_missionaries(&war, &sim, capacity, 0);
    }
}

fn offered(w: &World, date: GameDate) -> Vec<String> {
    let QueryResponse::Parliament(view) = w.execute_query(
        &SeatSyncTarget::Country(PLAYER.into()),
        &[],
        LedgerPolicy::Limited,
        date,
        &QueryRequest::Parliament,
    ) else {
        panic!("missing parliament")
    };
    assert_eq!(view.seat_count, 1);
    match view.phase {
        ParliamentPhaseView::Offered { issues, .. } => {
            assert!(view.issue_quotes.iter().map(|q| &q.issue_id).eq(&issues));
            issues
        }
        ParliamentPhaseView::Idle => vec![],
        other => panic!("{other:?}"),
    }
}

#[test]
fn parliament_capacity_bounds_the_eligible_pool_monthly_draw_and_restore() {
    use augustus_core::DebateBlock;
    for (base, count, limit) in [
        ("num_of_parliament_issues = 10", 26, 10),
        ("num_of_parliament_issues = 2", 26, 2),
        ("num_of_parliament_issues = 10", 4, 4),
        ("num_of_parliament_issues = 0", 26, 0),
        ("", 26, 2),
    ] {
        let o = capacity_opening(base, count, "");
        let mut w = o.state().clone();
        let d = o.start_date();
        let mut sim = Simulation::new(d);
        let pool = w.parliament_issue_pool(PLAYER, d, None).unwrap();
        assert!(pool.excluded.contains_key("blocked"));
        assert_eq!((pool.weights.len(), pool.limit), (count as usize, limit));
        let rng = w.script_state().rng.state();
        sim.advance_days(&mut w, 20, Some(PLAYER));
        let date = sim.clock().date();
        let issues = offered(&w, date);
        assert_eq!(issues.len(), limit);
        if limit == 0 {
            assert_eq!(w.script_state().rng.state(), rng);
        }
        let r = SavedGame::capture(&w, &sim, PLAYER)
            .restore(o.state())
            .unwrap();
        assert_eq!(offered(&r.world, date), issues);
        assert_eq!(
            r.world.script_state().rng.state(),
            w.script_state().rng.state()
        );
    }
    let negative = capacity_rules(
        "base_values = { num_of_parliament_issues = 1 } peace = { num_of_parliament_issues = -3 }",
        4,
        "",
    );
    assert_eq!(
        negative
            .state()
            .parliament_issue_pool(PLAYER, negative.start_date(), None)
            .unwrap()
            .limit,
        0
    );
    let missing = assembly_overlay(2, "", "", "", |write| {
        write("common/defines/assembly.lua", "")
    });
    assert_eq!(
        missing
            .state()
            .parliament_issue_pool(PLAYER, missing.start_date(), None),
        Err(DebateBlock::BrokenReference)
    );
    let bad = capacity_opening("num_of_parliament_issues = 1.5", 4, "");
    assert_eq!(
        bad.state()
            .parliament_issue_pool(PLAYER, bad.start_date(), None),
        Err(DebateBlock::Unsupported)
    );
}

fn country_row(value: &mut Value) -> &mut Value {
    value["game"]["countries"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|row| row["tag"] == PLAYER)
        .unwrap()
}

#[test]
fn v26_capacity_preserves_paid_conversions_and_offer_order_without_redrawing() {
    // 用公开命令和旧上限构造同形的历史行，不依赖本机存档。
    let source = capacity_opening("missionaries = 2 num_of_parliament_issues = 4", 26, "");
    let d = source.start_date();
    let mut w = source.state().clone();
    let mut sim = Simulation::new(d);
    w.execute(
        Command::StartConversion {
            country: PLAYER.into(),
            province: 1,
        },
        d,
    )
    .unwrap();
    w.execute(
        Command::SetAutomaticMissionaries {
            country: PLAYER.into(),
            count: 2,
        },
        d,
    )
    .unwrap();
    sim.advance_days(&mut w, 20, Some(PLAYER));
    let date = sim.clock().date();
    let issues = offered(&w, date);
    assert_eq!(issues.len(), 4);
    let mut old = json!(capacity_save(&w, &sim, d));
    old["schema_version"] = json!(26);
    let bytes = serde_json::to_vec(&old).unwrap();
    assert!(SaveCodec::decode_current_json(&bytes).is_err());
    let legacy = SaveCodec::decode_json(&bytes).unwrap();
    assert!(SaveCodec::encode_json(&legacy).is_err());
    let o = capacity_opening("missionaries = 1 num_of_parliament_issues = 2", 26, "");
    let mut r = legacy.game.restore(o.state()).unwrap();
    check_missionaries(&r.world, &r.simulation, 1, 2);
    assert_eq!(r.world.country(PLAYER).unwrap().automatic_missionaries, 1);
    assert_eq!(offered(&r.world, date), issues[..2]);
    assert_eq!(
        r.world.script_state().rng.state(),
        w.script_state().rng.state()
    );
    assert_eq!(
        r.world.country(PLAYER).unwrap().finances.treasury(),
        w.country(PLAYER).unwrap().finances.treasury()
    );
    for id in 1..=2 {
        assert_eq!(
            r.world.province(id).unwrap().conversion,
            w.province(id).unwrap().conversion
        );
    }
    assert_eq!(
        r.world.quote_manual_conversion(PLAYER, 3, date),
        Err(augustus_core::ConversionError::Capacity)
    );
    let (seat, _) = r.world.extract_seat_baseline(
        SeatSyncTarget::Country(PLAYER.into()),
        &r.world.visibility_for(Some(PLAYER)),
        SeatFrame {
            date,
            humans: &[PLAYER],
            events: &[],
        },
    );
    let mut mirror = o.state().clone();
    mirror
        .apply_authoritative_baseline(o.state(), &seat)
        .unwrap();
    check_missionaries(&mirror, &r.simulation, 1, 2);
    assert_eq!(offered(&mirror, date), issues[..2]);

    // 另一席即使看得到这些省份，也不能拿到我方的在途任务和候选。
    let mut sight = r.world.visibility_for(Some("ENG"));
    sight[1..=2].fill(2);
    let (other, _) = r.world.extract_seat_baseline(
        SeatSyncTarget::Country("ENG".into()),
        &sight,
        SeatFrame {
            date,
            humans: &[PLAYER, "ENG"],
            events: &[],
        },
    );
    let own = other.initial.own.as_ref().unwrap();
    assert_eq!(own.automatic_missionaries, Some(0));
    assert_eq!(
        own.parliament.as_ref(),
        Some(r.world.country("ENG").unwrap().parliament())
    );
    for id in 1..=2 {
        assert_eq!(other.initial.provinces[&id].conversion, Some(None));
    }

    let current = capacity_save(&r.world, &r.simulation, d);
    let bytes = SaveCodec::encode_json(&current).unwrap();
    let mut second = SaveCodec::decode_current_json(&bytes)
        .unwrap()
        .game
        .restore(o.state())
        .unwrap();
    assert_eq!(offered(&second.world, date), issues[..2]);
    assert_eq!(
        second.world.script_state().rng.state(),
        w.script_state().rng.state()
    );
    assert_eq!(
        second.world.country(PLAYER).unwrap().finances.treasury(),
        w.country(PLAYER).unwrap().finances.treasury()
    );
    for id in 1..=2 {
        assert_eq!(
            second.world.province(id).unwrap().conversion,
            w.province(id).unwrap().conversion
        );
    }
    for game in [&mut r, &mut second] {
        game.simulation
            .advance_days(&mut game.world, 31, Some(PLAYER));
        check_missionaries(&game.world, &game.simulation, 1, 2);
        assert_eq!(
            offered(&game.world, game.simulation.clock().date()),
            issues[..2]
        );
    }
    assert_eq!(
        r.world.script_state().rng.state(),
        second.world.script_state().rng.state()
    );

    // 先释放一名仍然满员，第二名返回后才可自动补派。
    for province in [1, 2] {
        r.world
            .execute(
                Command::CancelConversion {
                    country: PLAYER.into(),
                    province,
                },
                r.simulation.clock().date(),
            )
            .unwrap();
        r.simulation.advance_days(&mut r.world, 1, Some(PLAYER));
        check_missionaries(&r.world, &r.simulation, 1, 1);
    }

    let restore = |value: &Value| {
        SaveCodec::decode_json(&serde_json::to_vec(value).unwrap())
            .unwrap()
            .game
            .restore(o.state())
    };
    for (key, bad) in [
        ("automatic_missionaries", json!(3)),
        ("automatic_missionary_targets", json!([2, 2])),
        ("automatic_missionary_targets", json!([2, 3])),
    ] {
        let mut invalid = old.clone();
        country_row(&mut invalid)[key] = bad;
        assert!(restore(&invalid).is_err());
    }
    for id in [&issues[0], "absent", "blocked"] {
        let mut invalid = old.clone();
        country_row(&mut invalid)["parliament"]["phase"]["offered"]["issues"][3] = json!(id);
        assert!(restore(&invalid).is_err());
    }
    let mut excess = old.clone();
    country_row(&mut excess)["parliament"]["phase"]["offered"]["issues"]
        .as_array_mut()
        .unwrap()
        .push(json!(
            (0..26)
                .map(|n| format!("proposal_{n}"))
                .find(|id| !issues.contains(id))
                .unwrap()
        ));
    assert!(restore(&excess).is_err());
    // 缺键只给一个默认名额，不能把默认值当作旧通用表中的第二笔。
    for base in [
        "num_of_parliament_issues = 2",
        "num_of_parliament_issues = 2 missionaries = 0",
    ] {
        let restricted = capacity_opening(base, 26, "");
        assert!(
            SaveCodec::decode_json(&serde_json::to_vec(&old).unwrap())
                .unwrap()
                .game
                .restore(restricted.state())
                .is_err()
        );
    }
    let mut current = json!(current);
    for key in ["automatic_missionaries", "parliament"] {
        let valid = country_row(&mut current)[key].clone();
        country_row(&mut current)[key] = country_row(&mut old)[key].clone();
        assert!(restore(&current).is_err());
        country_row(&mut current)[key] = valid;
    }
}

#[test]
fn missionary_idea_survives_the_expiry_of_an_event_modifier() {
    let o = assembly_overlay(2, "", "", "", |write| {
        write(
            "common/religions/faith.txt",
            "sky = { dawn = { icon = 1 country = { missionaries = 1 } } }",
        );
        write(
            "common/static_modifiers/zz.txt",
            "base_values = { missionaries = 1 }",
        );
        write(
            "common/ideas/teachers.txt",
            "teachers = { free = yes trigger = { tag = FRA } start = { missionaries = 2 } }",
        );
        write(
            "common/event_modifiers/visitors.txt",
            "visitors = { missionaries = 3 }",
        );
        write(
            "history/countries/FRA - Fen.txt",
            "capital = 2 technology_group = belt religion = dawn add_country_modifier = { name = visitors duration = 3 }",
        );
    });
    let mut w = o.state().clone();
    let mut sim = Simulation::new(o.start_date());
    check_missionaries(&w, &sim, 7, 0);
    sim.advance_days(&mut w, 4, Some(PLAYER));
    check_missionaries(&w, &sim, 4, 0);
}

#[test]
fn v26_cross_block_capacity_clears_unselected_offers_and_keeps_debates() {
    use augustus_core::ParliamentPhase;
    let source = capacity_opening("missionaries = 2 num_of_parliament_issues = 4", 4, "");
    let mut w = source.state().clone();
    let d = source.start_date();
    let mut sim = Simulation::new(d);
    w.execute(
        Command::SetAutomaticMissionaries {
            country: PLAYER.into(),
            count: 2,
        },
        d,
    )
    .unwrap();
    sim.advance_days(&mut w, 20, Some(PLAYER));
    let date = sim.clock().date();
    let issues = offered(&w, date);
    // 末段缺议题数，现行回退 define 2，和平 -2；旧通用表还保留前段 4。
    // 同时基础传教士显式为零，旧国教 +1 曾计入两次。
    let o = capacity_rules(
        "base_values = { num_of_parliament_issues = 4 }
         base_values = { missionaries = 0 global_missionary_strength = 0.04 }
         peace = { num_of_parliament_issues = -2 }",
        4,
        "missionaries = 1",
    );
    let resume = |world: &World| {
        let mut value = json!(capacity_save(world, &sim, d));
        value["schema_version"] = json!(26);
        SaveCodec::decode_json(&serde_json::to_vec(&value).unwrap())
            .unwrap()
            .game
            .restore(o.state())
            .unwrap()
    };
    let r = resume(&w);
    assert!(offered(&r.world, date).is_empty());
    assert_eq!(
        r.world.script_state().rng.state(),
        w.script_state().rng.state()
    );
    check_missionaries(&r.world, &r.simulation, 1, 2);
    assert_eq!(r.world.country(PLAYER).unwrap().automatic_missionaries, 1);
    let mut after = json!(capacity_save(&r.world, &r.simulation, d));
    assert_eq!(
        country_row(&mut after)["automatic_missionary_targets"],
        json!([1])
    );

    w.execute(
        Command::EnactDecision {
            country: PLAYER.into(),
            decision_id: "fund".into(),
        },
        date,
    )
    .unwrap();
    let expected = w
        .quote_parliament_issue(PLAYER, &issues[0], date, Some(&[PLAYER]))
        .unwrap();
    w.execute(
        Command::StartParliamentDebate {
            country: PLAYER.into(),
            issue_id: issues[0].clone(),
            expected,
        },
        date,
    )
    .unwrap();
    assert!(matches!(
        w.country(PLAYER).unwrap().parliament().phase,
        ParliamentPhase::Debating { .. }
    ));
    let r = resume(&w);
    assert_eq!(
        w.country(PLAYER).unwrap().parliament(),
        r.world.country(PLAYER).unwrap().parliament()
    );
    assert_eq!(
        r.world.script_state().rng.state(),
        w.script_state().rng.state()
    );
    SavedGame::capture(&r.world, &r.simulation, PLAYER)
        .restore(o.state())
        .unwrap();
}
