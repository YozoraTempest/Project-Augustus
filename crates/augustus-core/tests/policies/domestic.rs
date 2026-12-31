// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use ModifierKey::*;
use MonarchPowerKind::Adm;
use augustus_core::{
    CountryMilitary, Faith, InstitutionDef, InstitutionRules, RebelBehavior, RebelRules,
    RebelTypeDef, ReligionRules, SpreadRule, script::WeightSpec,
};

fn home(def: PolicyDef, local: &str, core: bool) -> World {
    let mut a = Country::new("AAA");
    a.capital = Some(1);
    a.adm_tech = Some(0);
    a.mil_tech = Some(0);
    a.religion = Some("home".into());
    a.primary_culture = Some("home".into());
    a.monarch_power = MonarchPowerPool {
        adm: 1000,
        dip: 1000,
        mil: 1000,
        cap: 1000,
    };
    let mut p = Province::new(ProvinceKind::Land);
    p.owner = Some("AAA".into());
    p.controller = p.owner.clone();
    p.religion = Some(local.into());
    p.culture = Some("other".into());
    if core {
        p.cores.insert("AAA".into());
    }
    p.development.tax = Some(10);
    p.development.production = Some(5);
    p.development.manpower = Some(5);
    let mut params = default_params();
    params.minimum_years = Some(0);
    let mut religion = ReligionRules {
        maintenance_per_dev: Money::ZERO,
        strength_penalty_per_dev: 0,
        ..Default::default()
    };
    for (name, group) in [("home", "a"), ("heretic", "a"), ("heathen", "b")] {
        religion.faiths.insert(
            name.into(),
            Faith {
                group: group.into(),
                ..Default::default()
            },
        );
    }
    World::new(
        [a, Country::new(REBEL_TAG)],
        [(1, p)].into(),
        [1],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_technology_rules(technology_rules())
    .with_idea_rules(idea_rules(vec![("school", Adm, &["abc"])]))
    .with_script_catalog(ScriptCatalog {
        policy_rules: rules_with(params, vec![def]),
        ..Default::default()
    })
    .with_religion_rules(religion)
    .with_culture_groups(
        [
            ("home".into(), "same".into()),
            ("other".into(), "same".into()),
        ]
        .into(),
    )
}

#[test]
fn purchases_use_current_gates_and_cancellation_restores_price() {
    let mut def = prototype_policy_def(
        "cost",
        Adm,
        &[
            (
                "stability_cost_modifier",
                StabilityCostModifier,
                ModifierValue::Permille(-250),
            ),
            (
                "mil_tech_cost_modifier",
                MilTechCostModifier,
                ModifierValue::Permille(-100),
            ),
            (
                "core_creation",
                CoreCreationCost,
                ModifierValue::Permille(-50),
            ),
        ],
    );
    def.allow = TriggerExpr::FullIdeaGroup("school".into());
    let mut tech = technology_rules();
    tech.base_cost = 600;
    tech.levels[2] = vec![tech.levels[0][0].clone(); 2];
    let mut mil = CountryMilitary::from_shared(&common::military_rules().combat);
    mil.level = 1;
    tech.military.insert("AAA".into(), [None, Some(mil)].into());
    let mut w = home(def, "home", false).with_technology_rules(tech);
    select_and_complete_group(&mut w, "school", &[]);
    assert_eq!(
        w.quote_policy("AAA", "cost", true, opening(), None).block,
        Some(PolicyBlock::IdeasIncomplete)
    );
    w.execute(
        Command::BuyIdea {
            country: "AAA".into(),
            group: "school".into(),
            idea: "abc".into(),
            quoted_cost: 400,
        },
        opening(),
    )
    .unwrap();
    let mut control = w.clone();
    enable_policy_at(&mut w, "cost", opening());
    let mut cancelled = w.clone();
    cancel_policy_at(&mut cancelled, "cost", opening());
    let mut invalid = w
        .clone()
        .with_idea_rules(idea_rules(vec![("school", Adm, &["abc", "def"])]));
    for (world, stability, core, tech) in [
        (&mut control, 140, 200, 600),
        (&mut cancelled, 140, 200, 600),
        (&mut invalid, 140, 200, 600),
        (&mut w, 115, 190, 540),
    ] {
        let before = world.country("AAA").unwrap().monarch_power.clone();
        world.boost_stability("AAA").unwrap();
        assert_eq!(
            before.adm - world.country("AAA").unwrap().monarch_power.adm,
            stability
        );
        world
            .execute(
                Command::StartCoring {
                    country: "AAA".into(),
                    province: 1,
                },
                opening(),
            )
            .unwrap();
        assert_eq!(
            before.adm - world.country("AAA").unwrap().monarch_power.adm,
            stability + core
        );
        world
            .execute(
                Command::AdvanceTechnology {
                    country: "AAA".into(),
                    branch: MonarchPowerKind::Mil,
                    level: 1,
                    quoted_cost: tech,
                },
                opening(),
            )
            .unwrap();
        assert_eq!(
            before.mil - world.country("AAA").unwrap().monarch_power.mil,
            tech
        );
    }
}

#[test]
fn exchange_of_ideas_changes_purchase_and_monthly_spread() {
    let w = economic_policy_world(vec![prototype_policy_def(
        "exchange_of_ideas",
        Adm,
        &[
            ("idea_cost", IdeaCost, ModifierValue::Permille(-100)),
            (
                "global_institution_spread",
                GlobalInstitutionSpread,
                ModifierValue::Permille(200),
            ),
        ],
    )])
    .with_idea_rules(idea_rules(vec![("school", Adm, &["abc"])]))
    .with_institution_rules(
        InstitutionRules {
            definitions: vec![InstitutionDef {
                id: "print".into(),
                historical_start_year: 1445,
                historical_start_province: Some(1),
                trade_company_efficiency: None,
                bonus: vec![],
                history_trigger: TriggerExpr::Always(false),
                can_start: TriggerExpr::Always(true),
                can_embrace: TriggerExpr::Always(true),
                spread_rules: vec![SpreadRule {
                    factor: 1200,
                    scale: false,
                    trigger: TriggerExpr::Always(true),
                }],
            }],
            ..Default::default()
        },
        opening(),
    );
    for (enabled, paid, growth) in [(false, 400, 100), (true, 360, 120)] {
        let mut w = w.clone();
        if enabled {
            enable_policy_at(&mut w, "exchange_of_ideas", opening());
        }
        let before = w.country("AAA").unwrap().monarch_power.adm;
        select_and_complete_group(&mut w, "school", &["abc"]);
        assert_eq!(before - w.country("AAA").unwrap().monarch_power.adm, paid);
        Simulation::new(opening()).advance_days(&mut w, 51, None);
        assert_eq!(
            (1..=2).map(|p| w.institutions().progress(p, "print")).min(),
            Some(growth)
        );
    }
}

#[test]
fn culture_conversion_payment_and_promotion_slots() {
    let def = prototype_policy_def(
        "culture",
        Adm,
        &[
            (
                "culture_conversion_cost",
                CultureConversionCost,
                ModifierValue::Permille(-150),
            ),
            (
                "num_accepted_cultures",
                NumAcceptedCultures,
                ModifierValue::Flat(Money::from(2)),
            ),
        ],
    );
    let mut w = home(def, "home", true).with_culture_rules(Default::default());
    let promote = Command::PromoteCulture {
        country: "AAA".into(),
        culture: "other".into(),
    };
    let convert = Command::StartCultureConversion {
        country: "AAA".into(),
        province: 1,
    };
    let mut control = w.clone();
    assert!(control.execute(promote.clone(), opening()).is_err());
    control.execute(convert.clone(), opening()).unwrap();
    assert_eq!(control.country("AAA").unwrap().monarch_power.dip, 800);
    enable_policy_at(&mut w, "culture", opening());
    w.clone().execute(promote.clone(), opening()).unwrap();
    w.execute(convert, opening()).unwrap();
    assert_eq!(w.country("AAA").unwrap().monarch_power.dip, 830);
    cancel_policy_at(&mut w, "culture", opening());
    assert!(w.execute(promote, opening()).is_err());
    assert_eq!(
        w.province(1)
            .unwrap()
            .culture_conversion
            .as_ref()
            .unwrap()
            .paid_dip,
        170
    );
}

#[test]
fn missionary_policies_complete_conversions_with_correct_scope() {
    for (local, key, name, rate, months) in [
        (
            "heretic",
            GlobalHereticMissionaryStrength,
            "global_heretic_missionary_strength",
            30,
            20,
        ),
        (
            "heathen",
            GlobalHereticMissionaryStrength,
            "global_heretic_missionary_strength",
            30,
            20,
        ),
        (
            "heathen",
            GlobalMissionaryStrength,
            "global_missionary_strength",
            20,
            25,
        ),
    ] {
        let source = home(
            prototype_policy_def(
                "mission",
                Adm,
                &[(name, key, ModifierValue::Permille(rate))],
            ),
            local,
            true,
        );
        for active in [true, false] {
            let mut w = source.clone();
            if active {
                enable_policy_at(&mut w, "mission", opening());
            }
            w.execute(
                Command::StartConversion {
                    country: "AAA".into(),
                    province: 1,
                },
                opening(),
            )
            .unwrap();
            let days = opening().days_until(opening().checked_add_months(months).unwrap());
            Simulation::new(opening()).advance_days(&mut w, days as u32, None);
            let success = active && (key == GlobalMissionaryStrength || local == "heretic");
            assert_eq!(
                w.province(1).unwrap().religion.as_deref(),
                Some(if success { "home" } else { local }),
                "{local} {key:?} {active}"
            );
        }
    }
}

fn factions() -> RebelRules {
    RebelRules {
        chance_per_point_bp: 10000,
        types: [(
            "peasant".into(),
            RebelTypeDef {
                id: "peasant".into(),
                behavior: RebelBehavior::Peasant,
                religion: None,
                morale_permille: 1000,
                infantry_pct: 100,
                cavalry_pct: 0,
                artillery_pct: 0,
                general: false,
                resilient: false,
                can_negotiate: false,
                defect_delay_months: 0,
                spawn_weight: WeightSpec {
                    base_milli: 1000,
                    ..Default::default()
                },
                siege_won_effects: vec![],
                demands_enforced_effects: vec![],
            },
        )]
        .into(),
        ..Default::default()
    }
}

#[test]
fn unrest_and_tolerance_reach_factions_and_treatment_spends_mil() {
    for (local, key, name) in [
        ("home", ToleranceOwn, "tolerance_own"),
        ("heretic", ToleranceHeretic, "tolerance_heretic"),
        ("heathen", ToleranceHeathen, "tolerance_heathen"),
        ("home", GlobalUnrest, "global_unrest"),
    ] {
        let value = if key == GlobalUnrest { -1 } else { 1 };
        let def = prototype_policy_def(
            "order",
            Adm,
            &[
                (name, key, ModifierValue::Flat(Money::from(value))),
                (
                    "harsh_treatment_cost",
                    HarshTreatmentCost,
                    ModifierValue::Permille(-250),
                ),
            ],
        );
        let mut source = home(def, local, true).with_rebel_rules(factions());
        let mut rules = source.religion_rules().clone();
        rules.base_tolerance = [-4; 3];
        source = source.with_religion_rules(rules);
        for (active, cost) in [(false, 50), (true, 37)] {
            let mut w = source.clone();
            if active {
                enable_policy_at(&mut w, "order", opening());
            }
            let mut sim = Simulation::new(opening());
            sim.advance_days(&mut w, 20, None);
            let (&id, f) = w.rebels().factions.first_key_value().unwrap();
            assert_eq!(
                f.total_unrest_milli,
                if active { 3000 } else { 4000 },
                "{name}"
            );
            assert_eq!(f.progress, 10000);
            let before = w.country("AAA").unwrap().monarch_power.mil;
            w.execute(
                Command::HarshTreatment {
                    country: "AAA".into(),
                    faction_id: id,
                },
                date(1444, 12, 1),
            )
            .unwrap();
            assert_eq!(before - w.country("AAA").unwrap().monarch_power.mil, cost);
            assert_eq!(w.rebels().factions[&id].progress, 0);
        }
    }
}

#[test]
fn government_and_prestige_settle_monthly_and_stop_after_cancellation() {
    let source = economic_policy_world(vec![prototype_policy_def(
        "gov",
        Adm,
        &[
            (
                "reform_progress_growth",
                ReformProgressGrowth,
                ModifierValue::Permille(200),
            ),
            (
                "prestige",
                YearlyPrestige,
                ModifierValue::Flat(Money::new(5, 1)),
            ),
        ],
    )]);
    let mut w = source.clone();
    enable_policy_at(&mut w, "gov", opening());
    let mut control = source.clone();
    for world in [&mut control, &mut w] {
        Simulation::new(opening()).advance_days(world, 20, None);
    }
    let read = |w: &World| {
        let c = w.country("AAA").unwrap();
        (c.reform_progress_milli, c.prestige_milli)
    };
    let (a, b) = (read(&control), read(&w));
    assert!(b.0 > a.0, "{a:?} {b:?}");
    assert_eq!(b.1 - a.1, 42);
    let day = date(1444, 12, 1);
    let mut cancelled = w.clone();
    cancel_policy_at(&mut cancelled, "gov", day);
    for world in [&mut cancelled, &mut w] {
        Simulation::new(day).advance_days(world, 31, None);
    }
    assert!(read(&w).0 > read(&cancelled).0);
    assert_eq!(read(&w).1 - read(&cancelled).1, 42);
}

#[test]
fn policy_stacks_with_purchased_idea_until_cancellation() {
    let mut ideas = idea_rules(vec![("school", Adm, &["first", "second"])]);
    ideas.groups.get_mut("school").unwrap().ideas[0]
        .effects
        .push(IdeaEffect {
            key: IdeaCost,
            script_key: "idea_cost".into(),
            value: ModifierValue::Permille(-200),
        });
    let params = PolicyParams {
        minimum_years: Some(0),
        ..default_params()
    };
    let mut w = policy_world(
        rules_with(
            params,
            vec![prototype_policy_def(
                "school",
                Adm,
                &[("idea_cost", IdeaCost, ModifierValue::Permille(-100))],
            )],
        ),
        ideas,
    );
    let content = w.clone();
    select_and_complete_group(&mut w, "school", &["first"]);
    enable_policy_at(&mut w, "school", opening());
    let mut sim = Simulation::new(opening());
    sim.advance_days(&mut w, 20, None);
    let save = SaveCodec::decode_json(&serde_json::to_vec(&save_value(&w, &sim)).unwrap())
        .unwrap()
        .game;
    let mut other = save.restore(&content).unwrap().world;
    let day = date(1444, 12, 1);
    assert_eq!(other.idea_cost("AAA"), 280);
    cancel_policy_at(&mut other, "school", day);
    for (world, price) in [(&mut other, 320), (&mut w, 280)] {
        let adm = world.country("AAA").unwrap().monarch_power.adm;
        world
            .execute(
                Command::BuyIdea {
                    country: "AAA".into(),
                    group: "school".into(),
                    idea: "second".into(),
                    quoted_cost: price,
                },
                day,
            )
            .unwrap();
        assert_eq!(adm - world.country("AAA").unwrap().monarch_power.adm, price);
    }
}

#[test]
fn capital_capacity_changes_over_limit_stability_payment() {
    use augustus_core::{AdministrationRules, EconomyRules, script::ProvinceGeography};
    let mut catalog = ScriptCatalog {
        policy_rules: rules_with(
            default_params(),
            vec![prototype_policy_def(
                "limit",
                Adm,
                &[(
                    "governing_capacity_modifier",
                    GoverningCapacityModifier,
                    ModifierValue::Permille(100),
                )],
            )],
        ),
        ..Default::default()
    };
    catalog.modifiers.insert(
        "strain".into(),
        ModifierDef {
            id: "strain".into(),
            values: [(StabilityCostModifier, ModifierValue::Permille(1000))].into(),
            power_values: vec![],
            unsupported_keys: vec![],
            invalid_keys: vec![],
        },
    );
    let source = realm_catalog(Country::new("AAA"), catalog, IdeaRules::default())
        .with_script_geography(
            [(
                1,
                ProvinceGeography {
                    area: Some("capital".into()),
                    ..Default::default()
                },
            )]
            .into(),
        )
        .with_administration_rules(AdministrationRules {
            penalty_id: Some("strain".into()),
            ..Default::default()
        })
        .with_economy_rules(EconomyRules {
            base_modifiers: [(GoverningCapacity, ModifierValue::Flat(Money::from(2)))].into(),
            ..Default::default()
        });
    // 未造核的基础实扣为 106，治理超限另加 50 或 36。
    for (active, price) in [(false, 156), (true, 142)] {
        let mut w = source.clone();
        if active {
            enable_policy_at(&mut w, "limit", opening());
        }
        let before = w.country("AAA").unwrap().monarch_power.adm;
        w.boost_stability("AAA").unwrap();
        assert_eq!(before - w.country("AAA").unwrap().monarch_power.adm, price);
    }
}

#[test]
fn only_active_government_resource_receives_policy_and_keeps_remainders() {
    use augustus_core::{GovernmentDef, GovernmentPublic, GovernmentRules};
    let def = prototype_policy_def(
        "office",
        Adm,
        &[
            (
                "legitimacy",
                YearlyLegitimacy,
                ModifierValue::Flat(Money::ONE),
            ),
            (
                "republican_tradition",
                YearlyRepublicanTradition,
                ModifierValue::Flat(Money::new(-25, 2)),
            ),
            ("devotion", YearlyDevotion, ModifierValue::Flat(-Money::ONE)),
            (
                "horde_unity",
                YearlyHordeUnity,
                ModifierValue::Flat(-Money::from(2)),
            ),
        ],
    );
    for (kind, expected) in [
        ("monarchy", None),
        ("republic", Some((YearlyRepublicanTradition, 99750))),
        ("theocracy", Some((YearlyDevotion, 99000))),
        ("tribal", Some((YearlyHordeUnity, 98000))),
    ] {
        let mut a = Country::new("AAA");
        a.legitimacy_milli = 50000;
        a.government = Some(GovernmentPublic {
            kind: kind.into(),
            base_rank: 1,
            slots: vec![],
            legacy: None,
        });
        let mut gov = GovernmentRules::default();
        gov.governments.insert(
            kind.into(),
            GovernmentDef {
                id: kind.into(),
                basic_reform: (kind == "tribal").then(|| "steppe_horde".into()),
                ..Default::default()
            },
        );
        let mut w = realm(
            a,
            rules_with(default_params(), vec![def.clone()]),
            IdeaRules::default(),
        )
        .with_government_rules(gov);
        let mut control = w.clone();
        enable_policy_at(&mut w, "office", opening());
        for world in [&mut w, &mut control] {
            Simulation::new(opening()).advance_days(world, 365, None);
        }
        assert_eq!(w.active_government_balance("AAA"), expected, "{kind}");
        assert_eq!(
            w.country("AAA").unwrap().legitimacy_milli
                - control.country("AAA").unwrap().legitimacy_milli,
            if kind == "monarchy" { 996 } else { 0 }
        );
    }
}

#[test]
fn ai_uses_only_free_slot_and_respects_human_seat() {
    let mut w = policy_world(
        rules_with(
            default_params(),
            ["a", "b"]
                .map(|id| {
                    prototype_policy_def(
                        id,
                        Adm,
                        &[(
                            "global_institution_spread",
                            GlobalInstitutionSpread,
                            ModifierValue::Permille(200),
                        )],
                    )
                })
                .into(),
        ),
        idea_rules(vec![("one", Adm, &["first"]), ("two", Adm, &["second"])]),
    );
    select_and_complete_group(&mut w, "one", &["first"]);
    select_and_complete_group(&mut w, "two", &["second"]);
    let mut human = w.clone();
    Simulation::new(opening()).advance_days(&mut human, 51, Some("AAA"));
    assert!(human.country("AAA").unwrap().policies().active().is_empty());
    Simulation::new(opening()).advance_days_observe_with_events(&mut w, 51, None);
    assert_eq!(w.country("AAA").unwrap().policies().active().len(), 1);
    assert_eq!(w.policy_capacity("AAA").unwrap().monthly_due_total(), 0);
}

#[test]
fn stability_action_obeys_absolutism_cap_in_active_age_only() {
    let w = policy_world(
        rules_with(
            default_params(),
            vec![definition_with_modifier(
                "central",
                Adm,
                "max_absolutism",
                MaxAbsolutism,
                ModifierValue::Flat(Money::from(10)),
            )],
        ),
        IdeaRules::default(),
    );
    for (active_age, enable, expected) in
        [(true, false, 70000), (true, true, 80000), (false, true, 0)]
    {
        let mut rules = common::age_rules();
        rules.base_max_absolutism = 70;
        if active_age {
            rules.definitions[0]
                .absolutism_actions
                .insert(augustus_core::AbsolutismAction::Stability, 90);
        }
        let mut world = w.clone().with_age_rules(rules, opening());
        if enable {
            enable_policy_at(&mut world, "central", opening());
        }
        world.boost_stability("AAA").unwrap();
        assert_eq!(world.country("AAA").unwrap().absolutism_milli, expected);
    }
}

#[test]
fn transfer_uses_new_owners_policy_once_at_acquisition() {
    use augustus_core::script::{DecisionDef, EffectStmt, ScopeRef};
    let w = economic_policy_world(vec![prototype_policy_def(
        "liberation",
        Adm,
        &[
            (
                "global_unrest",
                GlobalUnrest,
                ModifierValue::Flat(-Money::ONE),
            ),
            (
                "years_of_nationalism",
                YearsOfNationalism,
                ModifierValue::Flat(Money::from(-5)),
            ),
        ],
    )]);
    let mut catalog = w.script_catalog().clone();
    catalog.decisions.insert(
        "transfer".into(),
        DecisionDef {
            id: "transfer".into(),
            title_key: "transfer".into(),
            desc_key: "transfer".into(),
            major: false,
            potential: TriggerExpr::Always(true),
            allow: TriggerExpr::Always(true),
            ai_will_do: Default::default(),
            effect: vec![EffectStmt::Scope(
                ScopeRef::ProvinceId(3),
                vec![EffectStmt::CedeProvince(ScopeRef::Root)],
            )],
        },
    );
    let w = w.with_script_catalog(catalog);
    for (enabled, years) in [(true, 25000), (false, 30000)] {
        let mut w = w.clone();
        if enabled {
            enable_policy_at(&mut w, "liberation", opening());
        }
        w.execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "transfer".into(),
            },
            opening(),
        )
        .unwrap();
        assert_eq!(w.province(3).unwrap().owner.as_deref(), Some("AAA"));
        if enabled {
            cancel_policy_at(&mut w, "liberation", opening());
        }
        assert_eq!(w.separatism_milli(3), years);
    }
}

#[test]
fn faith_policy_settles_only_current_resource_over_twelve_months() {
    use augustus_core::{FaithFeatures, FaithResourceKind as Kind, FaithSwitchState};
    let def = prototype_policy_def(
        "faith",
        Adm,
        &[
            (
                "monthly_piety",
                MonthlyPiety,
                ModifierValue::Flat(Money::new(1, 3)),
            ),
            (
                "yearly_harmony",
                YearlyHarmony,
                ModifierValue::Flat(Money::new(5, 1)),
            ),
            (
                "monthly_fervor_increase",
                MonthlyFervorIncrease,
                ModifierValue::Flat(Money::ONE),
            ),
        ],
    );
    let source = home(def, "home", true);
    for (kind, expected) in [
        (Kind::Piety, 12000),
        (Kind::Harmony, 500000),
        (Kind::Fervor, 12000000),
    ] {
        let mut catalog = source.script_catalog().clone();
        let rules = &mut catalog.faith_rules;
        rules.features.insert(
            "home".into(),
            FaithFeatures {
                religion: "home".into(),
                group: "a".into(),
                switches: [(kind, FaithSwitchState::Yes)].into(),
                ..Default::default()
            },
        );
        rules.params.piety.ruler_keep_ratio_micro = Some(500000);
        rules.params.harmony.default_micro = Some(50000000);
        rules.params.harmony.yearly_increase_micro = Some(250000);
        rules.params.harmony.loss_per_dev_converted_micro = Some(1000000);
        rules.params.fervor.max_micro = Some(100000000);
        let control = source
            .clone()
            .with_script_catalog(catalog)
            .with_age_rules(common::age_rules(), opening());
        let settle = |mut world: World| {
            Simulation::new(opening()).advance_days(&mut world, 365, None);
            world.faith_resource("AAA", kind).unwrap().value_micro
        };
        let mut w = control.clone();
        enable_policy_at(&mut w, "faith", opening());
        assert_eq!(
            settle(w.clone()) - settle(control.clone()),
            expected,
            "{kind:?}"
        );
        cancel_policy_at(&mut w, "faith", opening());
        assert_eq!(settle(w), settle(control));
    }
}

#[test]
fn conditional_group_selection_rechecks_reform_and_keeps_purchased_ideas_on_reload() {
    let (mut w, _) = government_reform_policy_world();
    let content = w.clone();
    assert!(w.quote_idea_group("AAA", "unknown").is_err());
    assert!(w.quote_idea_group("AAA", "second").is_ok());
    assert!(
        !w.quote_policy("AAA", "cavalry", true, opening(), None)
            .available
    );
    select_and_complete_group(&mut w, "steppe", &["horse"]);
    enable_policy_at(&mut w, "cavalry", opening());
    let q = w.quote_government_reform("AAA", "new_reform", opening(), Some(&["AAA"]));
    w.execute(
        Command::EnactGovernmentReform {
            country: "AAA".into(),
            reform_id: "new_reform".into(),
            expected_government: q.expected_government,
            expected_current: q.expected_current,
            expected_cost_milli: q.expected_cost_milli,
        },
        opening(),
    )
    .unwrap();
    let save = SaveCodec::decode_json(
        &serde_json::to_vec(&save_value(&w, &Simulation::new(opening()))).unwrap(),
    )
    .unwrap();
    let mut restored = save.game.restore(&content).unwrap().world;
    for world in [&mut w, &mut restored] {
        assert_eq!(
            world.has_attribute("AAA", "enables_horde_idea_group"),
            Some(false)
        );
        assert!(
            world
                .execute(
                    Command::SelectIdeaGroup {
                        country: "AAA".into(),
                        group: "second".into()
                    },
                    opening()
                )
                .is_err()
        );
        let country = world.country("AAA").unwrap();
        assert_eq!(country.idea_groups().len(), 1);
        assert_eq!(country.idea_groups()[0].purchased, 1);
        assert!(country.policies().active().contains_key("cavalry"));
        let before = country.monarch_power.adm;
        world.boost_stability("AAA").unwrap();
        assert_eq!(before - world.country("AAA").unwrap().monarch_power.adm, 75);
    }
}
