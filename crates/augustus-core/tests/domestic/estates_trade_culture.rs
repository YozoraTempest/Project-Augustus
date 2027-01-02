// SPDX-License-Identifier: GPL-3.0-only
use crate::common;
use ModifierKey as K;
use augustus_core::{
    script::{EffectStmt, TriggerExpr as T},
    *,
};

#[path = "../common/coast.rs"]
mod coast;
use coast::{date, realm};

fn guild(id: &str) -> EstateDef {
    EstateDef {
        id: id.into(),
        trigger: T::Always(true),
        base_influence_milli: 10_000,
        influence_from_dev_permille: 1000,
        privileges: vec![format!("{id}_charter")],
        ..Default::default()
    }
}
fn charter(id: &str) -> EstatePrivilegeDef {
    EstatePrivilegeDef {
        id: format!("{id}_charter"),
        estate_id: id.into(),
        influence_milli: 50_000,
        land_share_milli: 10_000,
        max_absolutism: -5,
        is_valid: T::Always(true),
        can_select: T::Always(true),
        can_revoke: T::Always(true),
        benefits: EstateModifierBundle {
            modifiers: vec![(K::CountryAdminPower, ModifierValue::Flat(Money::ONE))],
            ..Default::default()
        },
        ..Default::default()
    }
}
fn guilds() -> World {
    let mut town = guild("town");
    town.land_ownership_modifier
        .modifiers
        .push((K::GlobalTradePower, ModifierValue::Permille(200)));
    let mut rules = EstateRules {
        definitions: vec![town, guild("abbey")],
        max_concurrent_privileges: 2,
        angry_threshold_milli: 30_000,
        happy_threshold_milli: 60_000,
        lost_privilege_loyalty_milli: -20_000,
        ..Default::default()
    };
    let mut abbey = charter("abbey");
    abbey.mechanics.insert("exempt_from_seize_land".into());
    let town = charter("town");
    rules.privileges = [(abbey.id.clone(), abbey), (town.id.clone(), town)].into();
    rules.crown_land.min_distributed_crownland_milli = 30_000;
    for (id, value) in [("festival", 20_000), ("levy", -10_000), ("seize_land", 0)] {
        rules.crown_land.interactions.push(CrownLandInteractionDef {
            id: id.into(),
            cooldown_months: 60,
            trigger: T::Always(true),
            effect: vec![EffectStmt::AddEstateLoyalty {
                estate: "all".into(),
                value_milli: value,
            }],
            ai_will_do: Default::default(),
        });
    }
    realm().with_estates(rules, Default::default())
}
fn grant(id: &str) -> Command {
    Command::GrantEstatePrivilege {
        country: "AAA".into(),
        estate_id: id.into(),
        privilege_id: format!("{id}_charter"),
    }
}
fn interact(id: &str) -> Command {
    Command::TriggerCrownLandInteraction {
        country: "AAA".into(),
        interaction_id: id.into(),
    }
}
fn land(w: &World) -> u32 {
    let s = &w.estates().countries["AAA"];
    assert_eq!(
        s.crown_land_milli
            + s.slots
                .values()
                .map(|slot| slot.land_share_milli)
                .sum::<u32>(),
        100_000
    );
    s.crown_land_milli
}
#[test]
fn estate_privilege_lifecycle_conserves_crown_land_and_blocks_disloyal_revoke() {
    let mut w = guilds();
    let initial = w.monthly_monarch_power("AAA").unwrap()[0];
    let trade_bonus = |w: &World| {
        w.country_modifier_breakdown("AAA", K::GlobalTradePower)
            .unwrap()
            .permille_total
    };
    assert_eq!(land(&w), 30_000);
    let original = w.clone();
    assert_eq!(trade_bonus(&w), 70);
    w.execute(grant("town"), date()).unwrap();
    assert_eq!(land(&w), 20_000);
    assert_eq!(trade_bonus(&w), 90);
    assert_eq!(land(&original), 30_000);
    assert_eq!(trade_bonus(&original), 70);
    assert_eq!(w.monthly_monarch_power("AAA").unwrap()[0], initial + 1);
    assert_eq!(
        w.country_modifier_breakdown("AAA", K::MaxAbsolutism)
            .unwrap()
            .flat_total,
        Money::from(-5)
    );
    let revoke = Command::RevokeEstatePrivilege {
        country: "AAA".into(),
        estate_id: "town".into(),
        privilege_id: "town_charter".into(),
    };
    assert!(matches!(
        w.execute(revoke.clone(), date()),
        Err(CommandError::Estate(EstateError::LoyaltyBelowInfluence))
    ));
    w.execute(interact("festival"), date()).unwrap();
    w.execute(revoke, date()).unwrap();
    assert_eq!(land(&w), 20_000);
    assert_eq!(w.monthly_monarch_power("AAA").unwrap()[0], initial);
}
#[test]
fn seize_land_spawns_rebels_only_for_angry_estates_and_respects_exemption() {
    let mut w = guilds().with_rebel_rules(Default::default());
    let mut rules = w.rebel_rules().clone();
    let mut rebels = rules.types[NATIVE_RAID_KIND].clone();
    rebels.id = "guild".into();
    rebels.behavior = RebelBehavior::Noble;
    rules.types.insert(rebels.id.clone(), rebels);
    w = w.with_rebel_rules(rules);
    w.execute(grant("abbey"), date()).unwrap();
    let mut calm = w.clone();
    calm.execute(interact("seize_land"), date()).unwrap();
    assert!(calm.rebels().army_factions.is_empty());
    w.execute(interact("levy"), date()).unwrap();
    let before = w.estates().countries["AAA"].slots["abbey"].clone();
    w.execute(interact("seize_land"), date()).unwrap();
    assert_eq!(w.estates().countries["AAA"].slots["abbey"], before);
    assert_eq!(land(&w), 25_000);
    assert_eq!(w.rebels().army_factions.len(), 1);
    assert!(matches!(
        w.execute(interact("seize_land"), date()),
        Err(CommandError::Estate(EstateError::InteractionOnCooldown))
    ));
}
#[test]
fn light_ship_protect_trade_boosts_node_power_and_clears_on_loss() {
    let mut w = coast::maritime(realm());
    for kind in [ShipKind::Light, ShipKind::Heavy] {
        w.execute(
            Command::BuildShip {
                country: "AAA".into(),
                province: 1,
                kind,
            },
            date(),
        )
        .unwrap();
    }
    let mut sim = Simulation::new(date());
    sim.advance_days(&mut w, 2, None);
    let assign = |fleet_id| Command::AssignFleetProtectTrade {
        country: "AAA".into(),
        fleet_id,
        node_id: "bay".into(),
    };
    let id = |kind| {
        *w.fleets()
            .iter()
            .find(|(_, f)| {
                f.ships
                    .values()
                    .any(|m| w.ship_definition(m).unwrap().kind == kind)
            })
            .unwrap()
            .0
    };
    let (light, heavy) = (id(ShipKind::Light), id(ShipKind::Heavy));
    let income = |w: &World| w.trade_projection().income["AAA"];
    let power = |w: &World, at| {
        let focus = sync::SeatSyncTarget::Observer {
            focus: Some("AAA".into()),
        };
        let viewer = sync::SeatSyncTarget::Country("AAA".into());
        for (seat, policy, visibility) in [
            (&focus, LedgerPolicy::Standard, [2; 4]),
            (&viewer, LedgerPolicy::Limited, [2; 4]),
            (&viewer, LedgerPolicy::Standard, [0, 0, 0, 2]),
        ] {
            let QueryResponse::TradeOverview(rows) =
                w.execute_query(seat, &visibility, policy, at, &QueryRequest::TradeOverview)
            else {
                panic!("missing restricted overview")
            };
            let row = &rows[0];
            assert!(!row.summary.complete);
            assert!(row.summary.leader.is_none() && row.countries.is_empty());
            assert_eq!(
                row.summary.fallback_province,
                if visibility[1] == 0 { 3 } else { 1 }
            );
        }
        let read =
            |request| w.execute_query(&viewer, &[2; 4], LedgerPolicy::Standard, at, &request);
        let QueryResponse::TradeOverview(rows) = read(QueryRequest::TradeOverview) else {
            panic!("missing trade overview")
        };
        let QueryResponse::LedgerPage(query::LedgerPage::Trade(ledger)) =
            read(QueryRequest::LedgerPage {
                page: LedgerPageKind::Trade,
            })
        else {
            panic!("missing trade ledger")
        };
        assert_eq!(ledger[0], rows[0].summary);
        (rows[0].countries["AAA"].power, ledger[0].leader.clone())
    };
    let base = income(&w);
    let original = power(&w, sim.clock().date());
    assert!(matches!(
        w.execute(assign(heavy), sim.clock().date()),
        Err(CommandError::Naval(NavalError::NoLightShips))
    ));
    w.execute(assign(light), sim.clock().date()).unwrap();
    assert_eq!(income(&w), base);
    sim.advance_days(&mut w, 1, None);
    assert!(income(&w) > base);
    assert_eq!(
        power(&w, sim.clock().date()),
        (original.0 + Money::from(2), Some("AAA".into()))
    );
    w.execute(
        Command::CancelFleetMission {
            country: "AAA".into(),
            fleet_id: light,
        },
        sim.clock().date(),
    )
    .unwrap();
    assert_eq!(income(&w), base);
    assert_eq!(power(&w, sim.clock().date()), original);
}
#[test]
fn culture_promotion_respects_slot_cap_and_removes_tax_penalty() {
    let mut catalog = script::ScriptCatalog::default();
    let id = "non_accepted_culture".to_owned();
    catalog.modifiers.insert(
        id.clone(),
        script::ModifierDef {
            id,
            values: [
                (K::LocalTaxModifier, ModifierValue::Permille(-270)),
                (K::LocalSailorsModifier, ModifierValue::Permille(-200)),
            ]
            .into(),
            power_values: vec![],
            unsupported_keys: vec![],
            invalid_keys: vec![],
        },
    );
    let mut w =
        coast::cultures(realm().with_script_catalog(catalog)).with_naval_rules(NavalRules {
            ports: [(1, 4)].into(),
            sailors_per_development: 100,
            ..Default::default()
        });
    let promote = |id: &str| Command::PromoteCulture {
        country: "AAA".into(),
        culture: id.into(),
    };
    let tax = |w: &World| w.province_annual_tax(1).unwrap();
    let before = tax(&w);
    assert_eq!(w.sailors("AAA"), (1840, 1840));
    let unrest = w.province_unrest(1, date()).unwrap();
    assert!(matches!(
        w.execute(promote("hill"), date()),
        Err(CommandError::Culture(CultureError::InsufficientDev))
    ));
    w.execute(promote("coast"), date()).unwrap();
    assert_eq!(w.culture_status(1), Some(CultureStatus::Accepted));
    assert!(tax(&w) > before);
    assert_eq!(w.sailors("AAA"), (1840, 2300));
    assert_eq!(w.country("AAA").unwrap().monarch_power.dip, 400);
    assert!(matches!(
        w.execute(promote("hill"), date()),
        Err(CommandError::Culture(CultureError::SlotsFull))
    ));
    w.execute(
        Command::DemoteCulture {
            country: "AAA".into(),
            culture: "coast".into(),
        },
        date(),
    )
    .unwrap();
    assert_eq!(tax(&w), before);
    assert_eq!(w.sailors("AAA"), (1840, 1840));
    assert!(w.province_unrest(1, date()).unwrap() > unrest);
}

fn assert_ordered_charters(w: &mut World, day: GameDate) {
    let mut events = EventSink::for_commit();
    let mut sim = Simulation::new(day.previous_day().unwrap());
    sim.advance_days_with_events(w, 1, Some("BBB"), Some(&mut events));
    let granted: Vec<_> = events
        .drain()
        .filter_map(|e| match e.kind {
            EventKind::EstatePrivilegeGranted {
                country,
                privilege_id,
                ..
            } => Some((country, privilege_id)),
            _ => None,
        })
        .collect();
    assert_eq!(
        granted,
        [
            ("AAA".into(), "abbey_charter".into()),
            ("AAA".into(), "town_charter".into()),
        ]
    );
}

#[test]
fn monthly_estate_ai_commits_only_safe_grants_in_order() {
    let mut rules = guilds().estate_rules().clone();
    rules.crown_land.interactions.clear();
    rules.crown_land.min_distributed_crownland_milli = 40_000;
    let abbey = rules.privileges.get_mut("abbey_charter").unwrap();
    abbey.ai_will_do.base_milli = 10_000;
    let mut unaffordable = abbey.clone();
    unaffordable.id = "oversized".into();
    unaffordable.ai_will_do.base_milli = 50_000;
    unaffordable.land_share_milli = 26_000;

    let mut invalid = abbey.clone();
    invalid.id = "invalid_duration".into();
    invalid.ai_will_do.base_milli = 40_000;
    invalid
        .on_granted
        .push(EffectStmt::AddEstateInfluenceModifier {
            estate: "abbey".into(),
            desc_key: "invalid".into(),
            value_milli: 1_000,
            duration_days: u32::MAX,
        });
    let mut costly = abbey.clone();
    costly.id = "extra_land".into();
    costly.ai_will_do.base_milli = 30_000;
    costly.on_granted.push(EffectStmt::ChangeEstateLandShare {
        estate: "abbey".into(),
        share_milli: 16_000,
    });
    let mut dominant = abbey.clone();
    dominant.id = "dominant".into();
    dominant.ai_will_do.base_milli = 20_000;
    dominant
        .benefits
        .estate_influence_milli
        .insert("abbey".into(), 30_000);
    let def = rules
        .definitions
        .iter_mut()
        .find(|d| d.id == "abbey")
        .unwrap();
    for p in [unaffordable, invalid, costly, dominant] {
        def.privileges.push(p.id.clone());
        rules.privileges.insert(p.id.clone(), p);
    }
    let town = rules.privileges.get_mut("town_charter").unwrap();
    town.ai_will_do.base_milli = 10_000;
    town.can_select = T::HasEstatePrivilege("abbey_charter".into());
    town.on_granted.push(EffectStmt::ChangeEstateLandShare {
        estate: "town".into(),
        share_milli: 5_000,
    });

    let mut w = realm().with_estates(rules, Default::default());
    let day = GameDate::new(1450, 2, 1).unwrap();
    let offer = |id: &str| Command::GrantEstatePrivilege {
        country: "AAA".into(),
        estate_id: "abbey".into(),
        privilege_id: id.into(),
    };
    assert!(matches!(
        w.clone().execute(offer("invalid_duration"), day),
        Err(CommandError::Script(script::ScriptError::InvalidDate))
    ));
    let mut over_limit = w.clone();
    over_limit.execute(offer("dominant"), day).unwrap();
    assert_eq!(
        over_limit.estate_influence_milli("AAA", "abbey", day),
        Some(90_000)
    );
    let mut short = w.clone();
    short.execute(offer("extra_land"), day).unwrap();
    assert_eq!(land(&short), 14_000);

    assert_ordered_charters(&mut w, day);
    assert_eq!(land(&w), 15_000);
    assert_eq!(w.estate_influence_milli("AAA", "abbey", day), Some(60_000));
    assert_eq!(w.estates().countries["BBB"].crown_land_milli, 40_000);
}

#[test]
fn estate_grant_rechecks_the_mission_slot_before_scoring_the_next_estate() {
    let mut catalog = MissionCatalog::default();
    for (id, generic, potential) in [
        ("common", true, T::Always(true)),
        (
            "local",
            false,
            T::HasEstatePrivilege("abbey_charter".into()),
        ),
    ] {
        catalog.series.push(MissionSeriesDef {
            id: id.into(),
            slot: 1,
            generic,
            ai: false,
            has_country_shield: false,
            potential,
            mission_ids: vec![id.into()],
        });
        catalog.missions.insert(
            id.into(),
            MissionDef {
                id: id.into(),
                series_id: id.into(),
                slot: 1,
                position: 1,
                art_key: String::new(),
                required_missions: vec![],
                provinces_to_highlight: None,
                trigger: T::Always(false),
                effect: vec![],
            },
        );
    }
    let mut rules = guilds().estate_rules().clone();
    rules.crown_land.interactions.clear();
    rules.crown_land.min_distributed_crownland_milli = 40_000;
    let abbey = rules.privileges.get_mut("abbey_charter").unwrap();
    abbey.is_valid = T::HasMission("common".into());
    abbey.ai_will_do.base_milli = 10_000;
    // The local series displaces the generic mission after the first grant.
    // Its mission is still locked, but membership alone doubles the score.
    let town = rules.privileges.get_mut("town_charter").unwrap();
    town.ai_will_do.base_milli = 5_000;
    town.ai_will_do.modifiers.push(script::Factor {
        trigger: T::HasMission("local".into()),
        factor_milli: 2_000,
    });
    let mut world = realm()
        .with_mission_catalog(catalog)
        .with_estates(rules, Default::default());
    let day = GameDate::new(1450, 2, 1).unwrap();
    assert_eq!(
        world.country_mission_tree("AAA", day)[0].mission_id,
        "common"
    );
    assert_ordered_charters(&mut world, day);
    assert_eq!(
        world.country_mission_tree("AAA", day)[0].mission_id,
        "local"
    );
    assert_eq!(
        world.country_mission_tree("BBB", day)[0].mission_id,
        "common"
    );
    assert_eq!(land(&world), 20_000);
}

#[test]
fn tradition_moves_only_existing_estate_targets_and_loyalty_converges_monthly() {
    use augustus_core::tradition::{Branch, MICRO_PER_POINT, TraditionSource};
    let mut w = realm();
    let mut catalog = w.script_catalog().clone();
    for (id, key) in [
        ("army_tradition", K::NoblesLoyaltyModifier),
        ("navy_tradition", K::BurghersLoyaltyModifier),
    ] {
        catalog.tradition_modifiers.insert(id.into());
        catalog.modifiers.insert(
            id.into(),
            script::ModifierDef {
                id: id.into(),
                values: [(key, ModifierValue::Permille(50))].into(),
                unsupported_keys: vec![],
                invalid_keys: vec![],
                power_values: vec![],
            },
        );
    }
    let mut absent = guild("estate_rajput");
    absent.trigger = T::Always(false);
    let mut nobles = guild("estate_nobles");
    nobles.loyalty_modifiers.push(EstateStaticModifierRule {
        desc_key: "guild".into(),
        trigger: T::Always(true),
        value_milli: 1_000,
    });
    w = w.with_script_catalog(catalog).with_estates(
        EstateRules {
            definitions: vec![nobles, guild("estate_burghers"), absent],
            default_loyalty_milli: 50_000,
            loyalty_decay_min_milli: 1_200,
            loyalty_decay_max_milli: 1_200,
            ..Default::default()
        },
        Default::default(),
    );
    let eq = |w: &World, id: &str| w.estate_loyalty_equilibrium_milli("AAA", id, date());
    for (branch, change, noble, town) in [
        (Branch::Army, 0, 51_000, 50_000),
        (Branch::Army, 50_000_000, 53_500, 50_000),
        (Branch::Navy, 51_999_999, 53_500, 52_500),
        (Branch::Army, 50_000_000, 56_000, 52_500),
        (Branch::Army, -100 * MICRO_PER_POINT, 51_000, 52_500),
    ] {
        w.change_tradition("AAA", branch, change, TraditionSource::Script, date())
            .unwrap();
        assert_eq!(eq(&w, "estate_nobles"), Some(noble));
        assert_eq!(eq(&w, "estate_burghers"), Some(town));
        assert_eq!(eq(&w, "estate_rajput"), None);
    }
    let loyalty = |w: &World| w.estates().countries["AAA"].slots["estate_burghers"].loyalty_milli;
    assert_eq!(loyalty(&w), 50_000);
    let mut sim = Simulation::new(date());
    sim.advance_days(&mut w, 30, Some("AAA"));
    assert_eq!(loyalty(&w), 50_100);
    let mut restored = SavedGame::capture(&w, &sim, "AAA")
        .restore(&w)
        .unwrap()
        .world;
    assert_eq!(eq(&restored, "estate_burghers"), eq(&w, "estate_burghers"));
    for state in [&mut w, &mut restored] {
        Simulation::new(sim.clock().date()).advance_days(state, 28, Some("AAA"));
        assert_eq!(loyalty(state), 50_200);
    }
}
