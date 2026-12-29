// SPDX-License-Identifier: GPL-3.0-only

//! Revision-scoped ledger. Only materialize Godot values for the requested window.
use crate::war_overview::{historical_province, historical_title};
use augustus_core::{
    CasusBelli, GameDate, ModifierKey, Money, ShipKind, TradeProjection, UnitKind, World,
};
use augustus_eu4::{
    content::ContentStack,
    interface::{UiValue, parse_gui_bytes},
    world::{OpeningWorld, WorldNames},
};
use godot::prelude::*;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(Clone, Default)]
pub(crate) struct LedgerCache {
    version: (u64, u64, u64),
    player: String,
    projection: Option<Arc<TradeProjection>>,
    pages: HashMap<String, Arc<Page>>,
}

pub(crate) struct Page {
    revision: u64,
    rows: Vec<LedgerRow>,
}

struct LedgerRow {
    tag: String,
    name: String,
    province: u32,
    flags: i64,
    text: Vec<(&'static str, String)>,
    numbers: Vec<(&'static str, f64)>,
}

impl LedgerRow {
    fn new(tag: &str, name: String, province: u32, flags: i64) -> Self {
        Self {
            tag: tag.into(),
            name,
            province,
            flags,
            text: vec![],
            numbers: vec![],
        }
    }

    fn dictionary(&self) -> VarDictionary {
        let mut d = vdict! {
            "tag" => self.tag.as_str(), "name" => self.name.as_str(), "province" => self.province,
        };
        for &(key, ref value) in &self.text {
            d.set(key, value.as_str());
        }
        for &(key, value) in &self.numbers {
            if value.is_nan() {
                d.set(key, &Variant::nil());
            } else {
                d.set(key, value);
            }
        }
        d
    }
}

impl Page {
    pub(crate) fn query(
        &self,
        sort: &str,
        descending: bool,
        filter: &str,
        flags: i64,
        offset: i64,
        limit: i64,
    ) -> VarDictionary {
        let order = self.order(sort, descending, filter, flags);
        let result = self.range(&order, offset, limit);
        vdict! { "revision" => self.revision as i64, "total" => order.len() as i64, "rows" => &result }
    }

    /// 按列排序和过滤一次，只保存行号，拖动滚动条时沿用这一版的顺序。
    pub(crate) fn order(
        &self,
        sort: &str,
        descending: bool,
        filter: &str,
        flags: i64,
    ) -> Vec<usize> {
        let needle = filter.trim().to_lowercase();
        let mut rows: Vec<_> = (0..self.rows.len())
            .filter(|&i| {
                let r = &self.rows[i];
                r.flags & flags == flags
                    && (needle.is_empty()
                        || r.name.to_lowercase().contains(&needle)
                        || r.tag.to_lowercase().contains(&needle))
            })
            .collect();
        if let Some(&index) = rows.first() {
            let first = &self.rows[index];
            let number = first.numbers.iter().position(|p| p.0 == sort);
            let text = first.text.iter().position(|p| p.0 == sort);
            rows.sort_unstable_by(|&i, &j| {
                let (a, b) = (&self.rows[i], &self.rows[j]);
                let order = if let Some(i) = number {
                    a.numbers[i].1.total_cmp(&b.numbers[i].1)
                } else if let Some(i) = text {
                    a.text[i].1.cmp(&b.text[i].1)
                } else {
                    a.name.cmp(&b.name)
                };
                (if descending { order.reverse() } else { order })
                    .then_with(|| a.tag.cmp(&b.tag))
                    .then_with(|| a.province.cmp(&b.province))
            });
        }
        rows
    }

    fn range(&self, rows: &[usize], offset: i64, limit: i64) -> Array<VarDictionary> {
        let (start, count) = if limit > 0 {
            (offset.max(0) as usize, limit as usize)
        } else {
            (0, rows.len())
        };
        rows.iter()
            .skip(start)
            .take(count)
            .map(|&i| self.rows[i].dictionary())
            .collect()
    }

    /// 返回总数和取行方法。界面按可见范围调用，旧视图释放时一并释放行索引。
    pub(crate) fn window(self: Arc<Self>, order: Vec<usize>) -> VarDictionary {
        let total = order.len() as i64;
        let revision = self.revision as i64;
        let fetch = Callable::from_fn("ledger_range", move |args| {
            let [start, count] = args else {
                return Variant::nil();
            };
            self.range(&order, start.to::<i64>(), count.to::<i64>())
                .to_variant()
        });
        vdict! { "revision" => revision, "total" => total, "range" => &fetch }
    }
}

#[derive(Default)]
struct ProvinceRollup {
    count: u32,
    tax_total: u32,
    prod_total: u32,
    mp_total: u32,
    tax: Money,
    production: Money,
    fort: Money,
}

#[derive(Default)]
struct Forces {
    land: [u32; 3],
    men: u64,
    ships: [u32; 4],
    morale: u64,
    army: Money,
    navy: Money,
}

fn value(n: Money) -> f64 {
    f64::try_from(n).unwrap_or_default()
}

fn factor(s: &World, tag: &str, key: ModifierKey) -> Money {
    s.country_modifier_breakdown(tag, key)
        .map_or(Money::ONE, |b| b.factor_with_floor(Money::ZERO))
}

fn provinces(s: &World, economy: bool) -> HashMap<&str, ProvinceRollup> {
    let mut map = HashMap::<&str, ProvinceRollup>::new();
    for (&id, p) in s.province_entries() {
        let Some(owner) = p.owner.as_deref() else {
            continue;
        };
        let r = map.entry(owner).or_default();
        r.count += 1;
        r.tax_total += p.development.tax.unwrap_or_default();
        r.prod_total += p.development.production.unwrap_or_default();
        r.mp_total += p.development.manpower.unwrap_or_default();
        if economy && s.is_city(id) {
            r.fort += s.province_monthly_fort_maintenance(id).unwrap_or_default();
            let recipient = map
                .entry(p.controller.as_deref().unwrap_or(owner))
                .or_default();
            recipient.production += s.province_monthly_production(id).unwrap_or_default();
        }
    }
    if economy {
        for (tag, tax) in s.monthly_taxes(map.keys().copied()) {
            map.get_mut(tag).unwrap().tax = tax;
        }
    }
    map
}

fn forces<'a>(s: &'a World, page: &str) -> HashMap<&'a str, Forces> {
    let mut map = HashMap::<&str, Forces>::new();
    if matches!(page, "army" | "wars" | "economy") {
        for a in s.army_rows().values() {
            let f = map.entry(&a.country).or_default();
            for r in &a.regiments {
                f.land[r.kind as usize] += 1;
                f.men += u64::from(r.strength);
                if page == "economy" {
                    f.army += s.military_rules().annual_maintenance(r.kind);
                }
            }
        }
    }
    if matches!(page, "navy" | "economy") {
        for fleet in s.fleets().values() {
            let f = map.entry(&fleet.country).or_default();
            for (&id, model) in &fleet.ships {
                if let Some(ship) = s.ship_definition(model) {
                    f.ships[ship.kind as usize] += 1;
                    f.morale += u64::from(fleet.ship_condition(id).morale);
                    f.navy += ship.annual_maintenance;
                }
            }
        }
    }
    map
}

impl LedgerCache {
    pub(crate) fn remote(
        &mut self,
        world: &OpeningWorld,
        data: &LedgerPage,
        revision: u64,
        key: &str,
    ) -> &Arc<Page> {
        self.pages
            .entry(key.to_owned())
            .or_insert_with(|| Arc::new(remote(world, data, revision)))
    }
    pub(crate) fn invalidate_remote(&mut self) {
        self.pages.clear();
    }

    pub(crate) fn snapshot(
        &mut self,
        world: (&World, &WorldNames),
        locations: &HashMap<String, (u32, bool)>,
        player: &str,
        date: GameDate,
        version: (u64, u64, u64),
        page: &str,
    ) -> &Arc<Page> {
        if self.version != version || self.player != player {
            self.projection = None;
            self.pages.clear();
            self.version = version;
            self.player = player.into();
        }
        if !self.pages.contains_key(page) {
            let forecast = page == "economy"
                && world.0.country_entries().any(|(tag, c)| {
                    c.finances.last_settlement().is_none()
                        && world.0.owned_land_provinces(tag).next().is_some()
                });
            if (page == "trade" || forecast) && self.projection.is_none() {
                self.projection = Some(Arc::new(world.0.trade_projection()));
            }
            let rows = if page == "trade" {
                trade(
                    world,
                    player,
                    self.projection.as_deref().unwrap(),
                    locations,
                )
            } else {
                build(
                    world,
                    player,
                    date,
                    page,
                    self.projection.as_deref().filter(|_| forecast),
                )
            };
            self.pages.insert(
                page.into(),
                Arc::new(Page {
                    revision: version.1,
                    rows,
                }),
            );
        }
        &self.pages[page]
    }
}

fn build(
    (s, names): (&World, &WorldNames),
    player: &str,
    date: GameDate,
    page: &str,
    projection: Option<&TradeProjection>,
) -> Vec<LedgerRow> {
    let mut neighbors = HashSet::from([player]);
    for id in s.owned_land_provinces(player) {
        if let Some(edges) = s.land_neighbors(id) {
            neighbors.extend(
                edges
                    .keys()
                    .filter_map(|&n| s.province(n)?.owner.as_deref()),
            );
        }
    }
    let flags = |tag: &str, id: u32| {
        let known = player == tag
            || s.player_visibility()
                .get(id as usize)
                .is_some_and(|&v| v != 0);
        i64::from(known)
            + 2 * i64::from(neighbors.contains(tag))
            + 4 * i64::from(s.wars_of(tag).next().is_some())
    };
    let forces = if page == "economy" && projection.is_none() {
        HashMap::new()
    } else {
        forces(s, page)
    };
    if page == "wars" {
        let mut rows = vec![];
        // wars_of indexes participant IDs. Visit each edge once and emit only leaders.
        let strength = |t: &String| forces.get(t.as_str()).map_or(0, |f| f.men);
        for (tag, _) in s.country_entries() {
            for w in s.wars_of(tag).filter(|w| w.attacker() == tag) {
                let a = w.attacker();
                let b = w.defender();
                let capital = |t: &str| s.country(t).and_then(|c| c.capital).unwrap_or_default();
                let goal = match w.casus_belli() {
                    _ if w.historical_goal().is_some() => {
                        historical_province(s, w).unwrap_or_default()
                    }
                    CasusBelli::Conquest { province } | CasusBelli::Reconquest { province } => {
                        province
                    }
                    _ => w
                        .battles()
                        .last()
                        .map_or_else(|| capital(b), |x| x.province()),
                };
                let attacker = names.display_name(s, a);
                let defender = names.display_name(s, b);
                let mut row = LedgerRow::new(
                    a,
                    historical_title(s, names, w)
                        .unwrap_or_else(|| format!("{attacker} – {defender}")),
                    goal,
                    flags(a, capital(a)) | flags(b, capital(b)),
                );
                row.text = vec![
                    ("attacker", attacker),
                    ("defender", defender),
                    ("date", w.started_on().to_string()),
                ];
                row.numbers = vec![
                    (
                        "score",
                        s.war_score(a, w.id())
                            .map_or(0., |v| v.total_milli as f64 / 1000.),
                    ),
                    (
                        "attack",
                        w.attackers().keys().map(strength).sum::<u64>() as f64,
                    ),
                    (
                        "defense",
                        w.defenders().keys().map(strength).sum::<u64>() as f64,
                    ),
                ];
                rows.push(row);
            }
        }
        return rows;
    }
    let rolls = if matches!(page, "country" | "economy") {
        provinces(s, projection.is_some())
    } else {
        HashMap::new()
    };

    let dip = s.diplomacy();
    let mut subjects = HashMap::<&str, u32>::new();
    let mut allies = HashMap::<String, u32>::new();
    if page == "relations" {
        for tag in s.country_tags() {
            if let Some(subject) = dip.subject(tag) {
                *subjects.entry(&subject.overlord).or_default() += 1;
            }
        }
        // DiplomacyState exposes membership but not an iterator over alliance edges.
        if let Ok(data) = serde_json::to_value(dip)
            && let Some(edges) = data["alliances"].as_array()
        {
            for tag in edges
                .iter()
                .flat_map(|e| e.as_array())
                .flatten()
                .filter_map(|t| t.as_str())
            {
                *allies.entry(tag.into()).or_default() += 1;
            }
        }
    }
    let mut rows = Vec::with_capacity(s.country_tags().size_hint().0);
    let empty = Forces::default();
    for (tag, c) in s.country_entries() {
        let tag = tag.as_str();
        let Some(first) = s.owned_land_provinces(tag).next() else {
            continue;
        };
        let capital = c.capital.unwrap_or(first);
        let mut r = LedgerRow::new(
            tag,
            names.display_name(s, tag),
            capital,
            flags(tag, capital),
        );
        let f = forces.get(tag).unwrap_or(&empty);
        match page {
            "country" => {
                let p = &rolls[tag];
                let dev = p.tax_total + p.prod_total + p.mp_total;
                let tech = c.adm_tech.unwrap_or_default()
                    + c.dip_tech.unwrap_or_default()
                    + c.mil_tech.unwrap_or_default();
                let label =
                    |key: Option<&str>| key.map_or_else(String::new, |k| names.display_name(s, k));
                r.text = vec![
                    ("government", government_label(s, names, tag)),
                    ("religion", label(c.religion.as_deref())),
                ];
                r.numbers = vec![
                    ("provinces", p.count.into()),
                    ("dev", dev.into()),
                    ("tech", tech.into()),
                    ("stability", c.stability.into()),
                    ("prestige", c.prestige_milli as f64 / 1000.),
                    ("legitimacy", c.legitimacy_milli as f64 / 1000.),
                    (
                        "score",
                        f64::from(dev + tech) + f64::from(c.prestige_milli) / 1000.,
                    ),
                ];
            }
            "army" => {
                let mp = s.country_manpower(tag).unwrap();
                r.numbers = vec![
                    ("infantry", f.land[UnitKind::Infantry as usize].into()),
                    ("cavalry", f.land[UnitKind::Cavalry as usize].into()),
                    ("artillery", f.land[UnitKind::Artillery as usize].into()),
                    ("men", f.men as f64),
                    (
                        "limit",
                        s.country_land_force_limit(tag).unwrap_or_default() as f64,
                    ),
                    ("manpower", mp.available as f64),
                    ("capacity", mp.capacity as f64),
                    ("morale", s.country_morale_milli(tag) as f64 / 1000.),
                    (
                        "discipline",
                        value(factor(s, tag, ModifierKey::Discipline)) * 100.,
                    ),
                ];
            }
            "navy" => {
                let total = f.ships.iter().sum::<u32>();
                r.numbers = vec![
                    ("heavy", f.ships[ShipKind::Heavy as usize].into()),
                    ("light", f.ships[ShipKind::Light as usize].into()),
                    ("galley", f.ships[ShipKind::Galley as usize].into()),
                    ("transport", f.ships[ShipKind::Transport as usize].into()),
                    ("ships", total.into()),
                    (
                        "limit",
                        s.country_naval_force_limit(tag).unwrap_or_default() as f64,
                    ),
                    ("sailors", s.sailors(tag).0.into()),
                    ("morale", f.morale as f64 / 1000. / f64::from(total.max(1))),
                ];
            }
            "economy" => economy(
                &mut r,
                s,
                &rolls[tag],
                f,
                projection
                    .and_then(|p| p.income.get(tag))
                    .copied()
                    .unwrap_or_default(),
            ),
            "relations" => {
                let status = if tag == player {
                    "Self"
                } else if s.at_war(player, tag) {
                    "War"
                } else if dip.subject_pair(player, tag) {
                    "Subject"
                } else if dip.allied(player, tag) {
                    "Ally"
                } else if s
                    .truce_between(player, tag)
                    .is_some_and(|t| t.active_on(date))
                {
                    "Truce"
                } else if dip.historical_rival(player, tag) {
                    "Rival"
                } else {
                    "—"
                };
                r.text = vec![("status", status.into())];
                r.numbers = vec![
                    (
                        "opinion",
                        s.opinion_milli(tag, player).unwrap_or_default() as f64 / 1000.,
                    ),
                    (
                        "reputation",
                        s.country_modifier_breakdown(tag, ModifierKey::DiplomaticReputation)
                            .map_or(0., |m| value(m.flat_total)),
                    ),
                    (
                        "allies",
                        allies.get(tag).copied().unwrap_or_default().into(),
                    ),
                    (
                        "subjects",
                        subjects.get(tag).copied().unwrap_or_default().into(),
                    ),
                ];
            }
            _ => return vec![],
        }
        rows.push(r);
    }
    rows
}

fn economy(r: &mut LedgerRow, s: &World, p: &ProvinceRollup, f: &Forces, trade: Money) {
    let tag = &r.tag;
    let finances = &s.country(tag).unwrap().finances;
    let (income, tax, production, trade, expense) = if let Some(m) = finances.last_settlement() {
        let income = m.tax + m.production + m.trade + m.vassal_income;
        (income, m.tax, m.production, m.trade, income - m.balance())
    } else {
        // Before the first settlement use current province yields and fielded upkeep.
        let rules = s.military_rules();
        let limit = s.country_land_force_limit(tag).unwrap_or_default();
        let extra = rules.excess_annual_maintenance(
            f.army,
            f.land.iter().copied().sum::<u32>().into(),
            limit,
        );
        let ratio = Money::new((500 + finances.army_maintenance_permille() / 2).into(), 3)
            * factor(s, tag, ModifierKey::LandMaintenanceModifier);
        let interest: Money = finances.loans().iter().map(|l| l.annual_interest()).sum();
        let ships = u64::from(f.ships.iter().sum::<u32>());
        let naval_upkeep = if ships == 0 {
            Money::ZERO
        } else {
            let cap = s.country_naval_force_limit(tag).unwrap_or_default().max(1);
            let excess = Money::from(ships.saturating_sub(cap))
                * rules.naval_forcelimit_extra_cost_factor
                / Money::from(cap);
            f.navy * (Money::ONE + excess)
        };
        let cost = p.fort
            + s.monthly_state_maintenance(tag).unwrap_or_default()
            + s.colony_maintenance(tag)
            + s.missionary_maintenance(tag)
            + ((f.army + extra) * ratio + naval_upkeep + interest) / Money::from(12);
        (
            p.tax + p.production + trade,
            p.tax,
            p.production,
            trade,
            cost,
        )
    };
    r.numbers = vec![
        ("income", value(income)),
        ("tax", value(tax)),
        ("production", value(production)),
        ("trade", value(trade)),
        ("expense", value(expense)),
        ("net", value(income - expense)),
        ("treasury", value(finances.treasury())),
        ("loans", finances.loans().len() as f64),
    ];
    // The simulation has no inflation field.
    r.text.push(("inflation", "—".into()));
}

/// 按内容栈的覆盖顺序读取节点锚点及内陆标记；忽略缺少合法位置的声明。
pub(crate) fn trade_node_centers(stack: &ContentStack) -> HashMap<String, (u32, bool)> {
    let mut centers = HashMap::new();
    for path in stack
        .list_files("common/tradenodes", "txt", false)
        .unwrap_or_default()
    {
        let Ok(file) = stack.read(path) else { continue };
        // The EU4 adapter preserves non-widget Clausewitz objects as properties.
        let Ok(doc) = parse_gui_bytes(&file.path, &file.bytes) else {
            continue;
        };
        for node in doc.properties {
            let UiValue::Object(fields) = node.value else {
                continue;
            };
            if let Some(field) = fields.iter().find(|f| f.key == "location")
                && let UiValue::Integer(id) = field.value
                && let Ok(id) = u32::try_from(id)
            {
                let inland = fields
                    .iter()
                    .find(|f| f.key == "inland")
                    .is_some_and(|f| matches!(f.value, UiValue::Bool(true)));
                centers.insert(node.key, (id, inland));
            }
        }
    }
    centers
}

fn trade(
    (s, names): (&World, &WorldNames),
    player: &str,
    projection: &TradeProjection,
    locations: &HashMap<String, (u32, bool)>,
) -> Vec<LedgerRow> {
    let mut rows = vec![];
    for (id, node) in s.trade_graph().nodes() {
        let flow = &projection.nodes[id];
        let mut powers = HashMap::<&str, Money>::new();
        for &province in &node.members {
            let Some(tag) = s.province(province).and_then(|p| p.owner.as_deref()) else {
                continue;
            };
            let flat = s
                .province_modifier_breakdown(province, ModifierKey::ProvinceTradePowerValue)
                .unwrap()
                .flat_total;
            let power = s
                .province_modifier_breakdown(province, ModifierKey::ProvinceTradePowerModifier)
                .unwrap()
                .apply((Money::ONE + flat).max(Money::ZERO), Money::ZERO);
            *powers.entry(tag).or_default() += power;
        }
        for (tag, power) in &mut powers {
            *power *= factor(s, tag, ModifierKey::GlobalTradePower);
        }
        let total: Money = powers.values().copied().sum();
        let leader = powers
            .iter()
            .max_by_key(|(tag, p)| (*p, *tag))
            .map_or("", |(tag, _)| *tag);
        let share = powers
            .get(player)
            .copied()
            .unwrap_or_default()
            .checked_div(total)
            .unwrap_or_default();
        let center = locations
            .get(id)
            .map(|(province, _)| province)
            .or_else(|| node.members.first())
            .copied()
            .unwrap_or_default();
        let mut r = LedgerRow::new(leader, names.display_name(s, id), center, 0);
        r.text.push(("leader", names.display_name(s, leader)));
        r.numbers = vec![
            ("value", value(flow.local + flow.incoming)),
            ("local", value(flow.local)),
            ("incoming", value(flow.incoming)),
            ("outgoing", value(flow.outgoing.values().copied().sum())),
            ("power", value(total)),
            ("share", value(share) * 100.),
        ];
        rows.push(r);
    }
    rows
}

use augustus_core::query::{CountryRow, LedgerFlags, LedgerPage, LedgerPageKind, RelationStatus};
pub(crate) fn page_kind(key: &str) -> Option<LedgerPageKind> {
    use LedgerPageKind::*;
    Some(match key {
        "country" => Country,
        "army" => Army,
        "navy" => Navy,
        "economy" => Economy,
        "wars" => Wars,
        "trade" => Trade,
        "relations" => Relations,
        _ => return None,
    })
}
fn government_label(state: &World, names: &WorldNames, tag: &str) -> String {
    if let Some(government) = state.government(tag) {
        let key = format!("{}_name", government.kind);
        return names
            .loaded_text(&key)
            .map_or_else(|| government.kind.clone(), str::to_owned);
    }
    names
        .country_presentation(tag)
        .and_then(|value| value.government.as_deref())
        .map_or_else(String::new, |kind| names.display_name(state, kind))
}

fn remote(world: &OpeningWorld, page: &LedgerPage, revision: u64) -> Page {
    fn flags(f: LedgerFlags) -> i64 {
        i64::from(f.known) + 2 * i64::from(f.neighbor) + 4 * i64::from(f.at_war)
    }
    fn row<T>(world: &OpeningWorld, x: &CountryRow<T>) -> LedgerRow {
        LedgerRow::new(
            &x.tag,
            world.display_name(&x.tag),
            x.province,
            flags(x.flags),
        )
    }
    let rows = match page {
        LedgerPage::Army(xs) => xs
            .iter()
            .map(|x| {
                let mut r = row(world, x);
                r.numbers = vec![
                    (
                        "infantry",
                        x.stats.as_ref().map_or(f64::NAN, |a| a.infantry as f64),
                    ),
                    (
                        "cavalry",
                        x.stats.as_ref().map_or(f64::NAN, |a| a.cavalry as f64),
                    ),
                    (
                        "artillery",
                        x.stats.as_ref().map_or(f64::NAN, |a| a.artillery as f64),
                    ),
                    ("men", x.stats.as_ref().map_or(f64::NAN, |a| a.men as f64)),
                    (
                        "limit",
                        x.stats.as_ref().map_or(f64::NAN, |a| a.limit as f64),
                    ),
                    (
                        "manpower",
                        x.stats.as_ref().map_or(f64::NAN, |a| a.manpower as f64),
                    ),
                    (
                        "capacity",
                        x.stats.as_ref().map_or(f64::NAN, |a| a.capacity as f64),
                    ),
                    (
                        "morale",
                        x.stats
                            .as_ref()
                            .map_or(f64::NAN, |a| a.morale_milli as f64 / 1000.),
                    ),
                    (
                        "discipline",
                        x.stats
                            .as_ref()
                            .map_or(f64::NAN, |a| value(a.discipline_percent)),
                    ),
                ];
                r
            })
            .collect(),
        LedgerPage::Navy(xs) => xs
            .iter()
            .map(|x| {
                let mut r = row(world, x);
                r.numbers = vec![
                    (
                        "heavy",
                        x.stats.as_ref().map_or(f64::NAN, |a| a.heavy as f64),
                    ),
                    (
                        "light",
                        x.stats.as_ref().map_or(f64::NAN, |a| a.light as f64),
                    ),
                    (
                        "galley",
                        x.stats.as_ref().map_or(f64::NAN, |a| a.galley as f64),
                    ),
                    (
                        "transport",
                        x.stats.as_ref().map_or(f64::NAN, |a| a.transport as f64),
                    ),
                    (
                        "ships",
                        x.stats.as_ref().map_or(f64::NAN, |a| a.ships as f64),
                    ),
                    (
                        "limit",
                        x.stats.as_ref().map_or(f64::NAN, |a| a.limit as f64),
                    ),
                    (
                        "sailors",
                        x.stats.as_ref().map_or(f64::NAN, |a| a.sailors as f64),
                    ),
                    (
                        "morale",
                        x.stats
                            .as_ref()
                            .map_or(f64::NAN, |a| value(a.morale_milli) / 1000.),
                    ),
                ];
                r
            })
            .collect(),
        LedgerPage::Economy(xs) => xs
            .iter()
            .map(|x| {
                let mut r = row(world, x);
                r.numbers = vec![
                    (
                        "income",
                        x.stats.as_ref().map_or(f64::NAN, |a| value(a.income)),
                    ),
                    ("tax", x.stats.as_ref().map_or(f64::NAN, |a| value(a.tax))),
                    (
                        "production",
                        x.stats.as_ref().map_or(f64::NAN, |a| value(a.production)),
                    ),
                    (
                        "trade",
                        x.stats.as_ref().map_or(f64::NAN, |a| value(a.trade)),
                    ),
                    (
                        "expense",
                        x.stats.as_ref().map_or(f64::NAN, |a| value(a.expense)),
                    ),
                    ("net", x.stats.as_ref().map_or(f64::NAN, |a| value(a.net))),
                    (
                        "treasury",
                        x.stats.as_ref().map_or(f64::NAN, |a| value(a.treasury)),
                    ),
                    (
                        "loans",
                        x.stats.as_ref().map_or(f64::NAN, |a| a.loans as f64),
                    ),
                    (
                        "inflation",
                        x.stats
                            .as_ref()
                            .map_or(f64::NAN, |a| a.inflation.map_or(f64::NAN, value)),
                    ),
                ];
                r
            })
            .collect(),
        LedgerPage::Country(xs) => xs
            .iter()
            .map(|x| {
                let mut r = row(world, x);
                let a = &x.stats;
                let label = |k: Option<&str>| k.map_or_else(String::new, |k| world.display_name(k));
                r.text = vec![
                    (
                        "government",
                        government_label(world.state(), world.names(), &x.tag),
                    ),
                    ("religion", label(a.religion.as_deref())),
                ];
                r.numbers = vec![
                    ("provinces", a.provinces.into()),
                    ("dev", a.dev.into()),
                    ("tech", a.tech.into()),
                    ("stability", a.stability.into()),
                    ("prestige", a.prestige_milli as f64 / 1000.),
                    ("legitimacy", a.legitimacy_milli as f64 / 1000.),
                    ("score", a.score_milli as f64 / 1000.),
                ];
                r
            })
            .collect(),
        LedgerPage::Relations(xs) => xs
            .iter()
            .map(|x| {
                let mut r = row(world, x);
                let a = &x.stats;
                r.text = vec![(
                    "status",
                    match a.status {
                        RelationStatus::Own => "Self".into(),
                        RelationStatus::Neutral => "—".into(),
                        other => format!("{other:?}"),
                    },
                )];
                r.numbers = vec![
                    ("opinion", a.opinion_milli as f64 / 1000.),
                    ("reputation", value(a.reputation)),
                    ("allies", a.allies.into()),
                    ("subjects", a.subjects.into()),
                ];
                r
            })
            .collect(),
        LedgerPage::Trade(xs) => xs
            .iter()
            .map(|a| {
                let tag = a.leader.as_deref().unwrap_or_default();
                let mut r = LedgerRow::new(
                    tag,
                    world.display_name(&a.id),
                    a.fallback_province,
                    flags(a.flags),
                );
                if !a.complete {
                    return r;
                }
                r.text = vec![("leader", world.display_name(tag))];
                r.numbers = vec![
                    ("value", value(a.value)),
                    ("local", value(a.local)),
                    ("incoming", value(a.incoming)),
                    ("outgoing", value(a.outgoing)),
                    ("power", value(a.power)),
                    ("share", value(a.share_percent)),
                ];
                r
            })
            .collect(),
        LedgerPage::Wars(xs) => xs
            .iter()
            .map(|a| {
                let attacker = world.display_name(&a.attacker);
                let defender = world.display_name(&a.defender);
                let state = world.state();
                let history = state
                    .war(a.war_id)
                    .filter(|war| war.historical_goal().is_some());
                let mut r = LedgerRow::new(
                    &a.attacker,
                    history
                        .and_then(|war| historical_title(state, world.names(), war))
                        .unwrap_or_else(|| format!("{attacker} – {defender}")),
                    history.map_or(a.province, |war| {
                        historical_province(state, war).unwrap_or_default()
                    }),
                    flags(a.flags),
                );
                r.text = vec![
                    ("attacker", attacker),
                    ("defender", defender),
                    ("date", a.date.to_string()),
                ];
                r.numbers = vec![
                    ("score", a.score_milli as f64 / 1000.),
                    ("attack", a.attack.map_or(f64::NAN, |v| v as f64)),
                    ("defense", a.defense.map_or(f64::NAN, |v| v as f64)),
                ];
                r
            })
            .collect(),
    };
    Page { revision, rows }
}

#[cfg(test)]
#[path = "../tests/unit/ledger.rs"]
mod tests;
