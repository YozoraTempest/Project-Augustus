// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet};

use augustus_core::{
    DiplomaticAction, DirtyDomains as D, GameDate, Money, MonthlyBudget, WarRole, World,
    WorldChangeLog,
};

pub(crate) const COUNTRY_DIPLOMATIC_ACTIONS: [(&str, &str, DiplomaticAction); 10] = [
    (
        "can_offer_alliance",
        "offer_alliance_code",
        DiplomaticAction::OfferAlliance,
    ),
    (
        "can_break_alliance",
        "break_alliance_code",
        DiplomaticAction::BreakAlliance,
    ),
    (
        "can_send_improve_relations",
        "send_improve_relations_code",
        DiplomaticAction::SendImproveRelations,
    ),
    (
        "can_recall_diplomat",
        "recall_diplomat_code",
        DiplomaticAction::RecallDiplomat,
    ),
    (
        "can_request_military_access",
        "request_military_access_code",
        DiplomaticAction::RequestMilitaryAccess,
    ),
    (
        "can_cancel_military_access",
        "cancel_military_access_code",
        DiplomaticAction::CancelMilitaryAccess,
    ),
    (
        "can_demand_vassalization",
        "demand_vassalization_code",
        DiplomaticAction::DemandVassalization,
    ),
    (
        "can_release_subject",
        "release_subject_code",
        DiplomaticAction::ReleaseSubject,
    ),
    (
        "can_send_insult",
        "send_insult_code",
        DiplomaticAction::SendInsult,
    ),
    (
        "can_send_scornful_insult",
        "send_scornful_insult_code",
        DiplomaticAction::SendScornfulInsult,
    ),
];

type Fields = BTreeMap<&'static str, Value>;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Value {
    Nil,
    Bool(bool),
    Int(i64),
    Text(String),
    Rows(Vec<Fields>),
}

impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Self::Text(value.to_owned())
    }
}

fn number(value: impl Into<i64>) -> Value {
    Value::Int(value.into())
}

fn text(value: Option<&str>) -> Value {
    value.map_or(Value::Nil, Value::from)
}

fn money(value: Money) -> Value {
    Value::Text(format!("{:.3}", value.round_dp(3)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RefreshPolicy {
    Immediate,
    Throttled(u64),
    MonthOrManual,
}

impl RefreshPolicy {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "immediate" => Self::Immediate,
            "throttled" => Self::Throttled(150),
            "month_or_manual" => Self::MonthOrManual,
            _ => return None,
        })
    }
}

fn idea_effect_rows(effects: &[augustus_core::IdeaEffect]) -> Value {
    Value::Rows(
        effects
            .iter()
            .map(|effect| {
                Fields::from([
                    ("key", Value::from(effect.script_key.as_str())),
                    ("permille", number(effect.permille)),
                ])
            })
            .collect(),
    )
}

fn idea_fields(idea: &augustus_core::Idea) -> Fields {
    Fields::from([
        ("id", Value::from(idea.id.as_str())),
        ("icon", Value::from(idea.icon.as_str())),
        ("effects", idea_effect_rows(&idea.effects)),
    ])
}

fn ideas(world: &World, country: &augustus_core::Country) -> Fields {
    let tag = country.tag();
    let rules = world.idea_rules();
    let project = |id: &str, group: &augustus_core::IdeaGroup, purchased: usize| {
        let next = group
            .ideas
            .get(purchased)
            .and_then(|idea| world.quote_idea(tag, id, &idea.id).ok());
        Fields::from([
            ("id", Value::from(id)),
            ("branch", Value::from(group.branch.id())),
            ("purchased", number(purchased as u32)),
            ("cost", number(next.map_or(rules.cost, |quote| quote.cost))),
            (
                "available",
                next.map_or(Value::Nil, |quote| number(quote.available)),
            ),
            (
                "ideas",
                Value::Rows(group.ideas.iter().map(idea_fields).collect()),
            ),
            ("bonus", idea_effect_rows(&group.bonus.effects)),
        ])
    };
    let selected = country
        .idea_groups()
        .iter()
        .filter_map(|slot| {
            Some(project(
                &slot.group,
                rules.groups.get(&slot.group)?,
                slot.purchased,
            ))
        })
        .collect();
    let candidates = rules
        .groups
        .iter()
        .filter(|(id, _)| world.quote_idea_group(tag, id).is_ok())
        .map(|(id, group)| project(id, group, 0))
        .collect();
    let mut result = Fields::from([
        (
            "slots",
            number(world.idea_group_slots(tag).unwrap_or_default()),
        ),
        ("used", number(country.idea_groups().len() as u32)),
        ("selected", Value::Rows(selected)),
        ("candidates", Value::Rows(candidates)),
    ]);
    if let Some(national) = rules.national.get(tag)
        && let Some((unlocked, ambition)) = world.national_idea_progress(tag)
    {
        result.extend([
            ("national", Value::from(national.id.as_str())),
            ("unlocked", number(unlocked as u32)),
            (
                "purchased",
                number(
                    country
                        .idea_groups()
                        .iter()
                        .map(|slot| slot.purchased as u32)
                        .sum::<u32>(),
                ),
            ),
            ("ambition_active", Value::Bool(ambition)),
            ("ambition", idea_effect_rows(&national.ambition.effects)),
            ("traditions", idea_effect_rows(&national.traditions)),
            (
                "national_ideas",
                Value::Rows(national.ideas.iter().map(idea_fields).collect()),
            ),
        ]);
    }
    result
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SliceKind {
    Clock,
    Finances,
    Economy,
    Technology,
    Ideas,
    Politics,
    Manpower,
    DiplomacyCountry,
    DiplomacyWars,
    DiplomacyPeace,
    ProvinceCore,
    ProvincePolitics,
    LedgerCountries,
    LedgerProvinces,
}

impl SliceKind {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "clock" => Self::Clock,
            "finances" => Self::Finances,
            "economy" => Self::Economy,
            "technology" => Self::Technology,
            "ideas" => Self::Ideas,
            "politics" => Self::Politics,
            "manpower" => Self::Manpower,
            "diplomacy.country" => Self::DiplomacyCountry,
            "diplomacy.wars" => Self::DiplomacyWars,
            "diplomacy.peace" => Self::DiplomacyPeace,
            "province.core" => Self::ProvinceCore,
            "province.politics" => Self::ProvincePolitics,
            "ledger.countries" => Self::LedgerCountries,
            "ledger.provinces" => Self::LedgerProvinces,
            _ => return None,
        })
    }

    fn accepts(self, scope: &SliceScope) -> bool {
        match self {
            Self::Clock | Self::LedgerCountries | Self::LedgerProvinces => {
                *scope == SliceScope::Root
            }
            Self::Finances
            | Self::Economy
            | Self::Ideas
            | Self::Technology
            | Self::Politics
            | Self::Manpower
            | Self::DiplomacyCountry => {
                matches!(scope, SliceScope::Player | SliceScope::Country(_))
            }
            Self::DiplomacyWars => *scope == SliceScope::Player,
            Self::DiplomacyPeace => matches!(scope, SliceScope::Country(_)),
            Self::ProvinceCore | Self::ProvincePolitics => matches!(scope, SliceScope::Province(_)),
        }
    }

    fn domains(self) -> D {
        match self {
            Self::Clock => D::CLOCK,
            Self::Finances | Self::Economy => {
                D::TREASURY
                    | D::TRADE
                    | D::MODIFIERS
                    | D::DIPLOMACY
                    | D::MILITARY
                    | D::MANPOWER
                    | D::MAP_CONTROL
                    | D::PROVINCE_ECO
            }
            Self::Ideas | Self::Technology => D::MONARCH_PWR | D::MODIFIERS,
            Self::Politics => D::MONARCH_PWR | D::MODIFIERS | D::PROVINCE_ECO,
            Self::Manpower => D::MANPOWER | D::MAP_CONTROL | D::PROVINCE_ECO,
            Self::DiplomacyCountry => D::DIPLOMACY | D::MILITARY | D::PROVINCE_ECO | D::MAP_CONTROL,
            Self::DiplomacyWars | Self::DiplomacyPeace => {
                D::DIPLOMACY | D::MILITARY | D::MAP_CONTROL | D::PROVINCE_ECO
            }
            Self::ProvinceCore => {
                D::PROVINCE_ECO | D::CONSTRUCTION | D::MILITARY | D::MAP_CONTROL | D::MODIFIERS
            }
            Self::ProvincePolitics => {
                D::PROVINCE_ECO | D::MONARCH_PWR | D::DIPLOMACY | D::MODIFIERS | D::TREASURY
            }
            Self::LedgerCountries => D::TREASURY | D::PROVINCE_ECO | D::MONARCH_PWR,
            Self::LedgerProvinces => D::PROVINCE_ECO | D::MAP_CONTROL,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SliceScope {
    Root,
    Player,
    Country(String),
    Province(u32),
}

impl SliceScope {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "root" => Some(Self::Root),
            "player" => Some(Self::Player),
            _ => match value.split_once(':')? {
                ("country", tag) if !tag.is_empty() => Some(Self::Country(tag.to_owned())),
                ("province", id) => Some(Self::Province(id.parse().ok()?)),
                _ => None,
            },
        }
    }

    fn country<'a>(&'a self, player: Option<&'a str>) -> Option<&'a str> {
        match self {
            Self::Player => player,
            Self::Country(tag) => Some(tag),
            _ => None,
        }
    }
}

pub(crate) struct View<'a> {
    pub world: Option<&'a World>,
    pub player: Option<&'a str>,
    pub date: GameDate,
    pub paused: bool,
    pub speed: u32,
    pub started: bool,
    pub manual_advance_revision: Option<u64>,
    pub province_name: &'a dyn Fn(u32) -> String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct VirtualQuery {
    pub sort_by: String,
    pub ascending: bool,
    pub filter_text: String,
    pub start: usize,
    pub count: usize,
    pub target: Option<String>,
    pub war_id: Option<u32>,
    pub offer: bool,
    pub summary_only: bool,
}

impl Default for VirtualQuery {
    fn default() -> Self {
        Self {
            sort_by: String::new(),
            ascending: true,
            filter_text: String::new(),
            start: 0,
            count: 30,
            target: None,
            war_id: None,
            offer: false,
            summary_only: false,
        }
    }
}

struct Subscription {
    scope: SliceScope,
    kind: SliceKind,
    policy: RefreshPolicy,
    query: VirtualQuery,
    active: bool,
    force_full: bool,
    manual: bool,
    month_pending: bool,
    last_projected: Option<u64>,
    // Canonical field values also serve as collision-free fingerprints of the emitted values.
    fields: Fields,
}

impl Subscription {
    fn affected(
        &self,
        view: &View<'_>,
        change: &WorldChangeLog,
        last_date: Option<GameDate>,
    ) -> bool {
        let domains = self.kind.domains();
        if self.kind == SliceKind::Technology
            && change.domains.intersects(D::CLOCK)
            && last_date.is_none_or(|date| date.year() != view.date.year())
        {
            return true;
        }
        if self.kind == SliceKind::ProvincePolitics
            && change.domains.intersects(D::CLOCK)
            && let SliceScope::Province(id) = self.scope
            && let Some(province) = view.world.and_then(|world| world.province(id))
            && (province.coring.is_some()
                || province.conversion.is_some()
                || province.autonomy_changed_until.is_some_and(|until| {
                    until <= view.date && last_date.is_none_or(|date| date < until)
                }))
        {
            return true;
        }
        if self.kind == SliceKind::DiplomacyCountry
            && !self.query.summary_only
            && change.domains.intersects(D::CLOCK)
            && let Some(world) = view.world
            && let Some(tag) = self.scope.country(view.player)
        {
            let expired = |other: &str| {
                world
                    .diplomacy()
                    .alliance_cooldown_until(tag, other)
                    .is_some_and(|until| {
                        until <= view.date && last_date.is_none_or(|date| date < until)
                    })
            };
            if self.query.target.as_deref().map_or_else(
                || world.countries().keys().any(|other| expired(other)),
                expired,
            ) {
                return true;
            }
        }
        if !change.domains.intersects(domains) {
            return false;
        }
        match self.kind {
            SliceKind::DiplomacyCountry if self.query.summary_only => {
                return change.domains.intersects(D::DIPLOMACY)
                    && self.scope.country(view.player).is_some_and(|tag| {
                        change.countries.is_empty() || change.countries.contains(tag)
                    });
            }
            SliceKind::DiplomacyCountry if let Some(target) = &self.query.target => {
                return change.countries.is_empty()
                    || change.countries.contains(target)
                    || self
                        .scope
                        .country(view.player)
                        .is_some_and(|tag| change.countries.contains(tag))
                    || change.domains.intersects(D::MAP_CONTROL);
            }
            SliceKind::DiplomacyCountry | SliceKind::DiplomacyWars | SliceKind::DiplomacyPeace => {
                return true;
            }
            _ => {}
        }
        match &self.scope {
            SliceScope::Root => true,
            scope @ (SliceScope::Player | SliceScope::Country(_)) => {
                scope.country(view.player).is_some_and(|tag| {
                    change.countries.is_empty()
                        || change.countries.contains(tag)
                        || (matches!(self.kind, SliceKind::Finances | SliceKind::Economy)
                            && view.world.is_some_and(|world| {
                                // Merchant orders can change receipts anywhere downstream.
                                // Other armies can change supply where this country reinforces.
                                change
                                    .domains
                                    .intersects(D::TRADE | D::MILITARY | D::MAP_CONTROL)
                                    || change.countries.iter().any(|country| {
                                        world
                                            .diplomacy()
                                            .subject(country)
                                            .is_some_and(|tie| tie.overlord == tag)
                                            || world
                                                .diplomacy()
                                                .subject(tag)
                                                .is_some_and(|tie| tie.overlord == *country)
                                    })
                            }))
                })
            }
            SliceScope::Province(id) => {
                let owner_domains = match self.kind {
                    SliceKind::ProvinceCore => D::MODIFIERS,
                    SliceKind::ProvincePolitics => {
                        D::MONARCH_PWR | D::DIPLOMACY | D::MODIFIERS | D::TREASURY
                    }
                    _ => D::EMPTY,
                };
                change.provinces.contains(id)
                    || (change.domains.intersects(owner_domains)
                        && view
                            .world
                            .and_then(|world| world.province(*id))
                            .and_then(|province| province.owner.as_deref())
                            .is_some_and(|tag| change.countries.contains(tag)))
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct UiSubscriptionEngine {
    subscriptions: BTreeMap<String, Subscription>,
    pending: BTreeSet<String>,
    revision: u64,
    core_revision: u64,
    last_delivered: Option<u64>,
    player: Option<String>,
    last_date: Option<GameDate>,
    last_frame: Option<u64>,
    active: usize,
    total_projections: u64,
    skipped_unchanged_fields: u64,
    throttled_skips: u64,
    country_index: Option<LedgerIndex>,
    province_index: Option<LedgerIndex>,
}

#[derive(Debug, Default)]
pub(crate) struct PatchBatch {
    revision: u64,
    patches: BTreeMap<String, Fields>,
    projected_slices: usize,
    #[cfg(test)]
    budget_forecasts: usize,
}

#[derive(Debug)]
pub(crate) struct Stats {
    revision: u64,
    active_subscriptions: usize,
    inactive_subscriptions: usize,
    total_projections: u64,
    skipped_unchanged_fields: u64,
    throttled_skips: u64,
}

impl UiSubscriptionEngine {
    pub(crate) fn subscribe_slice(
        &mut self,
        id: String,
        scope: SliceScope,
        kind: SliceKind,
        policy: RefreshPolicy,
        query: VirtualQuery,
    ) -> bool {
        if id.is_empty() || self.subscriptions.contains_key(&id) || !kind.accepts(&scope) {
            return false;
        }
        self.pending.insert(id.clone());
        self.active += 1;
        self.subscriptions.insert(
            id,
            Subscription {
                scope,
                kind,
                policy,
                query,
                active: true,
                force_full: true,
                manual: false,
                month_pending: false,
                last_projected: None,
                fields: Fields::new(),
            },
        );
        true
    }

    pub(crate) fn set_subscription_active(&mut self, id: &str, active: bool) {
        if let Some(sub) = self
            .subscriptions
            .get_mut(id)
            .filter(|sub| sub.active != active)
        {
            sub.active = active;
            if active {
                self.active += 1;
                sub.force_full = true;
                self.pending.insert(id.to_owned());
            } else {
                self.active -= 1;
                self.pending.remove(id);
            }
        }
    }

    pub(crate) fn rebind_subscription(
        &mut self,
        id: &str,
        scope: SliceScope,
        query: VirtualQuery,
    ) -> bool {
        let Some(sub) = self
            .subscriptions
            .get_mut(id)
            .filter(|sub| sub.kind.accepts(&scope))
        else {
            return false;
        };
        sub.scope = scope;
        sub.query = query;
        sub.manual = true;
        if sub.active {
            self.pending.insert(id.to_owned());
        }
        true
    }

    pub(crate) fn unsubscribe_slice(&mut self, id: &str) {
        if self.subscriptions.remove(id).is_some_and(|sub| sub.active) {
            self.active -= 1;
        }
        self.pending.remove(id);
    }

    pub(crate) fn has_unobserved_changes(&self, core_revision: u64) -> bool {
        core_revision != self.core_revision
    }

    pub(crate) fn revision(&self, core_revision: u64) -> u64 {
        self.revision + core_revision.saturating_sub(self.core_revision)
    }

    pub(crate) fn reset_world(&mut self, old_revision: u64, new_revision: u64) {
        self.revision = old_revision + 1;
        self.core_revision = new_revision;
        self.last_date = None;
        self.country_index = None;
        self.province_index = None;
        self.refresh_active();
    }

    fn refresh_active(&mut self) {
        for (id, sub) in &mut self.subscriptions {
            if sub.active {
                sub.force_full = true;
                self.pending.insert(id.clone());
            }
        }
    }

    pub(crate) fn observe(&mut self, view: &View<'_>, change: WorldChangeLog) {
        if change.revision == self.core_revision {
            return;
        }
        let step = view
            .manual_advance_revision
            .is_some_and(|revision| revision > self.core_revision);
        self.revision = self.revision(change.revision);
        self.core_revision = change.revision;
        self.observe_player(view.player);
        if change
            .domains
            .intersects(SliceKind::LedgerCountries.domains())
        {
            self.country_index = None;
        }
        if change
            .domains
            .intersects(SliceKind::LedgerProvinces.domains())
        {
            self.province_index = None;
        }
        for (id, sub) in &mut self.subscriptions {
            if sub.active {
                let affected = sub.affected(view, &change, self.last_date);
                if affected {
                    self.pending.insert(id.clone());
                }
                if self.pending.contains(id) {
                    // Both events release earlier pending work as well as new changes.
                    sub.month_pending |= change.month_ticked;
                    sub.manual |= step;
                }
            }
        }
        self.last_date = Some(view.date);
    }

    fn observe_player(&mut self, player: Option<&str>) {
        if self.player.as_deref() == player {
            return;
        }
        self.player = player.map(str::to_owned);
        for (id, sub) in &mut self.subscriptions {
            if sub.active
                && (sub.scope == SliceScope::Player
                    || matches!(
                        sub.kind,
                        SliceKind::ProvincePolitics | SliceKind::DiplomacyPeace
                    ))
            {
                sub.manual = true;
                self.pending.insert(id.clone());
            }
        }
    }

    pub(crate) fn clock_changed(&mut self) {
        self.revision += 1;
        self.pending.extend(
            self.subscriptions
                .iter()
                .filter(|(_, sub)| sub.active && sub.kind == SliceKind::Clock)
                .map(|(id, _)| id.clone()),
        );
    }

    pub(crate) fn poll_ui_patches(
        &mut self,
        view: &View<'_>,
        since_rev: Option<u64>,
        now_msec: u64,
        frame: u64,
    ) -> Option<PatchBatch> {
        if self.last_frame == Some(frame) {
            return None;
        }
        self.last_frame = Some(frame);
        self.observe_player(view.player);
        if self.last_delivered.is_some() && since_rev != self.last_delivered && self.active > 0 {
            self.refresh_active();
        }
        if since_rev == Some(self.revision) && self.pending.is_empty() {
            return None;
        }
        let mut batch = PatchBatch {
            revision: self.revision,
            ..PatchBatch::default()
        };
        let (country_index, province_index) = (&mut self.country_index, &mut self.province_index);
        // Finance and Economy read the same immutable world for this poll.
        let mut budgets = BTreeMap::new();
        self.pending.retain(|id| {
            let sub = self.subscriptions.get_mut(id).unwrap();
            let limited = !sub.force_full
                && !sub.manual
                && !view.paused
                && match sub.policy {
                    RefreshPolicy::Immediate => false,
                    RefreshPolicy::Throttled(ms) => sub
                        .last_projected
                        .is_some_and(|last| now_msec.saturating_sub(last) < ms),
                    RefreshPolicy::MonthOrManual => !sub.month_pending,
                };
            if limited {
                self.throttled_skips += 1;
                return true;
            }
            let fields = match sub.kind {
                SliceKind::LedgerCountries => {
                    virtual_page(view, sub.kind, &sub.query, country_index).into_fields()
                }
                SliceKind::LedgerProvinces => {
                    virtual_page(view, sub.kind, &sub.query, province_index).into_fields()
                }
                _ => project(view, sub.kind, &sub.scope, &sub.query, &mut budgets),
            };
            let mut patch = Fields::new();
            for (&key, value) in &fields {
                if sub.force_full || sub.fields.get(key) != Some(value) {
                    patch.insert(key, value.clone());
                } else {
                    self.skipped_unchanged_fields += 1;
                }
            }
            for &key in sub.fields.keys().filter(|key| !fields.contains_key(*key)) {
                patch.insert(key, Value::Nil);
            }
            if !patch.is_empty() || sub.force_full {
                batch.patches.insert(id.clone(), patch);
            }
            sub.fields = fields;
            sub.force_full = false;
            sub.manual = false;
            sub.month_pending = false;
            sub.last_projected = Some(now_msec);
            batch.projected_slices += 1;
            false
        });
        #[cfg(test)]
        {
            batch.budget_forecasts = budgets.len();
        }
        self.total_projections += batch.projected_slices as u64;
        self.last_delivered = Some(self.revision);
        if since_rev == Some(self.revision) && batch.projected_slices == 0 {
            return None;
        }
        Some(batch)
    }

    pub(crate) fn query_virtual_slice(
        &mut self,
        view: &View<'_>,
        slice: SliceKind,
        query: &VirtualQuery,
    ) -> Option<VirtualPage> {
        let index = match slice {
            SliceKind::LedgerCountries => &mut self.country_index,
            SliceKind::LedgerProvinces => &mut self.province_index,
            _ => return None,
        };
        Some(virtual_page(view, slice, query, index))
    }

    pub(crate) fn ui_bridge_stats(&self, core_revision: u64) -> Stats {
        Stats {
            revision: self.revision(core_revision),
            active_subscriptions: self.active,
            inactive_subscriptions: self.subscriptions.len() - self.active,
            total_projections: self.total_projections,
            skipped_unchanged_fields: self.skipped_unchanged_fields,
            throttled_skips: self.throttled_skips,
        }
    }
}

fn project<'a>(
    view: &View<'a>,
    kind: SliceKind,
    scope: &SliceScope,
    query: &VirtualQuery,
    budgets: &mut BTreeMap<&'a str, MonthlyBudget>,
) -> Fields {
    if kind == SliceKind::Clock {
        return Fields::from([
            ("date", Value::Text(view.date.to_string())),
            ("paused", Value::Bool(view.paused)),
            ("speed", number(view.speed)),
            (
                "is_month_tick",
                Value::Bool(view.started && view.date.day() == 1),
            ),
            ("player_tag", text(view.player)),
            ("is_started", Value::Bool(view.started)),
        ]);
    }
    let Some(world) = view.world else {
        return Fields::new();
    };
    if let SliceScope::Province(id) = scope {
        return province_fields(view, world, *id, kind);
    }
    let Some(tag) = scope.country(view.player) else {
        return Fields::new();
    };
    let Some(country) = world.country(tag) else {
        return Fields::new();
    };
    match kind {
        SliceKind::Finances | SliceKind::Economy => {
            let budget = budgets.entry(country.tag()).or_insert_with(|| {
                world
                    .forecast_country_monthly_budget(tag, view.date)
                    .unwrap()
            });
            finances(world, tag, view.date, kind, budget)
        }
        SliceKind::DiplomacyCountry => {
            diplomacy_country(world, tag, view.date, view.province_name, query)
        }
        SliceKind::DiplomacyWars => diplomacy_wars(world, tag, view.date),
        SliceKind::DiplomacyPeace => {
            diplomacy_peace(world, view.player.unwrap_or(tag), tag, view.date, query)
        }
        SliceKind::Ideas => ideas(world, country),
        SliceKind::Technology => {
            let rows = augustus_core::TECHNOLOGY_BRANCHES
                .into_iter()
                .map(|branch| {
                    let mut row = Fields::from([
                        ("branch", Value::from(branch.id())),
                        (
                            "current_level",
                            country.technology_level(branch).map_or(Value::Nil, number),
                        ),
                    ]);
                    match world.quote_technology(tag, branch, view.date) {
                        Ok(quote) => row.extend([
                            ("next_level", number(quote.next_level)),
                            ("historical_year", number(quote.historical_year)),
                            ("base_cost", number(quote.base_cost)),
                            ("ahead_years", number(quote.ahead_years)),
                            ("ahead_cost", number(quote.ahead_cost)),
                            ("time_cost", number(quote.time_cost)),
                            ("cost", number(quote.cost)),
                            ("available", number(quote.available)),
                            ("shortfall", number(quote.shortfall())),
                        ]),
                        Err(error) => {
                            row.insert("error", Value::from(error.error_code()));
                        }
                    }
                    if branch == augustus_core::MonarchPowerKind::Adm {
                        row.insert(
                            "idea_slots",
                            world.idea_group_slots(tag).map_or(Value::Nil, number),
                        );
                    }
                    row
                })
                .collect();
            Fields::from([("rows", Value::Rows(rows))])
        }
        SliceKind::Politics => {
            let rules = world.politics_rules();
            let skills = country
                .monarch
                .as_ref()
                .map_or([rules.fallback_ruler_skill; 3], |ruler| {
                    [ruler.adm, ruler.dip, ruler.mil]
                });
            let power = &country.monarch_power;
            let boost = world.quote_stability(tag).ok();
            let missionaries = world.missionaries(tag);
            Fields::from([
                (
                    "missionary_capacity",
                    missionaries.map_or(Value::Nil, |(capacity, _)| number(capacity)),
                ),
                (
                    "missionary_used",
                    missionaries.map_or(Value::Nil, |(_, used)| number(used)),
                ),
                (
                    "religious_unity_permille",
                    world
                        .religious_unity_permille(tag)
                        .map_or(Value::Nil, number),
                ),
                ("adm", number(power.adm)),
                ("dip", number(power.dip)),
                ("mil", number(power.mil)),
                (
                    "adm_gain",
                    number(rules.base_monthly_power.saturating_add(skills[0])),
                ),
                (
                    "dip_gain",
                    number(rules.base_monthly_power.saturating_add(skills[1])),
                ),
                (
                    "mil_gain",
                    number(rules.base_monthly_power.saturating_add(skills[2])),
                ),
                ("power_cap", number(power.cap)),
                ("stability", number(country.stability)),
                ("boost_stability_cost", boost.map_or(Value::Nil, number)),
                (
                    "can_boost_stability",
                    Value::Bool(boost.is_some_and(|cost| power.adm >= cost)),
                ),
                (
                    "overextension_permille",
                    world
                        .country_overextension_permille(tag)
                        .map_or(Value::Nil, number),
                ),
            ])
        }
        SliceKind::Manpower => {
            let summary = world.country_manpower(tag).unwrap();
            Fields::from([
                ("available", number(summary.available as i64)),
                ("capacity", number(summary.capacity as i64)),
                ("monthly_recovery", number(summary.monthly_recovery as i64)),
            ])
        }
        _ => unreachable!("validated slice scope"),
    }
}

fn diplomacy_country(
    world: &World,
    tag: &str,
    date: GameDate,
    province_name: &dyn Fn(u32) -> String,
    query: &VirtualQuery,
) -> Fields {
    use augustus_core::DiplomatTask;
    let diplomacy = world.diplomacy();
    let pool = diplomacy.diplomat_pool(tag);
    let mut claim_targets = BTreeMap::<&str, Vec<Fields>>::new();
    let available = pool
        .tasks()
        .iter()
        .filter(|task| {
            matches!(task, DiplomatTask::Idle)
                || matches!(task, DiplomatTask::Returning { arrives_on } if *arrives_on <= date)
        })
        .count();
    if !query.summary_only && available > 0 {
        let neighbors: BTreeSet<_> = world
            .owned_land_provinces(tag)
            .filter_map(|id| world.land_neighbors(id))
            .flat_map(|neighbors| neighbors.keys().copied())
            .collect();
        for id in neighbors {
            let Some(province) = world.province(id) else {
                continue;
            };
            if let Some(other) = province.owner.as_deref()
                && query.target.as_deref().is_none_or(|target| target == other)
                && world.quote_claim(tag, other, id, date).is_ok()
            {
                claim_targets.entry(other).or_default().push(Fields::from([
                    ("id", number(id)),
                    ("name", Value::Text(province_name(id))),
                    (
                        "development",
                        number(province.development.total().unwrap_or_default() as i64),
                    ),
                ]));
            }
        }
    }
    let claims = (!query.summary_only)
        .then(|| diplomacy.claims(tag))
        .flatten()
        .into_iter()
        .flatten()
        .copied()
        .filter(|&id| world.province(id).is_some())
        .map(|id| Fields::from([("id", number(id))]))
        .collect::<Vec<_>>();
    let mut relations = Vec::new();
    let others = query
        .target
        .as_deref()
        .filter(|_| !query.summary_only)
        .and_then(|target| world.countries().get_key_value(target))
        .map(|(tag, _)| tag);
    let all = (!query.summary_only && query.target.is_none()).then(|| world.countries().keys());
    for other in others
        .into_iter()
        .chain(all.into_iter().flatten())
        .filter(|other| other.as_str() != tag)
    {
        let allied = diplomacy.allied(tag, other);
        let subject = diplomacy
            .subject(other)
            .is_some_and(|relation| relation.overlord == tag);
        let overlord = diplomacy
            .subject(tag)
            .is_some_and(|relation| relation.overlord == *other);
        let access = diplomacy.has_military_access(tag, other);
        let truce = world
            .truce_between(tag, other)
            .map(|truce| truce.until().to_string());
        let opinion = world.opinion_milli(tag, other).unwrap_or_default();
        let ae = diplomacy.aggressive_expansion_milli(tag, other);
        let coalition = diplomacy
            .coalition_members(other)
            .is_some_and(|members| members.contains(tag));
        let mut relation = Fields::from([
            ("key", Value::from(other.as_str())),
            ("tag", Value::from(other.as_str())),
            ("name", Value::Text(other.clone())),
            ("opinion", number(i64::from(opinion) / 1000)),
            ("opinion_milli", number(i64::from(opinion))),
            ("allied", Value::Bool(allied)),
            ("subject", Value::Bool(subject)),
            ("overlord", Value::Bool(overlord)),
            ("military_access", Value::Bool(access)),
            ("at_war", Value::Bool(world.at_war(tag, other))),
            ("war_allies", Value::Bool(world.war_allies(tag, other))),
            ("truce_until", truce.map_or(Value::Nil, Value::Text)),
            ("aggressive_expansion", number(i64::from(ae) / 1000)),
            ("coalition_member", Value::Bool(coalition)),
            ("claims", Value::Rows(claims.clone())),
            (
                "claim_targets",
                Value::Rows(claim_targets.remove(other.as_str()).unwrap_or_default()),
            ),
            (
                "vassalize_allowed",
                Value::Bool(
                    world
                        .quote_diplomatic_action(
                            tag,
                            other,
                            DiplomaticAction::DemandVassalization,
                            date,
                        )
                        .allowed,
                ),
            ),
        ]);
        for (allowed, code, action) in COUNTRY_DIPLOMATIC_ACTIONS {
            let alias = match action {
                DiplomaticAction::OfferAlliance => Some("offer_alliance_allowed"),
                DiplomaticAction::RequestMilitaryAccess => Some("access_allowed"),
                DiplomaticAction::SendImproveRelations => Some("improve_allowed"),
                _ => None,
            };
            if query.target.is_none() && alias.is_none() {
                continue;
            }
            let quote = world.quote_diplomatic_action(tag, other, action, date);
            if action == DiplomaticAction::OfferAlliance {
                relation.insert("offer_alliance_accepted", Value::Bool(quote.accepted));
            }
            if let Some(alias) = alias {
                relation.insert(alias, Value::Bool(quote.allowed));
            }
            if query.target.is_some() {
                relation.insert(allowed, Value::Bool(quote.allowed));
                if let Some(key) = match action {
                    DiplomaticAction::OfferAlliance => Some("offer_alliance_accepted"),
                    DiplomaticAction::RequestMilitaryAccess => {
                        Some("request_military_access_accepted")
                    }
                    DiplomaticAction::DemandVassalization => Some("demand_vassalization_accepted"),
                    _ => None,
                } {
                    relation.insert(key, Value::Bool(quote.accepted));
                }
                if let Some(code_value) = quote.error_code {
                    relation.insert(code, Value::from(code_value));
                }
            }
        }
        if query.target.is_some() {
            let improving = pool.tasks().iter().any(|task| {
                matches!(task, DiplomatTask::ImprovingRelations { target } if target == other)
            });
            let join = world.quote_join_coalition(tag, other, date);
            let can_claim = available > 0
                && matches!(relation.get("claim_targets"), Some(Value::Rows(rows)) if !rows.is_empty());
            relation.extend([
                ("can_join_coalition", Value::Bool(join.is_ok())),
                (
                    "join_coalition_code",
                    join.err()
                        .map_or(Value::Nil, |error| Value::from(error.error_code())),
                ),
                ("can_leave_coalition", Value::Bool(coalition)),
                ("can_fabricate_claim", Value::Bool(can_claim)),
                ("is_allied", Value::Bool(allied)),
                ("has_military_access", Value::Bool(access)),
                ("is_improving_relations", Value::Bool(improving)),
            ]);
        }
        relations.push(relation);
    }
    let tasks = pool
        .tasks()
        .iter()
        .map(|task| {
            Fields::from([
                (
                    "kind",
                    Value::Text(
                        match task {
                            DiplomatTask::Idle => "idle",
                            DiplomatTask::Returning { .. } => "returning",
                            DiplomatTask::ImprovingRelations { .. } => "improving_relations",
                            DiplomatTask::FabricatingClaim { .. } => "fabricating_claim",
                        }
                        .to_owned(),
                    ),
                ),
                (
                    "target",
                    Value::Text(match task {
                        DiplomatTask::ImprovingRelations { target } => target.clone(),
                        DiplomatTask::FabricatingClaim { target_country, .. } => {
                            target_country.clone()
                        }
                        _ => String::new(),
                    }),
                ),
            ])
        })
        .collect();
    Fields::from([
        ("tag", Value::from(tag)),
        ("relations", Value::Rows(relations)),
        ("diplomats", Value::Rows(tasks)),
        ("diplomats_total", number(pool.tasks().len() as i64)),
        ("diplomats_available", number(available as i64)),
        (
            "relation_slots",
            number(diplomacy.used_relation_slots(tag) as i64),
        ),
        (
            "relation_slots_base",
            number(augustus_core::BASE_RELATION_SLOTS as i64),
        ),
        (
            "relation_slot_penalty",
            number(i64::from(diplomacy.relation_slot_penalty(tag))),
        ),
    ])
}

fn diplomacy_wars(world: &World, tag: &str, date: GameDate) -> Fields {
    use augustus_core::WarSide;
    let wars = world
        .wars_of(tag)
        .map(|war| {
            let score = world.war_score(tag, war.id());
            let participants = |side: WarSide| {
                Value::Rows(
                    war.participants(side)
                        .keys()
                        .map(|country| {
                            Fields::from([
                                ("key", Value::from(country.as_str())),
                                ("tag", Value::from(country.as_str())),
                                ("name", Value::from(country.as_str())),
                            ])
                        })
                        .collect(),
                )
            };
            Fields::from([
                ("key", number(i64::from(war.id()))),
                ("id", number(i64::from(war.id()))),
                ("attacker", Value::from(war.attacker())),
                ("defender", Value::from(war.defender())),
                (
                    "casus_belli",
                    Value::Text(format!("{:?}", war.casus_belli())),
                ),
                ("is_coalition", Value::Bool(war.is_coalition_war())),
                (
                    "score",
                    score.map_or(Value::Nil, |score| number(score.total_milli)),
                ),
                ("attackers", participants(WarSide::Attacker)),
                ("defenders", participants(WarSide::Defender)),
            ])
        })
        .collect();
    Fields::from([
        ("wars", Value::Rows(wars)),
        ("date", Value::Text(date.to_string())),
    ])
}

fn diplomacy_peace(
    world: &World,
    offerer: &str,
    target: &str,
    date: GameDate,
    query: &VirtualQuery,
) -> Fields {
    let war = match query.war_id {
        Some(id) => world.war(id).filter(|war| {
            war.side_of(offerer)
                .is_some_and(|side| war.side_of(target) == Some(side.opposite()))
        }),
        None => world.war_between(offerer, target),
    };
    if query.summary_only {
        let status = war
            .ok_or_else(|| augustus_core::TreatyError::from(augustus_core::PeaceError::NotAtWar))
            .and_then(|war| world.check_peace_dispatch_in_war(war.id(), offerer, target, date));
        return Fields::from([
            ("target", Value::from(target)),
            ("war_id", war.map_or(Value::Nil, |war| number(war.id()))),
            ("offer", Value::Bool(query.offer)),
            ("state_revision", number(world.change_log().revision as i64)),
            ("can_send", Value::Bool(status.is_ok())),
            (
                "error_code",
                status
                    .as_ref()
                    .err()
                    .map_or(Value::Nil, |err| Value::from(err.error_code())),
            ),
        ]);
    }
    let mut fields = Fields::from([
        ("target", Value::from(target)),
        ("offerer", Value::from(offerer)),
        ("date", Value::Text(date.to_string())),
        ("war_id", Value::Nil),
        ("is_separate_peace", Value::Bool(false)),
        ("provinces", Value::Rows(Vec::new())),
        ("annul_alliances", Value::Rows(Vec::new())),
        ("return_cores", Value::Rows(Vec::new())),
        ("coalition_risk", Value::Rows(Vec::new())),
        ("ae_impacts", Value::Rows(Vec::new())),
        ("white_peace_accepted", Value::Bool(false)),
        ("white_peace_reason", Value::Text(String::new())),
        ("subject_locked", Value::Bool(false)),
    ]);
    let Some(war) = war else { return fields };
    let Some(side) = war.side_of(offerer) else {
        return fields;
    };
    let opposing_side = side.opposite();
    let separate = war.leader(side) != offerer || war.leader(opposing_side) != target;
    let subject_locked =
        [(side, offerer), (opposing_side, target)]
            .iter()
            .any(|(side, country)| {
                war.participants(*side)
                    .get(*country)
                    .is_some_and(|p| p.role == WarRole::Subject)
            });
    fields.insert("war_id", number(war.id()));
    fields.insert("is_separate_peace", Value::Bool(separate));
    fields.insert("subject_locked", Value::Bool(subject_locked));
    let Ok(view) = world.peace_negotiation_sheet(war.id(), offerer, target, query.offer, date)
    else {
        return fields;
    };
    let score = view.sheet.score;
    let quote = view.sheet.white_peace;
    fields.insert("score", number(score.total_milli));
    fields.insert("battle_score", number(score.battle_milli));
    fields.insert("occupation_score", number(score.occupation_milli));
    fields.insert("white_peace_accepted", Value::Bool(quote.accepted));
    fields.insert("white_peace_reason", Value::Text(quote.reason));
    fields.insert(
        "coalition_risk",
        Value::Rows(
            quote
                .coalition_risk_countries
                .iter()
                .map(|tag| Fields::from([("tag", Value::from(tag.as_str()))]))
                .collect(),
        ),
    );
    fields.insert(
        "ae_impacts",
        Value::Rows(
            quote
                .ae_impacts
                .iter()
                .map(|(tag, &amount)| {
                    Fields::from([
                        ("tag", Value::from(tag.as_str())),
                        ("amount_milli", number(amount)),
                    ])
                })
                .collect(),
        ),
    );
    let mut core_targets = BTreeMap::<u32, Vec<Fields>>::new();
    fields.insert(
        "return_cores",
        Value::Rows(
            view.return_cores
                .iter()
                .map(|(id, tag, cost)| {
                    let mut row = Fields::from([
                        ("tag", Value::from(tag.as_str())),
                        ("name", Value::from(tag.as_str())),
                    ]);
                    core_targets.entry(*id).or_default().push(row.clone());
                    row.insert("key", Value::Text(format!("{id}|{tag}")));
                    row.insert("province", number(*id));
                    row.insert("cost_milli", number(*cost));
                    row
                })
                .collect(),
        ),
    );
    fields.insert(
        "provinces",
        Value::Rows(
            view.sheet
                .provinces
                .iter()
                .map(|demand| {
                    let id = demand.province;
                    Fields::from([
                        ("key", number(id)),
                        ("id", number(id)),
                        ("development", number(demand.development as i64)),
                        ("cost_milli", number(demand.cost_milli)),
                        ("capital", Value::Bool(demand.capital)),
                        ("controlled", Value::Bool(demand.controlled_by_offerer)),
                        (
                            "return_core_targets",
                            Value::Rows(core_targets.remove(&id).unwrap_or_default()),
                        ),
                    ])
                })
                .collect(),
        ),
    );
    fields.insert(
        "annul_alliances",
        Value::Rows(
            view.annul_alliances
                .iter()
                .map(|(tag, cost)| {
                    Fields::from([
                        ("key", Value::from(tag.as_str())),
                        ("tag", Value::from(tag.as_str())),
                        ("name", Value::from(tag.as_str())),
                        ("cost_milli", number(*cost)),
                    ])
                })
                .collect(),
        ),
    );
    fields
}

fn finances(
    world: &World,
    tag: &str,
    date: GameDate,
    kind: SliceKind,
    budget: &MonthlyBudget,
) -> Fields {
    let finances = &world.country(tag).unwrap().finances;
    let treasury = finances.treasury();
    let mut fields = Fields::from([
        ("treasury", money(treasury)),
        ("treasury_negative", Value::Bool(treasury < Money::ZERO)),
        ("monthly_tax", money(budget.tax)),
        ("monthly_production", money(budget.production)),
        ("monthly_trade", money(budget.trade)),
        (
            "merchants",
            world.merchant_capacity(tag).filter(|&n| n > 0).map_or(
                Value::Text(String::new()),
                |n| {
                    Value::Text(format!(
                        "{}/{}",
                        n.saturating_sub(world.country(tag).unwrap().merchants.len()),
                        n
                    ))
                },
            ),
        ),
        ("fort_maintenance", money(budget.fort_maintenance)),
        (
            "army_maintenance",
            money(budget.army_maintenance + budget.army_reinforcement),
        ),
        ("loan_interest", money(budget.loan_interest)),
        ("loans_count", number(finances.loans().len() as i64)),
        (
            "monthly_balance",
            Value::Text(format!("{:+.3}", budget.balance().round_dp(3))),
        ),
        (
            "balance_negative",
            Value::Bool(budget.balance() < Money::ZERO),
        ),
    ]);
    if kind == SliceKind::Economy {
        let rules = world.economy_rules();
        let limit = world.country_loan_limit(tag).unwrap();
        let bankrupt = finances.bankrupt_until().is_some_and(|until| date < until);
        fields.extend([
            ("base_army_maintenance", money(budget.base_army_maintenance)),
            (
                "excess_army_maintenance",
                money(budget.excess_army_maintenance),
            ),
            ("army_reinforcement", money(budget.army_reinforcement)),
            ("vassal_income", money(budget.vassal_income)),
            ("vassal_fee", money(budget.vassal_fee)),
            ("total_income", money(budget.total_income())),
            ("total_expense", money(budget.total_expense())),
            (
                "army_maintenance_permille",
                number(finances.army_maintenance_permille()),
            ),
            (
                "army_maintenance_ratio",
                number(finances.army_maintenance_permille()),
            ),
            ("max_loans", number(limit)),
            (
                "loan_size",
                world.country_loan_size(tag).map_or(Value::Nil, money),
            ),
            ("bankrupt", Value::Bool(bankrupt)),
            (
                "bankrupt_until",
                finances
                    .bankrupt_until()
                    .map_or(Value::Nil, |until| Value::Text(until.to_string())),
            ),
            (
                "can_take_loan",
                Value::Bool(
                    !bankrupt
                        && finances.loans().len() < limit as usize
                        && date.checked_add_months(rules.loan_months).is_some(),
                ),
            ),
            (
                "can_declare_bankruptcy",
                Value::Bool(
                    !bankrupt
                        && !finances.loans().is_empty()
                        && rules
                            .bankruptcy_years
                            .checked_mul(12)
                            .and_then(|months| date.checked_add_months(months))
                            .is_some(),
                ),
            ),
            (
                "loans",
                Value::Rows(
                    finances
                        .loans()
                        .iter()
                        .map(|loan| {
                            Fields::from([
                                ("loan_id", number(loan.id)),
                                ("principal", money(loan.principal)),
                                (
                                    "interest_percent",
                                    Value::Text(
                                        Money::new(i64::from(loan.annual_interest_permille), 1)
                                            .normalize()
                                            .to_string(),
                                    ),
                                ),
                                ("due_on", Value::Text(loan.due_on.to_string())),
                                ("can_repay", Value::Bool(treasury >= loan.principal)),
                            ])
                        })
                        .collect(),
                ),
            ),
        ]);
        fields.extend(
            crate::economy::income_percentages(world, tag)
                .map(|(key, value)| (key, Value::Text(value))),
        );
    }
    fields
}

fn province_fields(view: &View<'_>, world: &World, id: u32, kind: SliceKind) -> Fields {
    let Some(province) = world.province(id) else {
        return Fields::new();
    };
    let owner = world.province_owner(id);
    let is_core = owner.is_some_and(|owner| province.cores.contains(owner.tag()));
    let autonomy = world.province_effective_autonomy_milli(id);
    let mut fields = Fields::from([
        ("is_core", Value::Bool(is_core)),
        ("local_autonomy_milli", autonomy.map_or(Value::Nil, number)),
        (
            "monthly_production",
            world
                .province_monthly_production(id)
                .map_or(Value::Nil, money),
        ),
    ]);
    match kind {
        SliceKind::ProvinceCore => fields.extend([
            ("id", number(id)),
            ("name", Value::Text((view.province_name)(id))),
            ("owner_tag", text(province.owner.as_deref())),
            ("controller_tag", text(province.controller.as_deref())),
            (
                "development",
                province
                    .development
                    .total()
                    .map_or(Value::Nil, |total| number(total as i64)),
            ),
            (
                "monthly_tax",
                world.province_monthly_tax(id).map_or(Value::Nil, money),
            ),
            ("fort_mothballed", Value::Bool(province.fort_mothballed)),
            ("fort_level", number(world.province_fort_level(id))),
            (
                "construction",
                text(
                    province
                        .construction
                        .as_ref()
                        .map(|project| project.building.as_str()),
                ),
            ),
        ]),
        SliceKind::ProvincePolitics => {
            let date = view.date;
            let controls = view.player.is_some_and(|tag| {
                province.owner.as_deref() == Some(tag)
                    && province.controller.as_deref() == Some(tag)
            });
            let quote = owner.and_then(|owner| world.quote_coring(owner.tag(), id, date).ok());
            let project = province.coring.as_ref();
            let conversion = province.conversion.as_ref();
            let (conversion_quote, conversion_error) = if controls && conversion.is_none() {
                match world.quote_conversion(view.player.unwrap(), id, date) {
                    Ok(quote) => (Some(quote), Value::Nil),
                    Err(error) => (None, Value::Text(error.to_string())),
                }
            } else {
                (None, Value::Nil)
            };
            fields.extend([
                (
                    "tolerance",
                    world.province_tolerance(id).map_or(Value::Nil, number),
                ),
                ("conversion_error", conversion_error),
                (
                    "conversion_price",
                    conversion_quote
                        .as_ref()
                        .or(conversion)
                        .map_or(Value::Nil, |order| money(order.paid)),
                ),
                (
                    "conversion_target",
                    conversion_quote
                        .as_ref()
                        .or(conversion)
                        .map_or(Value::Nil, |order| Value::Text(order.target.clone())),
                ),
                (
                    "conversion_days",
                    conversion_quote
                        .as_ref()
                        .or(conversion)
                        .map_or(Value::Nil, |order| {
                            number(order.task.progress(date).remaining_days)
                        }),
                ),
                (
                    "conversion_progress",
                    conversion.map_or(Value::Nil, |order| {
                        number(order.task.progress(date).progress_permille)
                    }),
                ),
                (
                    "conversion_paused",
                    Value::Bool(conversion.is_some() && province.owner != province.controller),
                ),
                (
                    "can_start_conversion",
                    Value::Bool(conversion_quote.is_some()),
                ),
                (
                    "can_cancel_conversion",
                    Value::Bool(
                        conversion.is_some_and(|order| view.player == Some(order.country.as_str())),
                    ),
                ),
            ]);
            let culture_order = province.culture_conversion.as_ref();
            let culture_quote = view
                .player
                .filter(|tag| province.owner.as_deref() == Some(*tag) && culture_order.is_none())
                .map(|tag| world.quote_culture_conversion(tag, id, date));
            let culture_project = culture_order
                .or_else(|| culture_quote.as_ref().and_then(|quote| quote.as_ref().ok()));
            let culture_status = world.culture_status(id);
            fields.extend([
                (
                    "culture_status",
                    culture_status.map_or(Value::Nil, |status| {
                        Value::Text(
                            match status {
                                augustus_core::CultureStatus::Primary => "主流文化",
                                augustus_core::CultureStatus::Accepted => "接受文化",
                                augustus_core::CultureStatus::SameGroup => "同组文化",
                                augustus_core::CultureStatus::OtherGroup => "异组文化",
                            }
                            .into(),
                        )
                    }),
                ),
                (
                    "culture_tax_permille",
                    culture_status.map_or(Value::Nil, |status| number(status.tax_permille())),
                ),
                (
                    "culture_conversion_error",
                    culture_quote
                        .as_ref()
                        .and_then(|quote| quote.as_ref().err())
                        .map_or(Value::Nil, |error| Value::Text(error.to_string())),
                ),
                (
                    "culture_conversion_target",
                    culture_project.map_or(Value::Nil, |order| Value::Text(order.target.clone())),
                ),
                (
                    "culture_conversion_days",
                    culture_project.map_or(Value::Nil, |order| {
                        number(order.task.progress(date).remaining_days)
                    }),
                ),
                (
                    "culture_conversion_cost",
                    culture_project.map_or(Value::Nil, |order| number(order.paid_dip)),
                ),
                (
                    "culture_conversion_progress",
                    culture_order.map_or(Value::Nil, |order| {
                        number(order.task.progress(date).progress_permille)
                    }),
                ),
                (
                    "culture_conversion_paused",
                    Value::Bool(culture_order.is_some() && province.owner != province.controller),
                ),
                (
                    "can_start_culture_conversion",
                    Value::Bool(culture_quote.is_some_and(|quote| quote.is_ok())),
                ),
                (
                    "can_cancel_culture_conversion",
                    Value::Bool(
                        culture_order
                            .is_some_and(|order| view.player == Some(order.country.as_str())),
                    ),
                ),
            ]);
            let cooldown = province
                .autonomy_changed_until
                .filter(|&until| date < until);
            let rules = world.politics_rules();
            let can_change_autonomy = controls
                && owner.is_some_and(|country| country.capital != Some(id))
                && cooldown.is_none()
                && rules.autonomy_step_milli > 0
                && rules
                    .autonomy_cooldown_years
                    .checked_mul(12)
                    .and_then(|months| date.checked_add_months(months))
                    .is_some();
            let floor = if is_core {
                0
            } else {
                augustus_core::NON_CORE_AUTONOMY_MILLI
            };
            fields.extend([
                (
                    "coring_cost",
                    project
                        .or(quote.as_ref())
                        .map_or(Value::Nil, |project| number(project.paid_adm)),
                ),
                (
                    "coring_progress_permille",
                    project.map_or(Value::Nil, |project| {
                        number(project.task.progress(date).progress_permille)
                    }),
                ),
                (
                    "coring_completes_on",
                    project.map_or(Value::Nil, |project| {
                        Value::Text(project.task.completes_on.to_string())
                    }),
                ),
                (
                    "can_core",
                    Value::Bool(
                        controls
                            && quote.as_ref().zip(owner).is_some_and(|(quote, owner)| {
                                owner.monarch_power.adm >= quote.paid_adm
                            }),
                    ),
                ),
                (
                    "autonomy_cooldown_until",
                    cooldown.map_or(Value::Nil, |until| Value::Text(until.to_string())),
                ),
                (
                    "can_raise_autonomy",
                    Value::Bool(
                        can_change_autonomy
                            && autonomy
                                .is_some_and(|value| value < augustus_core::MAX_AUTONOMY_MILLI),
                    ),
                ),
                (
                    "can_lower_autonomy",
                    Value::Bool(can_change_autonomy && autonomy.is_some_and(|value| value > floor)),
                ),
            ]);
        }
        _ => unreachable!("validated slice scope"),
    }
    fields
}

#[derive(Debug)]
pub(crate) struct VirtualPage {
    total_count: usize,
    start: usize,
    rows: Vec<Fields>,
}

impl VirtualPage {
    fn into_fields(self) -> Fields {
        Fields::from([
            ("total_count", number(self.total_count as i64)),
            ("start", number(self.start as i64)),
            ("rows", Value::Rows(self.rows)),
        ])
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum LedgerKey {
    Country(String),
    Province(u32),
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum SortKey {
    Text(String),
    Number(Money),
}

struct LedgerIndex {
    sort_by: String,
    ascending: bool,
    filter: String,
    keys: Vec<LedgerKey>,
}

fn virtual_page(
    view: &View<'_>,
    kind: SliceKind,
    query: &VirtualQuery,
    cache: &mut Option<LedgerIndex>,
) -> VirtualPage {
    let filter = query.filter_text.to_lowercase();
    let Some(world) = view.world else {
        return VirtualPage {
            total_count: 0,
            start: 0,
            rows: vec![],
        };
    };
    if cache.as_ref().is_none_or(|index| {
        index.sort_by != query.sort_by
            || index.ascending != query.ascending
            || index.filter != filter
    }) {
        let by = query.sort_by.as_str();
        let mut entries: Vec<_> = match kind {
            SliceKind::LedgerCountries => world
                .country_entries()
                .filter(|(tag, _)| tag.to_lowercase().contains(&filter))
                .map(|(tag, country)| {
                    (
                        match by {
                            "treasury" => SortKey::Number(country.finances.treasury()),
                            "stability" => SortKey::Number(Money::from(country.stability)),
                            _ => SortKey::Text(tag.clone()),
                        },
                        LedgerKey::Country(tag.clone()),
                    )
                })
                .collect(),
            SliceKind::LedgerProvinces => world
                .province_entries()
                .filter(|(id, _)| world.is_active_land(**id))
                .filter_map(|(&id, province)| {
                    let owner = province.owner.as_deref().unwrap_or_default();
                    let name = (!filter.is_empty() || by == "name")
                        .then(|| (view.province_name)(id).to_lowercase());
                    if !filter.is_empty()
                        && !id.to_string().contains(&filter)
                        && !name.as_ref().is_some_and(|name| name.contains(&filter))
                        && !owner.to_lowercase().contains(&filter)
                    {
                        return None;
                    }
                    Some((
                        match by {
                            "name" => SortKey::Text(name.unwrap()),
                            "owner_tag" => SortKey::Text(owner.to_owned()),
                            "development" => SortKey::Number(Money::from(
                                province.development.total().unwrap_or_default(),
                            )),
                            "local_autonomy_milli" => SortKey::Number(Money::from(
                                world
                                    .province_effective_autonomy_milli(id)
                                    .unwrap_or_default(),
                            )),
                            _ => SortKey::Number(Money::from(id)),
                        },
                        LedgerKey::Province(id),
                    ))
                })
                .collect(),
            _ => unreachable!("validated ledger slice"),
        };
        entries.sort_unstable_by(|(left, key), (right, other)| {
            let order = if query.ascending {
                left.cmp(right)
            } else {
                right.cmp(left)
            };
            order.then_with(|| key.cmp(other))
        });
        *cache = Some(LedgerIndex {
            sort_by: query.sort_by.clone(),
            ascending: query.ascending,
            filter,
            keys: entries.into_iter().map(|(_, key)| key).collect(),
        });
    }
    let keys = &cache.as_ref().unwrap().keys;
    let start = query.start.min(keys.len());
    let end = start.saturating_add(query.count).min(keys.len());
    let rows = keys[start..end]
        .iter()
        .map(|key| match key {
            LedgerKey::Country(tag) => {
                let country = world.country(tag).unwrap();
                Fields::from([
                    ("key", Value::from(tag.as_str())),
                    ("tag", Value::from(tag.as_str())),
                    ("treasury", money(country.finances.treasury())),
                    ("stability", number(country.stability)),
                ])
            }
            LedgerKey::Province(id) => {
                let province = world.province(*id).unwrap();
                Fields::from([
                    ("key", number(*id)),
                    ("id", number(*id)),
                    ("name", Value::Text((view.province_name)(*id))),
                    ("owner_tag", text(province.owner.as_deref())),
                    ("controller_tag", text(province.controller.as_deref())),
                    (
                        "development",
                        province
                            .development
                            .total()
                            .map_or(Value::Nil, |total| number(total as i64)),
                    ),
                    (
                        "local_autonomy_milli",
                        world
                            .province_effective_autonomy_milli(*id)
                            .map_or(Value::Nil, number),
                    ),
                ])
            }
        })
        .collect();
    VirtualPage {
        total_count: keys.len(),
        start,
        rows,
    }
}

pub(crate) mod godot_encoding {
    use super::*;
    use godot::prelude::*;

    pub(crate) fn decode_query(query: &VarDictionary) -> VirtualQuery {
        let defaults = VirtualQuery::default();
        VirtualQuery {
            sort_by: query
                .get("sort_by")
                .and_then(|v| v.try_to::<GString>().ok())
                .map_or(defaults.sort_by, |v| v.to_string()),
            ascending: query
                .get("ascending")
                .and_then(|v| v.try_to::<bool>().ok())
                .unwrap_or(defaults.ascending),
            filter_text: query
                .get("filter_text")
                .and_then(|v| v.try_to::<GString>().ok())
                .map_or(defaults.filter_text, |v| v.to_string()),
            start: query
                .get("start")
                .and_then(|v| v.try_to::<i64>().ok())
                .map_or(defaults.start, window_arg),
            count: query
                .get("count")
                .and_then(|v| v.try_to::<i64>().ok())
                .map_or(defaults.count, window_arg),
            target: query
                .get("target")
                .and_then(|v| v.try_to::<GString>().ok())
                .map(|v| v.to_string())
                .filter(|v| !v.is_empty()),
            war_id: query
                .get("war_id")
                .and_then(|v| v.try_to::<i64>().ok())
                .and_then(|v| u32::try_from(v).ok())
                .filter(|&id| id != 0),
            offer: query
                .get("offer")
                .and_then(|v| v.try_to::<bool>().ok())
                .unwrap_or_default(),
            summary_only: query
                .get("summary_only")
                .and_then(|v| v.try_to::<bool>().ok())
                .unwrap_or_default(),
        }
    }

    pub(crate) fn window_arg(value: i64) -> usize {
        usize::try_from(value.max(0)).unwrap_or(usize::MAX)
    }

    fn encode_fields(fields: Fields) -> VarDictionary {
        let mut result = VarDictionary::new();
        for (key, value) in fields {
            match value {
                Value::Nil => result.set(key, &Variant::nil()),
                Value::Int(value) => result.set(key, value),
                Value::Bool(value) => result.set(key, value),
                Value::Text(value) => result.set(key, value.as_str()),
                Value::Rows(rows) => result.set(
                    key,
                    &rows
                        .into_iter()
                        .map(encode_fields)
                        .collect::<Array<VarDictionary>>(),
                ),
            }
        }
        result
    }

    pub(crate) fn batch(batch: Option<PatchBatch>) -> VarDictionary {
        let Some(batch) = batch else {
            return VarDictionary::new();
        };
        let mut patches = VarDictionary::new();
        for (id, fields) in batch.patches {
            patches.set(id.as_str(), &encode_fields(fields));
        }
        vdict! {
            "revision" => batch.revision as i64,
            "patches" => &patches,
            "stats" => &vdict! { "projected_slices" => batch.projected_slices as i64 },
        }
    }

    pub(crate) fn page(page: Option<VirtualPage>, revision: u64) -> VarDictionary {
        let Some(page) = page else {
            return VarDictionary::new();
        };
        let mut fields = encode_fields(page.into_fields());
        fields.set("revision", revision as i64);
        fields
    }

    pub(crate) fn stats(stats: Stats) -> VarDictionary {
        vdict! {
            "revision" => stats.revision as i64,
            "active_subscriptions" => stats.active_subscriptions as i64,
            "inactive_subscriptions" => stats.inactive_subscriptions as i64,
            "total_projections" => stats.total_projections as i64,
            "skipped_unchanged_fields" => stats.skipped_unchanged_fields as i64,
            "throttled_skips" => stats.throttled_skips as i64,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use augustus_core::{
        BuildingDefinition, CombatRules, Command, Country, Development, ManpowerRules,
        MilitaryRules, Province, ProvinceKind, Simulation,
    };

    fn rules() -> MilitaryRules {
        MilitaryRules {
            infantry_cost: Money::from(10),
            cavalry_cost: Money::from(20),
            infantry_days: 15,
            cavalry_days: 20,
            infantry_speed: Money::ONE,
            cavalry_speed: Money::ONE,
            artillery_cost: Money::from(30),
            artillery_days: 120,
            artillery_speed: Money::ONE,
            recruitment_full_refund_progress: Money::ONE,
            land_maintenance_factor: Money::new(1, 1),
            monthly_reinforce: Money::ZERO,
            extra_land_reinforce_cost: Money::ZERO,
            supply_base: 10,
            base_land_forcelimit: Money::from(5),
            development_land_forcelimit: Money::ZERO,
            land_forcelimit_extra_cost_factor: Money::ONE,
            goods_land_forcelimit: Default::default(),
            tax_recruitment_time: Money::ZERO,
            starting_army_size: Money::ZERO,
            starting_army_size_at_war: Money::ZERO,
            manpower: ManpowerRules {
                base_capacity: 20_000,
                per_development: 100,
                recovery_months: 120,
                minimum_monthly: 1,
                infantry_cost: 1_000,
                cavalry_cost: 1_000,
            },
            combat: CombatRules::baseline(),
        }
    }

    pub(crate) fn date() -> GameDate {
        GameDate::new(1444, 11, 11).unwrap()
    }

    fn set_treasury(country: &mut Country, amount: i64) {
        let mut finances = serde_json::to_value(&country.finances).unwrap();
        finances["treasury"] = serde_json::json!(amount);
        country.finances = serde_json::from_value(finances).unwrap();
    }

    pub(crate) fn world(count: u32) -> World {
        world_with_second_country_land(count, false)
    }

    fn world_for_diplomacy(count: u32) -> World {
        world_with_second_country_land(count, true)
    }

    fn world_with_second_country_land(count: u32, second_country: bool) -> World {
        let mut aaa = Country::new("AAA");
        aaa.stability = 2;
        aaa.monarch_power.adm = 300;
        aaa.capital = Some(1);
        set_treasury(&mut aaa, 50);
        let mut bbb = Country::new("BBB");
        set_treasury(&mut bbb, 150);
        let provinces = (1..=count)
            .map(|id| {
                let mut province = Province::new(ProvinceKind::Land);
                province.owner = Some(
                    if second_country && id > 1 {
                        "BBB"
                    } else {
                        "AAA"
                    }
                    .into(),
                );
                province.controller = province.owner.clone();
                province.development = Development {
                    tax: Some(3),
                    production: Some(2),
                    manpower: Some(1),
                };
                province.local_autonomy_milli = 30_000;
                province.buildings.insert("workshop".into());
                (id, province)
            })
            .collect();
        World::new(
            [aaa, bbb],
            provinces,
            1..=count,
            [BuildingDefinition {
                id: "workshop".into(),
                cost: Money::from(50),
                months: 1,
                tax_modifier: Money::ZERO,
                local_production_efficiency: Money::new(5, 1),
                land_forcelimit: Money::ZERO,
                local_regiment_cost: Money::ZERO,
                regiment_recruit_speed: Money::ZERO,
                fort_level: 0,
                replaces: None,
                constructible: true,
            }],
            rules(),
            (2..=count)
                .filter(|_| second_country)
                .map(|to| augustus_core::LandConnection {
                    from: 1,
                    to,
                    distance: 2,
                }),
        )
        .unwrap()
    }

    fn view(world: &World) -> View<'_> {
        View {
            world: Some(world),
            player: Some("AAA"),
            date: date(),
            paused: false,
            speed: 5,
            started: true,
            manual_advance_revision: None,
            province_name: &|id| {
                if id % 2 == 0 {
                    format!("Coast {id}")
                } else {
                    format!("Hill {id}")
                }
            },
        }
    }

    fn register(
        engine: &mut UiSubscriptionEngine,
        scope: SliceScope,
        kind: SliceKind,
        policy: RefreshPolicy,
    ) {
        assert!(engine.subscribe_slice(
            "panel".to_owned(),
            scope,
            kind,
            policy,
            VirtualQuery::default()
        ));
    }

    fn change(revision: u64, domains: D, tag: &str) -> WorldChangeLog {
        WorldChangeLog {
            revision,
            domains,
            countries: BTreeSet::from([tag.to_owned()]),
            ..WorldChangeLog::default()
        }
    }

    #[test]
    fn diplomacy_claim_targets_exclude_pending_provinces_and_track_free_slots() {
        let mut world = world_for_diplomacy(3);
        let query = VirtualQuery {
            target: Some("BBB".into()),
            ..Default::default()
        };
        let candidates = |world: &World| {
            let fields = project(
                &view(world),
                SliceKind::DiplomacyCountry,
                &SliceScope::Player,
                &query,
                &mut BTreeMap::new(),
            );
            let Value::Rows(relations) = &fields["relations"] else {
                panic!("missing relation rows")
            };
            let Value::Rows(provinces) = &relations[0]["claim_targets"] else {
                panic!("missing claim rows")
            };
            provinces
                .iter()
                .map(|row| row["id"].clone())
                .collect::<Vec<_>>()
        };
        let fabricate = |province| Command::FabricateClaim {
            country: "AAA".into(),
            target: "BBB".into(),
            province,
        };
        assert_eq!(candidates(&world), vec![number(2), number(3)]);
        world.execute(fabricate(2), date()).unwrap();
        assert_eq!(candidates(&world), vec![number(3)]);
        world.execute(fabricate(3), date()).unwrap();
        assert!(candidates(&world).is_empty());
    }

    #[test]
    fn diplomacy_subscriptions_use_player_scope_and_selected_war() {
        let mut world = world_for_diplomacy(2);
        let query = VirtualQuery {
            target: Some("BBB".to_owned()),
            ..Default::default()
        };
        let fields = project(
            &view(&world),
            SliceKind::DiplomacyCountry,
            &SliceScope::Player,
            &query,
            &mut BTreeMap::new(),
        );
        assert_eq!(fields["tag"], Value::from("AAA"));
        let Value::Rows(relations) = &fields["relations"] else {
            panic!("missing relation rows")
        };
        assert_eq!(relations.len(), 1);
        assert_eq!(relations[0]["tag"], Value::from("BBB"));
        let overview = project(
            &view(&world),
            SliceKind::DiplomacyCountry,
            &SliceScope::Player,
            &VirtualQuery {
                summary_only: true,
                ..query
            },
            &mut BTreeMap::new(),
        );
        assert_eq!(overview["relations"], Value::Rows(Vec::new()));

        world
            .execute(
                Command::DeclareWar {
                    attacker: "AAA".into(),
                    defender: "BBB".into(),
                },
                date(),
            )
            .unwrap();
        let id = world.war_between("AAA", "BBB").unwrap().id();
        let scope = SliceScope::Country("BBB".into());
        let peace = |war_id| {
            project(
                &view(&world),
                SliceKind::DiplomacyPeace,
                &scope,
                &VirtualQuery {
                    war_id: Some(war_id),
                    ..Default::default()
                },
                &mut BTreeMap::new(),
            )
        };
        assert_eq!(peace(id)["war_id"], number(id));
        assert_eq!(peace(id + 1)["war_id"], Value::Nil);
        let summary = project(
            &view(&world),
            SliceKind::DiplomacyPeace,
            &scope,
            &VirtualQuery {
                war_id: Some(id),
                summary_only: true,
                offer: true,
                ..Default::default()
            },
            &mut BTreeMap::new(),
        );
        assert_eq!(summary["war_id"], number(id));
        assert_eq!(summary["offer"], Value::Bool(true));
        assert_eq!(
            summary["state_revision"],
            number(world.change_log().revision as i64)
        );
        assert!(!summary.contains_key("provinces"));
        assert!(!summary.contains_key("white_peace_accepted"));
    }

    #[test]
    #[ignore = "需要本机 EU4 目录，设置 AUGUSTUS_EU4_DIR"]
    fn declaration_diplomat_returns_and_refreshes_open_subscriptions() {
        use augustus_core::{CasusBelli, DiplomatTask, WarSide};
        use augustus_eu4::world::OpeningWorld;

        let mut opening = OpeningWorld::load(std::env::var("AUGUSTUS_EU4_DIR").unwrap()).unwrap();
        let day = opening.start_date();
        let world = opening.state_mut();
        let quote = world
            .quote_declaration("FRA", "BUR", Some(CasusBelli::NoCb), &["PRO".into()], day)
            .unwrap();
        assert_eq!(
            world.diplomacy().diplomat_pool("FRA").tasks(),
            &[DiplomatTask::Idle, DiplomatTask::Idle]
        );
        world
            .execute(
                Command::DeclareWarQuoted {
                    attacker: "FRA".into(),
                    defender: "BUR".into(),
                    cb: CasusBelli::NoCb,
                    call_allies: vec!["PRO".into()],
                    expected: quote.cost,
                },
                day,
            )
            .unwrap();
        let war_id = world.war_between("FRA", "BUR").unwrap().id();
        assert_eq!(
            world.war(war_id).unwrap().side_of("PRO"),
            Some(WarSide::Attacker)
        );
        let pool = world.diplomacy().diplomat_pool("FRA");
        let [DiplomatTask::Returning { arrives_on }, DiplomatTask::Idle] = pool.tasks() else {
            panic!(
                "expected exactly one returning diplomat, got {:?}",
                pool.tasks()
            );
        };
        let days = (1..=100)
            .find(|&offset| day.checked_add_days(offset) == Some(*arrives_on))
            .unwrap();
        assert!(days < 15);
        eprintln!(
            "FRA → BUR: two free before the quote, one after declaring with PRO, home {arrives_on} ({days} days)"
        );

        world
            .execute(
                Command::SendImproveRelations {
                    actor: "FRA".into(),
                    target: "POR".into(),
                },
                day,
            )
            .unwrap();
        assert_eq!(
            world.check_peace_negotiation_in_war(war_id, "FRA", "BUR"),
            Ok(())
        );
        let mut engine = UiSubscriptionEngine::default();
        for (id, scope, kind) in [
            ("topbar", SliceScope::Player, SliceKind::DiplomacyCountry),
            (
                "peace",
                SliceScope::Country("BUR".into()),
                SliceKind::DiplomacyPeace,
            ),
        ] {
            assert!(engine.subscribe_slice(
                id.into(),
                scope,
                kind,
                RefreshPolicy::Immediate,
                VirtualQuery {
                    summary_only: true,
                    war_id: Some(war_id),
                    ..Default::default()
                }
            ));
        }
        let publish = |world: &mut World, engine: &mut UiSubscriptionEngine, date, since, frame| {
            let changes = world.take_change_log();
            let view = View {
                player: Some("FRA"),
                date,
                ..view(world)
            };
            engine.observe(&view, changes);
            engine.poll_ui_patches(&view, since, frame, frame).unwrap()
        };
        let before = publish(world, &mut engine, day, None, 1);
        assert_eq!(before.patches["topbar"]["diplomats_available"], number(0));
        assert_eq!(before.patches["peace"]["can_send"], Value::Bool(false));
        let mut sim = Simulation::new(day);
        assert_eq!(sim.advance_days(world, days, Some("FRA")).days, days);
        let after = publish(
            world,
            &mut engine,
            sim.clock().date(),
            Some(before.revision),
            2,
        );
        assert_eq!(after.patches["topbar"]["diplomats_available"], number(1));
        assert_eq!(after.patches["peace"]["can_send"], Value::Bool(true));
    }

    #[test]
    fn hidden_subscription_projects_zero_slices_over_thirty_days() {
        let mut world = world(2);
        let mut sim = Simulation::new(date());
        let mut engine = UiSubscriptionEngine::default();
        register(
            &mut engine,
            SliceScope::Player,
            SliceKind::Economy,
            RefreshPolicy::Immediate,
        );
        engine.set_subscription_active("panel", false);
        let mut since = Some(0);
        for frame in 1..=30 {
            sim.advance_days(&mut world, 1, None);
            let changes = world.take_change_log();
            let view = view(&world);
            engine.observe(&view, changes);
            let batch = engine.poll_ui_patches(&view, since, frame, frame).unwrap();
            assert!(batch.patches.is_empty());
            since = Some(batch.revision);
        }
        let stats = engine.ui_bridge_stats(world.change_log().revision);
        assert_eq!(stats.total_projections, 0);
        assert_eq!(stats.active_subscriptions, 0);
        assert_eq!(stats.inactive_subscriptions, 1);
        engine.set_subscription_active("panel", true);
        assert_eq!(
            engine
                .poll_ui_patches(&view(&world), since, 31, 31)
                .unwrap()
                .projected_slices,
            1
        );
    }

    #[test]
    fn fingerprints_send_only_changed_fields_and_skip_identical_reprojections() {
        let world = world(1);
        let mut view = view(&world);
        let mut engine = UiSubscriptionEngine::default();
        register(
            &mut engine,
            SliceScope::Root,
            SliceKind::Clock,
            RefreshPolicy::Immediate,
        );
        let first = engine.poll_ui_patches(&view, Some(0), 0, 1).unwrap();
        engine.clock_changed();
        view.paused = true;
        let second = engine
            .poll_ui_patches(&view, Some(first.revision), 2, 2)
            .unwrap();
        assert_eq!(
            second.patches["panel"],
            Fields::from([("paused", Value::Bool(true))])
        );
        engine.clock_changed();
        let third = engine
            .poll_ui_patches(&view, Some(second.revision), 3, 3)
            .unwrap();
        assert!(third.patches.is_empty());
        assert_eq!(engine.ui_bridge_stats(0).skipped_unchanged_fields, 11);
    }

    #[test]
    fn province_core_refreshes_tax_when_owner_stability_changes() {
        let mut world = world(2);
        let mut engine = UiSubscriptionEngine::default();
        register(
            &mut engine,
            SliceScope::Province(1),
            SliceKind::ProvinceCore,
            RefreshPolicy::Immediate,
        );
        let initial = engine
            .poll_ui_patches(&view(&world), Some(0), 0, 0)
            .unwrap();
        let old_tax = &initial.patches["panel"]["monthly_tax"];

        world
            .execute(
                Command::BoostStability {
                    country: "AAA".into(),
                },
                date(),
            )
            .unwrap();
        let expected_tax = money(world.province_monthly_tax(1).unwrap());
        assert_ne!(*old_tax, expected_tax);
        let change = world.take_change_log();
        assert!(change.provinces.is_empty());
        engine.observe(&view(&world), change);

        let batch = engine
            .poll_ui_patches(&view(&world), Some(initial.revision), 1, 1)
            .unwrap();
        assert_eq!(
            batch.patches["panel"],
            Fields::from([("monthly_tax", expected_tax)])
        );
    }

    #[test]
    fn economy_projects_country_percentages_and_refreshes_the_overlords_tribute() {
        use augustus_core::{
            DiplomacyState, EconomyRules, ModifierKey, ModifierSource, SubjectKind,
        };

        let mut diplomacy = DiplomacyState::default();
        diplomacy.add_subject("BBB", "AAA", SubjectKind::Vassal);
        let mut world = world(2)
            .with_diplomacy(diplomacy)
            .with_economy_rules(EconomyRules {
                opening_income_modifiers: std::collections::BTreeMap::from([(
                    "BBB".into(),
                    vec![
                        (
                            ModifierKey::ProductionEfficiency,
                            ModifierSource::Technology {
                                branch: 0,
                                level: 3,
                            },
                            20,
                        ),
                        (
                            ModifierKey::TradeEfficiency,
                            ModifierSource::Technology {
                                branch: 1,
                                level: 3,
                            },
                            20,
                        ),
                        (
                            ModifierKey::VassalIncome,
                            ModifierSource::GovernmentReform {
                                id: "feudalism".into(),
                            },
                            250,
                        ),
                    ],
                )]),
                ..EconomyRules::default()
            });
        let scope = SliceScope::Country("BBB".into());
        let subject = project(
            &view(&world),
            SliceKind::Economy,
            &SliceScope::Player,
            &VirtualQuery::default(),
            &mut BTreeMap::new(),
        );
        assert_eq!(subject["tax_modifier_percent"], Value::from("10.0%"));
        assert_eq!(subject["production_modifier_percent"], Value::from("0.0%"));
        assert_eq!(subject["trade_modifier_percent"], Value::from("0.0%"));
        assert_eq!(subject["vassal_modifier_percent"], Value::from("0.0%"));
        let budget = world
            .forecast_country_monthly_budget("AAA", date())
            .unwrap();
        assert!(budget.vassal_fee > Money::ZERO);
        assert_eq!(subject["vassal_fee"], money(budget.vassal_fee));
        assert_eq!(subject["total_expense"], money(budget.vassal_fee));

        let mut engine = UiSubscriptionEngine::default();
        register(
            &mut engine,
            scope.clone(),
            SliceKind::Economy,
            RefreshPolicy::Immediate,
        );
        assert!(engine.subscribe_slice(
            "topbar".into(),
            scope,
            SliceKind::Finances,
            RefreshPolicy::Immediate,
            VirtualQuery::default(),
        ));
        let first = engine
            .poll_ui_patches(&view(&world), Some(0), 0, 0)
            .unwrap();
        let fields = &first.patches["panel"];
        assert_eq!(first.projected_slices, 2);
        assert_eq!(first.budget_forecasts, 1);
        assert_eq!(fields["production_modifier_percent"], Value::from("2.0%"));
        assert_eq!(fields["trade_modifier_percent"], Value::from("2.0%"));
        assert_eq!(fields["tariff_modifier_percent"], Value::from("0.0%"));
        assert_eq!(fields["vassal_modifier_percent"], Value::from("25.0%"));
        assert_eq!(fields["vassal_tribute_base_percent"], Value::from("10.0%"));
        assert_eq!(fields["vassal_tribute_percent"], Value::from("35.0%"));
        assert_eq!(fields["vassal_income"], subject["vassal_fee"]);
        assert_eq!(fields["total_income"], subject["vassal_fee"]);
        assert_eq!(
            first.patches["topbar"]["monthly_balance"],
            fields["monthly_balance"]
        );

        world
            .execute(
                Command::BoostStability {
                    country: "AAA".into(),
                },
                date(),
            )
            .unwrap();
        let changes = world.take_change_log();
        engine.observe(&view(&world), changes);
        let updated = engine
            .poll_ui_patches(&view(&world), Some(first.revision), 1, 1)
            .unwrap();
        let new_budget = world
            .forecast_country_monthly_budget("BBB", date())
            .unwrap();
        assert_eq!(updated.budget_forecasts, 1);
        assert_eq!(
            updated.patches["panel"]["vassal_income"],
            money(new_budget.vassal_income)
        );
        assert_eq!(
            updated.patches["topbar"]["monthly_balance"],
            updated.patches["panel"]["monthly_balance"]
        );
    }

    #[test]
    fn economy_disables_bankruptcy_when_its_end_date_is_outside_the_calendar() {
        let mut world = world(1);
        world
            .execute(
                Command::TakeLoan {
                    country: "AAA".into(),
                },
                date(),
            )
            .unwrap();
        let years = i16::try_from(world.economy_rules().bankruptcy_years).unwrap();
        let last_allowed = GameDate::new(i16::MAX - years, 12, 31).unwrap();
        let first_disallowed = last_allowed.checked_add_days(1).unwrap();
        for (date, expected) in [(last_allowed, true), (first_disallowed, false)] {
            let view = View {
                date,
                ..view(&world)
            };
            let fields = project(
                &view,
                SliceKind::Economy,
                &SliceScope::Player,
                &VirtualQuery::default(),
                &mut BTreeMap::new(),
            );
            assert_eq!(fields["can_declare_bankruptcy"], Value::Bool(expected));
        }
    }

    #[test]
    fn upstream_merchant_orders_refresh_open_downstream_player_budgets() {
        use augustus_core::{CommandOutcome, MerchantAssignment, TradeGraph, TradeNode};

        let node = |member, outgoing| TradeNode {
            members: BTreeSet::from([member]),
            outgoing,
        };
        let graph = TradeGraph::new(BTreeMap::from([
            ("home".into(), node(1, BTreeSet::new())),
            (
                "upstream".into(),
                node(2, BTreeSet::from(["home".into(), "sink".into()])),
            ),
            ("sink".into(), node(3, BTreeSet::new())),
        ]))
        .unwrap();
        let mut world = world_for_diplomacy(3).with_trade_graph(graph);
        let mut engine = UiSubscriptionEngine::default();
        for (id, kind) in [
            ("finances", SliceKind::Finances),
            ("economy", SliceKind::Economy),
        ] {
            assert!(engine.subscribe_slice(
                id.to_owned(),
                SliceScope::Player,
                kind,
                RefreshPolicy::Immediate,
                VirtualQuery::default()
            ));
        }
        let initial = engine
            .poll_ui_patches(&view(&world), Some(0), 0, 0)
            .unwrap();
        let baseline = initial.patches["finances"]["monthly_trade"].clone();
        assert_eq!(initial.patches["economy"]["monthly_trade"], baseline);
        let mut revision = initial.revision;

        for (frame, command) in [
            Command::TakeLoan {
                country: "BBB".into(),
            },
            Command::SetMerchant {
                country: "BBB".into(),
                node: "upstream".into(),
                assignment: Some(MerchantAssignment::Steer {
                    target: "home".into(),
                }),
            },
            Command::SetMerchant {
                country: "BBB".into(),
                node: "upstream".into(),
                assignment: None,
            },
        ]
        .into_iter()
        .enumerate()
        {
            let merchant = matches!(command, Command::SetMerchant { .. });
            let receipt = world.execute(command, date()).unwrap();
            if merchant {
                assert_eq!(receipt, CommandOutcome::Applied);
            }
            let changes = world.take_change_log();
            assert_eq!(changes.countries, BTreeSet::from(["BBB".to_owned()]));
            engine.observe(&view(&world), changes);
            let batch = engine
                .poll_ui_patches(
                    &view(&world),
                    Some(revision),
                    frame as u64 + 1,
                    frame as u64 + 1,
                )
                .unwrap();
            revision = batch.revision;
            if !merchant {
                assert_eq!(batch.projected_slices, 0);
                continue;
            }
            assert_eq!(
                batch.projected_slices, 2,
                "both downstream budget subscriptions must refresh"
            );
            let forecast = world
                .forecast_country_monthly_budget("AAA", date())
                .unwrap();
            let trade = money(forecast.trade);
            assert_eq!(trade == baseline, frame == 2);
            for id in ["finances", "economy"] {
                assert_eq!(batch.patches[id]["monthly_trade"], trade);
            }
            assert_eq!(
                batch.patches["economy"]["total_income"],
                money(forecast.total_income())
            );
        }
    }

    #[test]
    fn immediate_filters_by_domain_and_entity() {
        let mut world = world(1);
        let mut engine = UiSubscriptionEngine::default();
        register(
            &mut engine,
            SliceScope::Player,
            SliceKind::Finances,
            RefreshPolicy::Immediate,
        );
        engine
            .poll_ui_patches(&view(&world), Some(0), 0, 0)
            .unwrap();
        engine.observe(&view(&world), change(1, D::TREASURY, "BBB"));
        assert_eq!(
            engine
                .poll_ui_patches(&view(&world), Some(0), 1, 1)
                .unwrap()
                .projected_slices,
            0
        );
        engine.observe(&view(&world), change(2, D::MONARCH_PWR, "AAA"));
        assert_eq!(
            engine
                .poll_ui_patches(&view(&world), Some(1), 2, 2)
                .unwrap()
                .projected_slices,
            0
        );
        world
            .execute(
                Command::TakeLoan {
                    country: "AAA".into(),
                },
                date(),
            )
            .unwrap();
        let mut changes = world.take_change_log();
        changes.revision = 3;
        engine.observe(&view(&world), changes);
        let batch = engine
            .poll_ui_patches(&view(&world), Some(2), 3, 3)
            .unwrap();
        assert_eq!(batch.patches["panel"]["loans_count"], number(1));
    }

    #[test]
    fn throttled_combines_changes_and_does_not_lose_them_when_revision_is_acknowledged() {
        let world = world(1);
        let view = view(&world);
        let mut engine = UiSubscriptionEngine::default();
        register(
            &mut engine,
            SliceScope::Player,
            SliceKind::Finances,
            RefreshPolicy::Throttled(150),
        );
        engine.poll_ui_patches(&view, Some(0), 0, 0).unwrap();
        engine.observe(&view, change(1, D::TREASURY, "AAA"));
        assert_eq!(
            engine
                .poll_ui_patches(&view, Some(0), 10, 1)
                .unwrap()
                .projected_slices,
            0
        );
        engine.observe(&view, change(2, D::TREASURY, "AAA"));
        assert_eq!(
            engine
                .poll_ui_patches(&view, Some(1), 149, 2)
                .unwrap()
                .projected_slices,
            0
        );
        assert_eq!(
            engine
                .poll_ui_patches(&view, Some(2), 150, 3)
                .unwrap()
                .projected_slices,
            1
        );
        assert_eq!(engine.ui_bridge_stats(2).throttled_skips, 2);
    }

    #[test]
    fn paused_clock_releases_throttle_and_month_waits() {
        for policy in [RefreshPolicy::Throttled(150), RefreshPolicy::MonthOrManual] {
            let world = world(1);
            let mut view = view(&world);
            let mut engine = UiSubscriptionEngine::default();
            register(&mut engine, SliceScope::Player, SliceKind::Finances, policy);
            engine.poll_ui_patches(&view, Some(0), 0, 0).unwrap();
            engine.observe(&view, change(1, D::TREASURY, "AAA"));
            assert_eq!(
                engine
                    .poll_ui_patches(&view, Some(0), 1, 1)
                    .unwrap()
                    .projected_slices,
                0
            );
            view.paused = true;
            assert_eq!(
                engine
                    .poll_ui_patches(&view, Some(1), 2, 2)
                    .unwrap()
                    .projected_slices,
                1
            );
        }
    }

    #[test]
    fn month_policy_releases_pending_work_at_month_tick_and_on_rebind() {
        let world = world(1);
        let view = view(&world);
        let mut engine = UiSubscriptionEngine::default();
        register(
            &mut engine,
            SliceScope::Player,
            SliceKind::Finances,
            RefreshPolicy::MonthOrManual,
        );
        engine.poll_ui_patches(&view, Some(0), 0, 0).unwrap();
        engine.observe(&view, change(1, D::TREASURY, "AAA"));
        assert_eq!(
            engine
                .poll_ui_patches(&view, Some(0), 10, 1)
                .unwrap()
                .projected_slices,
            0
        );
        engine.observe(
            &view,
            WorldChangeLog {
                revision: 2,
                domains: D::CLOCK,
                month_ticked: true,
                ..WorldChangeLog::default()
            },
        );
        assert_eq!(
            engine
                .poll_ui_patches(&view, Some(1), 20, 2)
                .unwrap()
                .projected_slices,
            1
        );
        assert!(engine.rebind_subscription(
            "panel",
            SliceScope::Country("BBB".to_owned()),
            VirtualQuery::default()
        ));
        assert_eq!(
            engine
                .poll_ui_patches(&view, Some(2), 25, 3)
                .unwrap()
                .patches["panel"]["treasury"],
            Value::from("150.000")
        );
    }

    #[test]
    fn single_step_while_running_releases_pending_work() {
        let mut world = world(1);
        let mut engine = UiSubscriptionEngine::default();
        let mut sim = Simulation::new(date());
        sim.set_paused(false);
        register(
            &mut engine,
            SliceScope::Player,
            SliceKind::Finances,
            RefreshPolicy::MonthOrManual,
        );
        engine
            .poll_ui_patches(&view(&world), Some(0), 0, 0)
            .unwrap();
        world
            .execute(
                Command::TakeLoan {
                    country: "AAA".into(),
                },
                date(),
            )
            .unwrap();
        let changes = world.take_change_log();
        let before = changes.revision;
        engine.observe(&view(&world), changes);
        assert_eq!(
            engine
                .poll_ui_patches(&view(&world), Some(0), 1, 1)
                .unwrap()
                .projected_slices,
            0
        );
        sim.advance_days(&mut world, 1, None);
        let changes = world.take_change_log();
        let mut view = view(&world);
        view.manual_advance_revision = sim.manual_advance_revision();
        view.date = sim.clock().date();
        engine.observe(&view, changes);
        assert_eq!(
            engine
                .poll_ui_patches(&view, Some(before), 2, 2)
                .unwrap()
                .patches["panel"]["loans_count"],
            number(1)
        );
    }

    #[test]
    fn same_frame_and_idle_polls_return_no_batch() {
        let world = world(1);
        let view = view(&world);
        let mut engine = UiSubscriptionEngine::default();
        register(
            &mut engine,
            SliceScope::Root,
            SliceKind::Clock,
            RefreshPolicy::Immediate,
        );
        engine.poll_ui_patches(&view, Some(0), 0, 1).unwrap();
        engine.clock_changed();
        assert!(engine.poll_ui_patches(&view, Some(0), 100, 1).is_none());
        let batch = engine.poll_ui_patches(&view, Some(0), 100, 2).unwrap();
        assert_eq!(batch.revision, 1);
        assert!(engine.poll_ui_patches(&view, Some(1), 101, 3).is_none());
    }

    #[test]
    fn world_replacement_resends_visible_fields_and_clears_missing_fields() {
        let world = world(2);
        let mut view = view(&world);
        let mut engine = UiSubscriptionEngine::default();
        register(
            &mut engine,
            SliceScope::Province(2),
            SliceKind::ProvinceCore,
            RefreshPolicy::Immediate,
        );
        engine.poll_ui_patches(&view, Some(0), 0, 0).unwrap();
        engine.reset_world(7, 2);
        view.world = None;
        let batch = engine.poll_ui_patches(&view, Some(0), 1, 1).unwrap();
        assert_eq!(batch.revision, 8);
        assert_eq!(batch.patches["panel"]["id"], Value::Nil);
        engine.unsubscribe_slice("panel");
        assert_eq!(engine.ui_bridge_stats(2).active_subscriptions, 0);
    }

    #[test]
    fn four_thousand_provinces_page_by_stable_ties_and_clip_boundaries() {
        let world = world(4_002);
        let view = view(&world);
        let mut engine = UiSubscriptionEngine::default();
        let mut query = VirtualQuery {
            sort_by: "development".into(),
            ascending: false,
            ..VirtualQuery::default()
        };
        let first = engine
            .query_virtual_slice(&view, SliceKind::LedgerProvinces, &query)
            .unwrap();
        assert_eq!(first.total_count, 4_002);
        assert_eq!(first.rows[0]["key"], number(1));
        assert_eq!(first.rows[29]["key"], number(30));
        query.start = 30;
        let second = engine
            .query_virtual_slice(&view, SliceKind::LedgerProvinces, &query)
            .unwrap();
        assert_eq!(second.rows[0]["key"], number(31));
        query.start = 3_999;
        query.count = usize::MAX;
        let tail = engine
            .query_virtual_slice(&view, SliceKind::LedgerProvinces, &query)
            .unwrap();
        assert_eq!(tail.rows.len(), 3);
        query.start = usize::MAX;
        let empty = engine
            .query_virtual_slice(&view, SliceKind::LedgerProvinces, &query)
            .unwrap();
        assert_eq!(empty.start, 4_002);
        assert!(empty.rows.is_empty());
    }

    #[test]
    fn filters_ignore_case_and_countries_sort_by_numeric_treasury() {
        let world = world(4_002);
        let view = view(&world);
        let mut engine = UiSubscriptionEngine::default();
        let mut query = VirtualQuery {
            filter_text: "cOaSt".into(),
            sort_by: "id".into(),
            ascending: false,
            ..VirtualQuery::default()
        };
        let coast = engine
            .query_virtual_slice(&view, SliceKind::LedgerProvinces, &query)
            .unwrap();
        assert_eq!(coast.total_count, 2_001);
        assert_eq!(coast.rows[0]["id"], number(4_002));
        query.filter_text.clear();
        query.sort_by = "treasury".into();
        let countries = engine
            .query_virtual_slice(&view, SliceKind::LedgerCountries, &query)
            .unwrap();
        assert_eq!(countries.rows[0]["tag"], Value::from("BBB"));
        query.filter_text = "aA".into();
        let countries = engine
            .query_virtual_slice(&view, SliceKind::LedgerCountries, &query)
            .unwrap();
        assert_eq!(countries.total_count, 1);
        assert_eq!(countries.rows[0]["tag"], Value::from("AAA"));
    }
}
