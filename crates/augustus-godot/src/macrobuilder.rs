// SPDX-License-Identifier: GPL-3.0-only

//! Projection of the current player's orders. Only the active tab requests province rows.
use augustus_core::{
    AutonomyAction, CommandError, ConstructionError, ConversionError, CultureError,
    DevelopmentKind, DiplomaticAction, GameDate, MAX_AUTONOMY_MILLI, Money,
    NON_CORE_AUTONOMY_MILLI, NavalError, PoliticsError, RecruitmentError, ShipKind, TimedTask,
    UnitKind,
};
use augustus_eu4::world::OpeningWorld;
use godot::{builtin::vdict, prelude::*};

use crate::{
    construction,
    error_text::{self, CommandSubject},
    military,
};

const READY: i64 = 1;
const SHORT: i64 = 2;
const ACTIVE: i64 = 3;
const BLOCKED: i64 = 4;

fn amount(value: Money) -> String {
    value.normalize().to_string()
}

// Use the same command keys as the country's diplomatic action sheet. Economy
// remains a selectable empty category until it has a quoted action in core.
fn diplomacy_categories(actions: &[(&str, &str, DiplomaticAction)]) -> VarDictionary {
    use DiplomaticAction::*;
    let mut relations = PackedStringArray::new();
    let mut alliances = PackedStringArray::new();
    let mut influence = PackedStringArray::new();
    let mut dynastic = PackedStringArray::new();
    for &(key, _, kind) in actions {
        let group = match kind {
            OfferKnowledgeSharing
            | CancelKnowledgeSharing
            | SendImproveRelations
            | RecallDiplomat
            | SendInsult
            | SendScornfulInsult => &mut relations,
            OfferAlliance
            | BreakAlliance
            | RequestMilitaryAccess
            | CancelMilitaryAccess
            | OfferMilitaryAccess
            | RevokeMilitaryAccess => &mut alliances,
            RoyalMarriage | BreakRoyalMarriage => &mut dynastic,
            BreakMarriage | ClaimThrone | AcceptSuccession | DeclineSuccession => continue,
            DemandVassalization | ReleaseSubject | StartAnnexation | CancelAnnexation
            | Guarantee | RevokeGuarantee | OfferTributary | AskForTributary | BreakTributary => {
                &mut influence
            }
        };
        group.push(&GString::from(key.trim_start_matches("can_")));
    }
    vdict! {
        "relations" => &relations,
        "alliances" => &alliances,
        "influence" => &influence,
        "dynastic" => &dynastic,
        "economic" => &PackedStringArray::new(),
    }
}

pub(crate) fn catalog(
    world: &OpeningWorld,
    tag: &str,
    date: GameDate,
    actions: &[(&str, &str, DiplomaticAction)],
) -> VarDictionary {
    let state = world.state();
    let rules = state.military_rules();
    let mut land = Array::<VarDictionary>::new();
    let mut navy = Array::<VarDictionary>::new();
    let mut buildings = Array::<VarDictionary>::new();
    let mut cultures = Array::<VarDictionary>::new();
    let mut army_counts = [(0, 0); 3];
    let mut navy_counts = [(0, 0); 4];
    let defs = state.building_definitions().values().collect::<Vec<_>>();
    let mut counts = vec![(0, 0, 0, false); defs.len()];
    for id in state.owned_land_provinces(tag) {
        let p = state.province(id).unwrap();
        for (kind, (available, queued)) in UnitKind::ALL.into_iter().zip(&mut army_counts) {
            *available += i32::from(state.quote_recruitment(tag, id, kind, date).is_ok());
            *queued += state
                .recruitment_queue(id)
                .iter()
                .filter(|o| o.country == tag && o.kind == kind)
                .count() as i32;
        }
        if state.port_sea(id).is_some() {
            for (kind, (available, queued)) in ShipKind::ALL.into_iter().zip(&mut navy_counts) {
                *available += i32::from(state.quote_ship(tag, id, kind, date).is_ok());
                *queued += state
                    .ship_queue(id)
                    .iter()
                    .filter(|o| {
                        o.country == tag
                            && state
                                .ship_definition(&o.model)
                                .is_some_and(|m| m.kind == kind)
                    })
                    .count() as i32;
            }
        }
        for (d, (built, building, available, supported)) in defs.iter().zip(&mut counts) {
            *built += i32::from(p.buildings.contains(&d.id));
            *building += i32::from(p.construction.as_ref().is_some_and(|o| o.building == d.id));
            let quote = state.quote_construction(tag, id, &d.id, date);
            *available += i32::from(quote.is_ok());
            *supported |= !matches!(
                quote,
                Err(ConstructionError::UnavailableBuilding
                    | ConstructionError::InvalidProvince
                    | ConstructionError::NotOwnedAndControlled)
            );
        }
    }
    for (kind, (available, queued)) in UnitKind::ALL.into_iter().zip(army_counts) {
        let unit = state
            .country_military(tag)
            .map_or("", |m| m.unit_name(kind));
        let mut row = vdict! {
            "id" => kind.id(),
            "kind" => kind.id(),
            "name" => military::localized_unit_kind(world, kind),
            "unit" => world.display_name(unit).as_str(),
            "cost" => amount(military::overview_cost(state, tag, kind)).as_str(),
            "manpower" => rules.manpower_cost(kind) as i64,
            "days" => state.national_recruitment_days(tag,kind),
            "available_provinces" => available,
            "in_production" => queued,
        };
        if let Some(model) = state
            .unit_models(tag, kind)
            .into_iter()
            .find(|m| m.name == unit)
        {
            let u = &model.combat;
            row.set("fire_offensive", u.offensive_fire);
            row.set("fire_defensive", u.defensive_fire);
            row.set("shock_offensive", u.offensive_shock);
            row.set("shock_defensive", u.defensive_shock);
            row.set("morale_offensive", u.offensive_morale);
            row.set("morale_defensive", u.defensive_morale);
        }
        land.push(&row);
    }
    for (kind, (available, queued)) in ShipKind::ALL.into_iter().zip(navy_counts) {
        let mut row = vdict! {
            "id" => kind.id(),
            "kind" => kind.id(),
            "name" => world.display_name(kind.id()).as_str(),
            "available_ports" => available,
            "in_production" => queued,
        };
        if let Some(m) = state.ship_model(tag, kind) {
            row.set("unit", world.display_name(&m.id).as_str());
            row.set("cost", amount(state.ship_build_cost(tag, m)).as_str());
            row.set("sailors", m.sailors);
            if let Some(days) = state.ship_build_days(tag, m, None) {
                row.set("days", days);
            }
            row.set("speed_value", amount(m.speed).as_str());
            row.set("size_value", m.hull);
            row.set("cannons_value", m.cannons);
        }
        navy.push(&row);
    }
    for (d, (built, building, available, supported)) in defs.into_iter().zip(counts) {
        buildings.push(&vdict! {
            "id" => d.id.as_str(),
            "name" => world.building_name(&d.id).as_str(),
            "base_cost" => amount(d.cost).as_str(),
            "built_count" => built,
            "building_count" => building,
            "can_build_count" => available,
            "unlocked" => supported || d.constructible,
        });
    }
    if let Some(id) = state
        .country(tag)
        .and_then(|c| c.primary_culture.as_deref())
    {
        cultures.push(&vdict! {
            "id" => id,
            "name" => world.display_name(id).as_str(),
            "primary" => true,
            "accepted" => true,
        });
    }
    let force = vdict! {
        "land_used" => state.army_rows().values().filter(|a| a.country == tag).map(|a| a.regiments.len()).sum::<usize>() as i64,
        "land_limit" => state.country_land_force_limit(tag).unwrap_or_default() as i64,
        "land_in_prod" => army_counts.iter().map(|v| v.1).sum::<i32>(),
        "naval_used" => state.fleets().values().filter(|a| a.country == tag).map(|a| a.ships.len()).sum::<usize>() as i64,
        "naval_limit" => state.country_naval_force_limit(tag).unwrap_or_default() as i64,
        "naval_in_prod" => navy_counts.iter().map(|v| v.1).sum::<i32>(),
    };
    vdict! {
        "land_units" => &land,
        "naval_units" => &navy,
        "buildings" => &buildings,
        "cultures" => &cultures,
        "force_limit" => &force,
        "diplomacy_categories" => &diplomacy_categories(actions),
    }
}

pub(crate) struct Query<'a> {
    pub world: &'a OpeningWorld,
    pub tag: &'a str,
    pub date: GameDate,
    pub tab: &'a str,
    pub subject: &'a str,
    pub flags: i64,
}

fn insufficient(cost: u32, available: u32) -> String {
    error_text::project(
        "insufficient_monarch_power",
        &[
            ("$REQUIRED$", &cost.to_string()),
            ("$AVAILABLE$", &available.to_string()),
        ],
    )
}

impl Query<'_> {
    pub fn rows(
        &self,
        sort: &str,
        descending: bool,
        action: Option<DiplomaticAction>,
        remote: Option<&[augustus_core::query::ActionQuote]>,
    ) -> VarDictionary {
        let state = self.world.state();
        let mut rows = Vec::new();
        let mut states = PackedInt64Array::new();
        let mut header = vdict! {
            "any_can_increase" => false,
            "any_can_decrease" => false,
        };
        if self.tab == "diplomacy" {
            if let Some(xs) = remote {
                for a in xs {
                    let q = &a.quote;
                    rows.push(vdict!{
 "id"=>a.target.as_str(),"name"=>self.world.display_name(&a.target).as_str(),
 "allowed"=>q.allowed,"accepted"=>q.accepted,"score"=>q.score,"needs_acceptance"=>a.action.needs_acceptance(),"reason_key"=>q.error_code.as_deref().unwrap_or_default()
 });
                }
            } else if let Some(kind) = action {
                let sight = state.player_visibility();
                for target in state.country_tags() {
                    if target == self.tag
                        || !state.is_playable_country(target)
                        || (!sight.is_empty()
                            && !state
                                .owned_land_provinces(target)
                                .any(|id| sight.get(id as usize).is_some_and(|&v| v != 0)))
                    {
                        continue;
                    }
                    let q = state.quote_diplomatic_action(self.tag, target, kind, self.date);
                    if !q.allowed && q.error_code != Some("diplomacy_no_diplomat") {
                        continue;
                    }
                    rows.push(vdict! {
                        "id" => target.as_str(),
                        "name" => self.world.display_name(target).as_str(),
                        "allowed" => q.allowed,
                        "accepted" => q.accepted,
                        "score" => q.score,
                        "needs_acceptance" => kind.needs_acceptance(),
                        "reason_key" => q.error_code.unwrap_or_default(),
                    });
                }
            }
        } else {
            for id in state.owned_land_provinces(self.tag) {
                let Some(mut row) = self.province(id) else {
                    continue;
                };
                if self.tab == "autonomy" {
                    if let Some(faction) = state
                        .rebels()
                        .factions
                        .values()
                        .find(|f| f.owner_country == self.tag && f.provinces.contains(&id))
                    {
                        let name = self
                            .world
                            .loaded_text(&format!("{}_title", faction.kind))
                            .unwrap_or_default();
                        row.set("rebels", name);
                    }
                    let raise = row.at("raise").to::<bool>();
                    let lower = row.at("lower").to::<bool>();
                    if raise {
                        header.set("any_can_increase", true)
                    }
                    if lower {
                        header.set("any_can_decrease", true)
                    }
                    if (self.flags & 2 != 0 && !raise) || (self.flags & 4 != 0 && !lower) {
                        continue;
                    }
                }
                states.push(i64::from(id));
                states.push(row.at("state").to::<i64>());
                rows.push(row);
            }
        }
        if matches!(
            sort,
            "name" | "religion" | "culture" | "trade_good" | "rebels"
        ) {
            rows.sort_by_cached_key(|r| r.get(sort).map(|v| v.stringify().to_string()));
        } else {
            rows.sort_by_cached_key(|r| {
                r.get(sort)
                    .and_then(|v| v.stringify().to_string().parse::<Money>().ok())
            });
        }
        if descending {
            rows.reverse()
        }
        let rows = rows.into_iter().collect::<Array<VarDictionary>>();
        vdict! {
            "rows" => &rows,
            "map_states" => &states,
            "header_flags" => &header,
        }
    }

    fn province(&self, id: u32) -> Option<VarDictionary> {
        let Self {
            world,
            tag,
            date,
            subject,
            tab,
            ..
        } = *self;
        let state = world.state();
        let p = state.province(id)?;
        let country = state.country(tag)?;
        let power = &country.monarch_power;
        let rules = state.politics_rules();
        let dev = p.development.total()? as i64;
        let autonomy = state
            .province_effective_autonomy_milli(id)
            .unwrap_or_default();
        let mut row = vdict! {
            "id" => id,
            "name" => world.province_name(id).as_str(),
        };
        let mut status = READY;
        let mut reason = String::new();
        let mut cost = None;
        let mut days = None;
        let mut progress = None;
        let message = |error| {
            error_text::player_command(world, tag, &CommandSubject::Province(id, None), &error)
        };
        match tab {
            "land" => {
                let kind = military::parse_unit_kind(subject)?;
                match state.quote_recruitment(tag, id, kind, date) {
                    Ok(q) => {
                        row.set("ready", q.completes_on.to_string().as_str());
                        military::set_recruitment_expectation(&mut row, &q);
                        cost = Some(q.cost);
                        days = TimedTask::new(q.started_on, q.completes_on)
                            .map(|t| t.progress(date).total_days);
                    }
                    Err(e) => {
                        let terms = state.recruitment_terms(id, kind);
                        cost = Some(terms.0);
                        days = Some(terms.1);
                        status = if matches!(
                            e,
                            RecruitmentError::InsufficientFunds { .. }
                                | RecruitmentError::InsufficientManpower { .. }
                        ) {
                            SHORT
                        } else {
                            BLOCKED
                        };
                        reason = military::recruitment_error_reason(world, tag, id, &e);
                    }
                }
                row.set("can_queue", status == READY);
                if let Some(order) = state
                    .recruitment_queue(id)
                    .iter()
                    .rev()
                    .find(|o| o.country == tag && o.kind == kind)
                {
                    status = ACTIVE;
                    if state
                        .quote_cancel_recruitment(tag, id, order.id(), date)
                        .is_ok()
                    {
                        row.set("order_id", order.id() as i64)
                    }
                }
            }
            "navy" => {
                let kind = ShipKind::ALL.into_iter().find(|k| k.id() == subject)?;
                if let Some(m) = state.ship_model(tag, kind) {
                    cost = Some(state.ship_build_cost(tag, m));
                    days = state.ship_build_days(tag, m, Some(id))
                }
                match state.quote_ship(tag, id, kind, date) {
                    Ok(q) => row.set("ready", q.task.completes_on.to_string().as_str()),
                    Err(e) => {
                        status =
                            if matches!(e, NavalError::Funds { .. } | NavalError::Sailors { .. }) {
                                SHORT
                            } else {
                                BLOCKED
                            };
                        reason = error_text::naval(world, tag, Some(id), &e);
                    }
                }
                row.set("can_queue", status == READY);
                if state.ship_queue(id).iter().any(|o| o.country == tag) {
                    status = ACTIVE
                }
            }
            "building" => {
                let d = state.building_definitions().get(subject)?;

                let capacity = state
                    .province_building_slot_capacity(id)
                    .unwrap_or_default();
                row.set(
                    "free_slots",
                    capacity.saturating_sub(p.buildings.len()) as i64,
                );
                if let Some(o) = p.construction.as_ref().filter(|o| o.building == subject) {
                    status = ACTIVE;
                    cost = Some(o.paid_cost);
                    progress = Some(o.progress(date));
                    if let Ok(refund) = state.quote_cancel_construction(tag, id, subject, date) {
                        row.set("order_id", p.construction_order_id);
                        row.set("refund_permille", refund.permille);
                        row.set("refund", amount(refund.money).as_str());
                    }
                } else {
                    match state.quote_construction(tag, id, subject, date) {
                        Ok(q) => {
                            cost = Some(q.cost);
                            progress =
                                TimedTask::new(date, q.completes_on).map(|t| t.progress(date));
                            let improvement = q.monthly_tax_after - q.monthly_tax_before;
                            row.set("improvement", amount(improvement).as_str());
                            if !q.cost.is_zero() {
                                row.set("return", amount(improvement / q.cost).as_str())
                            }
                        }
                        Err(e) => {
                            status = if matches!(e, ConstructionError::InsufficientFunds { .. }) {
                                SHORT
                            } else {
                                BLOCKED
                            };
                            cost = state.construction_terms(id, d, date).map(|v| v.0);
                            reason = construction::error_reason(world, tag, id, subject, &e);
                        }
                    }
                }
            }
            "core" => {
                if p.cores.contains(tag) {
                    return None;
                }
                row.set("development", dev);
                row.set(
                    "overextension",
                    dev * i64::from(rules.overextension_per_dev_permille),
                );
                let quote = state.quote_coring(tag, id, date);
                if let Some(q) = p.coring.as_ref().or(quote.as_ref().ok()) {
                    cost = Some(Money::from(q.paid_adm));
                    progress = Some(q.task.progress(date));
                    if p.coring.is_some() {
                        status = ACTIVE
                    } else if q.paid_adm > power.adm {
                        status = SHORT;
                        reason = insufficient(q.paid_adm, power.adm)
                    }
                } else if let Err(e) = quote {
                    status = BLOCKED;
                    reason = message(CommandError::Politics(e))
                }
            }
            "missionary" => {
                if p.religion == country.religion && p.conversion.is_none() {
                    return None;
                }
                row.set(
                    "religion",
                    world
                        .display_name(p.religion.as_deref().unwrap_or_default())
                        .as_str(),
                );
                if let Some(frame) = p
                    .religion
                    .as_deref()
                    .and_then(|key| world.religion_icon(key))
                {
                    row.set("religion_frame", frame);
                }
                let quote = state.quote_conversion(tag, id, date);
                if let Some(q) = p.conversion.as_ref().or(quote.as_ref().ok()) {
                    cost = Some(q.paid);
                    let monthly = q.paid * Money::from(30)
                        / Money::from(q.task.progress(date).total_days.max(1));
                    row.set("monthly", amount(monthly.round_dp(3)).as_str());
                    progress = Some(q.task.progress(date));
                    if p.conversion.is_some() {
                        status = ACTIVE
                    }
                } else if let Err(e) = quote {
                    status = if matches!(e, ConversionError::Funds | ConversionError::Capacity) {
                        SHORT
                    } else {
                        BLOCKED
                    };
                    reason = message(CommandError::Conversion(e))
                }
            }
            "culture" => {
                if !subject.is_empty() && country.primary_culture.as_deref() != Some(subject) {
                    return None;
                }
                if p.culture == country.primary_culture && p.culture_conversion.is_none() {
                    return None;
                }
                row.set(
                    "culture",
                    world
                        .display_name(p.culture.as_deref().unwrap_or_default())
                        .as_str(),
                );
                let quote = state.quote_culture_conversion(tag, id, date);
                if let Some(q) = p.culture_conversion.as_ref().or(quote.as_ref().ok()) {
                    cost = Some(Money::from(q.paid_dip));
                    progress = Some(q.task.progress(date));
                    if p.culture_conversion.is_some() {
                        status = ACTIVE
                    }
                } else if let Err(e) = quote {
                    status = if e == CultureError::Funds {
                        SHORT
                    } else {
                        BLOCKED
                    };
                    reason = message(CommandError::Culture(e))
                }
            }
            "autonomy" => (status, reason) = self.autonomy(id, p, autonomy, &mut row),
            "development" => (status, reason, cost) = self.development(id, p, &mut row),
            _ => return None,
        }
        if matches!(tab, "development" | "building") {
            let good = p.trade_good.as_deref().unwrap_or_default();
            row.set("trade_good", world.display_name(good).as_str());
            if let Some(frame) = world.trade_good_frame(good) {
                row.set("frame", frame)
            }
        }
        if matches!(tab, "development" | "autonomy") {
            row.set("autonomy", autonomy)
        }
        if let Some(q) = progress {
            days = Some(q.remaining_days);
            row.set("progress", q.progress_permille);
        }
        if let Some(n) = cost {
            row.set("cost", amount(n).as_str())
        }
        if let Some(n) = days {
            row.set("time", n)
        }
        row.set("state", status);
        row.set("reason", reason.as_str());
        Some(row)
    }

    fn autonomy(
        &self,
        id: u32,
        p: &augustus_core::Province,
        autonomy: u32,
        row: &mut VarDictionary,
    ) -> (i64, String) {
        let Self {
            tag, date, world, ..
        } = *self;
        let state = world.state();
        let country = state.country(tag).unwrap();
        let rules = state.politics_rules();
        let mut reason = String::new();
        let mut status = BLOCKED;

        row.set(
            "unrest",
            amount(state.province_unrest(id, date).unwrap_or_default()).as_str(),
        );
        let floor = if p.cores.contains(tag) {
            0
        } else {
            NON_CORE_AUTONOMY_MILLI
        };
        for (key, action, limit) in [
            (
                "raise",
                AutonomyAction::Raise,
                autonomy >= MAX_AUTONOMY_MILLI,
            ),
            ("lower", AutonomyAction::Lower, autonomy <= floor),
        ] {
            let error = if p.controller.as_deref() != Some(tag) {
                Some(PoliticsError::NotOwnedAndControlled)
            } else if let Some(until) = p.autonomy_changed_until.filter(|&until| date < until) {
                Some(PoliticsError::AutonomyOnCooldown { until })
            } else if rules
                .autonomy_cooldown_years
                .checked_mul(12)
                .and_then(|months| date.checked_add_months(months))
                .is_none()
            {
                Some(PoliticsError::DateOutOfRange)
            } else if limit || country.capital == Some(id) || rules.autonomy_step_milli == 0 {
                Some(PoliticsError::AutonomyAtLimit)
            } else {
                None
            };
            row.set(key, error.is_none());
            if let Some(e) = error {
                reason = error_text::player_command(
                    world,
                    tag,
                    &CommandSubject::Province(id, Some(action)),
                    &CommandError::Politics(e),
                );
                row.set(format!("{key}_reason").as_str(), reason.as_str());
            } else {
                status = READY
            }
        }
        if status == READY {
            reason.clear()
        }

        (status, reason)
    }
    fn development(
        &self,
        id: u32,
        p: &augustus_core::Province,
        row: &mut VarDictionary,
    ) -> (i64, String, Option<Money>) {
        let state = self.world.state();
        let tag = self.tag;
        let power = &state.country(tag).unwrap().monarch_power;
        let dev = p.development.total().unwrap_or_default() as i64;
        let mut reason = String::new();
        let mut status = BLOCKED;
        let mut cost = None;

        row.set("development", dev);
        if let Some(tax) = state.province_monthly_tax(id) {
            row.set("tax_modifier", amount(tax).as_str())
        }
        if let Some(production) = state.province_monthly_production(id) {
            row.set("production_modifier", amount(production).as_str())
        }
        if let Some(manpower) = state.province_manpower(id) {
            row.set("manpower_modifier", manpower as i64)
        }
        for (key, kind, points, value) in [
            ("tax", DevelopmentKind::Tax, power.adm, p.development.tax),
            (
                "production",
                DevelopmentKind::Production,
                power.dip,
                p.development.production,
            ),
            (
                "manpower",
                DevelopmentKind::Manpower,
                power.mil,
                p.development.manpower,
            ),
        ] {
            let quote = state.quote_develop_province(tag, id, kind);
            let why = match quote {
                Ok(n) => {
                    cost = Some(Money::from(n));
                    row.set(format!("{key}_cost").as_str(), n);
                    if n > points {
                        status = status.min(SHORT);
                        insufficient(n, points)
                    } else {
                        status = READY;
                        String::new()
                    }
                }
                Err(e) => error_text::project(e.error_code(), &[]),
            };
            row.set(key, value.unwrap_or_default());
            row.set(format!("{key}_reason").as_str(), why.as_str());
            if status != READY {
                reason = why
            } else {
                reason.clear()
            }
        }

        (status, reason, cost)
    }
}
