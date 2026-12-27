// SPDX-License-Identifier: GPL-3.0-only

    use super::*;
    use super::test_fixtures::military_rules;
    use crate::{content::ContentStack, script::trade_investments::trade_overlay};
    use augustus_core::{Country, EconomyRules, Province, ProvinceKind};

    #[test]
    fn overview_follows_declarations_and_reports_power_once_per_upstream() {
        use augustus_core::{GameDate, LedgerPolicy, QueryRequest, QueryResponse, sync::SeatSyncTarget};

        let mut country = Country::new("AAA");
        country.capital = Some(1);
        country.mercantilism_milli = 12_500;
        let provinces = (1..=3)
            .map(|id| {
                let mut province = Province::new(ProvinceKind::Land);
                province.owner = Some("AAA".into());
                province.development.tax = Some(1);
                province.development.production = Some(6);
                province.development.manpower = Some(1);
                (id, province)
            })
            .collect();
        let world = World::new([country], provinces, 1..=3, [], military_rules(), [])
            .unwrap()
            .with_economy_rules(EconomyRules {
                trade_power_per_dev: Some(Money::ONE),
                trade_propagate_divider: Money::from(5),
                trade_propagate_threshold: Money::TWO,
                ..EconomyRules::default()
            });
        let a = "alpha = { members = { 2 } }";
        let z = "zeta = { members = { 3 } }";
        for (first, second, expected) in [(z, a, "zeta"), (a, z, "alpha")] {
            let script = format!(
                "{first} {second}
                 home = {{ members = {{ 1 }} outgoing = {{ name = zeta }} outgoing = {{ name = alpha }} }}
                 other = {{ outgoing = {{ name = zeta }} }}"
            );
            let (_dir, stack) = trade_overlay(
                &ContentStack::from_layers(vec![]),
                &[("common/tradenodes/nodes.txt", &script)],
            );
            let world = world.clone().with_trade_graph(load(&ContentRoot::from_stack(&stack)).unwrap());
            let overview = |visibility| {
                let QueryResponse::TradeOverview(rows) = world.execute_query(
                    &SeatSyncTarget::Country("AAA".into()),
                    &[visibility; 4],
                    LedgerPolicy::Standard,
                    GameDate::new(1444, 11, 11).unwrap(),
                    &QueryRequest::TradeOverview,
                ) else {
                    panic!("expected trade overview")
                };
                rows
            };
            let rows = overview(2);
            assert_eq!(rows[0].summary.id, expected);
            assert_eq!(rows[0].summary.power, rows[1].summary.power);
            assert!(!rows[0].home && !rows[0].toward_collection);
            assert_eq!(rows[0].transferred, Money::ZERO);
            assert_eq!(rows[0].propagating, Money::TWO);
            assert_eq!(overview(1)[0].propagating, Money::ZERO);
        }
    }

    #[test]
    fn inland_status_follows_the_winning_node_declaration() {
        let (_base_dir, base) = trade_overlay(
            &ContentStack::from_layers(vec![]),
            &[("common/tradenodes/base.txt", "market = { inland = yes }")],
        );
        let original = load(&ContentRoot::from_stack(&base)).unwrap();
        assert!(original.is_inland("market"));
        let overridden = |declaration: &str| {
            let (_dir, stack) = trade_overlay(&base, &[("common/tradenodes/mod.txt", declaration)]);
            load(&ContentRoot::from_stack(&stack)).map(|graph| graph.is_inland("market"))
        };
        assert!(!overridden("market = { inland = no }").unwrap());
        assert!(!overridden("market = { members = { 1 } }").unwrap());
        assert!(matches!(
            overridden("market = { inland = invalid }"),
            Err(Error::InvalidData { .. })
        ));
    }

    #[test]
    fn opening_steers_reachable_trade_home_and_keeps_explicit_orders() {
        let mut country = Country::new("AAA");
        country.capital = Some(1);
        let mut neighbor = Country::new("BBB");
        neighbor.capital = Some(5);
        neighbor
            .merchants
            .insert("remote".into(), MerchantAssignment::Collect);
        let provinces = [
            (1, "AAA", 10),
            (2, "AAA", 5),
            (3, "AAA", 5),
            (4, "BBB", 20),
            (5, "BBB", 10),
        ]
        .into_iter()
        .map(|(id, owner, goods)| {
            let mut province = Province::new(ProvinceKind::Land);
            province.development.tax = Some(1);
            province.development.production = Some(goods);
            province.development.manpower = Some(1);
            province.owner = Some(owner.into());
            (id, province)
        })
        .collect();
        let node = |id: Option<u32>, outgoing: &[&str]| TradeNode {
            members: id.into_iter().collect(),
            outgoing: outgoing.iter().map(|&id| id.to_owned()).collect(),
        };
        let graph = TradeGraph::new(BTreeMap::from([
            ("home".into(), node(Some(1), &[])),
            ("port".into(), node(Some(2), &["home", "sink"])),
            ("river".into(), node(Some(3), &["home", "sink"])),
            ("remote".into(), node(Some(4), &["home", "sink"])),
            ("sink".into(), node(Some(5), &[])),
        ]))
        .unwrap();
        let mut world = World::new(
            [country, neighbor],
            provinces,
            1..=5,
            [],
            military_rules(),
            [],
        )
        .unwrap()
        .with_economy_rules(EconomyRules {
            merchant_power: Money::ONE,
            home_merchant_income_bonus: Money::new(1, 1),
            ..EconomyRules::default()
        })
        .with_trade_graph(graph);
        seed_opening(&mut world, &["AAA".into(), "BBB".into()].into());
        let steer = MerchantAssignment::Steer {
            target: "home".into(),
        };
        assert_eq!(
            world.country("AAA").unwrap().merchants,
            BTreeMap::from([("port".into(), steer.clone()), ("river".into(), steer)]),
        );
        assert_eq!(
            world.country("BBB").unwrap().merchants,
            BTreeMap::from([("remote".into(), MerchantAssignment::Collect)]),
        );
    }
