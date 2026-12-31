// SPDX-License-Identifier: GPL-3.0-only

mod bindings;
pub(crate) use bindings::SpecialBinding;

use super::{
    World,
    revolution::guard::{RegimentClass, quota::Quota},
};
use crate::{GameDate, ModifierKey::*, Money, NavalError, ShipKind, SpecialShip};

impl SpecialShip {
    pub(super) const ALL: [Self; 3] = [Self::Geobukseon, Self::Galleass, Self::VocIndiamen];
    pub fn id(self) -> &'static str {
        match self {
            Self::Geobukseon => "geobukseon",
            Self::Galleass => "galleass",
            Self::VocIndiamen => "voc_indiamen",
        }
    }
    pub fn kind(self) -> ShipKind {
        match self {
            Self::Geobukseon | Self::Galleass => ShipKind::Galley,
            Self::VocIndiamen => ShipKind::Light,
        }
    }
}

impl World {
    pub(super) fn special_units_enabled(&self) -> bool {
        self.shadow_target.is_none() && self.script_catalog.enabled_dlcs.contains("Domination")
    }
    pub(super) fn special_construction_terms(
        &self,
        id: &str,
    ) -> Option<super::revolution::guard::ConstructionTerms> {
        self.military
            .guard_rules
            .special_construction
            .get(id)
            .copied()
    }
    fn fraction_at(&self, tag: &str, source: &str, key: &str) -> Money {
        let Some(rate) = self
            .script_catalog
            .political_rates
            .get(source)
            .and_then(|rates| rates.get(key))
        else {
            return Money::ZERO;
        };
        let scale = match source {
            "high_army_professionalism" => self.army_professionalism(tag),
            "trade_efficiency" => Money::new(self.country_rate(tag, TradeEfficiency), 3),
            _ => self
                .traditions(tag)
                .and_then(|t| t.power_basis(source, None))
                .map_or(Money::ZERO, |v| Money::new(v, 8)),
        };
        *rate * scale
    }
    fn culture_permits(&self, culture: Option<&str>, permit: crate::ModifierKey) -> bool {
        culture
            .and_then(|c| self.script_catalog.culture_permits.get(c))
            .is_some_and(|keys| keys.contains(&permit))
    }

    fn country_permits(&self, tag: &str, permit: crate::ModifierKey) -> bool {
        self.culture_permits(
            self.country(tag).and_then(|c| c.primary_culture.as_deref()),
            permit,
        ) || self.country_flat(tag, permit) > Money::ZERO
    }

    fn local_permit(&self, id: u32, key: crate::ModifierKey) -> bool {
        self.province(id).is_some_and(|p| {
            self.culture_permits(p.culture.as_deref(), key)
                || (self.script_catalog.port_permits.contains(&key) && self.port_sea(id).is_some())
                || self
                    .province_modifier_breakdown(id, key)
                    .is_some_and(|d| d.flat_total > Money::ZERO)
        })
    }

    pub(super) fn special_province(&self, id: u32, class: RegimentClass) -> bool {
        match class {
            RegimentClass::Samurai => self.local_permit(id, LocalHasSamurai),
            RegimentClass::Tercio => self.local_permit(id, LocalHasTercio),
            _ => false,
        }
    }
    pub fn special_regiment_quota(&self, tag: &str, class: RegimentClass) -> Option<Quota> {
        if !self.special_units_enabled() || self.special_construction_terms(class.id()).is_none() {
            return None;
        }
        let (permit, flat, ratio, key) = match class {
            RegimentClass::Samurai => (
                HasSamurai,
                AmountOfSamurai,
                AllowedSamuraiFraction,
                "allowed_samurai_fraction",
            ),
            RegimentClass::Tercio => (
                HasTercio,
                AmountOfTercio,
                AllowedTercioFraction,
                "allowed_tercio_fraction",
            ),
            _ => return None,
        };
        if !self.country_permits(tag, permit) {
            return None;
        }
        let fraction = self.country_flat(tag, ratio)
            + self.fraction_at(tag, "army_tradition", key)
            + self.fraction_at(tag, "high_army_professionalism", key);
        let limit = self.country_land_force_limit(tag)?;
        let cap = capacity(limit, fraction, self.country_flat(tag, flat));
        let serving = self
            .all_armies()
            .filter(|a| a.country == tag)
            .flat_map(|a| &a.regiments)
            .filter(|r| r.class == class)
            .count() as u64;
        let queued = self
            .recruitments()
            .values()
            .flatten()
            .filter(|o| o.country == tag && o.class == class)
            .count() as u64;
        Some(Quota {
            cap,
            serving,
            queued,
        })
    }
    pub fn special_ship_class(&self, id: u32) -> Option<SpecialShip> {
        if self.shadow_target.is_some() {
            return None;
        }
        self.naval.special_ships.get(&id).copied()
    }
    pub fn special_ship_quota(&self, tag: &str, class: SpecialShip) -> Option<Quota> {
        if !self.special_units_enabled() || self.special_construction_terms(class.id()).is_none() {
            return None;
        }
        let (permit, flat, ratio, source, key) = match class {
            SpecialShip::Geobukseon => (
                HasGeobukseon,
                AmountOfGeobukseon,
                AllowedGeobukseonFraction,
                "navy_tradition",
                "allowed_geobukseon_fraction",
            ),
            SpecialShip::Galleass => (
                HasGalleass,
                AmountOfGalleass,
                AllowedGalleassFraction,
                "navy_tradition",
                "allowed_galleass_fraction",
            ),
            SpecialShip::VocIndiamen => (
                HasVocIndiamen,
                AmountOfVocIndiamen,
                AllowedVocIndiamenFraction,
                "trade_efficiency",
                "allowed_voc_indiamen_fraction",
            ),
        };
        if !self.country_permits(tag, permit) {
            return None;
        }
        let fraction = self.country_flat(tag, ratio) + self.fraction_at(tag, source, key);
        let cap = capacity(
            self.country_naval_force_limit(tag)?,
            fraction,
            self.country_flat(tag, flat),
        );
        let serving = self
            .fleets()
            .values()
            .filter(|f| f.country == tag)
            .flat_map(|f| f.ships.keys())
            .chain(
                self.naval
                    .pending_ship_losses
                    .iter()
                    .filter(|(_, loss)| loss.owner == tag)
                    .map(|(id, _)| id),
            )
            .filter(|id| self.naval.special_ships.get(id) == Some(&class))
            .count() as u64;
        let queued = self
            .naval
            .orders
            .values()
            .flatten()
            .filter(|o| o.country == tag && self.naval.special_ships.get(&o.id) == Some(&class))
            .count() as u64;
        Some(Quota {
            cap,
            serving,
            queued,
        })
    }
    pub fn quote_special_ship(
        &self,
        tag: &str,
        port: u32,
        class: SpecialShip,
        date: GameDate,
    ) -> Result<crate::ShipQuote, NavalError> {
        if self
            .special_ship_quota(tag, class)
            .is_none_or(|q| q.free() == 0)
        {
            return Err(NavalError::Technology);
        }
        let permit = match class {
            SpecialShip::Geobukseon => LocalHasGeobukseon,
            SpecialShip::Galleass => LocalHasGalleass,
            SpecialShip::VocIndiamen => LocalHasVocIndiamen,
        };
        if !self.local_permit(port, permit) {
            return Err(NavalError::Port);
        }
        self.quote_ship_with_terms(
            tag,
            port,
            class.kind(),
            date,
            self.special_construction_terms(class.id()),
        )
    }
    pub(crate) fn start_special_ship(
        &mut self,
        tag: &str,
        port: u32,
        class: SpecialShip,
        date: GameDate,
    ) -> Result<(), NavalError> {
        let quote = self.quote_special_ship(tag, port, class, date)?;
        let payment = (quote.cost, quote.sailors);
        self.commit_ship(tag, port, quote);
        let id = self.naval.last_id;
        self.naval.ship_payments.insert(id, payment);
        self.naval.special_ships.insert(id, class);
        Ok(())
    }
    pub(crate) fn cancel_special_ship(
        &mut self,
        tag: &str,
        port: u32,
        id: u32,
        date: GameDate,
    ) -> Result<(), NavalError> {
        use crate::{DirtyDomains as D, RefundPolicy, TimedTask};
        if !self.controls_port(tag, port) {
            return Err(NavalError::Control);
        }
        let mut orders = self.ship_queue(port).to_vec();
        let i = orders
            .iter()
            .position(|o| o.id == id && o.country == tag && !o.task.is_complete(date))
            .ok_or(NavalError::Queue)?;
        let (paid, crew) = self
            .naval
            .ship_payments
            .get(&id)
            .copied()
            .ok_or(NavalError::Queue)?;
        let order = orders.remove(i);
        let mut tail = order.task.started_on.max(date);
        for q in &mut orders[i..] {
            q.task = TimedTask::append(tail, None, q.task.progress(date).total_days)
                .ok_or(NavalError::Limit)?;
            tail = q.task.completes_on;
        }
        let threshold_permille = u32::try_from(
            (self.military_rules.recruitment_full_refund_progress * Money::from(1000)).trunc(),
        )
        .unwrap_or_default();
        let refund = order.task.refund_money(
            paid,
            date,
            RefundPolicy::FullBeforeElseHalf { threshold_permille },
        );
        self.naval.ship_payments.remove(&id);
        self.naval.special_ships.remove(&id);
        if orders.is_empty() {
            self.naval.orders.remove(&port);
        } else {
            self.naval.orders.insert(port, orders);
        }
        self.countries.get_mut(tag).unwrap().finances.refund(refund);
        let (available, cap) = self.sailors(tag);
        self.store_sailors(tag, available.saturating_add(crew).min(cap), cap);
        self.change_log
            .province(D::MILITARY | D::TREASURY | D::MANPOWER, port, Some(tag));
        Ok(())
    }
}

fn capacity(limit: u64, fraction: Money, flat: Money) -> u64 {
    let raw = Money::from(limit) * fraction.clamp(Money::ZERO, Money::ONE) + flat;
    u64::try_from(raw.max(Money::ZERO).floor()).unwrap_or(u64::MAX)
}
