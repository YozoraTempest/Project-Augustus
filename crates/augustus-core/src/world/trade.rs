// SPDX-License-Identifier: GPL-3.0-only
use std::collections::BTreeMap;

use crate::{
    DirtyDomains, MerchantAssignment, ModifierKey, Money, ProvinceKind, TradeError, TradeGraph,
    TradeProjection,
};

use super::World;

impl World {
    pub fn with_trade_graph(mut self, graph: TradeGraph) -> Self {
        self.trade_graph = graph.into();
        self
    }

    pub fn trade_graph(&self) -> &TradeGraph {
        &self.trade_graph
    }

    pub fn main_trade_node(&self, tag: &str) -> Option<&str> {
        self.trade_graph.province_node(self.country(tag)?.capital?)
    }

    pub fn merchant_capacity(&self, tag: &str) -> Option<usize> {
        self.country(tag)?;
        Some(if self.trade_graph.nodes().is_empty() {
            0
        } else {
            self.economy_rules.base_merchants as usize
        })
    }

    fn trade_presence(&self, tag: &str, node: &str) -> bool {
        self.owned_land_provinces(tag)
            .any(|id| self.trade_graph.province_node(id) == Some(node))
    }

    pub fn quote_merchant(
        &self,
        tag: &str,
        node: &str,
        assignment: Option<&MerchantAssignment>,
    ) -> Result<(), TradeError> {
        let country = self.country(tag).ok_or(TradeError::UnknownCountry)?;
        let existing = country.merchants.contains_key(node);
        let Some(assignment) = assignment else {
            return if existing {
                Ok(())
            } else {
                Err(TradeError::NoMerchant)
            };
        };
        let definition = self
            .trade_graph
            .nodes()
            .get(node)
            .ok_or(TradeError::UnknownNode)?;
        if self.main_trade_node(tag) == Some(node) {
            return Err(TradeError::HomeNode);
        }
        if !self.trade_presence(tag, node) {
            return Err(TradeError::NoPresence);
        }
        if !existing && country.merchants.len() >= self.merchant_capacity(tag).unwrap() {
            return Err(TradeError::Capacity);
        }
        if let MerchantAssignment::Steer { target } = assignment
            && !definition.outgoing.contains(target)
        {
            return Err(TradeError::InvalidEdge);
        }
        Ok(())
    }

    pub(crate) fn set_merchant(
        &mut self,
        tag: &str,
        node: String,
        assignment: Option<MerchantAssignment>,
    ) -> Result<(), TradeError> {
        self.quote_merchant(tag, &node, assignment.as_ref())?;
        let merchants = &mut self.countries.get_mut(tag).unwrap().merchants;
        if let Some(assignment) = assignment {
            merchants.insert(node, assignment);
        } else {
            merchants.remove(&node);
        }
        self.change_log.country(DirtyDomains::TRADE, tag);
        Ok(())
    }

    pub(super) fn best_merchant_order(
        &self,
        tag: &str,
    ) -> Option<(String, Option<MerchantAssignment>)> {
        let country = self.country(tag)?;
        let mut nodes: std::collections::BTreeSet<_> = self
            .owned_land_provinces(tag)
            .filter_map(|id| self.trade_graph.province_node(id))
            .filter(|&node| self.main_trade_node(tag) != Some(node))
            .collect();
        nodes.extend(country.merchants.keys().map(String::as_str));
        if nodes.is_empty() {
            return None;
        }
        let mut best_income = self
            .trade_projection()
            .income
            .get(tag)
            .copied()
            .unwrap_or_default();
        let mut best = None;
        for node in nodes {
            let mut options = vec![None, Some(MerchantAssignment::Collect)];
            if let Some(definition) = self.trade_graph.nodes().get(node) {
                options.extend(definition.outgoing.iter().map(|target| {
                    Some(MerchantAssignment::Steer {
                        target: target.clone(),
                    })
                }));
            }
            for assignment in options {
                if country.merchants.get(node) == assignment.as_ref()
                    || self.quote_merchant(tag, node, assignment.as_ref()).is_err()
                {
                    continue;
                }
                let income = self
                    .project_trade(Some((tag, node, assignment.as_ref())))
                    .income
                    .get(tag)
                    .copied()
                    .unwrap_or_default();
                if income > best_income {
                    best_income = income;
                    best = Some((node.to_owned(), assignment));
                }
            }
        }
        best
    }

    pub fn trade_projection(&self) -> TradeProjection {
        self.project_trade(None)
    }

    fn project_trade(
        &self,
        change: Option<(&str, &str, Option<&MerchantAssignment>)>,
    ) -> TradeProjection {
        let mut result = TradeProjection::default();
        for id in &self.trade_graph.order {
            let node = &self.trade_graph.nodes()[id];
            let mut local = Money::ZERO;
            let mut power = BTreeMap::<&str, i128>::new();
            for &province_id in &node.members {
                if !self.active_provinces.contains(&province_id) {
                    continue;
                }
                let province = &self.provinces[&province_id];
                if province.kind != ProvinceKind::Land {
                    continue;
                }
                if let Some((_, value)) = self.province_goods_output(province) {
                    local += value.max(Money::ZERO);
                }
                if let Some(owner) = province.owner.as_deref() {
                    *power.entry(owner).or_default() += 2;
                }
            }
            let flow = result.nodes.entry(id.clone()).or_default();
            let available = units(local / Money::from(12)) + units(flow.incoming);
            flow.local = money(units(local / Money::from(12)));
            let mut collectors = BTreeMap::new();
            let mut transfer = 0;
            let mut steering = BTreeMap::<&str, i128>::new();
            for (tag, power) in power {
                if self.main_trade_node(tag) == Some(id.as_str()) {
                    collectors.insert(tag, power);
                    continue;
                }
                let assignment = match change {
                    Some((country, node, proposed)) if country == tag && node == id => proposed,
                    _ => self.countries[tag].merchants.get(id),
                };
                match assignment {
                    Some(MerchantAssignment::Collect) => {
                        collectors.insert(tag, power / 2);
                        transfer += power / 2;
                    }
                    Some(MerchantAssignment::Steer { target })
                        if node.outgoing.contains(target) =>
                    {
                        *steering.entry(target.as_str()).or_default() += power;
                        transfer += power;
                    }
                    _ => transfer += power,
                }
            }
            if collectors.is_empty() {
                transfer = transfer.max(1);
            }
            let shares = split(
                available,
                collectors
                    .into_iter()
                    .map(|(tag, weight)| (Some(tag), weight))
                    .chain((transfer > 0).then_some((None, transfer)))
                    .collect(),
            );
            for (tag, amount) in shares {
                if let Some(tag) = tag {
                    flow.collected.insert(tag.to_owned(), money(amount));
                    if amount != 0 {
                        let efficiency = self
                            .country_modifier_breakdown(tag, ModifierKey::TradeEfficiency)
                            .unwrap();
                        let income = efficiency
                            .apply(money(amount), Money::ZERO)
                            .max(Money::ZERO);
                        *result.income.entry(tag.to_owned()).or_default() += income;
                    }
                } else if node.outgoing.is_empty() {
                    flow.unclaimed += money(amount);
                } else {
                    if steering.is_empty() {
                        steering.extend(node.outgoing.iter().map(|edge| (edge.as_str(), 1)));
                    }
                    flow.outgoing.extend(
                        split(amount, std::mem::take(&mut steering))
                            .into_iter()
                            .map(|(target, value)| (target.to_owned(), money(value))),
                    );
                }
            }
            let outgoing = flow.outgoing.clone();
            for (target, amount) in outgoing {
                result.nodes.entry(target).or_default().incoming += amount;
            }
        }
        for income in result.income.values_mut() {
            *income = money(units(*income));
        }
        result
    }
}

fn units(value: Money) -> i128 {
    let mut value = value.trunc_with_scale(3);
    value.rescale(3);
    value.mantissa()
}

fn money(units: i128) -> Money {
    Money::from_i128_with_scale(units, 3)
}

fn split<K: Ord>(amount: i128, weights: BTreeMap<K, i128>) -> Vec<(K, i128)> {
    let total = weights.values().sum::<i128>();
    let mut shares: Vec<_> = weights
        .into_iter()
        .map(|(key, weight)| (key, amount * weight / total))
        .collect();
    let remainder = amount - shares.iter().map(|(_, value)| value).sum::<i128>();
    for (_, value) in shares.iter_mut().take(remainder as usize) {
        *value += 1;
    }
    shares
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Command, Country, Development, Faith, GameDate, Province, ReligionRules,
        SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope, SavedGame, Simulation, TradeNode,
    };

    fn fixture() -> World {
        let definition = |members: &[u32], edges: &[&str]| TradeNode {
            members: members.iter().copied().collect(),
            outgoing: edges.iter().map(|&s| s.to_owned()).collect(),
        };
        let graph = TradeGraph::new(BTreeMap::from([
            ("a".into(), definition(&[1], &["b", "c"])),
            ("b".into(), definition(&[2], &["d"])),
            ("c".into(), definition(&[3], &["d"])),
            ("d".into(), definition(&[4], &[])),
            ("empty_end".into(), definition(&[5], &[])),
        ]))
        .unwrap();
        let mut aaa = Country::new("AAA");
        aaa.capital = Some(4);
        let mut bbb = Country::new("BBB");
        bbb.capital = Some(3);
        let provinces = [
            (1, Some("AAA")),
            (2, Some("AAA")),
            (3, Some("BBB")),
            (4, Some("AAA")),
            (5, None),
        ]
        .into_iter()
        .map(|(id, owner)| {
            let mut p = Province::new(ProvinceKind::Land);
            p.owner = owner.map(str::to_owned);
            p.controller.clone_from(&p.owner);
            p.development = Development {
                tax: Some(1),
                production: Some(1),
                manpower: Some(1),
            };
            (id, p)
        })
        .collect();
        World::new(
            [aaa, bbb],
            provinces,
            1..=5,
            [],
            crate::debug::tests::world().military_rules().clone(),
            [],
        )
        .unwrap()
        .with_trade_graph(graph)
    }

    #[test]
    fn trade_graph_reports_cycles_and_remainders_use_ids() {
        let loop_node = TradeNode {
            outgoing: ["loop".into()].into(),
            ..Default::default()
        };
        assert!(
            TradeGraph::new(BTreeMap::from([("loop".into(), loop_node)]))
                .unwrap_err()
                .contains("cycle")
        );
        assert_eq!(
            split(5, BTreeMap::from([("b", 1), ("a", 1)])),
            [("a", 3), ("b", 2)]
        );
    }

    #[test]
    fn trade_flows_split_merge_collect_and_preserve_unclaimed_value() {
        let world = fixture();
        let projected = world.trade_projection();
        let nodes = projected.nodes;
        assert_eq!(nodes["a"].outgoing["b"], Money::new(17, 3));
        assert_eq!(nodes["a"].outgoing["c"], Money::new(16, 3));
        assert_eq!(nodes["d"].incoming, Money::new(50, 3));
        assert_eq!(nodes["d"].collected["AAA"], Money::new(83, 3));
        assert_eq!(nodes["empty_end"].unclaimed, Money::new(33, 3));
        assert_eq!(projected.income["BBB"], Money::new(49, 3));
    }

    #[test]
    fn v4_resumes_active_merchant_missionary_and_culture_conversion_together() {
        let start = GameDate::new(1444, 11, 11).unwrap();
        let mut content = fixture()
            .with_religion_rules(ReligionRules {
                faiths: ["state", "other"]
                    .into_iter()
                    .map(|faith| {
                        (
                            faith.into(),
                            Faith {
                                group: "group".into(),
                                ..Default::default()
                            },
                        )
                    })
                    .collect(),
                base_strength_permille: 503,
                ..Default::default()
            })
            .with_culture_groups(BTreeMap::from([
                ("primary".into(), "one".into()),
                ("local".into(), "two".into()),
            ]));
        let player = content.countries.get_mut("AAA").unwrap();
        player.religion = Some("state".into());
        player.primary_culture = Some("primary".into());
        player.monarch_power.dip = 100;
        player.finances.refund(Money::from(100));
        content.provinces.get_mut(&1).unwrap().religion = Some("other".into());
        let cultural = content.provinces.get_mut(&2).unwrap();
        cultural.religion = Some("state".into());
        cultural.culture = Some("local".into());
        cultural.cores.insert("AAA".into());

        let mut live = content.clone();
        let mut clock = Simulation::new(start);
        let unassigned_trade = live.country_monthly_budget("AAA").unwrap().trade;
        let mission = MerchantAssignment::Steer { target: "b".into() };
        for command in [
            Command::SetMerchant {
                country: "AAA".into(),
                node: "a".into(),
                assignment: Some(mission.clone()),
            },
            Command::StartConversion {
                country: "AAA".into(),
                province: 1,
            },
            Command::StartCultureConversion {
                country: "AAA".into(),
                province: 2,
            },
        ] {
            live.execute(command, start).unwrap();
        }
        let active_trade = live.country_monthly_budget("AAA").unwrap().trade;
        assert!(active_trade > unassigned_trade);
        clock.advance_days(&mut live, 15, Some("AAA"));
        let encode = |world: &World, simulation: &Simulation| {
            SaveCodec::encode_json(&SaveEnvelope {
                schema_version: SAVE_SCHEMA_VERSION,
                module_id: "eu4".into(),
                content_root: "combined-m2".into(),
                opening_date: start,
                debug_tainted: false,
                game: SavedGame::capture(world, simulation, "AAA"),
            })
            .unwrap()
        };
        let checkpoint = SaveCodec::decode_json(&encode(&live, &clock)).unwrap();
        assert_eq!(checkpoint.schema_version, 4);
        let mut copy = checkpoint.game.restore(&content).unwrap();
        assert_eq!(copy.world.country("AAA").unwrap().merchants["a"], mission);
        assert!(copy.world.province(1).unwrap().conversion.is_some());
        assert!(copy.world.province(2).unwrap().culture_conversion.is_some());

        assert!(encode(&live, &clock) == encode(&copy.world, &copy.simulation));
        for days in [1, 4, 900] {
            clock.advance_days(&mut live, days, Some("AAA"));
            copy.simulation
                .advance_days(&mut copy.world, days, Some("AAA"));
            assert!(encode(&live, &clock) == encode(&copy.world, &copy.simulation));
            if days == 4 {
                assert_eq!(
                    live.country("AAA")
                        .unwrap()
                        .finances
                        .last_settlement()
                        .unwrap()
                        .trade,
                    active_trade
                );
            }
        }
        assert_eq!(live.province(1).unwrap().religion.as_deref(), Some("state"));
        assert_eq!(
            live.province(2).unwrap().culture.as_deref(),
            Some("primary")
        );
        assert!(
            live.country("AAA")
                .unwrap()
                .finances
                .last_settlement()
                .unwrap()
                .trade
                > Money::ZERO
        );
    }

    #[test]
    fn merchant_commands_and_ai_change_real_monthly_trade_without_changing_production() {
        let content = fixture();
        let mut world = content.clone();
        let start = GameDate::new(1444, 11, 11).unwrap();
        let settled = GameDate::new(1444, 12, 1).unwrap();
        let baseline = world.country_monthly_budget("AAA").unwrap();
        let command = |node: &str, assignment| Command::SetMerchant {
            country: "AAA".into(),
            node: node.into(),
            assignment,
        };
        let steer = MerchantAssignment::Steer { target: "b".into() };
        assert_eq!(
            world.quote_merchant(
                "AAA",
                "a",
                Some(&MerchantAssignment::Steer { target: "d".into() })
            ),
            Err(TradeError::InvalidEdge)
        );
        world
            .execute(command("a", Some(steer.clone())), start)
            .unwrap();
        let forecast = world.forecast_country_monthly_budget("AAA", start).unwrap();
        assert_eq!(forecast.trade, Money::new(99, 3));
        assert_eq!(forecast.production, baseline.production.round_dp(3));
        let old_treasury = world.country("AAA").unwrap().finances.treasury();
        let state = SavedGame::capture(&world, &Simulation::new(start), "AAA");
        let mut restored = state.restore(&content).unwrap().world;
        assert_eq!(restored.country("AAA").unwrap().merchants["a"], steer);
        for w in [&mut world, &mut restored] {
            w.settle_monthly_finances(settled);
            let finances = &w.country("AAA").unwrap().finances;
            assert_eq!(finances.last_settlement().unwrap().trade, forecast.trade);
            assert_eq!(finances.treasury() - old_treasury, forecast.balance());
        }
        world.execute(command("a", None), settled).unwrap();
        assert_eq!(
            world.country_monthly_budget("AAA").unwrap().trade,
            baseline.trade
        );
        let mut ai = content.clone();
        ai.direct_peace_ai(&["BBB"], settled, start, None);
        assert_eq!(ai.country("AAA").unwrap().merchants["a"], steer);
        assert!(ai.country_monthly_budget("AAA").unwrap().trade > baseline.trade);
    }
}
