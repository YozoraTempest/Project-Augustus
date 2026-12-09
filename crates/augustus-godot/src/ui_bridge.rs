// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet};

use augustus_core::{
    DirtyDomains as D, GameDate, Money, PeaceTerms, ProvinceKind, WarRole, World, WorldChangeLog,
};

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SliceKind {
    Clock,
    Finances,
    Economy,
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
            Self::Finances | Self::Economy => D::TREASURY,
            Self::Politics => D::MONARCH_PWR | D::MODIFIERS,
            Self::Manpower => D::MANPOWER,
            Self::DiplomacyCountry | Self::DiplomacyWars | Self::DiplomacyPeace => {
                D::DIPLOMACY | D::MILITARY | D::MONARCH_PWR | D::MODIFIERS | D::MAP_CONTROL
            }
            Self::ProvinceCore => {
                D::PROVINCE_ECO | D::CONSTRUCTION | D::MILITARY | D::MAP_CONTROL | D::MODIFIERS
            }
            Self::ProvincePolitics => {
                D::PROVINCE_ECO | D::MONARCH_PWR | D::DIPLOMACY | D::MODIFIERS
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
}

impl Default for VirtualQuery {
    fn default() -> Self {
        Self {
            sort_by: String::new(),
            ascending: true,
            filter_text: String::new(),
            start: 0,
            count: 30,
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
        if self.kind == SliceKind::ProvincePolitics
            && change.domains.intersects(D::CLOCK)
            && let SliceScope::Province(id) = self.scope
            && let Some(province) = view.world.and_then(|world| world.province(id))
            && (province.coring.is_some()
                || province.autonomy_changed_until.is_some_and(|until| {
                    until <= view.date && last_date.is_none_or(|date| date < until)
                }))
        {
            return true;
        }
        if !change.domains.intersects(domains) {
            return false;
        }
        match &self.scope {
            SliceScope::Root => true,
            scope @ (SliceScope::Player | SliceScope::Country(_)) => scope
                .country(view.player)
                .is_some_and(|tag| change.countries.is_empty() || change.countries.contains(tag)),
            SliceScope::Province(id) => {
                let owner_domains = match self.kind {
                    SliceKind::ProvinceCore => D::MODIFIERS,
                    SliceKind::ProvincePolitics => D::MONARCH_PWR | D::DIPLOMACY | D::MODIFIERS,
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
                && (sub.scope == SliceScope::Player || sub.kind == SliceKind::ProvincePolitics)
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
                _ => project(view, sub.kind, &sub.scope),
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

fn project(view: &View<'_>, kind: SliceKind, scope: &SliceScope) -> Fields {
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
        SliceKind::Finances | SliceKind::Economy => finances(world, tag, view.date, kind),
        SliceKind::DiplomacyCountry => diplomacy_country(world, tag, view.date),
        SliceKind::DiplomacyWars => diplomacy_wars(world, tag, view.date),
        SliceKind::DiplomacyPeace => {
            diplomacy_peace(world, view.player.unwrap_or(tag), tag, view.date)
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
            Fields::from([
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

fn diplomacy_country(world: &World, tag: &str, date: GameDate) -> Fields {
    use augustus_core::{DiplomatTask, DiplomaticAction};
    let diplomacy = world.diplomacy();
    let pool = diplomacy.diplomat_pool(tag);
    let mut relations = Vec::new();
    for other in world
        .countries()
        .keys()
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
        let claims = diplomacy
            .claims(tag)
            .map(|claims| {
                claims
                    .iter()
                    .copied()
                    .filter(|id| world.province(*id).is_some())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        relations.push(Fields::from([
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
            (
                "claims",
                Value::Rows(
                    claims
                        .into_iter()
                        .map(|id| Fields::from([("id", number(id as i64))]))
                        .collect(),
                ),
            ),
            (
                "claim_targets",
                Value::Rows(
                    world
                        .provinces()
                        .iter()
                        .filter(|(id, province)| {
                            province.kind == ProvinceKind::Land
                                && province.owner.as_deref() == Some(other.as_str())
                                && world.land_neighbors(**id).is_some_and(|neighbors| {
                                    neighbors.values().any(|neighbor| {
                                        world
                                            .province(*neighbor)
                                            .and_then(|adjacent| adjacent.owner.as_deref())
                                            == Some(tag)
                                    })
                                })
                        })
                        .map(|(id, province)| {
                            Fields::from([
                                ("id", number(i64::from(*id))),
                                (
                                    "development",
                                    number(province.development.total().unwrap_or_default() as i64),
                                ),
                            ])
                        })
                        .collect(),
                ),
            ),
            (
                "offer_alliance_allowed",
                Value::Bool(
                    world
                        .quote_diplomatic_action(tag, other, DiplomaticAction::OfferAlliance, date)
                        .allowed,
                ),
            ),
            (
                "offer_alliance_accepted",
                Value::Bool(
                    world
                        .quote_diplomatic_action(tag, other, DiplomaticAction::OfferAlliance, date)
                        .accepted,
                ),
            ),
            (
                "access_allowed",
                Value::Bool(
                    world
                        .quote_diplomatic_action(
                            tag,
                            other,
                            DiplomaticAction::RequestMilitaryAccess,
                            date,
                        )
                        .allowed,
                ),
            ),
            (
                "improve_allowed",
                Value::Bool(
                    world
                        .quote_diplomatic_action(
                            tag,
                            other,
                            DiplomaticAction::SendImproveRelations,
                            date,
                        )
                        .allowed,
                ),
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
        ]));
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
        (
            "diplomats_available",
            number(
                pool.tasks()
                    .iter()
                    .filter(|task| {
                        matches!(task, DiplomatTask::Idle | DiplomatTask::Returning { .. })
                    })
                    .count() as i64,
            ),
        ),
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

fn diplomacy_peace(world: &World, offerer: &str, target: &str, date: GameDate) -> Fields {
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
    let Some(war) = world.war_between(offerer, target) else {
        return fields;
    };
    let Some(side) = war.side_of(offerer) else {
        return fields;
    };
    let opposing_side = side.opposite();
    let is_separate = war.leader(side) != offerer || war.leader(opposing_side) != target;
    let subject_locked = war
        .participants(side)
        .get(offerer)
        .is_some_and(|participant| participant.role == WarRole::Subject)
        || war
            .participants(opposing_side)
            .get(target)
            .is_some_and(|participant| participant.role == WarRole::Subject);
    fields.insert("war_id", number(i64::from(war.id())));
    fields.insert("is_separate_peace", Value::Bool(is_separate));
    fields.insert("subject_locked", Value::Bool(subject_locked));

    let empty_terms = PeaceTerms::default();
    let Ok(white_quote) = world.quote_peace_treaty(offerer, target, empty_terms, date) else {
        return fields;
    };
    fields.insert("score", number(white_quote.score_milli));
    fields.insert("battle_score", number(white_quote.score_milli));
    fields.insert("occupation_score", number(0));
    fields.insert("white_peace_accepted", Value::Bool(white_quote.accepted));
    fields.insert(
        "white_peace_reason",
        Value::Text(white_quote.reason.clone()),
    );
    fields.insert(
        "coalition_risk",
        Value::Rows(
            white_quote
                .coalition_risk_countries
                .iter()
                .map(|country| Fields::from([("tag", Value::from(country.as_str()))]))
                .collect(),
        ),
    );
    fields.insert(
        "ae_impacts",
        Value::Rows(
            white_quote
                .ae_impacts
                .iter()
                .map(|(country, amount)| {
                    Fields::from([
                        ("tag", Value::from(country.as_str())),
                        ("amount_milli", number(i64::from(*amount))),
                    ])
                })
                .collect(),
        ),
    );
    if let Some(score) = world.war_score(offerer, war.id()) {
        fields.insert("score", number(score.total_milli));
        fields.insert("battle_score", number(score.battle_milli));
        fields.insert("occupation_score", number(score.occupation_milli));
    }

    let provinces = world
        .provinces()
        .iter()
        .filter(|(_, province)| {
            province.kind == ProvinceKind::Land && province.owner.as_deref() == Some(target)
        })
        .filter_map(|(id, province)| {
            let ids = [*id];
            let terms = PeaceTerms {
                provinces: &ids,
                ..PeaceTerms::default()
            };
            let quote = world
                .quote_peace_treaty(offerer, target, terms, date)
                .ok()?;
            let demand = quote.demands.into_iter().next()?;
            let return_core_targets = province
                .cores
                .iter()
                .filter(|country| country.as_str() != target && world.country(country).is_some())
                .map(|country| {
                    Fields::from([
                        ("tag", Value::from(country.as_str())),
                        ("name", Value::from(country.as_str())),
                    ])
                })
                .collect();
            Some(Fields::from([
                ("key", number(i64::from(*id))),
                ("id", number(i64::from(*id))),
                ("development", number(demand.development as i64)),
                ("cost_milli", number(demand.cost_milli)),
                ("capital", Value::Bool(demand.capital)),
                ("controlled", Value::Bool(demand.controlled_by_offerer)),
                ("return_core_targets", Value::Rows(return_core_targets)),
            ]))
        })
        .collect();
    fields.insert("provinces", Value::Rows(provinces));

    let annul_alliances = world
        .countries()
        .keys()
        .filter(|ally| ally.as_str() != offerer && ally.as_str() != target)
        .filter(|ally| world.diplomacy().allied(target, ally))
        .map(|ally| {
            Fields::from([
                ("key", Value::from(ally.as_str())),
                ("tag", Value::from(ally.as_str())),
                ("name", Value::from(ally.as_str())),
            ])
        })
        .collect();
    fields.insert("annul_alliances", Value::Rows(annul_alliances));
    let return_cores = world
        .provinces()
        .iter()
        .filter(|(_, province)| province.owner.as_deref() == Some(target))
        .flat_map(|(id, province)| {
            province
                .cores
                .iter()
                .filter(|country| country.as_str() != target && world.country(country).is_some())
                .map(move |country| {
                    Fields::from([
                        ("key", Value::Text(format!("{id}|{country}"))),
                        ("province", number(i64::from(*id))),
                        ("tag", Value::from(country.as_str())),
                        ("name", Value::from(country.as_str())),
                    ])
                })
        })
        .collect();
    fields.insert("return_cores", Value::Rows(return_cores));
    fields
}

fn finances(world: &World, tag: &str, date: GameDate, kind: SliceKind) -> Fields {
    let finances = &world.country(tag).unwrap().finances;
    let budget = world.country_monthly_budget(tag).unwrap();
    let treasury = finances.treasury();
    let mut fields = Fields::from([
        ("treasury", money(treasury)),
        ("treasury_negative", Value::Bool(treasury < Money::ZERO)),
        ("monthly_tax", money(budget.tax)),
        ("monthly_production", money(budget.production)),
        ("fort_maintenance", money(budget.fort_maintenance)),
        ("army_maintenance", money(budget.army_maintenance)),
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
            ("total_income", money(budget.tax + budget.production)),
            (
                "total_expense",
                money(budget.army_maintenance + budget.fort_maintenance + budget.loan_interest),
            ),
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
                                ("due_on", Value::Text(loan.due_on.to_string())),
                                ("can_repay", Value::Bool(treasury >= loan.principal)),
                            ])
                        })
                        .collect(),
                ),
            ),
        ]);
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
                .countries()
                .iter()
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
                .provinces()
                .iter()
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
                province.owner = Some("AAA".into());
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
            [],
        )
        .unwrap()
    }

    fn view(world: &World) -> View<'_> {
        View {
            world: Some(world),
            player: Some("AAA"),
            date: date(),
            paused: false,
            speed: 8,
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
            let fields = project(&view, SliceKind::Economy, &SliceScope::Player);
            assert_eq!(fields["can_declare_bankruptcy"], Value::Bool(expected));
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
        engine.observe(&view(&world), change(2, D::MANPOWER, "AAA"));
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
