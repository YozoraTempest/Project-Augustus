// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use augustus_core::{
    Command,
    NativePolicy::{self, *},
    SavedGame, Simulation, World,
    lockstep::{Host, Seat},
    sync::{SeatFrame, SeatSyncTarget},
};

fn campaign(controller: &str, extra: &str, dlc: bool) -> OpeningWorld {
    let neighbor = format!(
        "owner = FRA controller = {controller} add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 trade_goods = reed"
    );
    let rates=format!("
        base_values = {{ colonists = 1 global_tax_income = 120 colonist_placement_chance = 0.3 production_efficiency = 0.4 }}
        no_adjacent_controlled = {{ local_colonial_growth = -12 }}
        colony_level = {{ local_tax_modifier = 0.04 local_colonist_placement_chance = -0.02 }}
        recent_uprising = {{ local_unrest = -10 }}
        native_aggressiveness = {{ local_colonist_placement_chance = -0.03 }}
        production_efficiency = {{ colonist_placement_chance = 0.25 }}
        native_assimilation = {{ trade_goods_size = 0.08 }}
        native_policy_trade = {{ native_assimilation = 0.25 native_uprising_chance = -0.75 }}
        native_policy_coexist = {{ native_uprising_chance = -1 }}
        native_policy_hostile = {{ global_colonial_growth = 36 }}
        {extra}");
    let (mut rules, _d) = layer(
        "The Cossacks",
        &[
            linked_policy::TERMS,
            (
                "common/policies/terms.txt",
                "settlers = { monarch_power = DIP potential = { always = yes } allow = { always = yes } global_colonial_growth = 10 native_assimilation = 0.5 production_efficiency = 0.2 effect = {} removed_effect = {} ai_will_do = { factor = 0 } }",
            ),
            ("history/provinces/1 - Dawn.txt", &neighbor),
            ("history/provinces/2 - Lark.txt", &neighbor),
            (
                "history/provinces/3 - Gale.txt",
                "base_tax = 10 base_production = 2 base_manpower = 1 trade_goods = reed native_size = 15 native_hostileness = 2 discovered_by = FRA",
            ),
            (
                "common/defines/settlement.lua",
                "NDefines.NCountry.NATIVE_UPRISING_CHANCE_PER_AGGRESSIVENESS = 50
NDefines.NCountry.RECENT_UPRISING_IN_MONTHS = 2",
            ),
            ("common/static_modifiers/z.txt", &rates),
            (
                "decisions/settlement.txt",
                "country_decisions = {
        start = { effect = { 3 = { create_colony = 99 } } ai_will_do = { factor = 0 } }
        more = { effect = { 3 = { add_colonysize = 1 } } ai_will_do = { factor = 0 } }
        threshold = { effect = { 3 = { add_colonysize = 300 } } ai_will_do = { factor = 0 } }
        near = { effect = { 3 = { add_colonysize = 899 } } ai_will_do = { factor = 0 } }
        handover = { effect = { 3 = { cede_province = ENG } } ai_will_do = { factor = 0 } }
        finish = { effect = { 3 = { add_colonysize = 1000 } } ai_will_do = { factor = 0 } }
        }",
            ),
        ],
    );
    if dlc {
        rules.kind = LayerKind::Dlc;
    }
    opening(&stack(&[rules])).unwrap()
}

fn decision(id: &str) -> Command {
    Command::EnactDecision {
        country: "FRA".into(),
        decision_id: id.into(),
    }
}
fn choose(policy: NativePolicy) -> Command {
    Command::SetNativePolicy {
        country: "FRA".into(),
        policy,
    }
}
fn send() -> Command {
    Command::SendColonist {
        country: "FRA".into(),
        province: 3,
    }
}

#[test]
fn population_controls_tax_and_resident_probability() {
    for (controller, annual) in [("FRA", 25), ("ENG", 13)] {
        let game = campaign(controller, "", true);
        let mut w = game.state().clone();
        let date = game.start_date();
        let mut sim = Simulation::new(date);
        w.execute(decision("start"), date).unwrap();
        assert_eq!(w.colony_annual_growth(3), Some(annual));
        assert_eq!(w.province_annual_tax(3), Some(Money::ZERO));
        assert_eq!(w.placement_chance_bp(3), Some(0));
        assert!(w.execute(send(), date).is_err());
        w.execute(choose(Coexist), date).unwrap();
        w.execute(send(), date).unwrap();
        sim.advance_days(&mut w, 2, None);
        let now = sim.clock().date();
        assert_eq!(w.placement_chance_bp(3), Some(3400));
        w.execute(decision("more"), now).unwrap();
        assert_eq!(w.placement_chance_bp(3), Some(3200));
        assert_eq!(w.province_effective_autonomy_milli(3), Some(75_000));
        assert_eq!(
            w.province_modifier_breakdown(3, ModifierKey::LocalTaxModifier)
                .unwrap()
                .permille_total,
            40
        );
        assert_eq!(w.province_annual_tax(3), Some(Money::new(1, 1)));
        assert_eq!(w.province_annual_production(3), Some(Money::ZERO));
        w.execute(
            Command::RecallColonist {
                country: "FRA".into(),
                province: 3,
            },
            now,
        )
        .unwrap();
        assert_eq!(w.placement_chance_bp(3), Some(0));
        assert_eq!(w.colony_maintenance("FRA"), Money::from(2));
        w.execute(
            Command::AbandonColony {
                country: "FRA".into(),
                province: 3,
            },
            now,
        )
        .unwrap();
        assert_eq!(w.colony_annual_growth(3), None);
        assert_eq!(w.colony_maintenance("FRA"), Money::ZERO);
    }
}

#[test]
fn choices_replace_each_other_and_control_actual_raids() {
    let game = campaign("FRA", "", true);
    let mut w = game.state().clone();
    let date = game.start_date();
    w.execute(decision("start"), date).unwrap();
    let start = w.country("FRA").unwrap().stability;
    for (i, policy, annual, rate) in [
        (0, Coexist, 25, -1000),
        (1, Trade, 25, -750),
        (2, Hostile, 61, 0),
    ] {
        w.execute(choose(policy), date).unwrap();
        assert!(w.execute(choose(policy), date).is_err());
        assert_eq!(w.country("FRA").unwrap().stability, start - i);
        assert_eq!(w.native_policy("FRA"), Some(policy));
        assert_eq!(w.colony_annual_growth(3), Some(annual));
        assert_eq!(
            w.country_modifier_breakdown("FRA", ModifierKey::NativeUprisingChance)
                .unwrap()
                .permille_total,
            rate
        );
        let mut copy = w.clone();
        Simulation::new(date).advance_days(&mut copy, 20, None);
        let progress = &copy.colonies().active_colonies[&3];
        assert_eq!(progress.population, 99 + annual / 12);
        if policy != Trade {
            assert_eq!(
                copy.rebels()
                    .army_factions
                    .iter()
                    .any(|(army, faction)| copy.rebels().factions[faction].kind
                        == augustus_core::rebel::NATIVE_RAID_KIND
                        && copy.armies()[army].province == 3),
                policy == Hostile
            );
            assert_eq!(
                progress.native_uprising_cooldown.is_some(),
                policy == Hostile
            );
            assert_eq!(copy.colonies().rng.count(), u64::from(policy == Hostile));
            assert!(
                copy.script_catalog()
                    .modifiers
                    .contains_key("recent_uprising")
            );
            assert!(
                !copy
                    .script_state()
                    .province_modifiers
                    .get(&3)
                    .into_iter()
                    .flatten()
                    .any(|m| m.id == "recent_uprising")
            );
        }
    }
    w.execute(choose(Trade), date).unwrap();
    assert!(w.execute(choose(Coexist), date).is_err());
    assert_eq!(w.native_policy("FRA"), Some(Trade));
    let mut invalid =
        serde_json::to_value(SavedGame::capture(&w, &Simulation::new(date), "FRA")).unwrap();
    let row = invalid["script"]["country_modifiers"]["FRA"]
        .as_array_mut()
        .unwrap();
    let mut extra = row.last().unwrap().clone();
    extra["id"] = "augustus_native_policy_hostile".into();
    row.push(extra);
    assert!(
        serde_json::from_value::<SavedGame>(invalid)
            .unwrap()
            .restore(game.state())
            .is_err()
    );
    let disabled = campaign("FRA", "", false);
    assert!(disabled.state().native_policy_cost("FRA", Trade).is_err());
    assert!(
        SavedGame::capture(&w, &Simulation::new(date), "FRA")
            .restore(disabled.state())
            .is_err()
    );
}

#[test]
fn completion_freezes_goods_and_survives_seat_delta_and_checkpoint() {
    let game = campaign("FRA", "", true);
    let mut w = game.state().clone();
    let date = game.start_date();
    let mut sim = Simulation::new(date);
    for cmd in [
        decision("start"),
        decision("more"),
        decision("near"),
        choose(Trade),
    ] {
        w.execute(cmd, date).unwrap();
    }
    assert_eq!(w.colonies().active_colonies[&3].population, 999);
    let goods = |w: &World| w.goods_output(3).unwrap().quantity;
    let initial = goods(&w);
    let mut regular = w.clone();
    regular.execute(choose(Coexist), date).unwrap();
    regular.execute(decision("finish"), date).unwrap();
    assert_eq!(goods(&regular), initial + Money::new(12, 2));
    let frame = |date| SeatFrame {
        date,
        humans: &["FRA"],
        events: &[],
    };
    let (base, mut cursor) = w.extract_seat_baseline(
        SeatSyncTarget::Country("FRA".into()),
        &w.visibility_for(Some("FRA")),
        frame(date),
    );
    let mut mirror = game.state().clone();
    mirror
        .apply_authoritative_baseline(game.state(), &base)
        .unwrap();
    assert_eq!(mirror.native_policy("FRA"), Some(Trade));
    let mut resumed = SavedGame::capture(&w, &sim, "FRA")
        .restore(game.state())
        .unwrap();
    w.take_change_log();
    sim.advance_days(&mut w, 20, None);
    resumed
        .simulation
        .advance_days(&mut resumed.world, 20, None);
    let now = sim.clock().date();
    assert_eq!(
        resumed.world.colonies().rng.state(),
        w.colonies().rng.state()
    );
    assert_eq!(goods(&resumed.world), initial + Money::new(15, 2));
    w.execute(choose(Coexist), now).unwrap();
    let delta = w.extract_seat_delta(&mut cursor, frame(now), w.change_log(), None);
    mirror
        .apply_authoritative_patch(game.state(), &delta)
        .unwrap();
    let host = Host::new(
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
        false,
        8,
    )
    .unwrap();
    let (replica, _, _) = host
        .checkpoint(&w, &sim)
        .unwrap()
        .restore(game.state(), 8)
        .unwrap();
    for state in [&w, &mirror, &replica] {
        assert!(state.is_city(3));
        assert_eq!(state.native_policy("FRA"), Some(Coexist));
        assert_eq!(state.colony_maintenance("FRA"), Money::ZERO);
        assert_eq!(goods(state), initial + Money::new(15, 2));
        assert!(state.province_annual_tax(3).unwrap() > Money::ZERO);
    }
}

#[test]
fn recalled_colony_pays_tax_with_no_placement_draw() {
    let mut paid = Vec::new();
    for override_block in ["colony_level = { local_tax_modifier = 0 }", ""] {
        let game = campaign("FRA", override_block, true);
        let mut w = game.state().clone();
        let date = game.start_date();
        let mut sim = Simulation::new(date);
        for cmd in [
            decision("start"),
            decision("threshold"),
            choose(Coexist),
            send(),
        ] {
            w.execute(cmd, date).unwrap();
        }
        sim.advance_days(&mut w, 2, None);
        assert_eq!(w.colonies().active_colonies[&3].population, 399);
        w.execute(
            Command::RecallColonist {
                country: "FRA".into(),
                province: 3,
            },
            sim.clock().date(),
        )
        .unwrap();
        sim.advance_days(&mut w, 18, None);
        assert_eq!(w.colonies().active_colonies[&3].population, 401);
        assert_eq!(w.colonies().rng.count(), 0);
        let account = w
            .country("FRA")
            .unwrap()
            .finances
            .last_settlement()
            .unwrap();
        assert_eq!(account.colony_maintenance, Money::from(2));
        paid.push(account.tax);
    }
    eprintln!("monthly tax without and with level rate {paid:?}");
    assert!(paid[1] > paid[0]);
}

#[test]
fn ai_chooses_once_when_dispatching() {
    let game = campaign("FRA", "", true);
    let mut w = game.state().clone();
    let mut sim = Simulation::new(game.start_date());
    sim.advance_days(&mut w, 21, Some("ENG"));
    assert_eq!(w.native_policy("FRA"), Some(Coexist));
    assert!(w.colonies().owned("FRA", 3));
}

#[test]
fn overridden_coefficients_bound_placement_and_remove_assimilation() {
    for (rate, expected) in [("-2", 0), ("2", 10000)] {
        let game = campaign(
            "FRA",
            &format!(
                "production_efficiency = {{ colonist_placement_chance = {rate} }} native_assimilation = {{ }}"
            ),
            true,
        );
        let mut w = game.state().clone();
        let date = game.start_date();
        let mut sim = Simulation::new(date);
        for cmd in [decision("start"), choose(Coexist), send()] {
            w.execute(cmd, date).unwrap();
        }
        sim.advance_days(&mut w, 2, None);
        assert_eq!(w.placement_chance_bp(3), Some(expected));
        sim.advance_days(&mut w, 18, None);
        assert_eq!(w.colonies().rng.count(), u64::from(expected > 0));
        assert_eq!(
            w.colonies().active_colonies[&3].population,
            101 + 25 * u32::from(expected > 0)
        );
        let before = w.goods_output(3).unwrap().quantity;
        w.execute(decision("finish"), sim.clock().date()).unwrap();
        assert_eq!(w.goods_output(3).unwrap().quantity, before);
    }
}

#[test]
#[ignore = "requires EU4_GAME_DIR and The Cossacks"]
fn real_settlement_rates_on_a_controlled_colony() {
    use augustus_eu4::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let mut selection = RulesPreset::Base1375Free.selection();
    selection
        .dlcs
        .push("dlc/dlc046_the_cossacks/dlc046.zip".into());
    let rules = assemble_rules(&root, &ModCatalog::default(), selection).unwrap();
    let (extra,_d)=layer("settlement",&[
        ("common/event_modifiers/settlement.txt","voyage_patent = { colonists = 1 } frontier_patent = { colonists = 1 production_efficiency = 0.35 }"),
        ("decisions/settlement.txt","country_decisions = {
        start_voyage = { potential = { tag = FRA } effect = { add_country_modifier = { name = voyage_patent duration = -1 } 1002 = { create_colony = 300 } } }
        end_voyage = { potential = { tag = FRA } effect = { 1002 = { add_colonysize = 700 } } }
        }"),
    ]);
    let game = opening(&ContentStack::from_layers(
        [rules.stack.layers(), &[extra]].concat(),
    ))
    .unwrap();
    let date = game.start_date();
    let mut w = game.state().clone();
    w.execute(decision("start_voyage"), date).unwrap();
    let r = &w.colony_rules().settlement;
    eprintln!("settlement rules {r:?}");
    assert_eq!(w.native_population(1002), 500);
    let growth = w.colony_annual_growth(1002).unwrap();
    assert_eq!(
        w.province_modifier_breakdown(1002, ModifierKey::LocalTaxModifier)
            .unwrap()
            .entries
            .iter()
            .filter(|m| matches!(
                m.source,
                ModifierSource::LocalYield {
                    source: augustus_core::LocalYieldSource::ColonyLevel
                }
            ))
            .map(|m| m.value)
            .collect::<Vec<_>>(),
        [ModifierValue::Permille(60)]
    );
    w.execute(choose(Hostile), date).unwrap();
    assert_eq!(w.colony_annual_growth(1002), Some(growth + 20));
    w.execute(choose(Coexist), date).unwrap();
    assert_eq!(w.colony_annual_growth(1002), Some(growth));
    let before = w
        .country_modifier_breakdown("FRA", ModifierKey::NativeUprisingChance)
        .unwrap()
        .permille_total;
    w.execute(choose(Trade), date).unwrap();
    assert_eq!(
        w.country_modifier_breakdown("FRA", ModifierKey::NativeUprisingChance)
            .unwrap()
            .permille_total,
        before + 500
    );
    let tax = w.province_annual_tax(1002);
    w.execute(decision("end_voyage"), date).unwrap();
    let flat = w
        .province_modifier_breakdown(1002, ModifierKey::GoodsProducedFlat)
        .unwrap()
        .flat_total;
    eprintln!(
        "growth {growth}, tax {tax:?} -> {:?}, goods {flat}, output {:?}",
        w.province_annual_tax(1002),
        w.goods_output(1002)
    );
    assert_eq!(flat, Money::new(375, 4));
    assert!(w.is_city(1002));
    let initial = game.state();
    let (province, country) = initial
        .colony_rules()
        .sites
        .iter()
        .find_map(|(&id, site)| {
            if site.aggressiveness == 0
                || site.native_population == 0
                || initial.province(id)?.owner.is_some()
            {
                return None;
            }
            initial.land_neighbors(id)?.keys().find_map(|&n| {
                let p = initial.province(n)?;
                let owner = p.owner.as_ref()?;
                (p.cores.contains(owner)
                    && initial
                        .visibility_for(Some(owner))
                        .get(id as usize)
                        .copied()
                        .unwrap_or_default()
                        > 0)
                .then(|| (id, owner.clone()))
            })
        })
        .unwrap();
    let mut frontier = initial.clone().with_initial_country_modifiers(
        [(country.clone(), vec![("frontier_patent".into(), None)])].into(),
    );
    frontier
        .execute(
            Command::SetNativePolicy {
                country: country.clone(),
                policy: Coexist,
            },
            date,
        )
        .unwrap();
    frontier
        .execute(
            Command::SendColonist {
                country: country.clone(),
                province,
            },
            date,
        )
        .unwrap();
    let mut sim = Simulation::new(date);
    sim.advance_days(&mut frontier, 2, None);
    let site = &frontier.colony_rules().sites[&province];
    let rate = |key| {
        frontier
            .country_modifier_breakdown(&country, key)
            .unwrap()
            .permille_total
    };
    let national = rate(ModifierKey::ColonistPlacementChance);
    let efficiency = rate(ModifierKey::ProductionEfficiency);
    let expected = (national * 10 + efficiency * 2
        - site.placement_penalty_bp
        - i64::from(site.aggressiveness) * 100)
        .clamp(0, 10000) as u64;
    eprintln!(
        "frontier {country} {province}, national {national}, efficiency {efficiency}, aggression {}, climate {}, bp {expected}",
        site.aggressiveness, site.placement_penalty_bp
    );
    assert_eq!(frontier.placement_chance_bp(province), Some(expected));
    let mut copy = SavedGame::capture(&frontier, &sim, &country)
        .restore(initial)
        .unwrap();
    sim.advance_days(&mut frontier, 18, None);
    copy.simulation.advance_days(&mut copy.world, 18, None);
    let progress = &frontier.colonies().active_colonies[&province];
    eprintln!(
        "settlers {}, draws {}",
        progress.population,
        frontier.colonies().rng.count()
    );
    assert_eq!(copy.world.colonies().active_colonies[&province], *progress);
    assert_eq!(
        copy.world.colonies().rng.state(),
        frontier.colonies().rng.state()
    );
}

#[test]
fn national_policy_is_paid_once_on_completion_and_follows_the_province() {
    let game = campaign("FRA", "", true);
    for (choice, annual, bonus) in [(Coexist, 35, 18), (Trade, 35, 21), (Hostile, 71, 18)] {
        let mut w = game.state().clone();
        let mut sim = Simulation::new(game.start_date());
        let d = game.start_date();
        w.execute(decision("start"), d).unwrap();
        w.execute(choose(choice), d).unwrap();
        w.execute(send(), d).unwrap();
        sim.advance_days(&mut w, 2, None);
        let now = sim.clock().date();
        let chance = w.placement_chance_bp(3).unwrap();
        linked_policy::set(&mut w, now, "settlers", true);
        assert_eq!(w.colony_annual_growth(3), Some(annual));
        assert_eq!(w.placement_chance_bp(3), Some(chance + 500));
        let goods = |w: &World| w.goods_output(3).unwrap().quantity;
        let expected = goods(&w) + Money::new(bonus, 2);
        w.execute(decision("finish"), now).unwrap();
        assert_eq!(goods(&w), expected);
        linked_policy::set(&mut w, now, "settlers", false);
        if choice != Coexist {
            w.execute(choose(Coexist), now).unwrap();
        }
        assert_eq!(goods(&w), expected);
        w.execute(decision("handover"), now).unwrap();
        assert_eq!(w.province(3).unwrap().owner.as_deref(), Some("ENG"));
        assert_eq!(goods(&w), expected);
        let save = SavedGame::capture(&w, &sim, "FRA");
        let resumed = save.clone().restore(game.state()).unwrap();
        assert_eq!(goods(&resumed.world), expected);
        let mut old = game.state().script_catalog().clone();
        old.modifiers
            .retain(|id, _| !id.starts_with("@assimilation/"));
        assert!(
            save.restore(&game.state().clone().with_script_catalog(old))
                .is_err()
        );
    }
}
