// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::world::TradeLedger;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivateerQuote {
    pub current_power: Money,
    pub added_power: Money,
    pub current_share_permille: i64,
    pub projected_share_permille: i64,
    pub income_delta: Money,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtectTradeNodeQuote {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub privateer: Option<PrivateerQuote>,
    pub node_id: String,
    pub has_merchant: bool,
    pub current_node_power: Money,
    pub fleet_added_power: Money,
    pub current_share_permille: i64,
    pub projected_share_permille: i64,
    pub projected_monthly_income_delta: Money,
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
        world
            .fleets()
            .get(&fleet_id)
            .filter(|fleet| fleet.country == actor)
            .ok_or(QueryError::UnavailableTarget)?;
        let graph = world.trade_graph();
        let destinations: Vec<_> = graph
            .order
            .iter()
            .filter(|&id| {
                graph.nodes()[id].members.iter().any(|&p| self.explored(p))
                    && !world.trade_seas(id).is_empty()
            })
            .map(String::as_str)
            .collect();
        Ok(TradeLedger::default().protection_quotes(world, actor, fleet_id, &destinations))
    }
}
