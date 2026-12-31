// SPDX-License-Identifier: GPL-3.0-only

use std::fs;

use augustus_core::{ModifierKey, ModifierValue, Money, SubjectKind, script::TriggerExpr};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};

#[test]
fn history_keeps_custom_type_and_uses_its_inherited_relation_slot_rule() {
    let overlay = tempfile::tempdir().unwrap();
    for (path, text) in [
        (
            "common/subject_types/00_subjects.txt",
            "harbor_charter = {}
             harbor_charter = { copy_from = coastal_guard annex_cost_per_development = 2.5 }
             coastal_guard = {
                 copy_from = default count = vassal
                 modifier_overlord = clear
                 modifier_overlord = { modifier = port_dues }
                 modifier_overlord = { modifier = war_dues trigger = { always = no } }
                 takes_diplo_slot = no can_be_annexed = yes
                 diplomacy_overlord_sprite = GFX_test_overlord
                 diplomacy_subject_sprite = GFX_test_subject
                 sprite = GFX_test_coastal_guard is_potential_overlord = { always = no }
             }
             default = {
                 joins_overlords_wars = no
                 modifier_overlord = { modifier = war_dues }
             }",
        ),
        (
            "common/subject_types/01_charter_override.txt",
            "harbor_charter = {
                diplomacy_subject_sprite = GFX_test_charter
                base_liberty_desire = 17
                modifier_overlord = { modifier = port_dues }
                modifier_overlord = { modifier = harbor_register }
            }",
        ),
        (
            "common/static_modifiers/coastal.txt",
            "port_dues = { pronoia_amount_check_influence = 2 }
             war_dues = { pronoia_amount_check_influence = 17 }
             harbor_register = { soyurghals_amount_check_influence = 3 num_of_pronoiars = 7 }",
        ),
        (
            "history/diplomacy/charter.txt",
            "dependency = { first = FRA second = ENG start_date = 1444.11.11
                            subject_type = harbor_charter }",
        ),
    ] {
        let file = overlay.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "subject-test".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    let (opening, _) = OpeningWorld::load_requested(
        &ContentStack::from_layers(layers),
        Some("1444.11.11"),
        None,
        None,
    )
    .unwrap();
    let world = opening.state();
    let tie = world.diplomacy().subject("ENG").unwrap();
    assert_eq!(tie.overlord, "FRA");
    assert_eq!(tie.kind, SubjectKind::Vassal);
    assert_eq!(tie.script_type_id(), "harbor_charter");
    assert_eq!(world.diplomacy().used_relation_slots("FRA"), 0);
    let total = |tag, key| {
        world
            .country_modifier_breakdown(tag, key)
            .unwrap()
            .flat_total
    };
    assert_eq!(
        total("FRA", ModifierKey::PronoiaAmountCheckInfluence),
        Money::from(4)
    );
    assert_eq!(
        total("FRA", ModifierKey::SoyurghalsAmountCheckInfluence),
        Money::from(3)
    );
    assert_eq!(
        total("ENG", ModifierKey::PronoiaAmountCheckInfluence),
        Money::ZERO
    );
    assert!(
        world
            .country_modifier_breakdown("FRA", ModifierKey::NumOfPronoiars)
            .unwrap()
            .entries
            .iter()
            .any(|entry| entry.value == ModifierValue::Flat(Money::from(7)))
    );
    let rules = &world.diplomacy_rules().subject_types[tie.script_type_id()];
    assert!(rules.can_be_annexed);
    assert!(!rules.joins_overlords_wars);
    assert_eq!(rules.base_liberty_desire, Money::from(17));
    assert_eq!(rules.annex_cost_per_development, Money::new(25, 1));
    assert_eq!(rules.count, None);
    assert_eq!(rules.is_potential_overlord, None::<TriggerExpr>);
    assert_eq!(
        opening.subject_type_sprite(tie.script_type_id()),
        Some("GFX_test_coastal_guard")
    );
    for (tag, other, icon) in [
        ("FRA", "ENG", "GFX_test_overlord"),
        ("ENG", "FRA", "GFX_test_charter"),
    ] {
        assert!(
            opening
                .country_presentation(tag)
                .unwrap()
                .diplomacy
                .iter()
                .any(|tie| tie.other == other && tie.icon == icon)
        );
    }
}

fn relationship(
    kind: &str,
    declarations: &str,
    modifiers: &str,
    extra: &[(&str, &str)],
) -> OpeningWorld {
    let overlay = tempfile::tempdir().unwrap();
    let tie = format!(
        "dependency = {{ first = FRA second = ENG start_date = 1444.11.11 subject_type = {kind} }}"
    );
    for (path, text) in [
        ("common/subject_types/shared.txt", declarations),
        ("common/static_modifiers/benefits.txt", modifiers),
        ("history/diplomacy/tie.txt", &tie),
    ]
    .into_iter()
    .chain(extra.iter().copied())
    {
        let file = overlay.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "benefits".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    OpeningWorld::load_requested(
        &ContentStack::from_layers(layers),
        Some("1444.11.11"),
        None,
        None,
    )
    .unwrap()
    .0
}

#[test]
fn named_benefits_settle_once_on_the_correct_side() {
    use augustus_core::{SavedGame, Simulation};
    use augustus_engine::compute::{BatchSize, map_batch};
    for (name, men, tax, limit) in [
        ("subject_nation", 0, 0, 0),
        ("subject_nation", 0, 20, 20),
        ("march_bonus", 0, 0, 0),
        ("march_bonus", 25, 0, 0),
        ("march_bonus", 0, 20, 20),
    ] {
        let game = relationship(
            "march",
            &format!(
                "march = {{ is_march = yes
            modifier_subject = {{ modifier = {name} trigger = {{ always = yes }} }}
            modifier_overlord = {{ modifier = march_subject }}
        }}"
            ),
            &format!(
                "{name} = {{ global_manpower_modifier = 0.{men} global_tax_income = {tax} }}
            march_subject = {{ land_forcelimit = {limit} }}"
            ),
            &[],
        );
        let w = game.state();
        let rate = w
            .country_modifier_breakdown("ENG", ModifierKey::GlobalManpowerModifier)
            .unwrap()
            .permille_total;
        let cap = w.country_land_force_limit("FRA").unwrap();
        assert_eq!(rate, men * 10);
        assert_eq!(cap, 11 + limit);
        let replay = |&human: &Option<&str>| {
            let mut branch = w.clone();
            let mut sim = Simulation::new(game.start_date());
            sim.advance_days(&mut branch, 19, human);
            let mut saved = SavedGame::capture(&branch, &sim, "FRA").restore(w).unwrap();
            let cash = |w: &augustus_core::World| w.country("ENG").unwrap().finances.treasury();
            saved.simulation.advance_days(&mut saved.world, 1, human);
            let delta = cash(&saved.world) - cash(w);
            let bill = saved
                .world
                .country("ENG")
                .unwrap()
                .finances
                .last_settlement()
                .unwrap();
            assert_eq!(bill.tax, Money::new(if tax == 0 { 2000 } else { 3666 }, 3));
            assert_eq!(
                delta,
                Money::new(if tax == 0 { 1975 } else { 3641 }, 3)
                    - if human == Some("FRA") {
                        Money::from(5)
                    } else {
                        Money::ZERO
                    },
                "{name} {human:?}"
            );
            serde_json::to_value(SavedGame::capture(&saved.world, &saved.simulation, "FRA"))
                .unwrap()
        };
        let seats = [None, Some("FRA"), Some("ENG")];
        let serial = map_batch(&seats, usize::MAX, BatchSize::Ordinary, replay);
        assert_eq!(serial, map_batch(&seats, 1, BatchSize::Ordinary, replay));
    }
}

#[test]
fn march_fraction_uses_current_development_and_loses_equality() {
    use augustus_core::{Command, ModifierKey::*, World};
    let game=relationship("march","
        base = { modifier_subject = { modifier = cancelled } modifier_overlord = { modifier = cancelled } }
        march = { copy_from = base is_march = yes modifier_subject = clear modifier_overlord = clear
            modifier_subject = { modifier = march_bonus
                trigger = { NOT = { development_of_overlord_fraction = 0.25 } }
                expiration_message_subject = SMALL expiration_message_overlord = LARGE }
            modifier_subject = { modifier = cancelled trigger = { NOT = { land_forcelimit = 2 } } }
            modifier_subject = { modifier = cancelled trigger = { NOT = { unknown_condition = yes } } }
            modifier_subject = { modifier = cancelled trigger = no }
            modifier_overlord = { modifier = owner trigger = { ROOT = { tag = ENG } FROM = { tag = FRA } } }
            modifier_overlord = { modifier = owner trigger = { overlord = { tag = FRA } } }
        }
        vassal = { copy_from = march is_march = no modifier_subject = clear modifier_overlord = clear }
    ","march_bonus = { global_manpower_modifier = 0.25 land_forcelimit_modifier = 0.3 naval_forcelimit_modifier = 0.3
            defensiveness = 0.2 fort_maintenance_modifier = -0.2 manpower_recovery_speed = 0.2
            land_maintenance_modifier = -0.2 naval_maintenance_modifier = -0.2 }
        cancelled = { global_tax_income = 90 } owner = { land_forcelimit = 9 }
        all_nations = { land_forcelimit = 6 naval_forcelimit = 12 }",
        &[("history/provinces/1 - Dawn.txt","owner = FRA controller = FRA add_core = FRA base_tax = 180 base_production = 6 base_manpower = 5 trade_goods = reed"),
          ("decisions/grow.txt","country_decisions = {
              drain = { effect = { add_manpower = -100 } }
              grow = { effect = { 4 = { add_base_tax = 1 } } }
              expand = { effect = { 1 = { add_base_tax = 1 } } }
          }")]);
    let date = game.start_date();
    let mut w = game.into_world();
    let check = |w: &World, active: bool| {
        assert_eq!(
            w.subject_benefit_active("ENG", false, "march_bonus"),
            active
        );
        for (key, rate) in [
            (GlobalManpowerModifier, 250),
            (LandForcelimitModifier, 300),
            (NavalForcelimitModifier, 300),
            (Defensiveness, 200),
            (FortMaintenanceModifier, -200),
            (ManpowerRecoverySpeed, 200),
            (LandMaintenanceModifier, -200),
            (NavalMaintenanceModifier, -200),
        ] {
            assert_eq!(
                w.country_modifier_breakdown("ENG", key)
                    .unwrap()
                    .permille_total,
                if active { rate } else { 0 },
                "{key:?}"
            );
            assert_eq!(
                w.country_modifier_breakdown("FRA", key)
                    .unwrap()
                    .permille_total,
                0
            );
        }
        assert_eq!(
            w.country_modifier_breakdown("ENG", GlobalTaxIncome)
                .unwrap()
                .flat_total,
            Money::ZERO
        );
        assert_eq!(
            w.country_naval_force_limit("ENG"),
            Some(if active { 15 } else { 12 })
        );
        assert_eq!(
            w.country_land_force_limit("ENG"),
            Some(if active { 15 } else { 11 })
        );
    };
    let enact = |w: &mut World, id: &str| {
        w.execute(
            Command::EnactDecision {
                country: "ENG".into(),
                decision_id: id.into(),
            },
            date,
        )
        .unwrap()
    };
    check(&w, true); // 57 / 229
    assert_eq!(w.country_land_force_limit("FRA"), Some(37));
    enact(&mut w, "drain");
    let boosted = w.country_manpower("ENG").unwrap();
    enact(&mut w, "grow");
    check(&w, false); // 58 / 229
    let ordinary = w.country_manpower("ENG").unwrap();
    assert_eq!(boosted.capacity, ordinary.capacity * 5 / 4);
    assert!(boosted.monthly_recovery > ordinary.monthly_recovery);
    for _ in 0..3 {
        enact(&mut w, "expand");
    }
    check(&w, false); // 58 / 232
    enact(&mut w, "expand");
    check(&w, true);
    for (kind, active) in [("vassal", false), ("march", true)] {
        let mut ties = w.diplomacy().clone();
        ties.add_subject_type_since(
            "FRA",
            "ENG",
            &w.diplomacy_rules().subject_types[kind],
            Some(date),
        );
        w = w.with_diplomacy(ties);
        check(&w, active);
    }
    let release = |actor: &str| Command::ReleaseSubject {
        actor: actor.into(),
        target: "ENG".into(),
    };
    assert!(w.execute(release("ENG"), date).is_err());
    check(&w, true);
    let mut annexed = w.clone();
    annexed
        .absorb_country_provinces(
            "FRA",
            "ENG",
            augustus_core::AbsorptionCause::Inheritance,
            date,
        )
        .unwrap();
    assert!(!annexed.subject_benefit_active("ENG", true, "owner"));
    assert!(!annexed.subject_benefit_active("ENG", false, "march_bonus"));
    assert_eq!(annexed.province(4).unwrap().owner.as_deref(), Some("FRA"));
    w.execute(release("FRA"), date).unwrap();
    check(&w, false);
}

#[test]
fn colonial_owner_threshold_and_clear_are_independent_of_the_subject() {
    use augustus_core::{ModifierKey::*, ModifierSource};
    let game = relationship(
        "colony",
        "colony = { has_colonial_parent = yes
            modifier_subject = { modifier = shipping }
            modifier_overlord = { modifier = large_colonial_nation trigger = { num_of_cities = 3 } }
          }
          charter = { copy_from = colony modifier_overlord = clear
            modifier_overlord = { modifier = large_colonial_nation trigger = { num_of_cities = 4 } }
          }",
        "shipping = { global_tax_income = 12 }
         large_colonial_nation = { global_tax_income = 24 }",
        &[],
    );
    let mut w = game.into_world();
    for (kind, active) in [("colony", true), ("charter", false), ("colony", true)] {
        let mut ties = w.diplomacy().clone();
        ties.add_subject_type_since("FRA", "ENG", &w.diplomacy_rules().subject_types[kind], None);
        w = w.with_diplomacy(ties);
        assert_eq!(
            w.subject_benefit_active("ENG", true, "large_colonial_nation"),
            active
        );
        let row = w
            .country_modifier_breakdown("FRA", GlobalTaxIncome)
            .unwrap();
        assert_eq!(row.entries.iter().filter(|e|matches!(&e.source,ModifierSource::LargeColonialNation{colony_tag} if colony_tag=="ENG")).count(),usize::from(active));
        assert_eq!(
            w.country_monthly_budget("FRA").unwrap().tax,
            Money::from(if active { 4 } else { 2 })
        );
        assert_eq!(w.country_monthly_budget("ENG").unwrap().tax, Money::from(3));
    }
}

#[test]
fn union_benefits_follow_the_senior_reform_and_independent_sources() {
    use augustus_core::{ModifierKey::*, SavedGame, Simulation};
    let open = |reform: &str| {
        relationship("personal_union","
        personal_union = { has_overlords_ruler = yes
            modifier_subject = { modifier = pu_subject_bonus trigger = { overlord = { has_government_attribute = personal_union_war_contribution } } }
            modifier_subject = { modifier = pu_subject_bonus trigger = { FROM = { has_government_attribute = personal_union_war_contribution } } }
            modifier_subject = { modifier = separate }
            modifier_overlord = { modifier = pu_overlord_bonus trigger = { overlord = { has_government_attribute = personal_union_war_contribution } } }
        }",
        "pu_subject_bonus = { global_manpower_modifier = 0.25 global_tax_income = 12 }
         pu_overlord_bonus = { global_manpower_modifier = 0.05 }
         separate = { global_manpower_modifier = 0.1256 }",
        &[("common/governments/crown.txt","monarchy = { reform_levels = { first = { reforms = { crown steward } } } }"),
          ("common/government_reforms/crown.txt","crown = {} steward = { custom_attributes = { personal_union_war_contribution = yes } }"),
          ("history/countries/FRA - Fen.txt",&format!("capital = 2 technology_group = belt government = monarchy add_government_reform = {reform}")),
          ("history/countries/ENG - Ember.txt","capital = 5 technology_group = belt government = monarchy add_government_reform = steward")])
    };
    for (reform, yes) in [("crown", false), ("steward", true)] {
        let game = open(reform);
        let w = game.state();
        assert_eq!(
            w.subject_benefit_active("ENG", false, "pu_subject_bonus"),
            yes
        );
        assert_eq!(
            w.subject_benefit_active("ENG", true, "pu_overlord_bonus"),
            yes
        );
        for (tag, expected) in [
            ("ENG", if yes { 376 } else { 126 }),
            ("FRA", if yes { 50 } else { 0 }),
        ] {
            assert_eq!(
                w.country_modifier_breakdown(tag, GlobalManpowerModifier)
                    .unwrap()
                    .permille_total,
                expected
            );
        }
        let mut saved = SavedGame::capture(w, &Simulation::new(game.start_date()), "ENG")
            .restore(w)
            .unwrap();
        saved.simulation.advance_days(&mut saved.world, 20, None);
        assert_eq!(
            saved
                .world
                .country("ENG")
                .unwrap()
                .finances
                .last_settlement()
                .unwrap()
                .tax,
            Money::from(if yes { 3 } else { 2 })
        );
    }
}

#[test]
#[ignore = "requires EU4_GAME_DIR (1.37.5)"]
fn real_march_threshold_and_subject_tax() {
    use augustus_core::{ModifierKey::*, Simulation};
    use augustus_eu4::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let rules = assemble_rules(
        &root,
        &ModCatalog::default(),
        RulesPreset::Base1375Free.selection(),
    )
    .unwrap();
    let game = OpeningWorld::load_requested(&rules.stack, Some("1444.11.11"), None, None)
        .unwrap()
        .0;
    let date = game.start_date();
    let mut w = game.into_world();
    for (ty, name) in [
        ("march", "march_bonus"),
        ("personal_union", "pu_subject_bonus"),
    ] {
        assert_eq!(
            w.economy_rules().subject_benefits[ty].subject[name]
                .values
                .len(),
            8
        );
    }
    for tag in ["AMG", "AUV", "BOU", "FOI", "ORL"] {
        assert!(w.subject_nation_kind(tag, GlobalTaxIncome).is_none());
    }
    for tag in ["SWE", "NOR", "THU"] {
        assert_eq!(w.subject_rules(tag).unwrap().type_id, "personal_union");
        assert!(!w.subject_benefit_active(tag, false, "pu_subject_bonus"));
    }
    assert_eq!(
        w.country_monthly_budget("BAM").unwrap().tax,
        Money::new(7, 1)
    );
    let mut ties = w.diplomacy().clone();
    assert!(ties.add_opening_tributary("MNG", "KOR"));
    for tag in ["BRE", "BAM", "ENG"] {
        ties.add_subject_type_since(
            "FRA",
            tag,
            &w.diplomacy_rules().subject_types["march"],
            Some(date),
        );
    }
    w = w.with_diplomacy(ties);
    assert!(w.subject_nation_kind("KOR", GlobalTaxIncome).is_none());
    assert!(w.subject_benefit_active("BAM", false, "march_bonus"));
    assert!(w.subject_benefit_active("BRE", false, "march_bonus"));
    assert!(!w.subject_benefit_active("ENG", false, "march_bonus"));
    for removed in [
        None,
        Some(LandMaintenanceModifier),
        Some(NavalMaintenanceModifier),
        Some(FortMaintenanceModifier),
        Some(ManpowerRecoverySpeed),
        Some(GlobalManpowerModifier),
        Some(LandForcelimitModifier),
        Some(NavalForcelimitModifier),
    ] {
        let mut economy = w.economy_rules().clone();
        if let Some(key) = removed {
            economy
                .subject_benefits
                .get_mut("march")
                .unwrap()
                .subject
                .get_mut("march_bonus")
                .unwrap()
                .values
                .remove(&key)
                .unwrap();
        }
        let mut branch = w.clone().with_economy_rules(economy);
        let men = branch.country_manpower("BAM").unwrap();
        let land = branch.country_land_force_limit("BAM").unwrap();
        let sea = branch.country_naval_force_limit("BAM").unwrap();
        let cash = |w: &augustus_core::World| w.country("BRE").unwrap().finances.treasury();
        let before = cash(&branch);
        Simulation::new(date).advance_days(&mut branch, 20, None);
        let bill = branch
            .country("BRE")
            .unwrap()
            .finances
            .last_settlement()
            .unwrap();
        let recovery = match removed {
            Some(GlobalManpowerModifier) => 0,
            Some(ManpowerRecoverySpeed) => 121,
            _ => 143,
        };
        assert_eq!(men.monthly_recovery, recovery);
        assert_eq!(
            men.capacity,
            if removed == Some(GlobalManpowerModifier) {
                10500
            } else {
                13125
            }
        );
        assert_eq!(
            branch.country_manpower("BAM").unwrap().available,
            10500 + recovery
        );
        assert_eq!(
            land,
            if removed == Some(LandForcelimitModifier) {
                3
            } else {
                4
            }
        );
        assert_eq!(
            sea,
            if removed == Some(NavalForcelimitModifier) {
                6
            } else {
                7
            }
        );
        let expected = match removed {
            Some(LandMaintenanceModifier) => [1354, 636, 800, 8],
            Some(NavalMaintenanceModifier) => [1083, 796, 800, 119],
            Some(FortMaintenanceModifier) => [1083, 636, 1000, 79],
            Some(LandForcelimitModifier) => [1624, 636, 800, -262],
            Some(NavalForcelimitModifier) => [1083, 944, 800, -29],
            _ => [1083, 636, 800, 279],
        };
        assert_eq!(
            [
                bill.army_maintenance,
                bill.naval_maintenance,
                bill.fort_maintenance,
                cash(&branch) - before
            ],
            expected.map(|v| Money::new(v, 3)),
            "{removed:?}"
        );
        assert_eq!(bill.balance(), cash(&branch) - before);
    }
}

#[test]
#[ignore = "requires EU4_GAME_DIR (1.37.5)"]
fn historical_march_uses_the_opening_development() {
    use augustus_eu4::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let rules = assemble_rules(
        &root,
        &ModCatalog::default(),
        RulesPreset::Base1375Free.selection(),
    )
    .unwrap();
    let game = OpeningWorld::load_requested(&rules.stack, Some("1480.1.1"), None, None)
        .unwrap()
        .0;
    let w = game.state();
    let dev = |tag: &str| {
        w.owned_land_provinces(tag)
            .map(|id| w.province(id).unwrap().development.total().unwrap())
            .sum::<u64>()
    };
    for (subject, owner, sizes) in [("CRI", "TUR", (73, 570)), ("MOL", "POL", (28, 252))] {
        let tie = w.diplomacy().subject(subject).unwrap();
        assert_eq!(tie.overlord, owner);
        assert_eq!(tie.kind, SubjectKind::March);
        assert_eq!((dev(subject), dev(owner)), sizes);
        assert!(w.subject_benefit_active(subject, false, "march_bonus"));
        assert!(w.subject_benefit_active(subject, true, "march_subject"));
        let mut control = w.economy_rules().clone();
        control
            .subject_benefits
            .get_mut("march")
            .unwrap()
            .subject
            .remove("march_bonus");
        let without = w.clone().with_economy_rules(control);
        assert!(
            w.country_manpower(subject).unwrap().capacity
                > without.country_manpower(subject).unwrap().capacity
        );
    }
}

#[test]
fn exported_slot_limits_compare_live_overlord_totals_in_action_conditions() {
    use ModifierKey::*;
    use augustus_core::{
        DiplomacyState,
        script::{Evaluator, ScopeContext, TriBool},
    };
    let game = relationship("charter",
        "charter = { modifier_overlord = { modifier = register } }",
        "register = { pronoia_amount_check_influence = 1 soyurghals_amount_check_influence = 1 diplomatic_reputation = 1 num_of_soyurghals = 0.5 }
         land_forcelimit = { num_of_pronoiars = 100 }",
        &[("common/static_modifiers/zz_slots.txt","land_forcelimit = { num_of_pronoiars = 10 }
           diplomatic_reputation = { num_of_soyurghals = 0.5 }"),
        ("common/scripted_triggers/slots.txt","has_room = { variable_arithmetic_trigger = {
          export_to_variable = { variable_name = used value = modifier:pronoia_amount_check_influence }
          export_to_variable = { variable_name = cap value = modifier:num_of_pronoiars }
          NOT = { check_variable = { which = used which = cap } }
        } }"),
        ("common/new_diplomatic_actions/slots.txt","grant = {
          category = influence require_acceptance = no
          is_visible = { has_room = yes }
          is_allowed = { variable_arithmetic_trigger = {
            export_to_variable = { variable_name = total value = modifier:num_of_soyurghals }
            export_to_variable = { variable_name = active value = modifier:soyurghals_amount_check_influence }
            check_variable = { which = active which = total }
          } }
          on_accept = {}
        }")]);
    let w = game.state();
    let check = |world: &augustus_core::World, tag: &str, used: i32| {
        let amount = |key| {
            world
                .country_modifier_breakdown(tag, key)
                .unwrap()
                .flat_total
        };
        assert_eq!(amount(PronoiaAmountCheckInfluence), Money::from(used));
        assert_eq!(amount(SoyurghalsAmountCheckInfluence), Money::from(used));
        let limit = Money::from(world.country_land_force_limit(tag).unwrap()) / Money::TEN;
        assert_eq!(amount(NumOfPronoiars), limit);
        assert_eq!(
            amount(NumOfSoyurghals),
            (amount(DiplomaticReputation) + Money::from(used)) / Money::TWO
        );
        let action = &world.script_catalog().scripted_diplomatic_actions["grant"];
        let eval = Evaluator::new(world, game.start_date(), None);
        let scope = ScopeContext::country(tag);
        let truth = |v| if v { TriBool::True } else { TriBool::False };
        assert_eq!(
            eval.eval_tri(&scope, &action.is_visible),
            truth(Money::from(used) < limit)
        );
        assert_eq!(
            eval.eval_tri(&scope, &action.is_allowed),
            truth(Money::from(used) >= amount(NumOfSoyurghals))
        );
    };
    check(w, "FRA", 1);
    check(w, "ENG", 0);
    let mut ties = DiplomacyState::default();
    ties.add_subject_type_since(
        "ENG",
        "FRA",
        &w.diplomacy_rules().subject_types["charter"],
        None,
    );
    let swapped = w.clone().with_diplomacy(ties);
    check(&swapped, "FRA", 0);
    check(&swapped, "ENG", 1);
    check(&swapped.with_diplomacy(Default::default()), "ENG", 0);
}

#[test]
#[ignore = "requires EU4_GAME_DIR (1.37.5) with all rule packs"]
fn real_tributary_rivals_preserve_the_world_across_new_year() {
    use augustus_core::{
        EventSink, SavedGame, Simulation, World,
        lockstep::{Checkpoint, Control, Host, Seat},
    };
    use augustus_eu4::assets::{
        dlc::{RulesPreset, assemble_rules, rule_packs},
        mods::ModCatalog,
    };
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let base = RulesPreset::Base1375Free.selection();
    let mut mandate = base.clone();
    mandate
        .dlcs
        .push("dlc/dlc066_mandate_of_heaven/dlc066.zip".into());
    let mut all = RulesPreset::PureFiles.selection();
    all.dlcs = rule_packs(&root)
        .unwrap()
        .into_iter()
        .map(|pack| pack.id)
        .collect();

    let compare = |a: &World, sa: &Simulation, b: &World, sb: &Simulation| {
        assert_eq!(
            a.country("AVA").unwrap().monarch_power.adm,
            b.country("AVA").unwrap().monarch_power.adm
        );
        assert_eq!(a.estates().countries["AVA"], b.estates().countries["AVA"]);
        let capture = |w, s| serde_json::to_vec(&SavedGame::capture_observing(w, s)).unwrap();
        assert!(
            capture(a, sa) == capture(b, sb),
            "world diverged on {:?}",
            sa.clock().date()
        );
    };
    for (selection, tributaries) in [(base, false), (mandate, true), (all, true)] {
        let mounted = assemble_rules(&root, &ModCatalog::default(), selection).unwrap();
        let (game, _) =
            OpeningWorld::load_requested(&mounted.stack, Some("1444.11.11"), None, None).unwrap();
        let opening = game.state();
        let mut world = opening.clone();
        world.set_local_control(Some("FRA"));
        let mut sim = Simulation::new(game.start_date());
        sim.advance_days(&mut world, 20, Some("FRA"));
        for (owner, subject) in [("AVA", "MYA"), ("MAJ", "BNJ")] {
            assert_eq!(
                world.diplomacy().tributary_overlord(subject),
                tributaries.then_some(owner)
            );
            if tributaries {
                assert!(!world.is_rival(owner, subject) && !world.is_rival(subject, owner));
            }
        }
        let saved = serde_json::to_vec(&SavedGame::capture(&world, &sim, "FRA")).unwrap();
        let mut loaded = serde_json::from_slice::<SavedGame>(&saved)
            .unwrap()
            .restore(opening)
            .unwrap();
        compare(&world, &sim, &loaded.world, &loaded.simulation);
        for days in [30, 1] {
            sim.advance_days(&mut world, days, Some("FRA"));
            loaded
                .simulation
                .advance_days(&mut loaded.world, days, Some("FRA"));
            compare(&world, &sim, &loaded.world, &loaded.simulation);
        }

        let mut world = opening.clone();
        let mut sim = Simulation::new(game.start_date());
        let seats = [(
            1,
            Seat {
                country: "FRA".into(),
                peer: Some(7),
            },
        )]
        .into();
        let mut host = Host::new(&mut world, 1, seats, true, 8).unwrap();
        let mut sink = EventSink::for_commit();
        for day in 0..20 {
            let controls = if day == 0 {
                vec![Control::Pause(false)]
            } else {
                vec![]
            };
            host.seal(&mut world, &mut sim, controls, true, &mut sink)
                .unwrap();
        }
        let bytes = serde_json::to_vec(&host.checkpoint(&world, &sim).unwrap()).unwrap();
        let (mut copy, mut clock, mut replica) = serde_json::from_slice::<Checkpoint>(&bytes)
            .unwrap()
            .restore(opening, 8)
            .unwrap();
        compare(&world, &sim, &copy, &clock);
        for day in 1..=32 {
            let controls = if day == 32 {
                vec![Control::Assign {
                    seat: 1,
                    peer: Some(8),
                }]
            } else {
                vec![]
            };
            let (frame, _) = host
                .seal(&mut world, &mut sim, controls, true, &mut sink)
                .unwrap();
            replica.insert(frame).unwrap();
            replica
                .apply_next(&mut copy, &mut clock, &mut sink)
                .unwrap()
                .unwrap();
            if day >= 30 {
                compare(&world, &sim, &copy, &clock);
            }
        }
        assert_eq!(replica.seat_for_peer(8), Some(1));
    }
}
