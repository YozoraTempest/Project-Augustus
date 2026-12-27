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
    let mut declaration_order = Vec::new();
    let mut locations = BTreeMap::new();
    let mut inland = BTreeSet::new();
    for path in files {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (key, _, value) in tape.eu4_reader().fields() {
            let id = key.read_string();
            let bad = || Error::invalid(&file.path, format!("invalid trade node {id}"));
            let mut node = TradeNode::default();
            let mut is_inland = false;
            locations.remove(&id);
            for (key, operator, value) in value.read_object().map_err(|_| bad())?.fields() {
                match key.read_str().as_ref() {
                    "inland" => {
                        script::equal(&file, operator, "inland")?;
                        is_inland = value
                            .read_scalar()
                            .map_err(|_| bad())?
                            .to_bool()
                            .map_err(|_| bad())?;
                    }
                    "location" => {
                        let province = value
                            .read_str()
                            .map_err(|_| bad())?
                            .parse()
                            .map_err(|_| bad())?;
                        locations.insert(id.clone(), province);
                    }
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
            if is_inland {
                inland.insert(id.clone());
            } else {
                inland.remove(&id);
            }
            declaration_order.push(id.clone());
            nodes.insert(id, node);
        }
    }
    TradeGraph::new(nodes)
        .map(|graph| {
            graph
                .with_declaration_order(declaration_order)
                .with_locations(locations)
                .with_inland_nodes(inland)
        })
        .map_err(|error| Error::invalid(content.path(), error))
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
#[path = "../../tests/unit/world/trade.rs"]
mod tests;
