// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use crate::campaign::{CampaignOptions, CampaignRules};

#[test]
fn reserved_seat_pauses_sailor_recovery_bonus_before_ai_order() {
    let mut w = world()
        .with_naval_rules(NavalRules {
            ships: [("cutter".into(), cutter())].into(),
            ports: [(1, 5)].into(),
            sailors_per_development: 100,
            recovery_months: 10,
            ..Default::default()
        })
        .with_economy_rules(EconomyRules {
            base_modifiers: [(
                ModifierKey::GlobalTaxIncome,
                ModifierValue::Flat(Money::from(1200)),
            )]
            .into(),
            ..Default::default()
        })
        .with_campaign_rules(CampaignRules {
            modifiers: [(
                "ai_nation".into(),
                [(
                    ModifierKey::SailorsRecoverySpeed,
                    ModifierValue::Permille(250),
                )]
                .into(),
            )]
            .into(),
            ..Default::default()
        });
    w.store_sailors("AAA", 14, 300);
    for (active, expected, orders) in [(Some(true), 44, 0), (Some(false), 44, 0), (None, 51, 1)] {
        let mut world = w.clone();
        let roster = world.control_roster(true, active.into_iter().map(|a| ("AAA", a)));
        world.apply_control(roster);
        world.recover_sailors();
        assert_eq!(world.sailors("AAA"), (expected, 300));
        let first = GameDate::new(1451, 1, 1).unwrap();
        let humans: &[&str] = if active == Some(true) {
            &["AAA", "BBB"]
        } else {
            &["BBB"]
        };
        world.direct_naval_ai(humans, first);
        assert_eq!(world.ship_queue(1).len(), orders);
        assert_eq!(world.sailors("AAA").0, if orders == 1 { 1 } else { 44 });
    }
}

#[test]
fn lucky_attacker_and_defender_use_opposite_sides_of_siege() {
    use ModifierKey::*;
    let phase = |player, luck| {
        let mut w = war().with_campaign_rules(CampaignRules {
            historical: vec!["AAA".into(), "BBB".into()],
            modifiers: [(
                "luck".into(),
                [
                    (Defensiveness, ModifierValue::Permille(100)),
                    (SiegeAbility, ModifierValue::Permille(50)),
                ]
                .into(),
            )]
            .into(),
            ..Default::default()
        });
        w.configure_campaign(CampaignOptions::parse("normal", luck, None).unwrap())
            .unwrap();
        w.set_local_control(Some(player));
        w.military.armies.get_mut(&1).unwrap().province = 2;
        w.military.armies.get_mut(&2).unwrap().province = 4;
        w.tick_sieges(date(), None);
        w.siege_phase_days(2)
    };
    assert_eq!(phase("AAA", "off"), 30);
    assert_eq!(phase("AAA", "historical"), 33);
    assert_eq!(phase("BBB", "historical"), 28);
}

#[test]
fn monthly_campaign_rates_settle_on_country_accounts() {
    use ModifierKey::*;
    let settle = |difficulty, luck| {
        let mut w = world().with_campaign_rules(CampaignRules {
            historical: vec!["BBB".into()],
            modifiers: [
                (
                    "difficulty_very_easy_player".into(),
                    [
                        (InflationReduction, ModifierValue::Flat(Money::new(12, 2))),
                        (WarExhaustion, ModifierValue::Flat(Money::new(-5, 2))),
                    ]
                    .into(),
                ),
                (
                    "luck".into(),
                    [(MonthlySplendor, ModifierValue::Flat(Money::ONE))].into(),
                ),
            ]
            .into(),
            ..Default::default()
        });
        w.configure_campaign(CampaignOptions::parse(difficulty, luck, None).unwrap())
            .unwrap();
        let a = w.country_mut("AAA").unwrap();
        a.finances.inflation = Money::ONE;
        a.war_exhaustion_milli = 1000;
        Simulation::new(date()).advance_days(&mut w, 1, Some("AAA"));
        let c = w.country("AAA").unwrap();
        (
            c.finances.inflation,
            c.war_exhaustion_milli,
            w.ages().countries.get("BBB").map_or(0, |s| s.splendor),
        )
    };
    let base = settle("normal", "off");
    let modified = settle("very_easy", "historical");
    assert_eq!(modified.0, base.0 - Money::new(1, 2));
    assert_eq!(modified.1, base.1 - 50);
    assert_eq!(modified.2, base.2 + 1);
}

#[test]
fn core_price_duration_and_envoy_progress_follow_new_player() {
    use ModifierKey::*;
    let mut w = world().with_campaign_rules(CampaignRules {
        modifiers: [(
            "difficulty_very_easy_player".into(),
            [
                (CoreCreationCost, ModifierValue::Permille(-250)),
                (ImproveRelationModifier, ModifierValue::Permille(100)),
            ]
            .into(),
        )]
        .into(),
        ..Default::default()
    });
    w.provinces.get_mut(&3).unwrap().cores.remove("AAA");
    w.configure_campaign(CampaignOptions::parse("very_easy", "off", None).unwrap())
        .unwrap();
    w.set_local_control(Some("BBB"));
    let before = w.quote_coring("AAA", 3, date()).unwrap();
    w.execute(
        crate::Command::SendImproveRelations {
            actor: "AAA".into(),
            target: "BBB".into(),
        },
        date(),
    )
    .unwrap();
    let mut other = w.clone();
    w.set_local_control(Some("AAA"));
    let after = w.quote_coring("AAA", 3, date()).unwrap();
    assert!(after.paid_adm < before.paid_adm);
    assert!(after.task.completes_on < before.task.completes_on);
    let next = date().checked_add_days(1).unwrap();
    w.settle_monthly_diplomacy(next, None);
    other.settle_monthly_diplomacy(next, None);
    assert_eq!(
        w.opinion_milli("BBB", "AAA").unwrap() - other.opinion_milli("BBB", "AAA").unwrap(),
        300
    );
    eprintln!(
        "core {} {} -> {} {}",
        before.paid_adm, before.task.completes_on, after.paid_adm, after.task.completes_on
    );
}

#[test]
fn institution_progress_and_embrace_price_follow_lucky_owner() {
    use crate::{
        InstitutionDef, InstitutionOrigin, InstitutionRules, SpreadRule,
        script::TriggerExpr::Always,
    };
    use ModifierKey::*;
    let w = world()
        .with_institution_rules(
            InstitutionRules {
                definitions: vec![InstitutionDef {
                    id: "print".into(),
                    historical_start_year: 1450,
                    historical_start_province: Some(1),
                    trade_company_efficiency: None,
                    bonus: vec![],
                    history_trigger: Always(false),
                    can_start: Always(false),
                    can_embrace: Always(true),
                    spread_rules: vec![SpreadRule {
                        factor: 1200,
                        scale: false,
                        trigger: Always(true),
                    }],
                }],
                embrace_cost: Money::from(10),
                ..Default::default()
            },
            date(),
        )
        .with_campaign_rules(CampaignRules {
            historical: vec!["AAA".into()],
            modifiers: [(
                "luck".into(),
                [
                    (GlobalInstitutionSpread, ModifierValue::Permille(100)),
                    (EmbracementCost, ModifierValue::Permille(-200)),
                ]
                .into(),
            )]
            .into(),
            ..Default::default()
        });
    let settle = |luck, active| {
        use crate::policy::economic_tests::*;
        let mut w = with_policy(
            w.clone(),
            &[(EmbracementCost, ModifierValue::Permille(-200))],
        );
        if active {
            set(&mut w, date(), true);
        }
        w.institutions.origins.insert(
            "print".into(),
            InstitutionOrigin {
                province: 1,
                date: date(),
            },
        );
        w.institutions.advance(1, "print", 100_000);
        w.configure_campaign(CampaignOptions::parse("normal", luck, None).unwrap())
            .unwrap();
        w.set_local_control(Some("BBB"));
        let price = w.quote_embrace_institution("AAA", "print", date()).unwrap();
        w.settle_institutions(date().checked_add_days(1).unwrap());
        let account = &mut w.country_mut("AAA").unwrap().finances;
        account.refund(price);
        let gold = account.treasury();
        let paid = w.quote_embrace_institution("AAA", "print", date()).unwrap();
        w.embrace_institution("AAA", "print".into(), date())
            .unwrap();
        assert_eq!(w.country("AAA").unwrap().finances.treasury(), gold - paid);
        (
            price,
            w.institutions.progress(3, "print"),
            w.institutions.progress(2, "print"),
        )
    };
    let regular = settle("off", false);
    let lucky = settle("historical", false);
    assert_eq!(settle("off", true), (lucky.0, regular.1, regular.2));
    let both = settle("historical", true);
    assert_eq!(both.0, regular.0 * Money::new(6, 1));
    assert_eq!(both.1, lucky.1);
    eprintln!("institution {regular:?} -> {lucky:?}");
    assert_eq!(lucky.0, regular.0 * Money::new(8, 1));
    assert!(lucky.1 > regular.1);
    assert_eq!(lucky.2, regular.2);
}

#[test]
fn reputation_prices_alliances_and_ae_applies_to_the_winner() {
    use ModifierKey::*;
    let setup = |mut w: World, player| {
        w = w.with_campaign_rules(CampaignRules {
            modifiers: [(
                "difficulty_very_easy_player".into(),
                [
                    (DiplomaticReputation, ModifierValue::Flat(Money::from(2))),
                    (AeImpact, ModifierValue::Permille(-330)),
                ]
                .into(),
            )]
            .into(),
            ..Default::default()
        });
        w.configure_campaign(CampaignOptions::parse("very_easy", "off", None).unwrap())
            .unwrap();
        w.set_local_control(Some(player));
        w
    };
    let quote = |player| {
        setup(world(), player)
            .quote_diplomatic_action("AAA", "BBB", crate::DiplomaticAction::OfferAlliance, date())
            .score
    };
    assert_eq!(quote("AAA") - quote("BBB"), 10);
    let ae = |player| {
        setup(war(), player)
            .quote_peace("AAA", "BBB", &[4], date())
            .unwrap()
            .ae_impacts["BBB"]
    };
    eprintln!("AE {} -> {}", ae("BBB"), ae("AAA"));
    assert!(ae("AAA") < ae("BBB"));
}

#[test]
fn lucky_republic_carries_fractional_tradition_over_twelve_months() {
    let annual = |luck| {
        let mut w = world().with_campaign_rules(CampaignRules {
            historical: vec!["AAA".into()],
            modifiers: [(
                "luck".into(),
                [(
                    ModifierKey::YearlyRepublicanTradition,
                    ModifierValue::Flat(Money::new(5, 1)),
                )]
                .into(),
            )]
            .into(),
            ..Default::default()
        });
        let a = w.country_mut("AAA").unwrap();
        a.government = Some(crate::GovernmentPublic {
            kind: "republic".into(),
            base_rank: 1,
            slots: vec![],
            legacy: None,
        });
        a.government_balances = Some([(50000, 0); 3]);
        w.configure_campaign(CampaignOptions::parse("normal", luck, None).unwrap())
            .unwrap();
        w.set_local_control(Some("BBB"));
        for _ in 0..12 {
            w.settle_monthly_politics();
        }
        w.active_government_balance("AAA").unwrap().1
    };
    assert_eq!(annual("historical"), annual("off") + 500);
}
#[test]
fn professionalism_stacks_with_luck_and_hard_siege_only_for_attacker() {
    use ModifierKey::*;
    for (difficulty, luck, professional, expected) in [
        ("normal", "off", false, 30),
        ("hard", "off", false, 27),
        ("hard", "historical", false, 25),
        ("hard", "historical", true, 19),
    ] {
        let mut w = war().with_campaign_rules(CampaignRules {
            historical: vec!["AAA".into()],
            modifiers: [
                (
                    "luck".into(),
                    [(SiegeAbility, ModifierValue::Permille(50))].into(),
                ),
                (
                    "difficulty_hard_ai".into(),
                    [(SiegeAbility, ModifierValue::Permille(100))].into(),
                ),
            ]
            .into(),
            ..Default::default()
        });
        w.configure_campaign(CampaignOptions::parse(difficulty, luck, None).unwrap())
            .unwrap();
        w.set_local_control(Some("BBB"));
        w.guard_rules_mut().high_range = Some([Money::new(2, 1), Money::new(8, 1)]);
        w.guard_rules_mut().professional_siege = 200;
        w.military.armies.get_mut(&1).unwrap().province = 2;
        w.military.armies.get_mut(&2).unwrap().province = 4;
        w.tick_sieges(date(), None);
        assert!(w.change_army_professionalism("BBB", Money::ONE));
        if professional {
            assert!(w.change_army_professionalism("AAA", Money::ONE));
        }
        assert_eq!(w.siege_phase_days(2), expected);
    }
}

#[test]
fn economic_policy_follows_country_after_seat_change() {
    use crate::{ModifierKey::*, policy::economic_tests::*};
    use augustus_engine::modifier::ModifierValue::*;
    let mut w = with_policy(
        world(),
        &[
            (ImproveRelationModifier, Permille(100)),
            (Diplomats, Flat(Money::ONE)),
            (DiplomaticUpkeep, Flat(Money::ONE)),
            (DiplomaticReputation, Flat(Money::TWO)),
        ],
    );
    let score = |w: &World| {
        w.quote_diplomatic_action("AAA", "BBB", crate::DiplomaticAction::OfferAlliance, date())
            .score
    };
    let base = score(&w);
    let slots = w.relation_slots("AAA");
    let capacity = w.diplomat_capacity("AAA");
    let mut control = w.clone();
    set(&mut w, date(), true);
    assert_eq!(score(&w), base + 10);
    let mut alliance = w.clone();
    alliance.diplomacy.add_opinion_modifier(
        "BBB",
        "AAA",
        crate::OpinionModifier {
            kind: crate::OpinionModifierKind::ImprovedRelations,
            value_milli: 120000,
            yearly_decay_milli: 0,
            max_abs_milli: 200000,
        },
    );
    alliance
        .execute(
            crate::Command::OfferAlliance {
                actor: "AAA".into(),
                target: "BBB".into(),
            },
            date(),
        )
        .unwrap();
    assert!(alliance.diplomacy().allied("AAA", "BBB"));
    alliance
        .execute(
            crate::Command::BreakAlliance {
                actor: "AAA".into(),
                target: "BBB".into(),
            },
            date(),
        )
        .unwrap();
    assert!(!alliance.diplomacy().allied("AAA", "BBB"));
    assert_eq!(alliance.diplomat_capacity("AAA"), capacity + 1);
    assert_eq!(w.relation_slots("AAA"), slots + 1);
    assert_eq!(w.diplomat_capacity("AAA"), capacity + 1);
    let next = date().checked_add_days(1).unwrap();
    for game in [&mut w, &mut control] {
        game.set_local_control(Some("BBB"));
        game.execute(
            crate::Command::SendImproveRelations {
                actor: "AAA".into(),
                target: "BBB".into(),
            },
            date(),
        )
        .unwrap();
        game.settle_monthly_diplomacy(next, None);
    }
    assert_eq!(
        w.opinion_milli("BBB", "AAA").unwrap() - control.opinion_milli("BBB", "AAA").unwrap(),
        300
    );
    set(&mut w, next, false);
    assert_eq!(w.relation_slots("AAA"), slots);
    assert_eq!(w.diplomat_capacity("AAA"), capacity);
}

#[test]
fn economic_policy_changes_signed_peace_for_different_religions() {
    use crate::{ModifierKey::*, policy::economic_tests::*};
    use augustus_engine::modifier::ModifierValue::Permille;
    let mut w = with_policy(
        war(),
        &[
            (AeImpact, Permille(-330)),
            (WarscoreCostVsOtherReligion, Permille(-250)),
        ],
    );
    w.set_province_controller(4, "AAA");
    w.set_province_controller(2, "AAA");
    w.country_mut("AAA").unwrap().religion = Some("a".into());
    w.country_mut("BBB").unwrap().religion = Some("a".into());
    let cost = |w: &World| {
        w.quote_peace("AAA", "BBB", &[4], date())
            .unwrap()
            .cost_milli
    };
    let normal = cost(&w);
    set(&mut w, date(), true);
    assert_eq!(cost(&w), normal);
    set(&mut w, date(), false);
    w.country_mut("BBB").unwrap().religion = Some("b".into());
    let full_cost = cost(&w);
    let impact = |w: &World| {
        w.quote_peace("AAA", "BBB", &[4], date())
            .unwrap()
            .ae_impacts["BBB"]
    };
    w.country_mut("AAA").unwrap().monarch_power.dip = 999;
    let full = impact(&w);
    set(&mut w, date(), true);
    let reduced = impact(&w);
    let discounted = cost(&w);
    assert!(discounted < full_cost);
    assert!(reduced < full);
    w.make_peace("AAA", "BBB", &[4], date()).unwrap();
    assert_eq!(
        w.diplomacy().aggressive_expansion_milli("BBB", "AAA"),
        reduced
    );
    assert_eq!(w.province(4).unwrap().owner.as_deref(), Some("AAA"));
    eprintln!("AE {full}->{reduced}, cost {full_cost}->{discounted}");
}
