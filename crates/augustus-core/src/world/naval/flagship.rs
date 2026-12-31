// SPDX-License-Identifier: GPL-3.0-only

use super::*;

impl World {
    pub fn flagship_capacity(&self, tag: &str) -> u32 {
        u32::try_from(
            self.country_flat(tag, crate::ModifierKey::MaxFlagships)
                .max(Money::ZERO)
                .trunc(),
        )
        .unwrap_or(u32::MAX)
    }
    /// 俘获的外舰只保留来源。正在裁定归属的海战损失仍占原名额。
    pub fn flagship_count(&self, tag: &str) -> usize {
        self.fleets()
            .values()
            .filter(|f| f.country == tag)
            .flat_map(|f| f.flagships.values())
            .filter(|origin| *origin == tag)
            .count()
            + self
                .naval
                .orders
                .values()
                .flatten()
                .filter(|q| q.country == tag && q.flagship_payment.is_some())
                .count()
            + self
                .naval
                .pending_ship_losses
                .values()
                .filter(|l| l.owner == tag && l.flagship.as_deref() == Some(tag))
                .count()
    }
    fn flagship_available(&self, tag: &str) -> bool {
        let Some(rules) = self.naval_rules.flagship else {
            return false;
        };
        self.shadow_target
            .as_ref()
            .is_none_or(|seat| !seat.observer() && seat.own() == Some(tag))
            && self.script_catalog.enabled_dlcs.contains("Golden Century")
            && self
                .country(tag)
                .and_then(|c| c.dip_tech)
                .is_some_and(|level| level >= rules.dip_tech)
            && self.flagship_count(tag) < self.flagship_capacity(tag) as usize
            && self
                .fleets()
                .values()
                .filter(|f| f.country == tag)
                .flat_map(|f| f.ships.values())
                .map(|model| u64::from(self.naval_rules.ships[model].sailors))
                .sum::<u64>()
                >= u64::from(rules.required_sailors)
    }
    pub fn quote_flagship(
        &self,
        tag: &str,
        port: u32,
        kind: ShipKind,
        date: GameDate,
    ) -> Result<ShipQuote, E> {
        if kind == ShipKind::Transport || !self.flagship_available(tag) {
            return Err(E::Technology);
        }
        let rules = self.naval_rules.flagship.unwrap();
        self.ship_order_quote(tag, port, kind, date, |_| {
            let rate = self.country_rate(tag, crate::ModifierKey::FlagshipCost);
            let cost = rules
                .cost
                .checked_mul(Money::new(rate.saturating_add(1000).max(0), 3))
                .ok_or(E::Limit)?;
            Ok((cost, rules.sailors, rules.days))
        })
    }
    pub(crate) fn start_flagship(
        &mut self,
        tag: &str,
        port: u32,
        kind: ShipKind,
        date: GameDate,
    ) -> Result<(), E> {
        let quote = self.quote_flagship(tag, port, kind, date)?;
        let payment = (quote.cost, quote.sailors);
        self.commit_ship(tag, port, quote);
        self.naval
            .orders
            .get_mut(&port)
            .unwrap()
            .last_mut()
            .unwrap()
            .flagship_payment = Some(payment);
        Ok(())
    }

    pub(super) fn valid_flagships(&self, state: &NavalState) -> bool {
        let eligible = |id: &u32, origin: &str, model: &str| {
            self.naval_rules.flagship.is_some()
                && self.script_catalog.enabled_dlcs.contains("Golden Century")
                && self.country(origin).is_some()
                && !state.special_ships.contains_key(id)
                && self
                    .ship_definition(model)
                    .is_some_and(|d| d.kind != ShipKind::Transport)
        };
        state.fleets.values().all(|f| {
            f.flagships.iter().all(|(key, tag)| {
                f.ships
                    .get(key)
                    .is_some_and(|model| eligible(key, tag, model))
            })
        }) && state.pending_ship_losses.iter().all(|(id, l)| {
            l.flagship
                .as_ref()
                .is_none_or(|tag| eligible(id, tag, &l.model))
        }) && state.orders.values().flatten().all(|q| {
            q.flagship_payment.is_none_or(|(cost, sailors)| {
                cost >= Money::ZERO
                    && eligible(&q.id, &q.country, &q.model)
                    && self
                        .naval_rules
                        .flagship
                        .is_some_and(|r| r.sailors == sailors)
            })
        })
    }

    pub(super) fn direct_flagships(&mut self, humans: &[&str], date: GameDate) {
        if self.naval_rules.flagship.is_none() {
            return;
        }
        let tags = self
            .fleets()
            .values()
            .map(|f| f.country.clone())
            .collect::<BTreeSet<_>>();
        for tag in tags {
            if humans.contains(&tag.as_str()) || !self.flagship_available(&tag) {
                continue;
            }
            let Some(port) = self.owned_land_provinces(&tag).find(|&p| {
                self.port_sea(p).is_some()
                    && self.controls_port(&tag, p)
                    && self.ship_queue(p).is_empty()
            }) else {
                continue;
            };
            for kind in [ShipKind::Heavy, ShipKind::Light, ShipKind::Galley] {
                if let Ok(q) = self.quote_flagship(&tag, port, kind, date)
                    && self.countries[&tag].finances.treasury() >= q.cost * Money::from(2)
                    && self.country_monthly_budget(&tag).is_some_and(|b| {
                        b.balance()
                            > self.naval_rules.ships[&q.model].annual_maintenance / Money::from(12)
                    })
                {
                    let _ = self.execute(
                        Command::BuildFlagship {
                            country: tag.clone(),
                            province: port,
                            kind,
                        },
                        date,
                    );
                    break;
                }
            }
        }
    }
}
