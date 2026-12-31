// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{ModifierKey, UnitKind};

#[test]
#[ignore = "requires EU4_GAME_DIR pointing to a local EU4 installation"]
fn real_opening_seeds_eligible_armies_fleets_and_dated_modifiers() {
    let root = std::env::var_os("EU4_GAME_DIR").expect("EU4_GAME_DIR");
    let stack = crate::content::ContentStack::single_base(root);
    let (early, _) = crate::world::OpeningWorld::load_requested_with_scripts(
        &stack,
        Some("1444.11.11"),
        None,
        None,
        false,
    )
    .unwrap();
    let world = early.state();
    let french_army = world
        .armies()
        .values()
        .find(|army| army.country == "FRA")
        .unwrap();
    assert!(french_army.composition(UnitKind::Infantry).0 > 0);
    assert!(french_army.composition(UnitKind::Cavalry).0 > 0);
    assert_eq!(french_army.composition(UnitKind::Artillery).0, 0);
    assert!(world.fleets().values().any(|fleet| fleet.country == "FRA"));
    assert!(!world.fleets().values().any(|fleet| fleet.country == "SWI"));
    assert!(world.fleets().values().all(|fleet| {
        world.port_sea(fleet.province).is_some()
            && world.province(fleet.province).unwrap().owner.as_deref()
                == Some(fleet.country.as_str())
    }));
    assert!(
        !world
            .script_state()
            .country_modifiers
            .get("TUR")
            .is_some_and(|entries| { entries.iter().any(|entry| entry.id == "tur_janissary") })
    );

    let (later, _) = crate::world::OpeningWorld::load_requested_with_scripts(
        &stack,
        Some("1446.1.1"),
        None,
        None,
        false,
    )
    .unwrap();
    assert!(
        later.state().script_state().country_modifiers["TUR"]
            .iter()
            .any(|entry| entry.id == "tur_janissary")
    );
    assert!(
        later
            .state()
            .country_modifier_breakdown("TUR", ModifierKey::Discipline)
            .unwrap()
            .permille_total
            >= 25
    );
}

#[test]
#[ignore = "requires local EU4 1.37.5 with Domination"]
fn real_shogunate_reserves_a_samurai_and_recovers_the_slot() {
    use crate::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    use augustus_core::{Command, Money, revolution::guard::RegimentClass};
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let mut selection = RulesPreset::Base1375Free.selection();
    selection
        .dlcs
        .push("dlc/dlc119_domination/dlc119.zip".into());
    let mounted = assemble_rules(&root, &ModCatalog::default(), selection).unwrap();
    let (opening, _) =
        crate::world::OpeningWorld::load_requested(&mounted.stack, Some("1444.11.11"), None, None)
            .unwrap();
    let date = opening.start_date();
    let mut world = opening.into_world();
    let class = RegimentClass::Samurai;
    assert_eq!(world.guard_rules().special_construction.len(), 11);
    use augustus_core::SpecialShip::*;
    let rules = &world.guard_rules().unit_effects;
    assert!(rules.land_musketeers);
    let samurai = world.regiment_effects(class);
    assert_eq!(
        (
            samurai.discipline,
            samurai.morale_received,
            samurai.reinforce_cost
        ),
        (50, -100, 500)
    );
    assert_eq!(world.regiment_effects(RegimentClass::Musketeer).fire, 150);
    assert_eq!(
        world.regiment_effects(RegimentClass::Tercio).shock_received,
        -300
    );
    assert_eq!(rules.ships[&Geobukseon].durability, 100);
    assert_eq!(rules.ships[&Galleass].power, 200);
    assert_eq!(rules.ships[&Galleon].hull, 100);
    assert_eq!(rules.ships[&ManOfWar].morale_damage, 150);
    assert_eq!(rules.ships[&Caravel].speed, Money::ONE);
    assert!(rules.ships[&VocIndiamen].transport);
    assert_eq!(rules.ships[&VocIndiamen].cannons, 330);
    let tag = world
        .country_tags()
        .find(|t| {
            world.has_reform(t, "shogunate") == Some(true)
                && world.owned_land_provinces(t).next().is_some()
        })
        .unwrap()
        .clone();
    let before = world.special_regiment_quota(&tag, class).unwrap();
    assert!(before.cap >= 10);
    let province = world.country(&tag).unwrap().capital.unwrap();
    if world.country(&tag).unwrap().finances.treasury() < Money::from(20) {
        world.take_loan(&tag, date).unwrap();
    }
    let quote = world
        .quote_regiment(&tag, province, UnitKind::Infantry, class, date)
        .unwrap();
    let cash = world.country(&tag).unwrap().finances.treasury();
    println!(
        "{tag} province={province} cap={} paid={} manpower={}",
        before.cap, quote.cost, quote.manpower
    );
    let cost = quote.cost;
    world
        .execute(
            Command::StartRecruitment {
                country: tag.clone(),
                province,
                kind: quote.kind,
                class,
                expected: Some(Box::new(quote)),
            },
            date,
        )
        .unwrap();
    assert_eq!(
        cash - world.country(&tag).unwrap().finances.treasury(),
        cost
    );
    assert_eq!(
        world.special_regiment_quota(&tag, class).unwrap().free() + 1,
        before.free()
    );
    let order_id = world.recruitment_queue(province).last().unwrap().id();
    world
        .execute(
            Command::CancelRecruitment {
                country: tag.clone(),
                province,
                order_id: order_id.into(),
                class,
            },
            date,
        )
        .unwrap();
    assert_eq!(world.special_regiment_quota(&tag, class).unwrap(), before);
    assert_eq!(cash, world.country(&tag).unwrap().finances.treasury());
}

#[test]
#[ignore = "requires EU4 1.37.5 and all local rule packs"]
fn real_special_unit_orders_distinguish_opening_permits_from_installed_rules() {
    use crate::assets::{
        dlc::{RulesPreset, assemble_rules, rule_packs},
        mods::ModCatalog,
    };
    use augustus_core::{SpecialShip::*, revolution::guard::RegimentClass::*};
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let mut selection = RulesPreset::PureFiles.selection();
    selection.dlcs = rule_packs(&root)
        .unwrap()
        .into_iter()
        .map(|p| p.id)
        .collect();
    let mounted = assemble_rules(&root, &ModCatalog::default(), selection).unwrap();
    let (opening, _) =
        crate::world::OpeningWorld::load_requested(&mounted.stack, Some("1444.11.11"), None, None)
            .unwrap();
    let date = opening.start_date();
    let w = opening.state();
    let rules = w.guard_rules();
    assert_eq!(rules.special_construction.len(), 20);
    assert_eq!(rules.guard_received, [-100, -100]);
    assert_eq!((rules.guard_gain, rules.guard_decay), (1000, -500));
    assert!(
        !rules
            .unit_effects
            .regiments
            .contains_key(&RevolutionaryGuard)
    );
    assert_eq!(w.regiment_effects(Marine).shock_received, 100);
    assert_eq!(w.regiment_effects(Hussars).cavalry_shock, 1000);
    assert_eq!(w.regiment_effects(Qizilbash).maintenance, -250);
    assert_eq!(w.regiment_effects(Mamluks).reinforce_speed, 330);
    assert!(rules.unit_effects.land_mamluks && rules.unit_effects.capital_qizilbash);
    let mut actual = Vec::new();
    for c in [
        Samurai, Tercio, Musketeer, Qizilbash, Mamluks, Hussars, Marine, Janissary, Cawa, Banner,
        Streltsy, Carolean, Cossacks, Rajput,
    ] {
        let kind = if c == Hussars {
            UnitKind::Cavalry
        } else {
            UnitKind::Infantry
        };
        let found = w.country_tags().find_map(|t| {
            let q = w.special_regiment_quota(t, c)?;
            if q.free() == 0 {
                return None;
            }
            w.owned_land_provinces(t)
                .find(|&p| w.quote_regiment(t, p, kind, c, date).is_ok())
                .map(|p| (t, p))
        });
        println!("{c:?} {found:?}");
        if let Some((tag, province)) = found {
            let mut orders = w.clone();
            let q = orders.quote_regiment(tag, province, kind, c, date).unwrap();
            let before = orders.country(tag).unwrap().finances.treasury();
            let price = q.cost;
            let payment = q.levy;
            let previous = orders.special_regiment_quota(tag, c).unwrap();
            let mil = orders.country(tag).unwrap().monarch_power.mil;
            let corruption = orders.corruption(tag).unwrap();
            orders
                .execute(
                    augustus_core::Command::StartRecruitment {
                        country: tag.clone(),
                        province,
                        kind,
                        class: c,
                        expected: Some(Box::new(q)),
                    },
                    date,
                )
                .unwrap();
            assert_eq!(
                before - orders.country(tag).unwrap().finances.treasury(),
                price
            );
            let after = orders.special_regiment_quota(tag, c).unwrap();
            if let Some(payment) = payment {
                use augustus_core::revolution::guard::LevyCost;
                assert_eq!(
                    (after.serving, after.queued),
                    (previous.serving + 1, previous.queued)
                );
                match payment {
                    LevyCost::Military(cost) => {
                        assert_eq!(mil - orders.country(tag).unwrap().monarch_power.mil, cost)
                    }
                    LevyCost::CorruptionMicro(v) => assert_eq!(
                        orders.corruption(tag).unwrap() - corruption,
                        augustus_core::Money::new(v, 6)
                    ),
                }
            } else {
                assert_eq!(after.queued, previous.queued + 1);
            }
            actual.push(c);
        }
    }
    for class in [Samurai, Mamluks, Streltsy, Banner, Cawa, Janissary] {
        assert!(actual.contains(&class), "{class:?}");
    }
    for c in [
        VocIndiamen,
        Geobukseon,
        Galleass,
        Caravel,
        ManOfWar,
        Galleon,
    ] {
        let found = w.country_tags().find_map(|t| {
            let q = w.special_ship_quota(t, c)?;
            if q.free() == 0 {
                return None;
            }
            w.owned_land_provinces(t)
                .find(|&p| w.quote_special_ship(t, p, c, date).is_ok())
                .map(|p| (t, p))
        });
        println!("{c:?} {found:?}");
    }
    // 仅在内存副本授予国家、地点和一个名额。普通船型、价格和水手仍由实际内容决定。
    use ModifierKey::*;
    for (class, permit, local, quota) in [
        (
            Geobukseon,
            HasGeobukseon,
            LocalHasGeobukseon,
            AmountOfGeobukseon,
        ),
        (ManOfWar, HasManOfWar, LocalHasManOfWar, AmountOfManOfWar),
        (Galleon, HasGalleon, LocalHasGalleon, AmountOfGalleon),
        (Galleass, HasGalleass, LocalHasGalleass, AmountOfGalleass),
        (Caravel, HasCaravel, LocalHasCaravel, AmountOfCaravel),
        (
            VocIndiamen,
            HasVocIndiamen,
            LocalHasVocIndiamen,
            AmountOfVocIndiamen,
        ),
    ] {
        let mut economy = w.economy_rules().clone();
        for k in [permit, quota] {
            economy.base_modifiers.insert(
                k,
                augustus_core::ModifierValue::Flat(augustus_core::Money::ONE),
            );
        }
        let mut catalog = w.script_catalog().clone();
        catalog.port_permits.insert(local);
        let mut orders = w
            .clone()
            .with_script_catalog(catalog)
            .with_economy_rules(economy);
        let (tag, port) = w
            .country_tags()
            .find_map(|tag| {
                w.owned_land_provinces(tag)
                    .find(|&port| {
                        w.controls_port(tag, port)
                            && w.quote_ship(tag, port, class.kind(), date).is_ok()
                    })
                    .map(|p| (tag, p))
            })
            .unwrap();
        let q = orders.quote_special_ship(tag, port, class, date).unwrap();
        let before = orders.country(tag).unwrap().finances.treasury();
        orders
            .execute(
                augustus_core::Command::BuildSpecialShip {
                    country: tag.clone(),
                    province: port,
                    class,
                },
                date,
            )
            .unwrap();
        let order = orders.ship_queue(port).last().unwrap();
        assert_eq!(order.model, q.model);
        assert_eq!(orders.special_ship_class(order.id), Some(class));
        assert_eq!(
            before - orders.country(tag).unwrap().finances.treasury(),
            q.cost
        );
        assert_eq!(orders.special_ship_quota(tag, class).unwrap().queued, 1);
    }
}

#[test]
#[ignore = "requires EU4_GAME_DIR (1.37.5)"]
fn land_orders_real_content() {
    use augustus_core::{Command, Money};
    let stack =
        crate::content::ContentStack::single_base(std::env::var_os("EU4_GAME_DIR").unwrap());
    let (early, _) = crate::world::OpeningWorld::load_requested_with_scripts(
        &stack,
        Some("1444.11.11"),
        None,
        None,
        false,
    )
    .unwrap();
    let w = early.state();
    let r = w.land_supply_rules();
    assert_eq!(
        (r.scorch_cost, r.scorch_months, r.scorch_impact),
        (Some(5), Some(60), Some(Money::from(10)))
    );
    assert_eq!(
        (r.scorch_speed, r.scorch_monthly),
        (Some(-500), Some(Money::new(25, 2)))
    );
    assert_eq!(
        (
            r.depot_cost,
            r.depot_months,
            r.depot_supply,
            r.depot_professionalism
        ),
        (Some(20), Some(60), Some(500), Some(Money::new(2, 1)))
    );
    assert_eq!(r.max_attrition, Money::from(5));
    let date = augustus_core::GameDate::new(1444, 11, 11).unwrap();
    // 在真实规则下固定两国的军事点和战况，避免依赖开局是否有军队能立即下令。
    use augustus_core::{Country, OpeningWarSpec, Province, ProvinceKind, World};
    let mut military = w.military_rules().clone();
    military.base_land_forcelimit = Money::from(6);
    military.starting_army_size = Money::ONE;
    let mut provinces = std::collections::BTreeMap::new();
    let countries = [("AAA", 1), ("BBB", 2)].map(|(tag, id)| {
        let mut country = Country::new(tag);
        country.capital = Some(id);
        country.monarch_power.mil = 30;
        let mut p = Province::new(ProvinceKind::Land);
        p.owner = Some(tag.into());
        p.controller = p.owner.clone();
        p.cores.insert(tag.into());
        p.development = augustus_core::Development {
            tax: Some(2),
            production: Some(2),
            manpower: Some(2),
        };
        provinces.insert(id, p);
        country
    });
    let mut controlled = World::new(countries, provinces, 1..=2, [], military, [])
        .unwrap()
        .with_opening_wars(
            vec![OpeningWarSpec {
                started_on: date,
                casus_belli: Default::default(),
                attackers: vec![("AAA".into(), date)],
                defenders: vec![("BBB".into(), date)],
            }],
            vec![],
        );
    controlled.install_land_supply_rules(r.clone());
    controlled.spawn_starting_armies();
    let army_id = controlled
        .armies()
        .values()
        .find(|a| a.country == "AAA")
        .unwrap()
        .id();
    controlled
        .execute(
            Command::ScorchEarth {
                country: "AAA".into(),
                army_id,
                province: 1,
            },
            date,
        )
        .unwrap();
    assert_eq!(controlled.country("AAA").unwrap().monarch_power.mil, 25);
    assert_eq!(controlled.province_devastation(1), Some(Money::from(10)));
    assert_eq!(controlled.land_leg_days("BBB", 1, 10, Money::ONE), 20);
    assert_eq!(
        controlled.script_state().province_modifiers[&1][0].expires_on,
        date.checked_add_months(60)
    );
}
