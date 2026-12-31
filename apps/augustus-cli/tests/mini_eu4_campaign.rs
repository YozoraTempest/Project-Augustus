// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    EventSink, ModifierKey, ModifierSource, Money, SaveCodec, SaveEnvelope, SavedGame, Simulation,
    UnitKind, World,
    campaign::CampaignOptions,
    lockstep::{Checkpoint, Control, Host, Seat},
};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};
use std::fs;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/mini_eu4");

fn opening(extra: &str) -> OpeningWorld {
    try_opening(extra).unwrap()
}

fn try_opening(extra: &str) -> Result<OpeningWorld, augustus_eu4::Error> {
    let dir = tempfile::tempdir().unwrap();
    let common = dir.path().join("common");
    fs::create_dir_all(common.join("static_modifiers")).unwrap();
    fs::write(
        common.join("historial_lucky.txt"),
        "FRA = { always = yes } ENG = { NOT = { exists = ZZZ is_year = 1500 } }",
    )
    .unwrap();
    fs::write(
        common.join("static_modifiers/first.txt"),
        "difficulty_easy_player = { global_tax_income = 96 interest = -3 }",
    )
    .unwrap();
    fs::write(common.join("static_modifiers/second.txt"),format!("
 difficulty_easy_player = {{ global_tax_income = 36 global_tax_income = 12 }}
 difficulty_very_easy_player = {{ manpower_recovery_speed = 0.5 global_regiment_cost = -0.2 interest = -1 }}
 difficulty_hard_ai = {{ global_tax_income = 24 }}
 difficulty_very_hard_ai = {{ land_forcelimit_modifier = 1 }}
 ai_nation = {{ diplomats = 2 }}
 luck = {{ global_tax_income = 48 }}
 {extra}")).unwrap();
    let mut layers = ContentStack::single_base(ROOT).layers().to_vec();
    layers.push(ContentLayer {
        id: "mod:campaign".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(dir.path().into()),
        replace_paths: vec![],
    });
    OpeningWorld::load_from_stack(&ContentStack::from_layers(layers))
}

fn start(content: &World, difficulty: &str, luck: &str) -> World {
    let mut w = content.clone();
    w.configure_campaign(CampaignOptions::parse(difficulty, luck, None).unwrap())
        .unwrap();
    w.set_local_control(Some("FRA"));
    w
}

fn bonus(w: &World, tag: &str, key: ModifierKey) -> Money {
    w.country_modifier_breakdown(tag, key)
        .unwrap()
        .entries
        .into_iter()
        .filter_map(|e| match (e.source, e.value) {
            (ModifierSource::Campaign { .. }, augustus_core::ModifierValue::Flat(v)) => Some(v),
            _ => None,
        })
        .sum()
}

#[test]
fn exclusive_blocks_and_monthly_receipts() {
    use ModifierKey::*;
    let o = opening("");
    let content = o.state();
    assert_eq!(bonus(content, "ENG", Diplomats), Money::ZERO);
    let mut normal = start(content, "normal", "off");
    let mut easy = start(content, "easy", "off");
    assert_eq!(bonus(&normal, "ENG", Diplomats), Money::from(2));
    assert_eq!(bonus(&normal, "FRA", Diplomats), Money::ZERO);
    assert_eq!(bonus(&easy, "FRA", GlobalTaxIncome), Money::from(12));
    let mut very = start(content, "very_easy", "off");
    assert_eq!(bonus(&very, "FRA", GlobalTaxIncome), Money::ZERO);
    let hard = start(content, "hard", "historical");
    assert_eq!(bonus(&hard, "ENG", GlobalTaxIncome), Money::from(72));
    assert_eq!(bonus(&hard, "FRA", GlobalTaxIncome), Money::ZERO);
    let highest = start(content, "very_hard", "off");
    assert_eq!(bonus(&highest, "ENG", GlobalTaxIncome), Money::ZERO);
    assert!(highest.country_land_force_limit("ENG") > normal.country_land_force_limit("ENG"));
    for w in [&mut normal, &mut easy, &mut very] {
        w.take_loan("FRA", o.start_date()).unwrap();
        let cash = w.country("FRA").unwrap().finances.treasury();
        let cost = w.recruitment_terms(1, UnitKind::Infantry).0;
        w.start_recruitment("FRA", 1, UnitKind::Infantry, o.start_date())
            .unwrap();
        assert_eq!(cash - w.country("FRA").unwrap().finances.treasury(), cost);
        let mut sim = Simulation::new(o.start_date());
        sim.advance_days(w, 21, Some("FRA"));
        let f = &w.country("FRA").unwrap().finances;
        eprintln!(
            "cost {cost}, loan {}, tax {}, manpower {:?}",
            f.loans()[0].annual_interest_permille,
            f.last_settlement().unwrap().tax,
            w.country_manpower("FRA")
        );
    }
    let n = &normal.country("FRA").unwrap().finances;
    let e = &easy.country("FRA").unwrap().finances;
    let v = &very.country("FRA").unwrap().finances;
    assert_eq!(
        e.last_settlement().unwrap().tax - n.last_settlement().unwrap().tax,
        Money::ONE
    );
    assert_eq!(
        n.loans()[0].annual_interest_permille,
        e.loans()[0].annual_interest_permille
    );
    assert_eq!(
        n.loans()[0].annual_interest_permille,
        v.loans()[0].annual_interest_permille + 10
    );
    assert!(
        very.country_manpower("FRA").unwrap().available
            > normal.country_manpower("FRA").unwrap().available
    );
    assert!(
        very.recruitment_terms(1, UnitKind::Infantry).0
            < normal.recruitment_terms(1, UnitKind::Infantry).0
    );
}

#[test]
fn checkpoint_replays_assignment_and_reservation() {
    use ModifierKey::*;
    let o = opening("");
    let mut w = o.state().clone();
    w.configure_campaign(CampaignOptions::parse("easy", "historical", None).unwrap())
        .unwrap();
    let mut sim = Simulation::new(o.start_date());
    let mut host = Host::new(
        &mut w,
        1,
        [(
            1,
            Seat {
                country: "FRA".into(),
                peer: Some(2),
            },
        )]
        .into(),
        true,
        8,
    )
    .unwrap();
    let mut events = EventSink::new(50);
    let bytes = serde_json::to_vec(&host.checkpoint(&w, &sim).unwrap()).unwrap();
    let (mut replay, mut clock, mut replica) = serde_json::from_slice::<Checkpoint>(&bytes)
        .unwrap()
        .restore(o.state(), 4)
        .unwrap();
    assert!(
        host.seal(
            &mut w,
            &mut sim,
            vec![Control::Assign {
                seat: 9,
                peer: None
            }],
            false,
            &mut events
        )
        .is_err()
    );
    assert_eq!(bonus(&w, "FRA", GlobalTaxIncome), Money::from(12));
    for peer in [None, Some(2)] {
        let (frame, _) = host
            .seal(
                &mut w,
                &mut sim,
                vec![Control::Assign { seat: 1, peer }],
                false,
                &mut events,
            )
            .unwrap();
        replica.insert(frame).unwrap();
        replica
            .apply_next(&mut replay, &mut clock, &mut events)
            .unwrap()
            .unwrap();
        for world in [&w, &replay] {
            assert_eq!(
                bonus(world, "FRA", GlobalTaxIncome),
                Money::from(if peer.is_some() { 12 } else { 0 })
            );
            assert_eq!(bonus(world, "FRA", Diplomats), Money::ZERO);
            assert_eq!(bonus(world, "ENG", GlobalTaxIncome), Money::from(48));
        }
    }
    w.set_local_control(Some("ENG"));
    assert_eq!(bonus(&w, "ENG", GlobalTaxIncome), Money::from(12));
    w.set_local_control(None);
    assert_eq!(bonus(&w, "ENG", GlobalTaxIncome), Money::from(48));
    assert_eq!(bonus(&w, "FRA", Diplomats), Money::from(2));
}

#[test]
fn current_save_roundtrip_and_absent_or_invalid_campaign() {
    let o = opening("");
    let w = start(o.state(), "hard", "random");
    let envelope = SaveEnvelope {
        schema_version: augustus_core::SAVE_SCHEMA_VERSION,
        module_id: "eu4".into(),
        content_root: ROOT.into(),
        opening_date: o.start_date(),
        rules_selection: w.rules_selection().clone(),
        debug_tainted: false,
        game: SavedGame::capture(&w, &Simulation::new(o.start_date()), "FRA"),
    };
    let bytes = SaveCodec::encode_json(&envelope).unwrap();
    let decode = |bytes: &[u8]| {
        SaveCodec::decode_current_json(bytes)
            .unwrap()
            .game
            .restore(o.state())
    };
    let restored = decode(&bytes).unwrap();
    assert_eq!(restored.world.campaign_options(), w.campaign_options());
    let mut json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let initial = &json["game"]["campaign"];
    assert_eq!(initial["lucky"][0]["tag"], "ENG");
    assert_eq!(initial["lucky"].as_array().unwrap().len(), 1);
    assert_eq!(
        *initial,
        serde_json::to_value(SavedGame::capture(
            &restored.world,
            &restored.simulation,
            "FRA"
        ))
        .unwrap()["campaign"]
    );
    let mut invalid = json.clone();
    invalid["game"]["campaign"]["control"]["players"][0]["generation"] = serde_json::json!(0);
    assert!(decode(&serde_json::to_vec(&invalid).unwrap()).is_err());
    invalid = json.clone();
    invalid["game"]["campaign"]["options"]["luck"] = serde_json::json!("off");
    assert!(decode(&serde_json::to_vec(&invalid).unwrap()).is_err());
    invalid = json.clone();
    let first = initial["lucky"][0].clone();
    invalid["game"]["campaign"]["lucky"] = serde_json::json!([first, first]);
    assert!(decode(&serde_json::to_vec(&invalid).unwrap()).is_err());
    json["game"].as_object_mut().unwrap().remove("campaign");
    assert!(SaveCodec::decode_current_json(&serde_json::to_vec(&json).unwrap()).is_err());
}

#[test]
#[ignore = "requires read-only EU4 1.37.5 installation"]
fn installation_campaign() {
    let root = std::env::var("EU4_GAME_DIR").unwrap();
    let o = OpeningWorld::load(root).unwrap();
    let initial = o.state();
    let normal = start(initial, "normal", "off");
    let easy = start(initial, "easy", "off");
    let very = start(initial, "very_easy", "off");
    let hard = start(initial, "hard", "off");
    let highest = start(initial, "very_hard", "off");
    let historical = start(initial, "normal", "historical");
    use ModifierKey::*;
    let keys = [
        AdvisorPool,
        AeImpact,
        BuildCost,
        CoreCreationCost,
        Defensiveness,
        DevelopmentCost,
        DiplomaticReputation,
        DiplomaticUpkeep,
        Diplomats,
        EmbracementCost,
        FreeLeaderPool,
        GlobalInstitutionSpread,
        GlobalManpowerModifier,
        GlobalMissionaryStrength,
        GlobalRegimentCost,
        GlobalShipCost,
        GlobalTaxIncome,
        GlobalUnrest,
        GoverningCapacityModifier,
        IdeaCost,
        ImproveRelationModifier,
        InflationReduction,
        InterestRate,
        LandForcelimitModifier,
        YearlyLegitimacy,
        ManpowerRecoverySpeed,
        MercenaryCost,
        MissionaryMaintenanceCost,
        MonthlySplendor,
        NavalForcelimitModifier,
        ProductionEfficiency,
        YearlyRepublicanTradition,
        SailorsRecoverySpeed,
        SiegeAbility,
        SpyOffence,
        StabilityCostModifier,
        WarExhaustion,
        YearlyCorruption,
    ];
    for (w, t, name, n) in [
        (&very, "FRA", "difficulty_very_easy_player", 20),
        (&easy, "FRA", "difficulty_easy_player", 5),
        (&hard, "ENG", "difficulty_hard_ai", 6),
        (&highest, "ENG", "difficulty_very_hard_ai", 17),
        (&historical, "ENG", "luck", 18),
        (&normal, "ENG", "ai_nation", 3),
    ] {
        let present = keys
            .iter()
            .filter(|&&key| {
                w.country_modifier_breakdown(t, key)
                    .unwrap()
                    .entries
                    .iter()
                    .filter(|e| matches!(&e.source,ModifierSource::Campaign{block} if block==name))
                    .count()
                    == 1
            })
            .count();
        assert_eq!(present, n, "{name}");
    }
    let lucky: Vec<_> = historical
        .country_tags()
        .filter(|t| bonus(&historical, t, ModifierKey::MonthlySplendor) > Money::ZERO)
        .collect();
    eprintln!("historical {lucky:?}");
    assert_eq!(lucky.len(), 8);
    let draw = |seed| {
        let mut world = initial.clone();
        world
            .configure_campaign(CampaignOptions::parse("normal", "random", Some(seed)).unwrap())
            .unwrap();
        world.set_local_control(Some("FRA"));
        let mut chosen = world
            .country_tags()
            .filter(|t| bonus(&world, t, MonthlySplendor) > Money::ZERO)
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(chosen.len(), 8);
        assert!(!chosen.iter().any(|t| t == "FRA"));
        chosen.sort();
        chosen
    };
    let a = draw(14);
    assert_eq!(a, draw(14));
    assert_ne!(a, draw(15));
    assert!(lucky.iter().any(|t| *t == "ENG"));
    assert!(!lucky.iter().any(|t| *t == "FRA"));
    for (w, t) in [
        (&normal, "FRA"),
        (&easy, "FRA"),
        (&very, "FRA"),
        (&normal, "ENG"),
        (&hard, "ENG"),
        (&highest, "ENG"),
        (&historical, "ENG"),
    ] {
        let id = w.owned_land_provinces(t).next().unwrap();
        eprintln!(
            "{:?} {t} manpower {:?}, limits {:?}/{:?}, diplomats {}, leaders {}, unrest {:?}, recruitment {:?}, tax {}",
            w.campaign_options(),
            w.country_manpower(t),
            w.country_land_force_limit(t),
            w.country_naval_force_limit(t),
            w.diplomat_capacity(t),
            w.free_leader_pool(t),
            w.province_unrest(id, o.start_date()),
            w.recruitment_terms(id, UnitKind::Infantry),
            w.country_monthly_budget(t).unwrap().tax
        );
    }
    assert_eq!(
        normal.diplomat_capacity("ENG"),
        initial.diplomat_capacity("ENG") + 1
    );
    assert_eq!(
        normal.free_leader_pool("ENG"),
        initial.free_leader_pool("ENG") + 1
    );
    assert!(very.country_land_force_limit("FRA") > normal.country_land_force_limit("FRA"));
    assert!(highest.country_naval_force_limit("ENG") > normal.country_naval_force_limit("ENG"));
    let province = normal.owned_land_provinces("ENG").next().unwrap();
    let building = normal
        .building_definitions()
        .values()
        .find(|b| b.cost > Money::ZERO && b.months > 0)
        .unwrap();
    let terms = |w: &World| {
        w.construction_terms(province, building, o.start_date())
            .unwrap()
    };
    let standard = terms(&normal);
    let discounted = terms(&highest);
    assert!(discounted.0 < standard.0);
    assert_eq!(discounted.1, standard.1);
    assert!(highest.idea_cost("ENG") < normal.idea_cost("ENG"));
    assert!(historical.quote_stability("ENG").unwrap() < normal.quote_stability("ENG").unwrap());
    eprintln!(
        "ENG construction {standard:?} -> {discounted:?}, idea {} -> {}, stability {} -> {}",
        normal.idea_cost("ENG"),
        highest.idea_cost("ENG"),
        normal.quote_stability("ENG").unwrap(),
        historical.quote_stability("ENG").unwrap()
    );
    let (regular, lucky) = normal
        .script_catalog()
        .mercenaries
        .templates
        .keys()
        .find_map(|id| {
            let quote = |w: &World| w.quote_mercenary("ENG", id, province, o.start_date()).ok();
            Some((quote(&normal)?, quote(&historical)?))
        })
        .unwrap();
    eprintln!("ENG mercenary {} -> {}", regular.cost, lucky.cost);
    assert!(lucky.cost < regular.cost);
    assert_eq!(lucky.monthly, regular.monthly);
    let ship = normal
        .naval_rules()
        .ships
        .values()
        .find(|s| s.cost > Money::ZERO && s.days > 0)
        .unwrap();
    let ship_price = |w: &World| w.ship_build_cost("ENG", ship);
    let time = |w: &World| w.ship_build_days("ENG", ship, None).unwrap();
    assert!(ship_price(&highest) < ship_price(&normal));
    assert_eq!(time(&highest), time(&normal));
    let mission = |w: &World| {
        w.missionary_monthly_cost("ENG", province, o.start_date())
            .unwrap()
    };
    assert!(mission(&highest) < mission(&hard) && mission(&hard) < mission(&normal));
    assert!(mission(&historical) < mission(&normal));
    let network = augustus_core::espionage::NetworkKey::new("ENG", "FRA");
    let spy = |w: &World| w.spy_rate_breakdown(&network).growth_micro;
    assert!(spy(&historical) > spy(&normal));
    let production = |w: &World| w.country_monthly_budget("FRA").unwrap().production;
    assert!(production(&very) > production(&normal));
    let corruption = |w: &World| w.next_corruption_month("FRA").unwrap().change;
    assert!(corruption(&easy) < corruption(&normal));
    eprintln!(
        "ENG ship {} -> {} in {} days, mission normal/hard/very hard/lucky {}/{}/{}/{}, espionage {} -> {}, FRA production {} -> {}, corruption {} -> {}",
        ship_price(&normal),
        ship_price(&highest),
        time(&normal),
        mission(&normal),
        mission(&hard),
        mission(&highest),
        mission(&historical),
        spy(&normal),
        spy(&historical),
        production(&normal),
        production(&very),
        corruption(&normal),
        corruption(&easy)
    );
    let legitimacy = |w: &World| w.political_changes("ENG").unwrap().2;
    assert!(legitimacy(&historical) > legitimacy(&normal));
    eprintln!(
        "ENG monthly legitimacy milli {} -> {}",
        legitimacy(&normal),
        legitimacy(&historical)
    );
    let capacity = |w: &World| w.administration_assessment("ENG").unwrap().limit;
    assert!(capacity(&historical) > capacity(&normal));
    let development = |w: &World| {
        w.quote_develop_province("ENG", province, augustus_core::DevelopmentKind::Production)
            .unwrap()
    };
    assert!(development(&highest) < development(&normal));
    eprintln!(
        "ENG capacity {} -> {}, development {} -> {}",
        capacity(&normal),
        capacity(&historical),
        development(&normal),
        development(&highest)
    );
    let (base_conversion, lucky_conversion) = historical
        .owned_land_provinces("TUR")
        .find_map(|id| {
            let quote = |w: &World| {
                w.quote_manual_conversion("TUR", id, o.start_date())
                    .ok()
                    .map(|c| c.task.completes_on)
            };
            let pair = (quote(&normal)?, quote(&historical)?);
            (pair.1.year() < 1700).then_some(pair)
        })
        .unwrap();
    eprintln!("TUR conversion {base_conversion} -> {lucky_conversion}");
    assert!(lucky_conversion < base_conversion);
    let advisors = |w: &World| {
        use augustus_core::{QueryRequest, QueryResponse, sync::SeatSyncTarget};
        let response = w.execute_query(
            &SeatSyncTarget::Country("FRA".into()),
            &[],
            Default::default(),
            o.start_date(),
            &QueryRequest::Advisors,
        );
        let QueryResponse::Advisors(quotes) = response else {
            panic!("advisor query unavailable")
        };
        quotes.len()
    };
    eprintln!("FRA advisors {} -> {}", advisors(&normal), advisors(&very));
    assert!(advisors(&very) > advisors(&normal));
    let recovery = |world: &World| {
        let mut w = world.clone();
        let province = w
            .owned_land_provinces("ENG")
            .find(|&id| {
                w.quote_recruitment("ENG", id, UnitKind::Infantry, o.start_date())
                    .is_ok()
            })
            .unwrap();
        w.start_recruitment("ENG", province, UnitKind::Infantry, o.start_date())
            .unwrap();
        let value = w.country_manpower("ENG").unwrap().monthly_recovery;
        eprintln!(
            "ENG after recruitment {:?} recovery {value}",
            w.campaign_options()
        );
        value
    };
    assert!(recovery(&historical) > recovery(&normal));
    assert_eq!(very.relation_slots("FRA"), normal.relation_slots("FRA") + 1);
    assert!(
        very.national_recruitment_cost("FRA", UnitKind::Infantry)
            < normal.national_recruitment_cost("FRA", UnitKind::Infantry)
    );
    assert!(
        highest.national_recruitment_cost("ENG", UnitKind::Infantry)
            < hard.national_recruitment_cost("ENG", UnitKind::Infantry)
    );
}

#[test]
fn ai_affordability_changes_real_recruitment() {
    let o = opening(
        "difficulty_hard_ai = { global_regiment_cost = 1000 } difficulty_very_hard_ai = { global_regiment_cost = -0.9 }",
    );
    let orders = |difficulty| {
        let mut w = start(o.state(), difficulty, "off");
        let mut sim = Simulation::new(o.start_date());
        let result = sim.advance_days(&mut w, 51, Some("FRA"));
        let orders = result
            .peace_decisions
            .iter()
            .filter(|d| d.country == "ENG")
            .flat_map(|d| &d.actions)
            .filter(|a| matches!(a, augustus_core::PeaceAiAction::StartRecruitment { .. }))
            .count();
        eprintln!(
            "{difficulty} {orders} ENG recruitments, cash {}, field cost {}",
            w.country("ENG").unwrap().finances.treasury(),
            w.national_recruitment_cost("ENG", UnitKind::Infantry)
        );
        orders
    };
    assert_eq!(orders("hard"), 0);
    assert!(orders("very_hard") > 0);
}

#[test]
fn disabled_ai_and_explicit_zero() {
    assert!(try_opening("difficulty_hard_ai = { interest = invalid }").is_err());
    let o = opening("ai_nation = { diplomats = 0 }");
    let mut w = o.state().clone();
    w.configure_campaign(CampaignOptions::parse("hard", "historical", None).unwrap())
        .unwrap();
    let _host = Host::new(&mut w, 1, Default::default(), false, 0).unwrap();
    assert_eq!(bonus(&w, "ENG", ModifierKey::GlobalTaxIncome), Money::ZERO);
    let _observer = Host::local(&mut w, 2, None).unwrap();
    assert_eq!(
        bonus(&w, "ENG", ModifierKey::GlobalTaxIncome),
        Money::from(72)
    );
    assert_eq!(
        w.diplomat_capacity("ENG"),
        o.state().diplomat_capacity("ENG")
    );
    assert!(CampaignOptions::parse("hard", "historical", Some(7)).is_err());
    assert!(CampaignOptions::parse("unknown", "off", None).is_err());
}

#[test]
fn serial_and_parallel_replay_keep_luck_across_month_end_handover() {
    use augustus_core::compute::{BatchSize, map_batch};
    let opening = opening("");
    let mut w = start(opening.state(), "hard", "random");
    let mut simulation = Simulation::new(opening.start_date());
    let mut host = Host::new(
        &mut w,
        1,
        [(
            1,
            Seat {
                country: "FRA".into(),
                peer: Some(1),
            },
        )]
        .into(),
        true,
        32,
    )
    .unwrap();
    let checkpoint = serde_json::to_vec(&host.checkpoint(&w, &simulation).unwrap()).unwrap();
    let mut events = EventSink::new(64);
    let mut frames = Vec::new();
    let mut states = Vec::new();
    for day in 1..=22 {
        let controls = match day {
            1 => vec![Control::Pause(false)],
            19 => vec![Control::Assign {
                seat: 1,
                peer: None,
            }],
            21 => vec![Control::Assign {
                seat: 1,
                peer: Some(2),
            }],
            _ => Vec::new(),
        };
        let (frame, _) = host
            .seal(&mut w, &mut simulation, controls, true, &mut events)
            .unwrap();
        frames.push(frame);
        if day >= 19 {
            assert_eq!(
                bonus(&w, "ENG", ModifierKey::GlobalTaxIncome),
                Money::from(72)
            );
            assert_eq!(bonus(&w, "FRA", ModifierKey::Diplomats), Money::ZERO);
            states
                .push(serde_json::to_vec(&SavedGame::capture_observing(&w, &simulation)).unwrap());
        }
    }
    let replay = |&days: &usize| {
        let (mut replica, mut clock, mut receiver) =
            serde_json::from_slice::<Checkpoint>(&checkpoint)
                .unwrap()
                .restore(opening.state(), 32)
                .unwrap();
        let mut sink = EventSink::new(64);
        for frame in &frames[..days] {
            receiver.insert(frame.clone()).unwrap();
            receiver
                .apply_next(&mut replica, &mut clock, &mut sink)
                .unwrap()
                .unwrap();
        }
        serde_json::to_vec(&SavedGame::capture_observing(&replica, &clock)).unwrap()
    };
    for threshold in [usize::MAX, 1] {
        let actual = map_batch(&[19, 20, 21, 22], threshold, BatchSize::Ordinary, replay);
        for (day, (expected, restored)) in states.iter().zip(actual).enumerate() {
            assert!(
                expected == &restored,
                "replay diverged after day {}",
                19 + day
            );
        }
    }
}
