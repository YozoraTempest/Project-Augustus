// SPDX-License-Identifier: GPL-3.0-only

use super::World;
use crate::{
    CommandError, DirtyDomains as D, GameDate, Money,
    identity::CountryInstance,
    script::{EffectStmt, ScopeContext, ScopeTarget, TimedModifier},
};
use std::collections::BTreeSet;

// 保留命名空间，旧端目录校验拒绝未登记的来源。
const PREFIX: &str = "@land/1/";

#[derive(serde::Serialize, serde::Deserialize, PartialEq, Eq)]
enum Source {
    Scorch,
    Depot(CountryInstance),
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Order(Source, u32, GameDate);

impl Order {
    fn id(&self) -> String {
        format!(
            "{PREFIX}{}",
            serde_json::to_string(self).expect("land order")
        )
    }
    fn read(m: &TimedModifier) -> Option<Self> {
        serde_json::from_str(m.id.strip_prefix(PREFIX)?).ok()
    }
}

impl World {
    fn duration_cost(&self, source: &Source) -> Option<(u32, u32)> {
        let r = &self.land_supply_rules;
        let pair = match source {
            Source::Scorch => {
                r.scorch_impact?;
                if r.scorch_speed.is_none() && r.scorch_monthly.is_none() {
                    return None;
                }
                (r.scorch_months?, r.scorch_cost?)
            }
            Source::Depot(_) => {
                if !self
                    .script_catalog
                    .enabled_dlcs
                    .contains("Cradle of Civilization")
                {
                    return None;
                }
                r.depot_professionalism?;
                r.depot_supply?;
                (r.depot_months?, r.depot_cost?)
            }
        };
        (pair.0 > 0).then_some(pair)
    }

    pub(super) fn land_record(m: &TimedModifier) -> bool {
        m.id.starts_with(PREFIX)
    }

    pub(super) fn land_source_visible(m: &TimedModifier, known: impl Fn(&str) -> bool) -> bool {
        match Order::read(m) {
            Some(Order(Source::Depot(builder), _, _)) => known(&builder.tag),
            _ => true,
        }
    }

    pub(super) fn valid_land_orders(&self, date: GameDate) -> bool {
        let mut seen = BTreeSet::new();
        for (&id, list) in self.script_state.province_modifiers.iter() {
            let mut scorched = false;
            for m in list.iter().filter(|m| Self::land_record(m)) {
                let Some(order) = Order::read(m) else {
                    return false;
                };
                let Some((months, _)) = self.duration_cost(&order.0) else {
                    return false;
                };
                if m.hidden
                    || order.id() != m.id
                    || order.1 != id
                    || !self.is_active_land(id)
                    || order.2 > date
                    || m.expires_on
                        .is_none_or(|d| d <= date || Some(d) != order.2.checked_add_months(months))
                {
                    return false;
                }
                match order.0 {
                    Source::Scorch => {
                        if std::mem::replace(&mut scorched, true) {
                            return false;
                        }
                    }
                    Source::Depot(builder) => {
                        let Some(area) = self.area_of(id) else {
                            return false;
                        };
                        if !self.owned_land.contains_key(&builder.tag)
                            || self.country_instance(&builder.tag) != builder
                            || self.provinces[&id].controller.as_deref().is_none_or(|t| {
                                t == crate::REBEL_TAG || self.at_war(&builder.tag, t)
                            })
                            || !seen.insert((area, builder))
                        {
                            return false;
                        }
                    }
                }
            }
        }
        true
    }

    fn sources(&self, id: u32, on: Option<GameDate>) -> impl Iterator<Item = Source> + '_ {
        self.script_state
            .province_modifiers
            .get(&id)
            .into_iter()
            .flatten()
            .filter(move |m| on.is_none_or(|d| m.expires_on.is_some_and(|end| end > d)))
            .filter_map(|m| Order::read(m).map(|o| o.0))
    }
    pub(super) fn scorched(&self, id: u32) -> bool {
        self.sources(id, self.modifier_date)
            .any(|s| s == Source::Scorch)
    }
    fn friendly_depot(&self, a: &str, b: &str) -> bool {
        !self.at_war(a, b) && (self.same_war_side(a, b) || self.diplomacy.subject_pair(a, b))
    }
    fn area_depots(
        &self,
        id: u32,
        on: Option<GameDate>,
    ) -> impl Iterator<Item = CountryInstance> + '_ {
        self.area_of(id)
            .and_then(|a| self.script_regions.get(a))
            .into_iter()
            .flat_map(|(_, ids)| ids)
            .flat_map(move |&p| self.sources(p, on))
            .filter_map(|s| match s {
                Source::Depot(b) => Some(b),
                _ => None,
            })
    }
    pub(super) fn supplied_by_depot(&self, id: u32, tag: &str, on: Option<GameDate>) -> bool {
        self.land_supply_rules.depot_supply.is_some()
            && self
                .area_depots(id, on)
                .any(|b| self.friendly_depot(tag, &b.tag))
    }
    pub(super) fn lose_hostile_depots(&mut self, id: u32, controller: &str) {
        let remove: Vec<_> = self
            .script_state
            .province_modifiers
            .get(&id)
            .into_iter()
            .flatten()
            .filter_map(|m| {
                let Order(Source::Depot(builder), _, _) = Order::read(m)? else {
                    return None;
                };
                (controller == crate::REBEL_TAG || self.at_war(&builder.tag, controller))
                    .then(|| m.id.clone())
            })
            .collect();
        if !remove.is_empty() {
            let rows = &mut self.script_state.province_modifiers;
            let list = rows.get_mut(&id).unwrap();
            list.retain(|m| !remove.contains(&m.id));
            if list.is_empty() {
                rows.remove(&id);
            }
        }
    }
    pub(super) fn reassign_depots(&mut self, old: &str, new: Option<&CountryInstance>) {
        self.script_state.province_modifiers.retain(|_, rows| {
            rows.retain_mut(|m| {
                if let Some(Order(Source::Depot(b), id, start)) = Order::read(m)
                    && b.tag == old
                {
                    let Some(new) = new else { return false };
                    m.id = Order(Source::Depot(new.clone()), id, start).id();
                }
                true
            });
            !rows.is_empty()
        });
    }

    fn land_order(
        &self,
        tag: &str,
        army: u32,
        id: u32,
        date: GameDate,
        source: Source,
    ) -> Option<(TimedModifier, u32)> {
        let a = self.march_commanded_army(tag, army).ok()?;
        if self.shadow_target.is_some()
            || a.province != id
            || a.exiled
            || a.landing.is_some()
            || a.strength() == 0
            || !self.is_active_land(id)
        {
            return None;
        }
        let (months, cost) = self.duration_cost(&source)?;
        if self.country(tag)?.monarch_power.mil < cost {
            return None;
        }
        let p = self.province(id)?;
        let controller = p.controller.as_deref()?;
        match &source {
            Source::Scorch => {
                if self.wars_of(tag).next().is_none()
                    || (controller != tag && !self.at_war(tag, p.owner.as_deref()?))
                    || self.colonies.active_colonies.contains_key(&id)
                    || self.sources(id, Some(date)).any(|s| s == Source::Scorch)
                    || self.province_devastation(id)? + self.land_supply_rules.scorch_impact?
                        > Money::from(100)
                {
                    return None;
                }
            }
            Source::Depot(b) => {
                self.script_regions.get(self.area_of(id)?)?;
                if !self.friendly_depot(tag, controller)
                    || (self.army_professionalism(tag)
                        < self.land_supply_rules.depot_professionalism?
                        && self.country_flat(tag, crate::ModifierKey::MayBuildSupplyDepot)
                            <= Money::ZERO)
                    || self.area_depots(id, Some(date)).any(|x| x == *b)
                {
                    return None;
                }
            }
        }
        Some((
            TimedModifier {
                id: Order(source, id, date).id(),
                expires_on: Some(date.checked_add_months(months)?),
                hidden: false,
            },
            cost,
        ))
    }

    pub fn quote_scorch_earth(&self, tag: &str, army: u32, id: u32, date: GameDate) -> Option<u32> {
        self.land_order(tag, army, id, date, Source::Scorch)
            .map(|(_, cost)| cost)
    }
    pub fn quote_supply_depot(&self, tag: &str, army: u32, id: u32, date: GameDate) -> Option<u32> {
        self.land_order(
            tag,
            army,
            id,
            date,
            Source::Depot(self.country_instance(tag)),
        )
        .map(|(_, cost)| cost)
    }
    pub(crate) fn apply_land_order(
        &mut self,
        tag: &str,
        army: u32,
        id: u32,
        date: GameDate,
        depot: bool,
    ) -> Result<(), CommandError> {
        let source = if depot {
            Source::Depot(self.country_instance(tag))
        } else {
            Source::Scorch
        };
        let (m, cost) = self
            .land_order(tag, army, id, date, source)
            .ok_or(CommandError::Unavailable)?;
        if !depot {
            self.script_change(
                &ScopeContext::new(ScopeTarget::Province(id)),
                &EffectStmt::AddDevastation(self.land_supply_rules.scorch_impact.unwrap()),
                date,
                None,
            )?;
        }
        self.script_state
            .province_modifiers
            .entry(id)
            .or_default()
            .push(m);
        self.countries.get_mut(tag).unwrap().monarch_power.mil -= cost;
        self.change_log.country(D::MONARCH_PWR, tag);
        self.change_log.province(
            D::MODIFIERS | D::MILITARY,
            id,
            self.provinces[&id].owner.as_deref(),
        );
        Ok(())
    }
}
