// SPDX-License-Identifier: GPL-3.0-only
use crate::encoding::Eu4Tape;
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, VecDeque},
    io::ErrorKind,
};

use crate::{Error, content::ContentRoot, script};
use augustus_core::{MerchantAssignment, Money, TradeGraph, TradeNode, World};

pub(super) fn load(content: &ContentRoot) -> Result<TradeGraph, Error> {
    let files = match content.text_files("common/tradenodes") {
        Ok(files) => files,
        Err(Error::Read { source, .. }) if source.kind() == ErrorKind::NotFound => {
            return Ok(TradeGraph::default());
        }
        Err(error) => return Err(error),
    };
    let mut nodes = BTreeMap::new();
    for path in files {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (key, _, value) in tape.eu4_reader().fields() {
            let id = key.read_string();
            let bad = || Error::invalid(&file.path, format!("invalid trade node {id}"));
            let mut node = TradeNode::default();
            for (key, _, value) in value.read_object().map_err(|_| bad())?.fields() {
                match key.read_str().as_ref() {
                    "members" => {
                        for province in value.read_array().map_err(|_| bad())?.values() {
                            node.members.insert(
                                province
                                    .read_str()
                                    .map_err(|_| bad())?
                                    .parse()
                                    .map_err(|_| bad())?,
                            );
                        }
                    }
                    "outgoing" => {
                        let target = value
                            .read_object()
                            .map_err(|_| bad())?
                            .fields()
                            .find(|(key, _, _)| key.read_str() == "name")
                            .ok_or_else(&bad)?
                            .2;
                        node.outgoing
                            .insert(target.read_str().map_err(|_| bad())?.into_owned());
                    }
                    _ => {}
                }
            }
            nodes.insert(id, node);
        }
    }
    TradeGraph::new(nodes).map_err(|error| Error::invalid(content.path(), error))
}

/// 按开局贸易图和产值为有领土的国家安排商人，已有历史委派时保留原样。
pub(super) fn seed_opening(world: &mut World, landed: &BTreeSet<String>) {
    let graph = world.trade_graph();
    if graph.nodes().is_empty() {
        return;
    }
    // 各国共用派驻前的同一份贸易投影，国家遍历顺序不影响推荐结果。
    let projection = world.trade_projection();
    let node_values: BTreeMap<_, _> = projection
        .nodes
        .iter()
        .map(|(node, flow)| (node.as_str(), flow.local + flow.incoming))
        .collect();
    let mut feeders = BTreeMap::<&str, Vec<&str>>::new();
    for (node, definition) in graph.nodes() {
        for target in &definition.outgoing {
            feeders.entry(target).or_default().push(node);
        }
    }
    let mut collections = BTreeMap::<&str, Vec<_>>::new();
    for (node, flow) in &projection.nodes {
        let value = node_values[node.as_str()];
        if value <= Money::ZERO {
            continue;
        }
        let total: Money = flow.powers.values().copied().sum();
        for (tag, power) in &flow.powers {
            if let Some(share) = power.checked_div(total)
                && share > Money::ZERO
            {
                collections
                    .entry(tag)
                    .or_default()
                    .push((node.as_str(), value * share));
            }
        }
    }
    let mut routes = BTreeMap::new();
    let mut plans = Vec::new();
    let rules = world.economy_rules();
    for tag in landed {
        if world
            .country(tag)
            .is_none_or(|country| !country.merchants.is_empty())
            || world.merchant_capacity(tag).unwrap_or_default() == 0
        {
            continue;
        }
        let Some(home) = world.main_trade_node(tag) else {
            continue;
        };
        let routes = routes
            .entry(home)
            .or_insert_with(|| opening_routes(home, &feeders, &node_values));
        let mut candidates: Vec<_> = routes
            .iter()
            .filter(|&&(node, _)| {
                // 单出边已输送全部可分流贸易额，派驻引导不改变流向。
                graph.nodes()[node].outgoing.len() > 1
                    && (rules.merchant_power > Money::ZERO
                        || projection.nodes[node].powers.contains_key(tag))
            })
            .map(|&(node, target)| {
                (
                    node.to_owned(),
                    MerchantAssignment::Steer {
                        target: target.to_owned(),
                    },
                )
            })
            .collect();
        if let Some(mut local) = collections.remove(tag.as_str()) {
            local.sort_unstable_by_key(|&(node, value)| (node != home, Reverse(value), node));
            candidates.extend(
                local
                    .into_iter()
                    .filter(|&(node, _)| {
                        node != home || rules.home_merchant_income_bonus > Money::ZERO
                    })
                    .map(|(node, _)| (node.to_owned(), MerchantAssignment::Collect)),
            );
        }
        if !candidates.is_empty() {
            plans.push((tag, candidates));
        }
    }
    for (tag, candidates) in plans {
        world.seed_opening_merchants(tag, candidates);
    }
}

/// 从收集节点逆向找最短贸易路线，按跳数、节点价值及 ID 排序。
fn opening_routes<'a>(
    home: &'a str,
    feeders: &BTreeMap<&'a str, Vec<&'a str>>,
    values: &BTreeMap<&str, Money>,
) -> Vec<(&'a str, &'a str)> {
    let mut visited = BTreeSet::from([home]);
    let mut pending = VecDeque::from([(home, 0)]);
    let mut routes = Vec::new();
    while let Some((target, depth)) = pending.pop_front() {
        for &node in feeders.get(target).into_iter().flatten() {
            if visited.insert(node) {
                pending.push_back((node, depth + 1));
                if values[node] > Money::ZERO {
                    routes.push((depth, Reverse(values[node]), node, target));
                }
            }
        }
    }
    routes.sort_unstable();
    routes
        .into_iter()
        .map(|(_, _, node, target)| (node, target))
        .collect()
}

#[cfg(test)]
#[allow(dead_code)]
#[path = "../../../augustus-core/tests/common/mod.rs"]
mod test_fixtures;

#[cfg(test)]
mod tests {
    use super::test_fixtures::military_rules;
    use super::*;
    use augustus_core::{Country, EconomyRules, Province, ProvinceKind};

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
}
