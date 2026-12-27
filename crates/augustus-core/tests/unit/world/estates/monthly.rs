// SPDX-License-Identifier: GPL-3.0-only

    use super::*;
    use crate::{Country, script::{EffectStmt, TriggerExpr}, world::trade::test_fixtures::military_rules};

    #[test]
    fn estate_expiry_keeps_earlier_changes_and_discards_failing_effects() {
        let date = GameDate::new(1445, 1, 1).unwrap();
        let privilege = |id: &str, on_cooldown_expires| EstatePrivilegeDef {
            id: id.into(),
            estate_id: "guild".into(),
            is_valid: TriggerExpr::Always(true),
            on_cooldown_expires,
            ..Default::default()
        };
        let rules = EstateRules {
            definitions: vec![EstateDef {
                id: "guild".into(),
                trigger: TriggerExpr::Always(true),
                ..Default::default()
            }],
            privileges: BTreeMap::from([
                (
                    "charter".into(),
                    privilege(
                        "charter",
                        vec![EffectStmt::SetCountryFlag("charter_ready".into())],
                    ),
                ),
                (
                    "broken".into(),
                    privilege(
                        "broken",
                        vec![
                            EffectStmt::SetCountryFlag("broken_ready".into()),
                            EffectStmt::AddEstateInfluenceModifier {
                                estate: "guild".into(),
                                desc_key: "unreachable_date".into(),
                                value_milli: 1000,
                                duration_days: u32::MAX,
                            },
                        ],
                    ),
                ),
            ]),
            ..Default::default()
        };
        let mut state = EstateState::default();
        let privileges = ["charter", "broken"]
            .into_iter()
            .map(|id| GrantedPrivilege {
                id: id.into(),
                granted_on: date,
                cooldown_until: Some(date),
            })
            .collect();
        state.countries.insert(
            "AAA".into(),
            CountryEstateState {
                crown_land_milli: FULL,
                slots: BTreeMap::from([(
                    "guild".into(),
                    CountryEstateSlot {
                        privileges,
                        ..Default::default()
                    },
                )]),
                ..Default::default()
            },
        );
        let mut world = World::new(
            [Country::new("AAA")],
            BTreeMap::new(),
            [],
            [],
            military_rules(),
            [],
        )
        .unwrap()
        .with_estates(rules, state);
        world.change_log.mark(D::CLOCK);
        let before = world.change_log().revision;

        world.settle_estates(date, None, None);

        let eval = Evaluator::new(&world, date, None);
        let scope = ScopeContext::country("AAA");
        assert!(eval.eval_bool(&scope, &TriggerExpr::HasCountryFlag("charter_ready".into())));
        assert!(!eval.eval_bool(&scope, &TriggerExpr::HasCountryFlag("broken_ready".into())));
        let log = world.change_log();
        assert_eq!(log.domains, D::CLOCK | D::SCRIPT | D::ESTATES | D::MODIFIERS);
        assert_eq!(log.revision, before + 2);
        assert!(log.countries.iter().map(String::as_str).eq(["AAA"]));
    }
