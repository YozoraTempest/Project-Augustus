// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{Command, CompanyTarget, Money, world::TradeLedger};

impl World {
    /// Shortlist by production and stable province ID before requesting the
    /// same economic forecast as a player. Only positive gains justify a change.
    pub(in crate::world) fn company_order(
        &self,
        tag: &str,
        date: GameDate,
        ledger: &mut TradeLedger,
    ) -> Option<Command> {
        if !self.trade_company_rules().enabled {
            return None;
        }
        let mut shortlist = BTreeMap::new();
        for id in self.owned_land_provinces(tag) {
            let add = !self.is_in_trade_company(id);
            if self.trade_company_region(id).is_none()
                || (add && self.provinces[&id].conversion.is_some())
                || self.check_trade_company_change(tag, id, add, date).is_err()
            {
                continue;
            }
            let rank = (
                self.provinces[&id]
                    .development
                    .production
                    .unwrap_or_default(),
                std::cmp::Reverse(id),
            );
            shortlist
                .entry(add)
                .or_insert_with(BTreeSet::new)
                .insert(rank);
        }
        let expected = shortlist
            .into_iter()
            .filter_map(|(add, candidates)| {
                candidates
                    .into_iter()
                    .rev()
                    .find_map(|(_, std::cmp::Reverse(id))| {
                        self.quote_trade_company(
                            tag,
                            CompanyTarget::Province(id),
                            add,
                            date,
                            ledger,
                        )
                        .ok()
                        .filter(|q| q.monthly_balance_delta > Money::ZERO)
                    })
            })
            .max_by_key(|q| {
                (
                    q.monthly_balance_delta,
                    q.capacity_after,
                    std::cmp::Reverse(q.provinces[0]),
                )
            })?;
        let country = tag.into();
        Some(if expected.add {
            Command::AddTradeCompanyProvince { country, expected }
        } else {
            Command::RemoveTradeCompanyProvince { country, expected }
        })
    }
}
