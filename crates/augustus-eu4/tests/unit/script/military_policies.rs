// SPDX-License-Identifier: GPL-3.0-only
use super::*;

#[test]
#[ignore = "requires local EU4 1.37.5 runtime"]
fn real_military_policy_consumers() {
    let root = std::env::var_os("EU4_GAME_DIR").expect("set EU4_GAME_DIR");
    let stack = ContentStack::single_base(root);
    let (mut catalog, _) = crate::compile_script_catalog(&stack);
    let ideas = policy_idea_rules_from_stack(&stack);
    let mut rules = std::mem::take(&mut catalog.policy_rules);
    let mut report = std::mem::take(&mut catalog.policy_report);
    super::super::policies::link(&mut rules, &mut report, Some(&catalog), Some(&ideas));
    for def in rules.definitions.values() {
        for gap in &def.support.gaps {
            eprintln!(
                "policy-gap,{},{},{}",
                def.id,
                gap.code_str(),
                gap.key.as_deref().unwrap_or("")
            );
        }
        for effect in &def.modifiers {
            eprintln!(
                "policy-effect,{},{},{:?},{:?},{:?},{}",
                def.id,
                effect.key,
                effect.target,
                effect.value,
                effect.state,
                def.is_executable()
            );
        }
    }
    use ModifierKey::*;
    use augustus_core::Money;
    for (id, target, value) in [
        (
            "innovative_payment_techniques_act",
            MercenaryCost,
            ModifierValue::Permille(-330),
        ),
        (
            "mercenary_registration_act",
            MercMaintenanceModifier,
            ModifierValue::Permille(-200),
        ),
        (
            "the_mercenary_registration_act",
            MercenaryManpower,
            ModifierValue::Permille(200),
        ),
        (
            "mobile_siege_engines_act",
            ArtilleryLevelsAvailableVsFort,
            ModifierValue::Flat(Money::TWO),
        ),
        (
            "the_naval_supremacy_act",
            BlockadeEfficiency,
            ModifierValue::Permille(500),
        ),
        (
            "omne_datum_optimum_policy",
            ManpowerInTrueFaithProvinces,
            ModifierValue::Permille(150),
        ),
    ]
    .into_iter()
    .chain(
        [
            "maritime_expertise_act",
            "the_recruiting_act",
            "trained_marines_act",
        ]
        .map(|id| {
            (
                id,
                AllowedMarineFraction,
                ModifierValue::Flat(Money::new(1, 1)),
            )
        }),
    ) {
        let def = rules.definition(id).unwrap();
        assert!(
            def.modifiers
                .iter()
                .any(|m| m.target == Some(target) && m.value == Some(value) && m.is_consumed()),
            "{id}"
        );
    }
    for id in [
        "innovative_payment_techniques_act",
        "the_mercenary_registration_act",
        "mobile_siege_engines_act",
    ] {
        assert!(rules.definition(id).unwrap().is_executable(), "{id}");
    }
    let def = rules.definition("the_best_defense_policy").unwrap();
    assert!(def.is_executable());
    assert!(!def.support.has_gap(
        augustus_core::PolicySupportGapCode::MissingReference,
        Some("horde_gov_ideas")
    ));
    assert_eq!(def.modifiers.len(), 2);
    for target in [
        ModifierKey::FireDamageReceived,
        ModifierKey::ShockDamageReceived,
    ] {
        assert!(def.modifiers.iter().any(|m| m.target == Some(target)
            && m.value == Some(ModifierValue::Permille(-50))
            && m.is_consumed()));
    }
}

#[test]
fn military_mod_preserves_units_and_blocks_whole_unresolved_policy() {
    let (catalog, _) = policy_linked_catalog(
        &[
            (POLICY_DEFINES_PATCH_PATH, POLICY_DEFINES_PATCH),
            (
                "common/policies/00_mil.txt",
                r#"
        arsenal = {
            monarch_power = MIL potential = { always = yes } allow = { always = yes }
            heavy_ship_power = 0.10 galley_power = 0.15 leader_naval_manuever = 1
            leader_land_fire = 1 leader_naval_fire = 1 leader_siege = 1
            leader_land_shock = 1 leader_naval_shock = 1 leader_land_manuever = 1
            morale_damage_received = -0.1
            effect = {} removed_effect = {} ai_will_do = { factor = 1 }
        }
        partial = {
            monarch_power = DIP potential = { always = yes } allow = { always = yes }
            shock_damage_received = -0.05 unresolved_training = 0.1
            effect = {} removed_effect = {} ai_will_do = { factor = 1 }
        }
        fraction = {
            monarch_power = ADM potential = { always = yes } allow = { always = yes }
            leader_land_fire = 0.5
            effect = {} removed_effect = {} ai_will_do = { factor = 1 }
        }
        "#,
            ),
        ],
        &[],
    );
    let rules = &catalog.policy_rules;
    let arsenal = rules.definition("arsenal").unwrap();
    assert!(arsenal.is_executable(), "{:?}", arsenal.support);
    assert_eq!(arsenal.modifiers.len(), 10);
    for m in &arsenal.modifiers {
        let expected = match m.key.as_str() {
            "heavy_ship_power" => ModifierValue::Permille(100),
            "galley_power" => ModifierValue::Permille(150),
            "morale_damage_received" => ModifierValue::Permille(-100),
            _ => ModifierValue::Flat(augustus_core::Money::ONE),
        };
        assert_eq!(m.value, Some(expected));
    }
    assert!(!rules.definition("partial").unwrap().is_executable());
    assert!(!rules.definition("fraction").unwrap().is_executable());
}

use augustus_core::{
    Command, Country, CountryMilitary, GameDate, LandConnection, MilitaryRules, Money, Province,
    ProvinceKind, REBEL_TAG, Simulation, UnitKind, World,
};

pub(super) fn battle_world(
    mut rules: MilitaryRules,
    attacker: Option<(Country, Province)>,
) -> World {
    rules.combat = augustus_core::CombatRules::baseline();
    rules.infantry_days = 1;
    rules.infantry_cost = Money::ZERO;
    rules.infantry_speed = Money::ONE;
    rules.manpower.base_capacity = 100000;
    rules.tax_recruitment_time = Money::ZERO;
    let side = |tag: &str, id| {
        let mut c = Country::new(tag);
        c.capital = Some(id);
        c.military = Some(CountryMilitary::from_shared(&rules.combat));
        let mut p = Province::new(ProvinceKind::Land);
        p.owner = Some(tag.into());
        p.controller = p.owner.clone();
        p.cores.insert(tag.into());
        p.development.tax = Some(2);
        p.development.production = Some(1);
        p.development.manpower = Some(2);
        (c, p)
    };
    let (mut a, p) = attacker.unwrap_or_else(|| side("AAA", 1));
    a.military = Some(CountryMilitary::from_shared(&rules.combat));
    let (b, q) = side("BBB", 2);
    World::new(
        [a, b, Country::new(REBEL_TAG)],
        [(1, p), (2, q)].into(),
        [1, 2],
        [],
        rules,
        [LandConnection {
            from: 1,
            to: 2,
            distance: 1,
        }],
    )
    .unwrap()
}

fn recruit(w: &mut World, start: GameDate) -> Simulation {
    let mut sim = Simulation::new(start);
    for (tag, province) in [("AAA", 1), ("BBB", 2)] {
        for _ in 0..4 {
            w.execute(
                Command::StartRecruitment {
                    country: tag.into(),
                    province,
                    kind: UnitKind::Infantry,
                    class: Default::default(),
                    expected: None,
                },
                start,
            )
            .unwrap();
        }
    }
    sim.advance_days(w, 4, None);

    sim
}

pub(super) fn defense_losses(mut w: World, date: GameDate) -> Vec<u64> {
    let sim = recruit(&mut w, date);
    losses(w, sim)
}

fn losses(mut w: World, mut sim: Simulation) -> Vec<u64> {
    let now = sim.clock().date();
    let army_id = w
        .armies()
        .values()
        .find(|a| a.country == "AAA")
        .unwrap()
        .id();
    w.execute(
        Command::DeclareWar {
            attacker: "AAA".into(),
            defender: "BBB".into(),
        },
        now,
    )
    .unwrap();
    w.execute(
        Command::MoveArmy {
            country: "AAA".into(),
            army_id,
            destination: 2,
        },
        now,
    )
    .unwrap();
    let mut losses = Vec::new();
    for _ in 0..14 {
        sim.advance_days(&mut w, 1, None);
        if let Some(b) = w.battle_in_province(2)
            && b.elapsed_days() > 0
        {
            let side = usize::from(!b.side_armies(0).contains(&army_id));
            losses.push(b.strength_lost(side));
            if losses.len() == 4 {
                return losses;
            }
        }
    }
    panic!("missing battle");
}

// 通过独立 Mod 走完整的解析、开关和日结，不绕过原版条件理念组限制。
#[test]
fn mod_defense_terms_reach_existing_armies() {
    let terms = POLICY_DEFINES_PATCH.replace("MINIMUM_POLICY_TIME = 10", "MINIMUM_POLICY_TIME = 0");
    let run = |fire: &str, shock: &str, active: bool, remove: bool| {
        let script = format!(
            r#"
        river_drill = {{
            monarch_power = MIL
            potential = {{ always = yes }} allow = {{ always = yes }}
            {fire} {shock}
            effect = {{}} removed_effect = {{}} ai_will_do = {{ factor = 1 }}
        }}
        closed_drill = {{
            monarch_power = MIL
            potential = {{ always = yes }} allow = {{ always = no }}
            fire_damage_received = -0.5
            effect = {{}} removed_effect = {{}} ai_will_do = {{ factor = 1 }}
        }}
        "#
        );
        let loaded = opening(
            &[
                (POLICY_DEFINES_PATCH_PATH, &terms),
                ("common/policies/00_mil.txt", &script),
            ],
            "1444.11.11",
        );
        let mut w = battle_world(loaded.state().military_rules().clone(), None)
            .with_script_catalog(loaded.state().script_catalog().clone());
        let start = GameDate::new(1444, 11, 11).unwrap();
        let sim = recruit(&mut w, start);
        let now = sim.clock().date();
        assert!(
            !w.quote_policy("AAA", "closed_drill", true, now, None)
                .available
        );
        if active {
            for on in [true, false] {
                let quote = w.quote_policy("AAA", "river_drill", on, now, None);
                assert!(quote.available, "{:?}", quote.block);
                w.execute(
                    Command::SetPolicy {
                        country: "AAA".into(),
                        policy_id: "river_drill".into(),
                        active: on,
                        expected: quote.expected.unwrap(),
                    },
                    now,
                )
                .unwrap();
                if !remove {
                    break;
                }
            }
        }
        losses(w, sim)
    };
    let fire = "fire_damage_received = -0.05";
    let shock = "shock_damage_received = -0.05";
    let base = run(fire, shock, false, false);
    let both = run(fire, shock, true, false);
    let first = run(fire, "shock_damage_received = 0", true, false);
    let last = run("fire_damage_received = 0", shock, true, false);
    eprintln!("mod losses {base:?} {both:?} {first:?} {last:?}");
    assert_eq!(run("", "", true, false), base);
    assert_eq!(run(fire, shock, true, true), base);
    assert_eq!(both[..3], first[..3]);
    assert_eq!(last[..3], base[..3]);
    assert!(both[0] < base[0] && both[3] < first[3] && last[3] < base[3]);
}
