// SPDX-License-Identifier: GPL-3.0-only
mod common;
use ModifierKey as K;
use augustus_core::{
    script::{EffectStmt, TriggerExpr as T},
    *,
};

fn date() -> GameDate {
    GameDate::new(1450, 1, 2).unwrap()
}
fn realm() -> World {
    let mut a = Country::new("AAA");
    a.capital = Some(1);
    a.primary_culture = Some("home".into());
    a.monarch_power.dip = 500;
    a.dip_tech = Some(1);
    let mut b = Country::new("BBB");
    b.capital = Some(3);
    let land = |tag: &str, c: &str, tax| {
        let mut p = Province::new(ProvinceKind::Land);
        p.owner = Some(tag.into());
        p.controller = p.owner.clone();
        p.cores.insert(tag.into());
        p.culture = Some(c.into());
        p.development.tax = Some(tax);
        p.development.manpower = Some(2);
        p.development.production = Some(5);
        p
    };
    World::new(
        [a, b, Country::new(REBEL_TAG)],
        [
            (1, land("AAA", "coast", 16)),
            (2, land("AAA", "hill", 2)),
            (3, land("BBB", "hill", 20)),
            (4, Province::new(ProvinceKind::Sea)),
        ]
        .into(),
        [1, 2, 3, 4],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_age_rules(common::age_rules(), date())
}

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
    assert_eq!(trade_bonus(&w), 70);
    w.execute(grant("town"), date()).unwrap();
    assert_eq!(land(&w), 20_000);
    assert_eq!(trade_bonus(&w), 90);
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
    let mut rules = NavalRules {
        ports: [(1, 4)].into(),
        sea_edges: [(4, Default::default())].into(),
        ..Default::default()
    };
    for kind in [ShipKind::Light, ShipKind::Heavy] {
        let id = kind.id().to_owned();
        rules.ships.insert(
            id.clone(),
            ShipDefinition {
                id,
                kind,
                dip_tech: 1,
                cost: Money::ZERO,
                days: 1,
                sailors: 0,
                speed: Money::ONE,
                annual_maintenance: Money::ZERO,
                hull: 10,
                cannons: 1,
                trade_power: Money::from(2),
            },
        );
    }
    let node = TradeNode {
        members: [1, 3].into(),
        ..Default::default()
    };
    let mut w = realm()
        .with_naval_rules(rules)
        .with_trade_graph(TradeGraph::new([("bay".into(), node)].into()).unwrap());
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
        let viewer = sync::SeatSyncTarget::Observer {
            focus: Some("AAA".into()),
        };
        let read = |request| w.execute_query(&viewer, &[], LedgerPolicy::Standard, at, &request);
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
    let mut w = realm()
        .with_culture_groups(
            [
                ("home".into(), "a".into()),
                ("coast".into(), "b".into()),
                ("hill".into(), "b".into()),
            ]
            .into(),
        )
        .with_culture_rules(CultureRules {
            base_max_accepted_cultures: 1,
            min_dev_to_promote: 20,
            promote_cost_dip: 100,
            demote_cost_dip: 10,
            demote_unrest_years: 5,
            demote_local_unrest: Money::from(5),
        });
    let promote = |id: &str| Command::PromoteCulture {
        country: "AAA".into(),
        culture: id.into(),
    };
    let tax = |w: &World| {
        w.province_modifier_breakdown(1, K::LocalTaxModifier)
            .unwrap()
            .flat_total
    };
    let before = tax(&w);
    let unrest = w.province_unrest(1, date()).unwrap();
    assert!(matches!(
        w.execute(promote("hill"), date()),
        Err(CommandError::Culture(CultureError::InsufficientDev))
    ));
    w.execute(promote("coast"), date()).unwrap();
    assert_eq!(w.culture_status(1), Some(CultureStatus::Accepted));
    assert!(tax(&w) > before);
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
    assert!(w.province_unrest(1, date()).unwrap() > unrest);
}
