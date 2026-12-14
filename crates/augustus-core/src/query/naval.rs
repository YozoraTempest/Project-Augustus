// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{Fleet, FleetMission, MerchantAssignment, ModifierKey, ProvinceKind, ShipKind};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtectTradeNodeQuote {
    pub node_id: String,
    pub has_merchant: bool,
    pub current_node_power: Money,
    pub fleet_added_power: Money,
    pub current_share_permille: i64,
    pub projected_share_permille: i64,
    pub projected_monthly_income_delta: Money,
}

#[derive(Clone)]
struct NodeInput {
    local: i128,
    power: BTreeMap<String, i128>,
}

fn trunc_units(value: Money) -> i128 {
    let mut value = value.trunc_with_scale(3);
    value.rescale(3);
    value.mantissa()
}

fn units_money(units: i128) -> Money {
    Money::from_i128_with_scale(units, 3)
}

fn raw_power_to_money(raw: i128) -> Money {
    Money::from_i128_with_scale(raw.saturating_mul(5), 4)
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

fn factor_permille(world: &World, tag: &str, key: ModifierKey) -> i64 {
    (1000
        + world
            .country_modifier_breakdown(tag, key)
            .map_or(0, |b| b.permille_total))
    .max(0)
}

fn ship_trade_power(world: &World, fleet: &Fleet) -> Money {
    fleet
        .ships
        .values()
        .filter_map(|model| world.ship_definition(model))
        .filter(|ship| ship.kind == ShipKind::Light)
        .map(|ship| ship.trade_power)
        .sum()
}

fn fleet_added_money(world: &World, country: &str, fleet: &Fleet) -> Money {
    let base = ship_trade_power(world, fleet);
    if base <= Money::ZERO {
        return Money::ZERO;
    }
    let factor = world
        .country_modifier_breakdown(country, ModifierKey::GlobalShipTradePower)
        .map_or(Money::ONE, |b| b.factor_with_floor(Money::new(1, 1)));
    base * factor
}

fn node_sea_areas(world: &World, node_id: &str) -> BTreeSet<u32> {
    let mut areas = BTreeSet::new();
    let Some(node) = world.trade_graph().nodes().get(node_id) else {
        return areas;
    };
    for &id in &node.members {
        let Some(province) = world.province(id) else {
            continue;
        };
        if province.kind == ProvinceKind::Sea {
            areas.insert(id);
        } else if let Some(sea) = world.port_sea(id) {
            areas.insert(sea);
        }
    }
    areas
}

fn trade_inputs(world: &World, exclude_fleet: Option<u32>) -> Vec<NodeInput> {
    let graph = world.trade_graph();
    graph
        .order
        .iter()
        .map(|id| trade_input(world, id, exclude_fleet, None))
        .collect()
}

fn trade_input(
    world: &World,
    id: &str,
    exclude_fleet: Option<u32>,
    extra_fleet: Option<&Fleet>,
) -> NodeInput {
    let graph = world.trade_graph();
    let node = &graph.nodes()[id];
    let sea_areas = node_sea_areas(world, id);
    let mut local = Money::ZERO;
    let mut power = BTreeMap::<String, i128>::new();
    for &province_id in &node.members {
        if !world.is_active_land(province_id) {
            continue;
        }
        let Some(province) = world.province(province_id) else {
            continue;
        };
        if let Some((_, value)) = world.province_goods_output(province_id) {
            local += value.max(Money::ZERO);
        }
        if let Some(owner) = province.owner.as_deref() {
            let Some(value) = world
                .province_modifier_breakdown(province_id, ModifierKey::ProvinceTradePowerValue)
            else {
                continue;
            };
            let Some(modifier) = world
                .province_modifier_breakdown(province_id, ModifierKey::ProvinceTradePowerModifier)
            else {
                continue;
            };
            let province_power = modifier.apply(
                (Money::ONE + value.flat_total).max(Money::ZERO),
                Money::ZERO,
            );
            *power.entry(owner.to_owned()).or_default() += trunc_units(province_power) * 2;
        }
    }
    for (&fleet_id, fleet) in world.fleets() {
        if Some(fleet_id) == exclude_fleet {
            continue;
        }
        let Some(FleetMission::ProtectTrade { node_id }) = &fleet.mission else {
            continue;
        };
        if node_id != id || fleet.retreating || world.naval_battle_at(fleet.province) {
            continue;
        }
        if world.country(&fleet.country).is_none() {
            continue;
        }
        let location = world.port_sea(fleet.province).unwrap_or(fleet.province);
        if !sea_areas.contains(&location) {
            continue;
        }
        let added = fleet_added_money(world, &fleet.country, fleet);
        if added <= Money::ZERO {
            continue;
        }
        *power.entry(fleet.country.clone()).or_default() += trunc_units(added) * 2;
    }
    if let Some(fleet) = extra_fleet {
        let added = fleet_added_money(world, &fleet.country, fleet);
        if added > Money::ZERO
            && world.country(&fleet.country).is_some()
            && !fleet.retreating
            && !world.naval_battle_at(fleet.province)
        {
            *power.entry(fleet.country.clone()).or_default() += trunc_units(added) * 2;
        }
    }
    for (tag, value) in &mut power {
        *value =
            *value * i128::from(factor_permille(world, tag, ModifierKey::GlobalTradePower)) / 1000;
    }
    power.retain(|_, value| *value > 0);
    NodeInput {
        local: trunc_units(local / Money::from(12)),
        power,
    }
}

fn project_actor_income(world: &World, inputs: &[NodeInput], actor: &str) -> Money {
    let graph = world.trade_graph();
    let efficiency = world.country_modifier_breakdown(actor, ModifierKey::TradeEfficiency);
    let mut incoming = BTreeMap::<String, i128>::new();
    let mut income = Money::ZERO;
    for (index, id) in graph.order.iter().enumerate() {
        let node = &graph.nodes()[id];
        let input = &inputs[index];
        let available = input.local + incoming.get(id).copied().unwrap_or_default();
        let mut collectors = BTreeMap::<String, i128>::new();
        let mut transfer = 0i128;
        let mut steering = BTreeMap::<&str, i128>::new();
        for (tag, &power) in &input.power {
            if world.main_trade_node(tag) == Some(id.as_str()) {
                collectors.insert(tag.clone(), power);
                continue;
            }
            let assignment = world
                .country(tag)
                .and_then(|country| country.merchants.get(id));
            match assignment {
                Some(MerchantAssignment::Collect) => {
                    collectors.insert(tag.clone(), power / 2);
                    transfer += power / 2;
                }
                Some(MerchantAssignment::Steer { target }) if node.outgoing.contains(target) => {
                    let weight = power
                        * i128::from(factor_permille(world, tag, ModifierKey::TradeSteering))
                        / 1000;
                    if weight > 0 {
                        *steering.entry(target.as_str()).or_default() += weight;
                    }
                    transfer += power;
                }
                _ => transfer += power,
            }
        }
        if collectors.is_empty() {
            transfer = transfer.max(1);
        }
        let mut weights = BTreeMap::<Option<&str>, i128>::new();
        for (tag, weight) in &collectors {
            weights.insert(Some(tag.as_str()), *weight);
        }
        if transfer > 0 {
            weights.insert(None, transfer);
        }
        for (tag, amount) in split(available, weights) {
            if let Some(tag) = tag {
                if amount != 0 && tag == actor {
                    let value = match &efficiency {
                        Some(rate) => rate.apply(units_money(amount), Money::ZERO),
                        None => Money::ZERO,
                    }
                    .max(Money::ZERO);
                    income += value;
                }
            } else if !node.outgoing.is_empty() {
                if steering.is_empty() {
                    steering.extend(node.outgoing.iter().map(|edge| (edge.as_str(), 1)));
                }
                for (target, value) in split(amount, std::mem::take(&mut steering)) {
                    *incoming.entry(target.to_owned()).or_default() += value;
                }
            }
        }
    }
    units_money(trunc_units(income))
}

impl View<'_> {
    pub(super) fn fleet_trade_mission_quote(
        &self,
        fleet_id: u32,
    ) -> Result<Vec<ProtectTradeNodeQuote>, QueryError> {
        let world = self.world;
        let actor = self
            .viewer
            .own()
            .filter(|tag| world.is_playable_country(tag))
            .ok_or(QueryError::UnavailableTarget)?;
        let fleet = world
            .fleets()
            .get(&fleet_id)
            .filter(|fleet| fleet.country == actor)
            .ok_or(QueryError::UnavailableTarget)?;
        let added_base = fleet_added_money(world, actor, fleet);
        let gtp = factor_permille(world, actor, ModifierKey::GlobalTradePower);
        let added_raw = trunc_units(added_base) * 2 * i128::from(gtp) / 1000;
        let display_added = raw_power_to_money(added_raw);
        let inputs = trade_inputs(world, None);
        let base_inputs = trade_inputs(world, Some(fleet_id));
        let current_income = project_actor_income(world, &inputs, actor);
        let mut quotes = Vec::new();
        let graph = world.trade_graph();
        for (index, node_id) in graph.order.iter().enumerate() {
            let node = &graph.nodes()[node_id];
            if !self.viewer.observer() && !node.members.iter().any(|&p| self.explored(p)) {
                continue;
            }
            if node_sea_areas(world, node_id).is_empty() {
                continue;
            }
            let actor_power = inputs[index].power.get(actor).copied().unwrap_or_default();
            let total: i128 = inputs[index].power.values().sum();
            let current_share_permille = if total > 0 {
                (actor_power * 1000 / total) as i64
            } else {
                0
            };
            let projected_node = trade_input(world, node_id, Some(fleet_id), Some(fleet));
            let projected_actor = projected_node.power.get(actor).copied().unwrap_or_default();
            let projected_total: i128 = projected_node.power.values().sum();
            let projected_share_permille = if projected_total > 0 {
                (projected_actor * 1000 / projected_total) as i64
            } else {
                0
            };
            let mut projected = base_inputs.clone();
            projected[index] = projected_node;
            let projected_income = project_actor_income(world, &projected, actor);
            let merchant = world
                .country(actor)
                .is_some_and(|country| country.merchants.contains_key(node_id));
            quotes.push(ProtectTradeNodeQuote {
                node_id: node_id.clone(),
                has_merchant: merchant,
                current_node_power: raw_power_to_money(actor_power),
                fleet_added_power: display_added,
                current_share_permille,
                projected_share_permille,
                projected_monthly_income_delta: projected_income - current_income,
            });
        }
        Ok(quotes)
    }
}
