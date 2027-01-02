// SPDX-License-Identifier: GPL-3.0-only

mod scope;
use scope::{Target, View};

use super::{
    ScriptError,
    ast::*,
    cache::{EvaluationCache, IncomeCache},
};
use crate::{
    FaithBlock, FaithResourceKind, FaithSupportStatus, FaithSwitchState, GameDate, Money,
    ProvinceKind, World,
};

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_SCOPE_DEPTH: u8 = 16;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriBool {
    True,
    False,
    Unknown,
}

impl TriBool {
    pub fn all(items: impl IntoIterator<Item = Self>) -> Self {
        combine(items, true)
    }
}

impl From<bool> for TriBool {
    fn from(b: bool) -> Self {
        if b { Self::True } else { Self::False }
    }
}

impl std::ops::Not for TriBool {
    type Output = Self;
    fn not(self) -> Self {
        match self {
            Self::True => Self::False,
            Self::False => Self::True,
            Self::Unknown => Self::Unknown,
        }
    }
}

fn at_least(required: usize, items: impl Iterator<Item = TriBool>) -> TriBool {
    if required == 0 {
        return TriBool::True;
    }
    let (mut yes, mut unknown) = (0, 0);
    for item in items {
        match item {
            TriBool::True => yes += 1,
            TriBool::Unknown => unknown += 1,
            TriBool::False => (),
        }
        if yes >= required {
            return TriBool::True;
        }
    }
    if yes + unknown >= required {
        TriBool::Unknown
    } else {
        TriBool::False
    }
}
fn combine(items: impl IntoIterator<Item = TriBool>, all: bool) -> TriBool {
    let mut result = all.into();
    for v in items {
        if v == TriBool::from(!all) {
            return v;
        }
        if v == TriBool::Unknown {
            result = v
        }
    }
    result
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TriggerSupport {
    Clean,
    Partial,
    Blocked,
}

impl TriggerExpr {
    /// 只处理无需建立作用域的浅层贸易政策旗标。其余表达式仍需完整求值。
    pub(crate) fn eval_policy_flags(&self, has: impl Fn(&str) -> bool) -> Option<bool> {
        use TriggerExpr::{HasCountryFlag, Not, Or};
        match self {
            HasCountryFlag(key) => Some(has(key)),
            Not(inner) => match inner.as_ref() {
                HasCountryFlag(key) => Some(!has(key)),
                Or(items) if let [HasCountryFlag(a), HasCountryFlag(b)] = items.as_slice() => {
                    Some(!has(a) && !has(b))
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// Classify unsupported syntax separately from runtime truth. A NOT
    /// reverses which operands are mandatory, including inside nested groups.
    pub fn support_status(&self) -> TriggerSupport {
        self.support_for(true)
    }

    fn support_for(&self, want: bool) -> TriggerSupport {
        use TriggerExpr::*;
        use TriggerSupport::*;
        match self {
            Unsupported => Blocked,
            Not(x) => x.support_for(!want),
            And(xs) | Or(xs) => {
                let worst = xs
                    .iter()
                    .map(|x| x.support_for(want))
                    .max()
                    .unwrap_or(Clean);
                if matches!(self, And(_)) == want {
                    worst
                } else {
                    worst.min(Partial)
                }
            }
            FirstMatch(arms) => arms
                .iter()
                .map(|(a, b)| a.support_for(true).max(b.support_for(want)))
                .max()
                .unwrap_or(Clean),
            TriggerIf { limit, body } => limit
                .support_for(!want)
                .max(body.support_for(want))
                .min(Partial),
            Scope(_, x) | InstitutionOrigin(_, x) | ScriptDescription(_, x) | HiddenTrigger(x) => {
                x.support_for(want)
            }
            CalcTrueIf { amount, terms } => {
                if let [AllTradeNode(body) | AllTradeNodeMemberProvince(body)] = terms.as_slice() {
                    return body.support_for(want);
                }
                let needed = if want {
                    *amount
                } else {
                    terms.len().saturating_add(1).saturating_sub(*amount)
                };
                let possible = terms
                    .iter()
                    .filter(|x| x.support_for(want) != Blocked)
                    .count();
                if possible == terms.len() {
                    Clean
                } else if possible < needed {
                    Blocked
                } else {
                    Partial
                }
            }
            GeoScope {
                body: x,
                all: false,
                ..
            }
            | NumOfOwnedProvincesWith {
                body: x,
                value: 1..,
            }
            | CountOwned {
                body: x,
                value: 1..,
                ..
            }
            | AnyElector(x)
            | AnyCountry(x)
            | AnyActiveTradeNode(x)
            | AnyTradeNodeMemberProvince(x)
            | AnyCountryActiveInNode(x)
            | AnyOwnedProvince(x)
            | AnyKnownCountry(x)
            | AnyAlly(x)
            | AnyProvince(x)
            | AnyNeighborCountry(x)
            | AnyFriendlyCoastBorderProvince(x)
            | AnyNeighborProvince(x)
            | AnyRivalCountry(x)
            | AnyEnemyCountry(x)
            | AnyWarEnemyCountry(x)
            | AnySubjectCountry(x) => x
                .support_for(want)
                .min(if want { Blocked } else { Partial }),
            GeoScope {
                body: x, all: true, ..
            }
            | AllCountry(x)
            | AllSubjectCountry(x)
            | AllRivalCountry(x)
            | AllStateProvince(x)
            | AllTradeNode(x)
            | AllTradeNodeMemberProvince(x)
            | AllOwnedProvince(x)
            | AllNeighborCountry(x) => {
                x.support_for(want)
                    .min(if want { Partial } else { Blocked })
            }
            // 政策引用是否有定义由目录审计报告；静态支持分类保持 Clean。
            HasActivePolicy(_) => Clean,
            _ => Clean,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScopeTarget {
    Country(String),
    Province(u32),
}

impl ScopeTarget {
    pub fn country(&self) -> Option<&str> {
        match self {
            Self::Country(t) => Some(t),
            _ => None,
        }
    }

    pub fn province(&self) -> Option<u32> {
        match self {
            Self::Province(p) => Some(*p),
            _ => None,
        }
    }

    pub(crate) fn geographic_province(&self, w: &World) -> Option<u32> {
        Target::from(self).geographic_province(w)
    }

    pub(crate) fn owner<'a>(&'a self, w: &'a World) -> Option<&'a str> {
        Target::from(self).owner(w)
    }
}

#[derive(Debug, Clone)]
pub struct ScopeContext {
    pub current: ScopeTarget,
    pub root: ScopeTarget,
    pub from: ScopeTarget,
    pub prev: Option<ScopeTarget>,
    pub depth: u8,
    pub event_targets: BTreeMap<String, ScopeTarget>,
}

impl ScopeContext {
    pub fn new(root: ScopeTarget) -> Self {
        Self {
            current: root.clone(),
            from: root.clone(),
            root,
            prev: None,
            depth: 0,
            event_targets: BTreeMap::new(),
        }
    }

    pub fn country(tag: &str) -> Self {
        Self::new(ScopeTarget::Country(tag.into()))
    }

    pub fn enter(&self, target: ScopeTarget) -> Option<Self> {
        (self.depth < MAX_SCOPE_DEPTH).then(|| Self {
            current: target,
            prev: Some(self.current.clone()),
            depth: self.depth + 1,
            root: self.root.clone(),
            from: self.from.clone(),
            event_targets: self.event_targets.clone(),
        })
    }

    pub fn resolve(&self, w: &World, r: &ScopeRef) -> Option<ScopeTarget> {
        View::new(self).resolve(w, r).and_then(Target::owned)
    }
}

pub(super) fn known_tags<'a>(w: &'a World, tag: &'a str) -> impl Iterator<Item = &'a String> {
    let visible = w.visibility_for(Some(tag));
    w.landed_country_tags().filter(move |other| {
        other.as_str() != tag
            && w.owned_land_provinces(other)
                .any(|id| visible.get(id as usize).is_some_and(|v| *v > 0))
    })
}

/// 只有合取首项为已知假才能直接排除一省。进入成员作用域后，PREV 固定为
/// 外层对象；THIS、Owner、Controller 等引用仍取决于正在访问的省份。
fn required_province_owner(body: &TriggerExpr, depth: u8) -> Option<&ScopeRef> {
    use ScopeRef::*;
    use TriggerExpr::{And, OwnedBy};
    let gate = match body {
        And(terms) if depth + 2 <= MAX_SCOPE_DEPTH => terms.first()?,
        OwnedBy(_) if depth < MAX_SCOPE_DEPTH => body,
        _ => return None,
    };
    match gate {
        OwnedBy(
            r @ (Root | From | Prev | Emperor | CountryTag(_) | ProvinceId(_) | EventTarget(_)
            | GlobalEventTarget(_)),
        ) => Some(r),
        _ => None,
    }
}

/// 仅当无政策的国家必然得到 False 时才可用槽位枚举。宏展开可能多一层
/// OR，所有叶子都必须读取同一 PREV，且不能因递归深度而变成 Unknown。
fn requires_prev_policy(w: &World, c: &View<'_>, body: &TriggerExpr, depth: u8) -> bool {
    use TriggerExpr::*;
    let (terms, level) = match body {
        And(terms) => (terms.as_slice(), depth + 2),
        _ => (std::slice::from_ref(body), depth + 1),
    };
    if level > MAX_SCOPE_DEPTH {
        return false;
    }
    let policy = |term: &TriggerExpr| {
        matches!(
            term,
            TradingPolicyInNode {
                node: ScopeRef::Prev,
                ..
            }
        )
    };
    for term in terms {
        match term {
            // 仅越过只读、不会递归求值其他脚本的排除项。后缀仍由原合取短路。
            Not(x)
                if matches!(
                    x.as_ref(),
                    TagScope(ScopeRef::Root) | WarWith(ScopeRef::Root)
                ) && level < MAX_SCOPE_DEPTH
                    && c.resolve(w, &ScopeRef::Root)
                        .and_then(Target::country)
                        .is_some() => {}
            Or(xs) => return level < MAX_SCOPE_DEPTH && !xs.is_empty() && xs.iter().all(policy),
            _ => return policy(term),
        }
    }
    false
}

pub(super) fn active_countries(w: &World) -> impl Iterator<Item = ScopeTarget> + '_ {
    w.landed_country_tags().cloned().map(ScopeTarget::Country)
}

pub(super) fn neighbor_provinces(w: &World, id: u32) -> impl Iterator<Item = u32> + '_ {
    let sea = w.province(id).is_some_and(|p| p.kind == ProvinceKind::Sea);
    w.land_neighbors(id)
        .filter(|_| !sea)
        .into_iter()
        .flat_map(|ns| ns.keys().copied())
        .chain(
            sea.then(|| w.map_contacts(id))
                .into_iter()
                .flatten()
                .copied(),
        )
        .filter(|&p| w.is_active_land(p))
}

pub(super) fn neighbor_countries<'a>(
    w: &'a World,
    tag: &str,
) -> impl Iterator<Item = ScopeTarget> + 'a {
    neighbor_tags(w, tag).map(|t| ScopeTarget::Country(t.into()))
}

fn neighbor_tags<'a>(w: &'a World, tag: &str) -> impl Iterator<Item = &'a str> + 'a {
    w.owned_land_provinces(tag)
        .flat_map(|id| neighbor_provinces(w, id))
        .filter_map(|id| w.province(id)?.owner.as_deref())
        .filter(|&other| other != tag)
        .collect::<BTreeSet<_>>()
        .into_iter()
}

pub(super) fn subject_countries<'a>(
    w: &'a World,
    tag: &'a str,
) -> impl Iterator<Item = ScopeTarget> + 'a {
    subject_tags(w, tag).map(|t| ScopeTarget::Country(t.into()))
}

impl World {
    /// 与 every_subject_country 共用直属关系列表。按现有领土计算，不追溯附庸的附庸。
    pub(crate) fn direct_subject_development<'a>(
        &'a self,
        tag: &'a str,
        date: GameDate,
    ) -> impl Iterator<Item = (&'a str, i64)> + 'a {
        subject_tags(self, tag)
            .filter(move |subject| {
                *subject != tag
                    && self
                        .diplomacy()
                        .subject(subject)
                        .and_then(|tie| tie.established_on)
                        .is_none_or(|start| start <= date)
            })
            .filter_map(move |subject| {
                let development: i64 = self
                    .owned_land_provinces(subject)
                    .filter(|&id| {
                        self.shadow_target.is_none()
                            || self
                                .player_visibility()
                                .get(id as usize)
                                .is_some_and(|&v| v > 0)
                    })
                    .filter_map(|id| self.province(id)?.development.total())
                    .map(|dev| dev as i64)
                    .sum();
                (development > 0).then_some((subject, development))
            })
    }
}

fn war_enemy_tags<'a>(w: &'a World, tag: &str) -> BTreeSet<&'a String> {
    w.wars_of(tag)
        .filter_map(|war| Some(war.participants(war.side_of(tag)?.opposite()).keys()))
        .flatten()
        .collect()
}

pub(super) fn war_enemy_countries(w: &World, tag: &str) -> Vec<ScopeTarget> {
    war_enemy_tags(w, tag)
        .into_iter()
        .map(|enemy| ScopeTarget::Country(enemy.clone()))
        .collect()
}

fn subject_tags<'a>(w: &'a World, tag: &'a str) -> impl Iterator<Item = &'a str> + 'a {
    w.diplomacy()
        .subjects
        .iter()
        .filter(move |(_, s)| s.overlord == tag)
        .map(|(t, _)| t.as_str())
        .chain(
            w.diplomacy()
                .tributary_overlords
                .iter()
                .filter(move |(_, overlord)| overlord.as_str() == tag)
                .map(|(t, _)| t.as_str()),
        )
}

fn subject_type<'a>(w: &'a World, tag: &str) -> Option<&'a str> {
    let d = w.diplomacy();
    d.subject(tag)
        .map(crate::SubjectRelation::script_type_id)
        .or_else(|| d.tributary_overlord(tag).map(|_| "tributary_state"))
}

fn subject_overlord<'a>(w: &'a World, tag: &str) -> Option<&'a str> {
    let d = w.diplomacy();
    d.subject(tag)
        .map(|tie| tie.overlord.as_str())
        .or_else(|| d.tributary_overlord(tag))
}

/// `uses_piety` 等授权条件的三值结果：`None` 表示规则不明，求值器映射为 Unknown。
fn faith_uses_authorized(w: &World, tag: &str, kind: FaithResourceKind) -> Option<bool> {
    let country = w.country(tag)?;
    let Some(religion) = country.religion.as_deref().filter(|id| !id.is_empty()) else {
        return Some(false);
    };
    let rules = &w.script_catalog.faith_rules;
    if rules.features.is_empty() {
        return None;
    }
    let feature = rules.feature(religion)?;
    if feature.has_switch_conflict() || feature.support.status == FaithSupportStatus::Blocked {
        return None;
    }
    match feature.switch_state(kind) {
        FaithSwitchState::Yes => match w.faith_resource(tag, kind) {
            Ok(_) => Some(true),
            Err(FaithBlock::Inactive) => Some(false),
            Err(_) => None,
        },
        FaithSwitchState::No | FaithSwitchState::Missing => Some(false),
        FaithSwitchState::Invalid => None,
    }
}

/// 数值资源触发器读取权威真值（micro）；任何未授权或规则不明都返回 `None`（Unknown）。
fn faith_metric_value(w: &World, tag: &str, kind: FaithResourceKind) -> Option<i64> {
    if w.script_catalog.faith_rules.features.is_empty() {
        return None;
    }
    w.faith_resource(tag, kind)
        .ok()
        .map(|view| view.value_micro)
}

/// `has_active_fervor` 的三值结果；无资格、未知焦点或坏状态均返回 `None`（Unknown）。
fn has_active_fervor_value(w: &World, tag: &str, selector: &FervorSelector) -> Option<bool> {
    let country = w.country(tag)?;
    let religion = country.religion.as_deref().filter(|id| !id.is_empty())?;
    let rules = &w.script_catalog.faith_rules;
    if rules.features.is_empty() {
        return None;
    }
    let feature = rules.feature(religion)?;
    if feature.has_switch_conflict()
        || feature.support.status == FaithSupportStatus::Blocked
        || feature.active_resource() != Some(FaithResourceKind::Fervor)
        || feature.switch_state(FaithResourceKind::Fervor) != FaithSwitchState::Yes
    {
        return None;
    }
    let view = w.faith_resource(tag, FaithResourceKind::Fervor).ok()?;
    Some(match selector {
        FervorSelector::None => view.active_foci.is_empty(),
        FervorSelector::Any => !view.active_foci.is_empty(),
        FervorSelector::Focus(id) => {
            if !rules.foci.contains_key(id) {
                return None;
            }
            view.active_foci.contains(id)
        }
    })
}

/// Dated inputs borrowed from history, without constructing a preview world.
#[derive(Clone, Copy)]
pub struct CountryHistoryFacts<'a> {
    pub country: &'a crate::Country,
    pub technology_group: Option<&'a str>,
    pub government: Option<&'a str>,
    pub reforms: Option<&'a [String]>,
    pub flags: Option<&'a BTreeSet<String>>,
    /// A declaration can outlive the revolutionary government that made it eligible.
    pub declared_revolution_target: bool,
    pub diplomacy: &'a crate::DiplomacyState,
}

/// None disables AI for every seat.
#[derive(Clone, Copy)]
pub struct Evaluator<'a> {
    pub world: &'a World,
    pub(crate) history: Option<CountryHistoryFacts<'a>>,
    pub(super) subject_modifier: bool,
    pub date: GameDate,
    pub humans: Option<&'a [&'a str]>,
    pub(crate) discovery: Option<&'a std::cell::OnceCell<(String, Vec<u8>)>>,
    pub(crate) trade_rank: Option<&'a std::sync::OnceLock<Option<(String, String)>>>,
    pub(super) income: Option<&'a IncomeCache<'a>>,
    pub(super) cache: Option<&'a EvaluationCache<'a>>,
}

impl<'a> Evaluator<'a> {
    pub fn new(world: &'a World, date: GameDate, humans: Option<&'a [&'a str]>) -> Self {
        Self {
            world,
            history: None,
            subject_modifier: false,
            date,
            humans,
            income: None,
            cache: None,
            discovery: None,
            trade_rank: None,
        }
    }

    /// 让同一批界面条件共享任务归属、贸易力量和视野查询。
    /// `read` 接收只读求值器并返回 `R`，这一批读完即释放缓存。
    pub fn with_query_cache<R>(self, read: impl FnOnce(Evaluator<'_>) -> R) -> R {
        let cache = EvaluationCache::default();
        read(Evaluator {
            cache: Some(&cache),
            ..self
        })
    }

    /// Share projections only while the same world is immutably borrowed.
    pub(crate) fn with_cached_income<R>(self, read: impl FnOnce(Evaluator<'_>) -> R) -> R {
        self.with_trade_ledger(None, read)
    }

    pub(crate) fn with_trade_ledger<R>(
        self,
        ledger: Option<&crate::world::TradeLedger>,
        read: impl FnOnce(Evaluator<'_>) -> R,
    ) -> R {
        let income = IncomeCache::with_ledger(ledger);
        read(Evaluator {
            income: Some(&income),
            ..self
        })
    }

    pub fn is_ai(&self, t: &str) -> bool {
        self.humans.is_some_and(|h| !h.contains(&t))
    }

    fn trading_power<'b>(&'b self, node: &'b str) -> crate::trade::TradeNodePower<&'b str> {
        match self.income.and_then(|cache| cache.ledger) {
            Some(ledger) => ledger.node_power(self.world, node),
            None => self.world.trade_node_power(node),
        }
    }

    fn node_power(&self, province: u32, tag: &str) -> Option<(i64, bool)> {
        match self.cache {
            Some(cache) => cache.node_power(self.world, province, tag),
            None => self.world.node_power(province, tag),
        }
    }

    /// 首项要求与观察国交战时，只查对方参战国，保留发现判断和完整条件。
    fn indexed_known(
        &self,
        c: &View<'_>,
        observer: &str,
        body: &TriggerExpr,
        depth: u8,
    ) -> Option<TriBool> {
        use TriggerExpr::*;
        let cache = self.cache.filter(|cache| cache.in_read_batch())?;
        let gate = match body {
            And(terms) if depth + 2 <= MAX_SCOPE_DEPTH => terms.first()?,
            _ if depth < MAX_SCOPE_DEPTH => body,
            _ => return None,
        };
        let WarWith(ScopeRef::Prev) = gate else {
            return None;
        };
        let member = c.enter(c.current)?;
        let w = self.world;
        let enemy_of = member.resolve(w, &ScopeRef::Prev)?.country()?;
        let check = |other: &String| {
            if other != observer
                && w.owned_land_provinces(other)
                    .any(|id| cache.discovered(w, observer, id) == Some(true))
            {
                c.enter(Target::Country(other))
                    .map_or(TriBool::Unknown, |child| {
                        self.evaluate_view(&child, Some(c), body, depth + 1)
                    })
            } else {
                TriBool::False
            }
        };
        Some(combine(
            war_enemy_tags(w, enemy_of).into_iter().map(check),
            false,
        ))
    }

    pub(crate) fn has_mission(&self, tag: &str, id: &str, depth: u8) -> TriBool {
        if depth > MAX_SCOPE_DEPTH {
            return TriBool::Unknown;
        }
        if !self.world.is_playable_country(tag) {
            return TriBool::False;
        }
        if let Some(cache) = self.cache
            && let Some(found) = cache.has_mission(self.world, tag, id, depth, |candidates| {
                self.mission_slot_winner(tag, depth, candidates)
            })
        {
            return found.into();
        }
        self.assembled(tag, depth)
            .values()
            .any(|(_, mission)| mission.id == id)
            .into()
    }

    pub fn custom_gui_frame(&self, c: &ScopeContext, def: &CustomGuiDef) -> u32 {
        def.frames
            .iter()
            .find(|rule| self.eval_bool(c, &rule.trigger))
            .map_or(1, |rule| rule.number)
    }

    pub fn eval_bool(&self, c: &ScopeContext, e: &TriggerExpr) -> bool {
        self.eval_tri(c, e) == TriBool::True
    }

    pub(crate) fn metric_value(&self, scope: &ScopeContext, metric: &Metric) -> Option<i64> {
        let view = View::new(scope);
        self.metric(&view, metric, view.current)
    }

    /// ROOT and THIS start on the actor. FROM stays a node across nested PREV hops.
    pub fn eval_trading_policy(&self, actor: &str, node: &str, expr: &TriggerExpr) -> TriBool {
        if self.world.country(actor).is_none()
            || !self.world.trade_graph().nodes().contains_key(node)
        {
            return TriBool::Unknown;
        }
        if let Some(result) =
            expr.eval_policy_flags(|key| self.world.script_state.has_country_flag(actor, key))
        {
            return result.into();
        }
        let origin = ScopeContext::country(actor);
        let mut view = View::new(&origin);
        view.from = Target::TradeNode(node);
        self.evaluate_view(&view, None, expr, 0)
    }

    pub fn for_country_history(
        world: &'a World,
        date: GameDate,
        facts: CountryHistoryFacts<'a>,
    ) -> Self {
        Self {
            history: Some(facts),
            ..Self::new(world, date, None)
        }
    }

    fn country_at(&self, tag: &str) -> Option<&'a crate::Country> {
        match self.history {
            Some(h) => (h.country.tag() == tag).then_some(h.country),
            None => self.world.country(tag),
        }
    }

    pub(crate) fn eval_subject_modifier(self, scope: &ScopeContext, expr: &TriggerExpr) -> TriBool {
        Self {
            subject_modifier: true,
            ..self
        }
        .eval_tri(scope, expr)
    }

    pub fn eval_tri(&self, c: &ScopeContext, e: &TriggerExpr) -> TriBool {
        // A single region condition may visit hundreds of provinces for one country.
        let cache = std::cell::OnceCell::new();
        Evaluator {
            discovery: self.discovery.or(Some(&cache)),
            ..*self
        }
        .evaluate(c, e, 0)
    }

    pub(crate) fn evaluate(&self, c: &ScopeContext, e: &TriggerExpr, depth: u8) -> TriBool {
        self.evaluate_view(&View::new(c), None, e, depth)
    }

    fn evaluate_view(
        &self,
        c: &View<'_>,
        parent: Option<&View<'_>>,
        e: &TriggerExpr,
        depth: u8,
    ) -> TriBool {
        use TriggerExpr::*;
        if depth > MAX_SCOPE_DEPTH {
            return TriBool::Unknown;
        }
        // 修正条件只能读直接事实。收入、军限及间接查询修正的脚本不能重入本次归集。
        if self.subject_modifier && !subject_modifier_fact(e) {
            return TriBool::Unknown;
        }
        // Keep missing domains unknown inside recursion so a known sibling can still decide.
        if self.history.is_some()
            && !matches!(
                e,
                And(_)
                    | Or(_)
                    | Not(_)
                    | FirstMatch(_)
                    | TriggerIf { .. }
                    | ScriptDescription(..)
                    | HiddenTrigger(_)
                    | CalcTrueIf { .. }
                    | Scope(ScopeRef::Root | ScopeRef::This | ScopeRef::Prev, _)
                    | Always(_)
                    | Tag(_)
                    | TagScope(ScopeRef::Root | ScopeRef::This | ScopeRef::Prev)
                    | HasCountryFlag(_)
                    | HasDlc(_)
                    | Religion(_)
                    | ReligionGroup(_)
                    | PrimaryCulture(_)
                    | CultureGroup(_)
                    | AcceptedCulture(_)
                    | Dynasty(_)
                    | SameDynasty(_)
                    | TechnologyGroup(_)
                    | Government(_)
                    | HasReform(_)
                    | IsColonialNation
                    | HasColonialParent
                    | IsColonialNationOf(ScopeRef::CountryTag(_) | ScopeRef::Root | ScopeRef::This)
                    | IsRevolutionary
                    | IsRevolutionTarget
                    | Compare(
                        Metric::Year
                            | Metric::Month
                            | Metric::AdmTech
                            | Metric::DipTech
                            | Metric::MilTech,
                        ..
                    )
            )
        {
            return TriBool::Unknown;
        }
        let eval = |x: &TriggerExpr| self.evaluate_view(c, parent, x, depth + 1);
        let nested = |t, x: &TriggerExpr| {
            c.enter(t).map_or(TriBool::Unknown, |n| {
                self.evaluate_view(&n, Some(c), x, depth + 1)
            })
        };
        match e {
            ProvinceIdPrevPrev => {
                let previous = parent
                    .and_then(|view| view.resolve(self.world, &ScopeRef::Prev))
                    .and_then(Target::province);
                c.current
                    .province()
                    .zip(previous)
                    .map_or(TriBool::Unknown, |(a, b)| (a == b).into())
            }
            HasMission(id) => c
                .current
                .country()
                .map_or(TriBool::Unknown, |tag| self.has_mission(tag, id, depth + 1)),
            CanBeOverlord(id) if c.current.country().is_some() => {
                self.world.diplomacy_rules().subject_types.get(id).map_or(
                    TriBool::Unknown,
                    |rules| {
                        rules
                            .is_potential_overlord
                            .as_ref()
                            .map_or(TriBool::True, eval)
                    },
                )
            }
            FirstMatch(arms) => {
                for (limit, body) in arms {
                    match eval(limit) {
                        TriBool::True => return eval(body),
                        TriBool::Unknown => return TriBool::Unknown,
                        TriBool::False => {}
                    }
                }
                TriBool::True
            }
            CalcTrueIf { amount, terms } if self.history.is_some() => {
                at_least(*amount, terms.iter().map(eval))
            }
            CalcTrueIf { amount, terms } => match terms.as_slice() {
                [AllTradeNode(body)] => at_least(
                    *amount,
                    self.world
                        .trade_graph()
                        .nodes()
                        .keys()
                        .map(|n| nested(Target::TradeNode(n), body)),
                ),
                [AllTradeNodeMemberProvince(body)] => {
                    c.current.node(self.world).map_or(TriBool::Unknown, |node| {
                        at_least(
                            *amount,
                            self.world.trade_graph().nodes()[node]
                                .members
                                .iter()
                                .map(|&id| nested(Target::Province(id), body)),
                        )
                    })
                }
                _ => at_least(*amount, terms.iter().map(eval)),
            },
            AllTradeNode(body) => combine(
                self.world
                    .trade_graph()
                    .nodes()
                    .keys()
                    .map(|n| nested(Target::TradeNode(n), body)),
                true,
            ),
            AnyActiveTradeNode(body) => c.current.country().map_or(TriBool::Unknown, |actor| {
                let row = self
                    .income
                    .and_then(|cache| cache.activity)
                    .and_then(|activity| activity.nodes(self.world, actor));
                if let Some(nodes) = row.and_then(|row| row.get()) {
                    return combine(
                        nodes.iter().map(|n| nested(Target::TradeNode(n), body)),
                        false,
                    );
                }
                let owners = self
                    .income
                    .and_then(|income| income.weight_owner(self.world, actor));
                let mut nodes = Vec::new();
                let result = combine(
                    self.world
                        .active_trade_nodes(actor, move |index, node, definition| {
                            self.cache
                                .and_then(|cache| cache.cached_node_owner(self.world, node, actor))
                                .or_else(|| owners.as_ref().map(|owns| owns(index, definition)))
                        })
                        .map(|n| {
                            if row.is_some() {
                                nodes.push(n.clone());
                            }
                            nested(Target::TradeNode(n), body)
                        }),
                    false,
                );
                // 短路为真时还有未访问的节点。递归条件或并行计划也可能先完成同一行。
                if result != TriBool::True
                    && let Some(row) = row
                {
                    let _ = row.set(nodes);
                }
                result
            }),
            AnyCountryActiveInNode(body) => {
                c.current.node(self.world).map_or(TriBool::Unknown, |node| {
                    if let Some(activity) = self.income.and_then(|cache| cache.activity) {
                        return combine(
                            activity
                                .countries(self.world, node)
                                .iter()
                                .map(|tag| nested(Target::Country(tag), body)),
                            false,
                        );
                    }
                    combine(
                        self.world
                            .active_trade_countries(node)
                            .into_iter()
                            .map(|tag| nested(Target::Country(tag), body)),
                        false,
                    )
                })
            }
            AnyTradeNodeMemberProvince(body) | AllTradeNodeMemberProvince(body) => {
                c.current.node(self.world).map_or(TriBool::Unknown, |node| {
                    let members = &self.world.trade_graph().nodes()[node].members;
                    if matches!(e, AnyTradeNodeMemberProvince(_))
                        && let Some(cache) = self.cache
                        && let Some(r) = required_province_owner(body, depth)
                        && let Some(&first) = members.first()
                        && let Some(member) = c.enter(Target::Province(first))
                        && let Some(owner) = member
                            .resolve(self.world, r)
                            .and_then(|t| t.owner(self.world))
                        && let Some(ids) = cache.owned_node_members(self.world, node, owner)
                    {
                        return combine(
                            ids.iter().map(|&id| nested(Target::Province(id), body)),
                            false,
                        );
                    }
                    combine(
                        members.iter().map(|&id| nested(Target::Province(id), body)),
                        matches!(e, AllTradeNodeMemberProvince(_)),
                    )
                })
            }
            GeoScope {
                kind,
                name,
                all,
                body,
            } => {
                let name = if name == "region_for_scope_province" {
                    let Some(region) = c
                        .current
                        .province()
                        .and_then(|id| self.world.script_geography.get(&id))
                        .and_then(|geo| geo.region.as_deref())
                        .filter(|name| !name.is_empty())
                    else {
                        return TriBool::Unknown;
                    };
                    region
                } else {
                    name.as_str()
                };
                if !self.world.has_script_region(*kind, name) {
                    return TriBool::Unknown;
                }
                combine(
                    self.world
                        .region_provinces(*kind, name)
                        .iter()
                        .map(|&p| nested(Target::Province(p), body)),
                    *all,
                )
            }
            CountOwned {
                value,
                include_subjects,
                body,
            } => c.current.country().map_or(TriBool::Unknown, |tag| {
                let w = self.world;
                let subjects = w
                    .diplomacy()
                    .subjects
                    .iter()
                    .filter(|(_, s)| s.overlord == tag)
                    .flat_map(|(t, _)| w.owned_land_provinces(t));
                let ids = w
                    .owned_land_provinces(tag)
                    .chain(include_subjects.then_some(subjects).into_iter().flatten());
                at_least(*value, ids.map(|p| nested(Target::Province(p), body)))
            }),
            And(xs) => TriBool::all(xs.iter().map(eval)),
            Or(xs) => combine(xs.iter().map(eval), false),
            Not(x) => !eval(x),
            ScriptDescription(_, x) | HiddenTrigger(x) => eval(x),
            TriggerIf { limit, body } => match eval(limit) {
                TriBool::False => TriBool::True,
                TriBool::True => eval(body),
                TriBool::Unknown => combine([TriBool::Unknown, eval(body)], false),
            },
            Scope(r, x) => match c.resolve(self.world, r) {
                Some(t) => nested(t, x),
                None if matches!(r, ScopeRef::CountryTag(_)) => TriBool::False,
                None => TriBool::Unknown,
            },
            AnyElector(x) => combine(
                self.world
                    .hre
                    .electors
                    .iter()
                    .map(|t| nested(Target::Country(t), x)),
                false,
            ),
            AnyKnownCountry(x) => c.current.country().map_or(TriBool::Unknown, |t| {
                self.indexed_known(c, t, x, depth).unwrap_or_else(|| {
                    combine(
                        known_tags(self.world, t).map(|other| nested(Target::Country(other), x)),
                        false,
                    )
                })
            }),
            AnyAlly(x) => c.current.country().map_or(TriBool::Unknown, |t| {
                combine(
                    self.world
                        .landed_country_tags()
                        .filter(|other| self.world.diplomacy().allied(t, other))
                        .map(|other| nested(Target::Country(other), x)),
                    false,
                )
            }),
            AnyProvince(body) => {
                let w = self.world;
                // 只读批次的省主索引与 active_land 同为升序有效陆地。沿原作用域
                // 验证引用，保留整个条件的深度和短路；缺失引用可能为未知。
                if self.cache.is_some_and(EvaluationCache::in_read_batch)
                    && let Some(r) = required_province_owner(body, depth)
                    && let Some(first) = w.active_land().next()
                    && let Some(member) = c.enter(Target::Province(first))
                    && let Some(owner) = member.resolve(w, r).and_then(|t| t.owner(w))
                {
                    return combine(
                        w.owned_land_provinces(owner)
                            .map(|id| nested(Target::Province(id), body)),
                        false,
                    );
                }
                combine(
                    w.active_land().map(|id| nested(Target::Province(id), body)),
                    false,
                )
            }
            AnyCountry(body)
                if let Target::TradeNode(node) = c.current
                    && requires_prev_policy(self.world, c, body, depth)
                    && c.enter(c.current).is_some()
                    && self.world.trade_graph().nodes().contains_key(node) =>
            {
                combine(
                    self.world
                        .landed_policy_holders(node)
                        .map(|tag| nested(Target::Country(tag), body)),
                    false,
                )
            }
            AnyCountry(body) | AllCountry(body) => combine(
                self.world
                    .landed_country_tags()
                    .map(|tag| nested(Target::Country(tag), body)),
                matches!(e, AllCountry(_)),
            ),
            AnyNeighborCountry(x) | AllNeighborCountry(x) => {
                c.current.country().map_or(TriBool::Unknown, |tag| {
                    combine(
                        neighbor_tags(self.world, tag).map(|t| nested(Target::Country(t), x)),
                        matches!(e, AllNeighborCountry(_)),
                    )
                })
            }
            AnySubjectCountry(x) | AllSubjectCountry(x) => {
                c.current.country().map_or(TriBool::Unknown, |tag| {
                    combine(
                        subject_tags(self.world, tag).map(|t| nested(Target::Country(t), x)),
                        matches!(e, AllSubjectCountry(_)),
                    )
                })
            }
            AnyRivalCountry(x) | AllRivalCountry(x) => {
                c.current.country().map_or(TriBool::Unknown, |tag| {
                    combine(
                        self.world
                            .diplomacy()
                            .rivals_of(tag)
                            .map(|t| nested(Target::Country(t), x)),
                        matches!(e, AllRivalCountry(_)),
                    )
                })
            }
            AnyEnemyCountry(x) => c.current.country().map_or(TriBool::Unknown, |tag| {
                combine(
                    self.world
                        .diplomacy()
                        .enemies_of(tag)
                        .map(|t| nested(Target::Country(t), x)),
                    false,
                )
            }),
            AnyWarEnemyCountry(x) => {
                let Some(tag) = c
                    .current
                    .country()
                    .filter(|t| self.world.country(t).is_some())
                else {
                    return TriBool::Unknown;
                };
                combine(
                    war_enemy_tags(self.world, tag)
                        .into_iter()
                        .map(|t| nested(Target::Country(t), x)),
                    false,
                )
            }
            InstitutionOrigin(key, x) => self
                .world
                .institutions
                .origins
                .get(key)
                .map_or(TriBool::Unknown, |o| {
                    nested(Target::Province(o.province), x)
                }),
            AnyFriendlyCoastBorderProvince(x) => {
                let w = self.world;
                let (Some(id), Some(tag)) = (c.current.province(), c.current.owner(w)) else {
                    return TriBool::Unknown;
                };
                let ports = w.port_sea(id).into_iter().flat_map(|sea| {
                    w.map_contacts(sea)
                        .iter()
                        .copied()
                        .filter(move |&p| p != id && w.port_sea(p) == Some(sea))
                });
                combine(
                    neighbor_provinces(w, id)
                        .chain(ports)
                        .filter(|&p| {
                            w.province(p)
                                .and_then(|p| p.owner.as_deref())
                                .is_some_and(|owner| {
                                    owner == tag
                                        || w.opinion_milli(tag, owner).is_some_and(|n| n > 0)
                                })
                        })
                        .map(|p| nested(Target::Province(p), x)),
                    false,
                )
            }
            AnyNeighborProvince(x) => c.current.province().map_or(TriBool::Unknown, |id| {
                combine(
                    neighbor_provinces(self.world, id).map(|p| nested(Target::Province(p), x)),
                    false,
                )
            }),
            NumOfOwnedProvincesWith { value, body } => {
                c.current.country().map_or(TriBool::Unknown, |tag| {
                    at_least(
                        *value,
                        self.world
                            .owned_land_provinces(tag)
                            .map(|p| nested(Target::Province(p), body)),
                    )
                })
            }
            AllStateProvince(x) => c.current.country().map_or(TriBool::Unknown, |tag| {
                combine(
                    self.world
                        .owned_state_provinces(tag)
                        .map(|id| nested(Target::Province(id), x)),
                    true,
                )
            }),
            AnyOwnedProvince(x) | AllOwnedProvince(x) => {
                c.current.country().map_or(TriBool::Unknown, |tag| {
                    combine(
                        self.world
                            .owned_land_provinces(tag)
                            .map(|id| nested(Target::Province(id), x)),
                        !matches!(e, AnyOwnedProvince(_)),
                    )
                })
            }
            _ => self.predicate(c, e).map_or(TriBool::Unknown, Into::into),
        }
    }

    fn parliament(&self, tag: &str) -> Option<&crate::ParliamentState> {
        let w = self.world;
        let state = w.country(tag)?.parliament();
        match w.ordinary_parliament_status(tag, self.date, self.humans) {
            Ok(()) => Some(state),
            Err(crate::ParliamentBlock::Ineligible)
                if tag != crate::REBEL_TAG
                    && w.owned_land_provinces(tag).next().is_some()
                    && state.seats.is_empty()
                    && state.phase == crate::ParliamentPhase::Idle =>
            {
                Some(state)
            }
            _ => None,
        }
    }

    fn predicate<'expr>(&self, c: &View<'_>, e: &'expr TriggerExpr) -> Option<bool> {
        use TriggerExpr::*;
        let w = self.world;
        let s = &w.script_state;
        let tag = c.current.country();
        let id = c.current.province();
        let country = || self.country_at(tag?);
        let province = || w.province(id?);
        let other = |r| c.resolve(w, r)?.country();
        let pid = |r: &ScopeRef| c.resolve(w, r)?.province();
        let faith = || {
            country()
                .and_then(|a| a.religion.as_ref())
                .or_else(|| province()?.religion.as_ref())
        };
        let culture = || {
            country()
                .and_then(|a| a.primary_culture.as_ref())
                .or_else(|| province()?.culture.as_ref())
        };
        let state = || w.estates.countries.get(tag?);
        let attribute = |name: &str| {
            Some(
                w.government_attributes
                    .get(tag?)
                    .is_some_and(|set| set.contains(name)),
            )
        };
        let flag = |name: &str| {
            Some(
                s.country_flags
                    .get(tag?)
                    .is_some_and(|set| set.contains(name)),
            )
        };

        Some(match e {
            HasEstate(x) => state().is_some_and(|st| st.slots.contains_key(x)),
            HasAnyEstates => state().is_some_and(|st| !st.slots.is_empty()),
            HasEstatePrivilege(x) => {
                // An undeclared privilege is unknown even under negation.
                let def = w.estate_rules.privileges.get(x)?;
                state()
                    .and_then(|st| st.slots.get(&def.estate_id))
                    .is_some_and(|slot| slot.privileges.iter().any(|p| p.id == *x))
            }
            HasEstateAgenda(x) => state()
                .and_then(|st| st.active_agenda.as_ref())
                .is_some_and(|a| x.as_ref().is_none_or(|id| a.agenda_id == *id)),
            HasEstateAgendaAutoCompletion => flag("auto_complete_estate_agenda_all")?,
            HasDisabledEstate(x) => w.has_disabled_estate(tag?, x)?,
            IsCenterOfRevolution => {
                let id = id?;
                w.revolution
                    .history
                    .center
                    .current()
                    .is_some_and(|c| c.province == id)
            }
            HasRevolutionInProvince => {
                w.revolution_progress(id?) == crate::revolution_types::Progress::COMPLETE
            }
            IsRevolutionTarget => match self.history {
                Some(h) => {
                    h.declared_revolution_target
                        && w.historical_revolutionary(h.country.government.as_ref()?, self)?
                }
                None => w.is_revolution_target(tag?),
            },
            RevolutionTargetExists => w.revolution_target().is_some(),
            UsesRevolutionaryZeal => w.uses_revolutionary_zeal(tag?),
            HadGlobalFlag(x, days) => {
                s.global_flags.contains(x)
                    && s.global_flag_dates.get(x).is_some_and(|since| {
                        since
                            .checked_add_days(*days)
                            .is_some_and(|d| d <= self.date)
                    })
            }
            IsRevolutionary => match self.history {
                Some(h) => w.historical_revolutionary(h.country.government.as_ref()?, self)?,
                None => w.government_flag_at(tag?, "revolutionary", self.date)?,
            },
            HasParliament => w.has_parliament(tag?)?,
            HasActiveDebate => matches!(
                self.parliament(tag?)?.phase,
                crate::ParliamentPhase::Debating { .. }
            ),
            CurrentDebate(id) => {
                w.script_catalog.parliament_rules.issues.get(id)?;
                matches!(&self.parliament(tag?)?.phase, crate::ParliamentPhase::Debating { issue_id, .. } if issue_id == id)
            }
            HasSeatInParliament => self
                .parliament(province()?.owner.as_deref()?)?
                .seats
                .contains(&id?),
            HasActivePolicy(id) => {
                let tag = c.current.country()?;
                let def = w.script_catalog.policy_rules.definition(id)?;
                if !policy_definition_executable(def) {
                    return None;
                }
                w.country(tag)?.policies().active().contains_key(id)
            }
            HasReformOnLevel(level) => w.has_reform_on_level(tag?, *level)?,
            HasGovernmentMechanic(id) => {
                w.has_government_mechanic_at(tag?, id, self.date, self.humans)?
            }
            HasGovernmentPower {
                mechanic_id,
                power_id,
                at_least_milli,
            } => w.eval_has_government_power(
                tag?,
                mechanic_id,
                power_id,
                *at_least_milli,
                self.date,
                self.humans,
            )?,
            GovernmentPowerFrozen {
                mechanic_id,
                power_id,
            } => {
                w.eval_government_power_frozen(tag?, mechanic_id, power_id, self.date, self.humans)?
            }
            LocalAutonomyAboveMin(threshold_milli) => {
                let province = c.current.province()?;
                w.province_effective_autonomy_above_min_milli(province)? >= *threshold_milli
            }
            HasUnlockedGovernmentReform(id) => w.has_unlocked_government_reform(tag?, id)?,
            HaveHadReform(id) => w.have_had_reform(tag?, id)?,
            HasGovernmentAttribute(x) => {
                if w.has_government_content() {
                    let value = w.has_attribute_with_evaluator(tag?, x, self)?;
                    if let Some(id) = x
                        .strip_prefix("has_enabled_estate_")
                        .or_else(|| x.strip_prefix("has_unlocked_estate_"))
                    {
                        return w
                            .estate_rules
                            .definitions
                            .iter()
                            .any(|d| d.id == id)
                            .then_some(value);
                    }
                    return Some(value);
                }
                let present = attribute(x)?;
                if let Some(id) = x
                    .strip_prefix("has_enabled_estate_")
                    .or_else(|| x.strip_prefix("has_unlocked_estate_"))
                {
                    return w
                        .estate_rules
                        .definitions
                        .iter()
                        .any(|d| d.id == id)
                        .then_some(present);
                }
                if !present && !w.government_attribute_known(x) {
                    return None;
                }
                present
            }
            HasAbsolutismReductionForEstatePrivileges => {
                let present = if w.has_government_content() {
                    w.has_attribute(tag?, "has_halved_absolutism_reduction_gov")?
                } else {
                    attribute("has_halved_absolutism_reduction_gov")?
                };
                present || flag("has_halved_absolutism_reduction")?
            }
            EstateLoyalty {
                estate,
                value_milli,
            } => {
                let slots = &state()?.slots;
                if estate == "all" {
                    slots
                        .values()
                        .all(|s| i64::from(s.loyalty_milli) >= *value_milli)
                } else {
                    i64::from(slots.get(estate)?.loyalty_milli) >= *value_milli
                }
            }
            EstateTerritory {
                estate,
                value_milli,
            } => i64::from(state()?.slots.get(estate)?.land_share_milli) >= *value_milli,
            EstateInfluence {
                estate,
                value_milli,
            } => {
                i64::from(c.with_context(|ctx| w.estate_influence_in_scope(estate, self, ctx))?)
                    >= *value_milli
            }
            NumFreeBuildingSlots(n) => {
                w.province_building_slot_capacity(id?)?
                    .saturating_sub(province()?.buildings.len())
                    >= *n as usize
            }
            CurrentAge(id) => w.ages.current_age == *id,
            HasDisaster(id) => w.disasters.active.get(tag?).is_some_and(|d| d.id == *id),
            HasAnyDisaster => w.disasters.active.contains_key(tag?),
            HasDisasterProgress { id, value } => {
                w.disasters
                    .progress
                    .get(tag?)
                    .and_then(|p| p.get(id))
                    .copied()
                    .unwrap_or_default()
                    >= *value
            }
            CelestialReformPassed(id) => {
                let rules = &w.script_catalog().celestial_rules;
                if w.shadow_target.is_some()
                    || !rules.enabled
                    || !rules.reforms.iter().any(|d| d.id == *id)
                {
                    return None;
                }
                w.celestial().passed_reforms.contains(id)
            }
            IsEmperorOfChina => w.celestial_emperor() == Some(tag?),
            UsesMeritocracy => w.uses_meritocracy(tag?),
            DefenderOfFaith => w.is_defender_of_faith(tag?).ok()?,
            ReligiousBorder => {
                let t = tag?;
                let faith = w.country(t)?.religion.as_deref()?;
                neighbor_tags(w, t).any(|other| {
                    w.country(other)
                        .and_then(|c| c.religion.as_deref())
                        .is_some_and(|r| r != faith)
                })
            }
            HasKnownCountry => {
                let t = tag?;
                let visible = w.visibility_for(Some(t));
                w.landed_country_tags().any(|other| {
                    other != t
                        && w.owned_land_provinces(other)
                            .any(|id| visible.get(id as usize).is_some_and(|v| *v > 0))
                })
            }
            MonarchLeader => {
                let t = tag?;
                w.revolution_court(t).is_some_and(|court| {
                    w.generals().keys().any(|id| court.ruler_ref(*id).is_some())
                })
            }
            HasOwnerCulture => w.culture_status(id?)? == crate::CultureStatus::Primary,
            HasOwnerAcceptedCulture => w.culture_status(id?)? == crate::CultureStatus::Accepted,
            ProvinceIsOrAcceptsCulture => {
                matches!(
                    w.culture_status(id?)?,
                    crate::CultureStatus::Primary | crate::CultureStatus::Accepted
                )
            }
            HasOwnerReligion => {
                province()?.religion.as_deref()? == w.province_owner(id?)?.religion.as_deref()?
            }
            SecondaryReligion(faith) => country()?.secondary_religion.as_ref() == Some(faith),
            IsGreatPower => w.is_great_power(tag?)?,
            IsEmperor => w.hre.emperor.as_deref() == Some(tag?),
            IsElector => w.hre.electors.contains(tag?),
            IsPartOfHre => {
                if let Some(t) = tag {
                    w.is_hre_member(t)
                } else {
                    province()?.hre && !w.hre.dissolved
                }
            }
            IsFreeCity => w.hre.free_cities.contains(tag?),
            HreReligion(r) => w.hre.dominant_religion == *r,
            InLeague(r) => {
                if r == &w.hre_rules.default_dominant_religion {
                    w.hre.catholic_league.contains(tag?)
                } else if r == &w.hre_rules.default_heretic_religion {
                    w.hre.protestant_league.contains(tag?)
                } else {
                    return None;
                }
            }
            HreReligionLocked => w.hre.religion_locked,
            HreReligionTreaty => w.hre.religion_treaty,
            HreReformPassed(r) => w.hre.enacted_reforms.contains(r),
            IsPapalController => w.papacy.controller.as_deref() == Some(tag?),
            IsExcommunicated => w.papacy.excommunicated.contains_key(tag?),
            HasGoldenBull(b) => w.papacy.active_golden_bull.as_ref() == Some(b),
            IsAbsolutismActive => w.is_absolutism_active(),
            InGoldenAge => w
                .ages
                .countries
                .get(tag?)
                .and_then(|state| state.golden_age_until)
                .is_some_and(|end| self.date < end),
            HasHadGoldenAge => w
                .ages
                .countries
                .get(tag?)
                .is_some_and(|state| state.has_had_golden_age),
            IsReligionEnabled(id) => w.enabled_religions.contains(id),
            UsesFaithResource(kind) => faith_uses_authorized(w, tag?, *kind)?,
            HasAspect(id, true) => w
                .script_state
                .country_flags
                .get(tag?)
                .is_some_and(|flags| flags.contains(&crate::world::legacy_aspect_flag(id))),
            HasAspect(id, false) => w
                .church_account(tag?)
                .is_some_and(|a| a.selected.contains(id)),
            AspectCount(n) => w
                .church_account(tag?)
                .is_some_and(|a| a.selected.len() >= *n),
            HasActiveFervor(selector) => has_active_fervor_value(w, tag?, selector)?,
            IsReformationCenter => {
                province()?;
                w.papacy.reformation_centers.contains_key(&id?)
            }
            Always(v) => *v,
            HasSavedEventTarget(name) => {
                c.origin.event_targets.contains_key(name)
                    || s.global_event_targets.contains_key(name)
            }
            HasSavedGlobalEventTarget(name) => s.global_event_targets.contains_key(name),
            Compare(m, op, b) => op.matches(self.metric(c, m, c.current)?, *b),
            DevelopmentOfOverlordFraction(op, fraction) => {
                country()?;
                let total = |owner: &str| {
                    w.owned_land_provinces(owner).try_fold(0_i64, |sum, id| {
                        sum.checked_add(i64::try_from(w.province(id)?.development.total()?).ok()?)
                    })
                };
                let denominator = total(other(&ScopeRef::Overlord)?)?;
                if denominator == 0 {
                    return None;
                }
                op.matches(
                    total(tag?)?.checked_mul(1000)?,
                    denominator.checked_mul(*fraction)?,
                )
            }
            CompareCountry(m, op, r) => {
                country()?;
                let rhs = Target::Country(other(r)?);
                op.matches(self.metric(c, m, c.current)?, self.metric(c, m, rhs)?)
            }
            CompareModifiers(left, right) => {
                country()?;
                let read = |key| self.metric(c, &Metric::GlobalModifierValue(key), c.current);
                read(*left)? >= read(*right)?
            }
            CheckVariable(name, op, rhs) => {
                let target = c.current.owned()?;
                op.matches(s.variable(&target, name), s.operand(&target, rhs))
            }
            HasSpawnedRebels(kind) | HasRebelFaction(kind) => {
                let owner = c.current.owner(w)?;
                w.rebels.factions.iter().any(|(&id, f)| {
                    f.owner_country == owner
                        && (kind == "yes" || kind == "REB" || kind == &f.kind)
                        && c.current.province().is_none_or(|p| {
                            f.provinces.contains(&p)
                                || w.rebels.province_occupiers.get(&p) == Some(&id)
                        })
                        && (matches!(e, HasRebelFaction(_)) || w.rebels.has_army(id))
                })
            }
            MissionCompleted(m) => w.missions().contains(tag?, m),
            FullIdeaGroup(x) => country()?.idea_groups().iter().any(|g| {
                g.group == *x
                    && w.idea_rules()
                        .groups
                        .get(x)
                        .is_some_and(|d| g.purchased == d.ideas.len())
            }),
            IsPermanentClaim(r) => w.diplomacy().has_permanent_claim(other(r)?, id?),
            CountryOrSubjectHolds(r) | OwnsOrSubject(r) => {
                let (p, t) = if matches!(e, OwnsOrSubject(_)) {
                    (pid(r)?, tag?)
                } else {
                    (id?, other(r)?)
                };
                w.province(p)?.owner.as_deref().is_some_and(|owner| {
                    owner == t
                        || w.diplomacy()
                            .subject(owner)
                            .is_some_and(|s| s.overlord == t)
                })
            }
            HasTrader(r) => w
                .country(other(r)?)?
                .merchants
                .contains_key(c.current.node(w)?),
            IsNodeInTradeCompanyRegion => w.trade_graph().nodes()[c.current.node(w)?]
                .members
                .iter()
                .any(|&id| w.trade_company_region(id).is_some()),
            TradingPolicyInNode {
                node,
                policy,
                include_upgrade,
            } => {
                let node = c.resolve(w, node)?.node(w)?;
                w.has_trading_policy(tag?, node, policy, *include_upgrade)
            }
            DominantReligion(r) => {
                let expected = w.country(other(r)?)?.religion.as_deref()?;
                let mut counts = BTreeMap::new();
                let mut count = |id| {
                    if let Some(faith) = w.province(id).and_then(|p| p.religion.as_deref()) {
                        *counts.entry(faith).or_insert(0usize) += 1;
                    }
                };
                if let Some(tag) = tag {
                    w.owned_land_provinces(tag).for_each(count);
                } else {
                    for &id in &w.trade_graph().nodes()[c.current.node(w)?].members {
                        count(id);
                    }
                }
                let votes = counts.remove(expected).unwrap_or_default();
                votes > 0 && counts.values().all(|&n| n < votes)
            }
            StrongestTradePower(r) => match c.current {
                Target::TradeNode(n) => self.trading_power(n).for_country(other(r)?)?.1,
                _ => self.node_power(id?, other(r)?)?.1,
            },
            HasDiscovered(r) => {
                if let (Some(p), ScopeRef::Root, None, Some((owner, levels))) = (
                    id,
                    r,
                    self.cache,
                    self.discovery.and_then(|cache| cache.get()),
                ) && c.origin.root.country() == Some(owner.as_str())
                {
                    return Some(*levels.get(p as usize)? > 0);
                }
                let target = c.resolve(w, r)?;
                let (t, p) = if let Some(id) = id {
                    (target.country()?, id)
                } else {
                    (tag?, target.geographic_province(w)?)
                };
                if let Some(cache) = self.cache {
                    return cache.discovered(w, t, p);
                }
                let cached = self
                    .discovery
                    .map(|v| v.get_or_init(|| (t.to_owned(), w.visibility_for(Some(t)))));
                if let Some((country, levels)) = cached
                    && country == t
                {
                    *levels.get(p as usize)? > 0
                } else {
                    *w.visibility_for(Some(t)).get(p as usize)? > 0
                }
            }
            TagScope(reference) => tag? == other(reference)?,
            Tag(t) => tag? == t,
            WasTag(old) => w.was_tag(tag?, old),
            EndGameTagsBlocked => !s.global_flags.contains("augustus_allow_end_game_tags"),
            HasCustomIdeas => s.has_country_flag(tag?, "augustus_custom_ideas"),
            FormerColonialNation => w.is_former_colonial_nation(tag?),
            AdvisorSkill(kind, level) => w.has_advisor(tag?, self.date, kind, true, *level)?,
            Advisor(kind, employed) => w.has_advisor(tag?, self.date, kind, *employed, 0)?,
            HasEstateInfluenceModifier(estate, modifier) => w
                .estates()
                .countries
                .get(tag?)?
                .slots
                .get(estate)
                .is_some_and(|slot| {
                    slot.influence_modifiers
                        .iter()
                        .any(|m| m.desc_key == *modifier && m.expires_on > self.date)
                }),
            ConsortCulture(value) => {
                w.officeholder(tag?, crate::court::Role::Consort)?
                    .profile()
                    .culture
                    .as_deref()?
                    == value
            }
            IsOverseas => {
                let owner = province()?.owner.as_deref()?;
                let capital = w.country(owner)?.capital?;
                let continent = |id| w.script_geography.get(&id)?.continent.as_deref();
                continent(capital)? != continent(id?)? && !w.land_connected_to_capital(owner, id?)
            }
            InDeficit => country()?.finances.last_settlement()?.balance() < crate::Money::ZERO,
            HasAgeAbility(key) => w
                .ages()
                .countries
                .get(tag?)
                .is_some_and(|s| s.abilities.contains(key)),
            HasConsortRegency => {
                w.has_regency(tag?)
                    && w.person_id(tag?, crate::court::Role::Consort)
                        .and_then(|id| w.person(id))
                        .is_some_and(|p| p.office.regent)
            }
            DominantReligionName(key) => {
                let mut totals = std::collections::BTreeMap::new();
                for p in w.owned_land_provinces(tag?).filter_map(|id| w.province(id)) {
                    if let Some(faith) = p.religion.as_deref() {
                        *totals.entry(faith).or_insert(0u64) +=
                            p.development.total().unwrap_or_default();
                    }
                }
                let wanted = if key.eq_ignore_ascii_case("root") {
                    w.country(c.origin.root.country()?)?.religion.as_deref()?
                } else {
                    key
                };
                totals.into_iter().max_by_key(|(_, n)| *n)?.0 == wanted
            }
            WasPlayer => {
                self.humans.is_some() && !self.is_ai(tag?)
                    || s.has_country_flag(tag?, "augustus_was_player")
            }
            HasConsort => w.person_id(tag?, crate::court::Role::Consort).is_some(),
            HasRuler => w.person_id(tag?, crate::court::Role::Ruler).is_some(),
            IdeaGroupLevel(group, n) => w
                .country(tag?)?
                .idea_groups()
                .iter()
                .any(|g| g.group == *group && g.purchased >= *n),
            Exists(r) => c.resolve(w, r).is_some_and(|t| {
                t.country()
                    .is_none_or(|a| w.owned_land_provinces(a).next().is_some())
            }),
            Ai => self.is_ai(tag?),
            HasDlc(x) => {
                if w.script_catalog.enabled_dlcs.contains(x) {
                    true
                } else if w.script_catalog.known_dlcs.contains(x) {
                    false
                } else {
                    return None;
                }
            }
            HasGlobalFlag(x) => s.global_flags.contains(x),
            HadCountryFlag(x, days) => s
                .country_flag_dates
                .get(tag?)
                .and_then(|flags| flags.get(x))
                .is_some_and(|since| {
                    since
                        .checked_add_days(*days)
                        .is_some_and(|until| until <= self.date)
                }),
            HasPersonality(role, key) => w.has_personality(tag?, *role, key),
            AncestorPersonality(key) => w.ancestor_trait(tag?, key),
            HasRulerFlag(key) => w
                .officeholder(tag?, crate::court::Role::Ruler)
                .is_some_and(|p| p.office.flags.contains(key)),
            HasRulerModifier(key) => w.has_ruler_modifier(tag?, key, self.date),
            HasRegency => w.has_regency(tag?),
            HasHeir => w.person_id(tag?, crate::court::Role::Heir).is_some(),
            FemaleRuler => w.country(tag?)?.monarch.as_ref()?.female,
            PapacyActive => !w.papacy_rules.papal_tag.is_empty(),
            Dynasty(key) => {
                let ruler = |t: &str| {
                    if self.history.is_some() {
                        return self.country_at(t)?.monarch.as_ref()?.dynasty.as_deref();
                    }
                    w.officeholder(t, crate::court::Role::Ruler)?
                        .dynasty_id
                        .as_deref()
                };
                let target = match key.as_str() {
                    "ROOT" | "root" => ruler(c.origin.root.country()?)?,
                    "FROM" | "from" => ruler(c.from.country()?)?,
                    t if w.country(t).is_some() => ruler(t)?,
                    _ => key,
                };
                ruler(tag?)?.eq_ignore_ascii_case(target)
            }
            HasCountryFlag(x) => match self.history {
                Some(h) => h.flags?.contains(x),
                None => s.has_country_flag(tag?, x),
            },
            HasProvinceFlag(x) => s.province_flags.get(&id?).is_some_and(|f| f.contains(x)),
            HasCountryModifier(x) => {
                w.has_ruler_modifier(tag?, x, self.date)
                    || s.country_modifiers
                        .get(tag?)
                        .is_some_and(|v| v.iter().any(|m| m.id == *x))
            }
            HasTradeCompanyInvestmentInArea(investor, investment) => {
                w.has_trade_company_investment_in_area(other(investor)?, id?, investment)
            }
            NumInvestmentsInTradeCompanyRegion(investment, value) => {
                w.num_investments_in_trade_company_region(other(&ScopeRef::Root)?, id?, investment)
                    >= *value as usize
            }
            HasProvinceModifier(x) if x == "in_trade_company" => w.is_in_trade_company(id?),
            HasProvinceModifier(x) => s
                .province_modifiers
                .get(&id?)
                .is_some_and(|v| v.iter().any(|m| m.id == *x)),
            IsSubjectOfType(name) => subject_type(w, tag?) == Some(name.as_str()),
            IsSubjectOfTypeWithOverlord(r, name) => {
                let actor = tag?;
                subject_overlord(w, actor) == Some(other(r)?)
                    && subject_type(w, actor) == Some(name.as_str())
            }
            HasSubjectOfType(name) => {
                subject_tags(w, tag?).any(|subject| subject_type(w, subject) == Some(name.as_str()))
            }
            SameOverlord(r) => {
                let other = other(r)?;
                subject_overlord(w, tag?)
                    .is_some_and(|overlord| subject_overlord(w, other) == Some(overlord))
            }
            IsRival(r) => w.diplomacy().rival(tag?, other(r)?),
            IsEnemy(r) => w.diplomacy().enemy(tag?, other(r)?),
            IsColonialNation | IsColonialNationOf(_) | HasColonialParent => {
                let parent = self
                    .history
                    .map_or_else(|| w.diplomacy(), |h| h.diplomacy)
                    .subject(tag?)
                    .filter(|s| s.kind == crate::SubjectKind::Colony);
                if let IsColonialNationOf(r) = e {
                    let target = other(r)?;
                    parent.is_some_and(|s| s.overlord == target)
                } else {
                    parent.is_some()
                }
            }
            SubjectType(kind) => w.diplomacy().subject(tag?).is_some_and(|s| s.kind == *kind),
            SubjectOf(r, kind) => {
                let target = other(r)?;
                let tag = tag?;
                w.diplomacy()
                    .subject(tag)
                    .is_some_and(|s| s.overlord == target && kind.is_none_or(|k| s.kind == k))
                    || (kind.is_none() && w.diplomacy().tributary_overlord(tag) == Some(target))
            }
            OverlordOf(r) => subject_overlord(w, other(r)?) == Some(tag?),
            HasInstitution(key) => match &c.current {
                Target::TradeNode(_) => return None,
                Target::Province(p) => w.institutions.progress(*p, key) == crate::FULL_PROGRESS,
                Target::Country(t) => w.institutions.embraced(t, key),
            },
            IsInstitutionEnabled(key) => w.institutions.origins.contains_key(key),
            TechnologyGroup(x) => match self.history {
                Some(h) => h.technology_group? == x,
                None => w.active_technology_group(tag?)? == x,
            },
            Government(x) => {
                if w.has_government_content() {
                    // 未知政体 ID 不能退化为确定否定，否则 NOT 会越权为真。
                    w.government_rules().government(x)?;
                    country()?.government.as_ref()?.kind == *x
                } else {
                    match self.history {
                        Some(h) => h.government? == x,
                        None => w.institution_rules().governments.get(tag?)? == x,
                    }
                }
            }
            HasReform(x) => {
                if w.has_government_content() {
                    w.government_rules()
                        .has_selected_reform(country()?.government.as_ref()?, x)
                } else {
                    match self.history {
                        Some(h) => h.reforms?.contains(x),
                        None => w.institution_rules().reforms.get(tag?)?.contains(x),
                    }
                }
            }
            ProvinceHasCenterOfTradeOfLevel(level) => w.trade_center_level(id?) >= *level,
            IsState => match w.land_status(province()?.owner.as_deref()?, id?) {
                LandStatus::State => true,
                LandStatus::Territory => false,
                _ => return None,
            },
            IsStateCore(r) | IsTerritorialCore(r) => {
                province()?;
                let grade = if matches!(e, IsStateCore(_)) {
                    CoreGrade::Full
                } else {
                    CoreGrade::Territorial
                };
                w.core_grade(other(r)?, id?) == Some(grade)
            }
            IsIsland => w.is_island(id?),
            HighestValueTradeNode | StrongestInHighestNode => {
                let local = std::sync::OnceLock::new();
                let (node, leader) = self
                    .trade_rank
                    .unwrap_or(&local)
                    .get_or_init(|| w.highest_trade_node())
                    .as_ref()?;
                if matches!(e, StrongestInHighestNode) {
                    tag? == leader
                } else {
                    c.current.node(w)? == node.as_str()
                }
            }
            HasPort => w.port_sea(id?).is_some(),
            IsSea => province()?.kind == ProvinceKind::Sea,
            InCapitalArea => {
                let capital = w.country(province()?.owner.as_deref()?)?.capital?;
                w.script_geography.get(&capital)?.area.as_ref()?
                    == w.script_geography.get(&id?)?.area.as_ref()?
            }
            Terrain(name) => w.script_geography.get(&id?)?.terrain.as_ref()? == name,
            SameContinent(reference) => {
                let continent = |target: &Target<'_>| {
                    let province = target.geographic_province(w)?;
                    w.script_geography
                        .get(&province)?
                        .continent
                        .as_deref()
                        .filter(|s| !s.is_empty())
                };
                continent(&c.current)? == continent(&c.resolve(w, reference)?)?
            }
            Area(target) | Region(target) | Superregion(target) | Continent(target) => {
                let key = |id| {
                    let geo = w.script_geography.get(&id)?;
                    match e {
                        Area(_) => geo.area.as_deref(),
                        Region(_) => geo.region.as_deref(),
                        Superregion(_) => geo.superregion.as_deref(),
                        _ => geo.continent.as_deref(),
                    }
                };
                let here = key(id?)?;
                match target {
                    GeographicTarget::Name(name) => here == name,
                    GeographicTarget::Scope(r) => {
                        let other = c.resolve(w, r)?.geographic_province(w)?;
                        here == key(other)?
                    }
                }
            }
            WarLeader(r, attacker) => {
                let target = other(r)?;
                let side = if *attacker {
                    crate::WarSide::Attacker
                } else {
                    crate::WarSide::Defender
                };
                w.wars_of(tag?).any(|war| war.leader(side) == target)
            }
            IndependenceWar => w
                .wars_of(tag?)
                .any(|war| matches!(war.casus_belli(), crate::CasusBelli::ColonialIndependence)),
            IsSubject => subject_overlord(w, tag?).is_some(),
            IsOverseasSubject => {
                let Some(overlord) = subject_overlord(w, country()?.tag()) else {
                    return Some(false);
                };
                let continent =
                    |capital: u32| w.script_geography.get(&capital)?.continent.as_deref();
                continent(country()?.capital?)? != continent(w.country(overlord)?.capital?)?
            }
            IsInDeficit => {
                let tag = tag?;
                let budget = match self.income.and_then(|cache| cache.ledger) {
                    Some(ledger) => w.monthly_budget_with_trade(tag, || ledger.income(w, tag)),
                    None => w.country_monthly_budget(tag),
                }?;
                budget.balance() < Money::ZERO
            }
            IsMigratoryTribe => w.government_flag_at(tag?, "allow_migration", self.date)?,
            IsPrimitive => {
                let rules = w.institution_rules();
                rules
                    .primitive_technology_groups
                    .contains(rules.technology_groups.get(country()?.tag())?)
            }
            SameDynasty(r) => {
                let left = country()?.monarch.as_ref()?.dynasty.as_ref()?;
                let right = self
                    .country_at(other(r)?)?
                    .monarch
                    .as_ref()?
                    .dynasty
                    .as_ref()?;
                left == right
            }
            IsAtWar => w.wars_of(tag?).next().is_some(),
            WarWith(r) => w.at_war(tag?, other(r)?),
            IsInWar(filter) => {
                country()?;
                let current = tag?;
                let resolve = |target: Option<&'expr WarCountry>| match target {
                    None => Some(None),
                    Some(WarCountry::Current) => Some(Some(current)),
                    Some(WarCountry::Scope(r)) => other(r).map(Some),
                };
                let attacker = resolve(filter.attacker_leader.as_ref())?;
                let defender = resolve(filter.defender_leader.as_ref())?;
                let attacking = resolve(filter.attackers.as_ref())?;
                let defending = resolve(filter.defenders.as_ref())?;
                let cb = filter.casus_belli.as_deref();
                if cb.is_some_and(|id| !w.diplomacy_rules().war_goals.contains_cb(id)) {
                    return None;
                }
                w.wars_of(current).any(|war| {
                    attacker.is_none_or(|a| war.attacker() == a)
                        && defender.is_none_or(|d| war.defender() == d)
                        && attacking.is_none_or(|a| war.attackers().contains_key(a))
                        && defending.is_none_or(|d| war.defenders().contains_key(d))
                        && cb.is_none_or(|id| {
                            war.historical_goal()
                                .map(|goal| goal.casus_belli.as_str())
                                .filter(|key| !key.is_empty())
                                .unwrap_or_else(|| crate::WarGoalRules::cb_key(war.casus_belli()))
                                == id
                        })
                })
            }
            DefendingAgainstLeader(r) => {
                let defender = tag?;
                country()?;
                let attacker = other(r)?;
                w.wars_of(defender)
                    .any(|war| war.defender() == defender && war.attacker() == attacker)
            }
            InTradeRange(r) => w.province_in_trade_range(other(r)?, id?)?,
            WarWithDefenderLeader(r) => {
                country()?;
                let leader = other(r)?;
                w.wars_of(tag?).any(|war| war.defender() == leader)
            }
            WarWithAttacker(r) => {
                country()?;
                let attacker = other(r)?;
                w.wars_of(tag?)
                    .any(|war| war.attackers().contains_key(attacker))
            }
            IsBankrupt => country()?
                .finances
                .bankrupt_until()
                .is_some_and(|d| d > self.date),
            HasIdeaGroup(x) => country()?.idea_groups().iter().any(|g| g.group == *x),
            HasIdea(x) => {
                let a = tag?;
                let groups = country()?.idea_groups();
                groups.iter().any(|g| {
                    w.idea_rules().groups.get(&g.group).is_some_and(|d| {
                        d.ideas.iter().take(g.purchased).any(|i| i.id == *x)
                            || (g.purchased == d.ideas.len() && d.bonus.id == *x)
                    })
                }) || w.effective_national_ideas(a).is_some_and(|d| {
                    let (n, full) = d.progress(groups);
                    d.ideas.iter().take(n).any(|i| i.id == *x) || (full && d.ambition.id == *x)
                })
            }
            UsesDoom => w.doom_micro(tag?).is_some(),
            Religion(x) => faith()? == x,
            ReligionGroup(x) => {
                w.religion_rules()
                    .matches_group(faith()?, x, || match &c.origin.root {
                        ScopeTarget::Country(tag) => self.country_at(tag)?.religion.as_deref(),
                        ScopeTarget::Province(id) => w.province(*id)?.religion.as_deref(),
                    })?
            }
            HasReligiousSchoolOf(r) => matches!(
                (w.religious_school(country()?.tag()), w.religious_school(other(r)?)),
                (Some((ours, _)), Some((theirs, _))) if ours == theirs
            ),
            CultureGroup(x) => w.script_culture_group(culture()?)? == x,
            PrimaryCulture(x) => country()?.primary_culture.as_ref()? == x,
            SamePrimaryCulture(reference) => {
                country()?.primary_culture.as_ref()?
                    == self
                        .country_at(other(reference)?)?
                        .primary_culture
                        .as_ref()?
            }
            AcceptedCulture(x) => {
                country()?.accepted_cultures.contains(x)
                    || country()?.primary_culture.as_ref() == Some(x)
            }
            Owns(r) => w.province(pid(r)?)?.owner.as_deref() == Some(tag?),
            OwnsCoreProvince(r) => {
                let p = w.province(pid(r)?)?;
                p.owner.as_deref() == Some(tag?) && p.cores.contains(tag?)
            }
            Controls(r) => w.province(pid(r)?)?.controller.as_deref() == Some(tag?),
            Capital(r) => country()?.capital == Some(pid(r)?),
            TradeEmbargoBy(r) => w.embargoes(other(r)?, tag?),
            TradeEmbargoing(r) => w.embargoes(tag?, other(r)?),
            MarriageWith(r) => w.diplomacy().married(tag?, other(r)?),
            SeniorUnionWith(r) => w.diplomacy().senior_union_with(tag?, other(r)?),
            AllianceWith(r) => match r {
                ScopeRef::CountryTag(target) => w.diplomacy().allied(tag?, target),
                _ => w.diplomacy().allied(tag?, other(r)?),
            },
            GuaranteedBy(r) => w.diplomacy().guarantees(other(r)?, tag?),
            HasGuaranteed(r) => w.diplomacy().guarantees(country()?.tag(), other(r)?),
            HasAggressiveExpansion(target, value) => {
                let ae = w
                    .diplomacy()
                    .aggressive_expansion_milli(tag?, other(target)?);
                ae > 0 && value.is_none_or(|(op, threshold)| op.matches(-i64::from(ae), threshold))
            }
            HasNamedOpinion { who, id, value } => {
                w.diplomacy_rules().opinions.get(id)?.value_milli?;
                w.diplomacy()
                    .opinion_modifiers(country()?.tag(), other(who)?)
                    .iter()
                    .any(|entry| {
                        matches!(
                            &entry.kind,
                            crate::OpinionModifierKind::Named { id: name, expires_on }
                                if name == id && expires_on.is_none_or(|until| self.date < until)
                        ) && value.is_none_or(|(op, threshold)| {
                            op.matches(i64::from(entry.value_milli), threshold)
                        })
                    })
            }
            ProvinceUnitCount(unit, op, value) => {
                let need = match op {
                    CompareOp::Ge | CompareOp::Lt => *value,
                    _ => value.saturating_add(1),
                };
                let limit = usize::try_from(need).unwrap_or(usize::MAX);
                let count = province_units(w, id?, c.origin.root.owner(w)?, *unit, limit);
                op.matches(i64::try_from(count).ok()?, *value)
            }
            ProvinceUnitOwner(unit, r) => {
                let owner = other(r)?;
                province_units(w, id?, owner, *unit, 1) != 0
            }
            TruceWith(r) => w.truce_between(tag?, other(r)?).is_some(),
            HasTruce => w.truces_of(tag?).next().is_some(),
            IsNeighborOf(r) => {
                let b = other(r)?;
                tag? != b
                    && w.owned_land_provinces(tag?).any(|p| {
                        w.land_neighbors(p).is_some_and(|ns| {
                            ns.keys()
                                .any(|n| w.province(*n).and_then(|p| p.owner.as_deref()) == Some(b))
                        })
                    })
            }
            ProvinceId(p) => id? == *p,
            OwnedBy(r) => province()?.owner.as_deref() == Some(c.resolve(w, r)?.owner(w)?),
            ControlledBy(r) => province()?.controller.as_deref() == Some(other(r)?),
            IsCore(r) => province()?.cores.contains(other(r)?),
            IsClaim(r) => w.diplomacy().has_claim(other(r)?, id?),
            IsCapital => w.province_owner(id?).is_some_and(|a| a.capital == id),
            IsCity => w.is_city(id?),
            IsEmpty => province()?.kind == ProvinceKind::Land && province()?.owner.is_none(),
            IsColony => w.colonies().active_colonies.contains_key(&id?),
            ColonialRegion(region) => {
                w.colony_rules()
                    .regions
                    .get(&c.current.geographic_province(w)?)
                    == Some(region)
            }
            Culture(x) => province()?.culture.as_ref()? == x,
            TradeGoods(x) => province()?.trade_good.as_ref()? == x,
            HasBuilding(x) => province()?.buildings.contains(x),
            _ => return None,
        })
    }

    fn metric(&self, c: &View<'_>, m: &Metric, target: Target<'_>) -> Option<i64> {
        use Metric::*;
        let w = self.world;
        let t = target.country();
        let p = target.province();
        let a = || self.country_at(t?);
        let d = || Some(w.province(p?)?.development);
        let milli = |v: Money| i64::try_from((v * Money::from(1000)).trunc()).ok();
        let income = || match self.income {
            Some(cache) => cache.monthly(w, t?),
            None => w.projected_monthly_income(t?),
        };
        Some(match m {
            CrownLandShare => w.estates.countries.get(t?)?.crown_land_milli.into(),
            NumOfEstatePrivileges(x) => {
                w.estates.countries.get(t?)?.slots.get(x)?.privileges.len() as i64
            }
            EstateLoyaltyMetric(x) => w
                .estates
                .countries
                .get(t?)?
                .slots
                .get(x)?
                .loyalty_milli
                .into(),
            EstateTerritoryMetric(x) => w
                .estates
                .countries
                .get(t?)?
                .slots
                .get(x)?
                .land_share_milli
                .into(),
            EstateInfluenceMetric(x) => {
                i64::from(c.with_context(|ctx| w.estate_influence_in_scope(x, self, ctx))?)
            }
            HreSize => w.hre_members().len() as i64,
            ImperialInfluence => w.hre.authority_milli.into(),
            NumOfFreeCities => w.hre.free_cities.len() as i64,
            NumOfElectors => w.hre.electors.len() as i64,
            PapalInfluence => w
                .papacy
                .countries
                .get(t?)
                .map_or(0, |s| s.influence_milli.into()),
            InvestedPapalInfluence => w
                .papacy
                .countries
                .get(t?)
                .map_or(0, |s| s.invested_influence.into()),
            ReformDesire => w.papacy.reform_desire_milli.into(),
            CuriaTreasury => milli(w.papacy.curia_treasury)?,
            Mercantilism => a()?.mercantilism_milli.into(),
            NumOfCardinals => w.cardinal_count(t?) as i64,
            Absolutism => a()?.absolutism_milli.into(),
            MaxAbsolutism => w.max_absolutism(t?).into(),
            Splendor => w
                .ages
                .countries
                .get(t?)
                .map_or(0, |s| i64::from(s.splendor)),
            NumOfAgeRewards => w
                .ages
                .countries
                .get(t?)
                .map_or(0, |s| s.abilities.len() as i64),
            NumOfContinents => w
                .owned_land_provinces(t?)
                .filter_map(|id| w.script_geography.get(&id)?.continent.as_ref())
                .collect::<BTreeSet<_>>()
                .len() as i64,
            NumAcceptedCultures => a()?.accepted_cultures.len() as i64,
            NumOfVassals => {
                let tag = t?;
                w.diplomacy()
                    .subjects
                    .values()
                    .filter(|s| s.overlord == tag && s.kind == crate::SubjectKind::Vassal)
                    .count() as i64
            }
            LandForcelimit => w.country_land_force_limit(t?)?.try_into().ok()?,
            CurrentInstitution => w
                .institution_rules()
                .definitions
                .iter()
                .filter(|def| match &target {
                    Target::TradeNode(_) => false,
                    Target::Country(t) => w.institutions.embraced(t, &def.id),
                    Target::Province(id) => {
                        w.institutions.progress(*id, &def.id) == crate::FULL_PROGRESS
                    }
                })
                .count() as i64,
            InstitutionProgress(key) => w.institutions.progress(p?, key).into(),
            Year => self.date.year().into(),
            Month => (self.date.month() - 1).into(),
            Treasury => milli(a()?.finances.treasury())?,
            MonthlyIncome => milli(income()?)?,
            YearsOfIncome => milli(
                a()?.finances
                    .treasury()
                    .checked_div(income()? * Money::from(12))?,
            )?,
            NumOfLoans => a()?.finances.loans().len() as i64,
            CurrentSizeOfParliament => self.parliament(t?)?.seats.len().try_into().ok()?,
            Manpower => a()?.manpower.as_ref()?.available.try_into().ok()?,
            ManpowerPercentage => {
                let pool = w.country_manpower(t?)?;
                (u128::from(pool.available) * 1000 / u128::from(pool.capacity.max(1)))
                    .try_into()
                    .ok()?
            }
            MonthlyAdm | MonthlyDip | MonthlyMil => w.monthly_monarch_power(t?)?[match m {
                MonthlyAdm => 0,
                MonthlyDip => 1,
                _ => 2,
            }],
            TariffValue => w.tariff_permille(t?)?,
            LibertyDesire => w.liberty_desire(t?)?.into(),
            NumOfColonists => w.colonist_capacity(t?).into(),
            NumOfGenerals => {
                let tag = t?;
                w.generals()
                    .values()
                    .filter(|g| g.country == tag && !g.is_naval())
                    .count() as i64
            }
            TradeIncomePercentage => {
                let tag = t?;
                let budget = w.estimated_monthly_budget::<false>(tag, || w.trade_income(tag))?;
                let total = budget.total_income();
                if total.is_zero() {
                    0
                } else {
                    milli(budget.trade.checked_div(total)?)?
                }
            }
            TradeShare(r) => {
                let actor = c.resolve(w, r)?.country()?;
                match target {
                    Target::TradeNode(node) => self.trading_power(node).for_country(actor)?.0,
                    _ => self.node_power(p?, actor)?.0,
                }
            }
            ArmySizePercentage | NavySizePercentage => {
                let (size, limit) = if matches!(m, ArmySizePercentage) {
                    (ArmySize, w.country_land_force_limit(t?)?)
                } else {
                    (NavySize, w.country_naval_force_limit(t?)?)
                };
                (self.metric(c, &size, target)? * 1000).checked_div(i64::try_from(limit).ok()?)?
            }
            ArmySize if t.is_none() => return None,
            NavySize if t.is_none() => return None,
            ArmySize => w
                .army_rows()
                .values()
                .filter(|a| Some(a.country.as_str()) == t)
                .map(|a| a.regiments.len() as i64)
                .sum(),
            NavySize => w
                .fleets()
                .values()
                .filter(|a| Some(a.country.as_str()) == t)
                .map(|a| a.ships.len() as i64)
                .sum(),
            Stability => a()?.stability.into(),
            NumOfAllies => w.diplomacy().allies_of(t?).count() as i64,
            NumOfFreeDiplomaticRelations => {
                let tag = a()?.tag();
                w.relation_slots(tag)
                    .saturating_sub(w.diplomacy().used_relation_slots(tag))
                    .try_into()
                    .ok()?
            }
            NumOfRoyalMarriages => {
                let tag = t?;
                w.diplomacy()
                    .succession
                    .marriages
                    .keys()
                    .filter(|(left, right)| left == tag || right == tag)
                    .count() as i64
            }
            NumOfSubjects => subject_tags(w, t?).count() as i64,
            NumOfNonTributarySubjects => {
                let t = t?;
                w.diplomacy()
                    .subjects
                    .values()
                    .filter(|s| s.overlord == t)
                    .count() as i64
            }
            NumSubjectsOfType {
                type_id,
                liberty_desire,
            } => subject_tags(w, t?)
                .filter(|subject| {
                    subject_type(w, subject) == Some(type_id.as_str())
                        && liberty_desire.is_none_or(|(op, value)| {
                            w.liberty_desire(subject)
                                .is_some_and(|desire| op.matches(desire.into(), value))
                        })
                })
                .count() as i64,
            WarScore => {
                let tag = t?;
                w.wars_of(tag)
                    .filter_map(|war| w.war_score(tag, war.id()))
                    .map(|s| s.total_milli)
                    .max()
                    .unwrap_or(0)
            }
            Isolationism => match w.isolationism(t?) {
                crate::Isolationism::Known(level) => i64::from(level) * crate::FAITH_MICRO_PER_UNIT,
                _ => return None,
            },
            Doom => w.doom_micro(t?)?,
            Corruption => i64::try_from(w.corruption(t?)? * Money::from(1_000_000)).ok()?,
            Prestige => a()?.prestige_milli.into(),
            Inflation => i64::try_from(a()?.finances.inflation * crate::Money::from(1000)).ok()?,
            RepublicanTradition | Devotion => {
                let expected = if matches!(m, RepublicanTradition) {
                    crate::ModifierKey::YearlyRepublicanTradition
                } else {
                    crate::ModifierKey::YearlyDevotion
                };
                w.active_government_balance(t?)
                    .filter(|(key, _)| *key == expected)
                    .map_or(0, |(_, v)| i64::from(v))
            }
            ArmyTradition => w.traditions(t?)?.army.balance_micro,
            NavyTradition => w.traditions(t?)?.navy.balance_micro,
            ArmyProfessionalism => {
                if w.shadow_target.is_some() {
                    return None;
                }
                i64::try_from(w.army_professionalism(a()?.tag()) * Money::from(1_000_000)).ok()?
            }
            Legitimacy => (!w.uses_meritocracy(t?)).then_some(a()?.legitimacy_milli.into())?,
            Meritocracy => milli(w.meritocracy(t?)?)?,
            CelestialReformCount => {
                if w.shadow_target.is_some() || !w.script_catalog().celestial_rules.enabled {
                    return None;
                }
                w.celestial().passed_reforms.len() as i64
            }
            ImperialMandate => milli(w.mandate()?)?,
            WarExhaustion => a()?.war_exhaustion_milli.into(),
            AdmPower => a()?.monarch_power.adm.into(),
            DipPower => a()?.monarch_power.dip.into(),
            MilPower => a()?.monarch_power.mil.into(),
            NumOfPorts => w
                .owned_land_provinces(t?)
                .filter(|id| w.port_sea(*id).is_some())
                .count() as i64,
            NumOfMissionaries => w.missionaries(t?)?.0.into(),
            CourtMetric(role, index) => {
                let p = w.officeholder(t?, *role)?;
                let v = p.profile();
                match index {
                    0 => v.adm.into(),
                    1 => v.dip.into(),
                    2 => v.mil.into(),
                    3 => v.age_at(self.date)?.into(),
                    _ => p.office.claim?.into(),
                }
            }
            Adm => a()?.monarch.as_ref()?.adm.into(),
            Dip => a()?.monarch.as_ref()?.dip.into(),
            Mil => a()?.monarch.as_ref()?.mil.into(),
            HeirAdm => a()?.heir.as_ref()?.adm.into(),
            HeirDip => a()?.heir.as_ref()?.dip.into(),
            HeirMil => a()?.heir.as_ref()?.mil.into(),
            AdmTech => a()?.adm_tech?.into(),
            DipTech => a()?.dip_tech?.into(),
            MilTech => a()?.mil_tech?.into(),
            TechDifference => {
                let levels = |tag: &str| {
                    let country = w.country(tag)?;
                    Some(
                        i64::from(country.adm_tech?)
                            + i64::from(country.dip_tech?)
                            + i64::from(country.mil_tech?),
                    )
                };
                levels(t?)? - levels(c.resolve(w, &ScopeRef::Prev)?.country()?)?
            }
            OverextensionPercentage => w.country_overextension_permille(t?)?.into(),
            ReligiousUnity => w.religious_unity_permille(t?)?.into(),
            FaithResource(kind) => faith_metric_value(w, t?, *kind)?,
            NumOfCities if self.subject_modifier => w
                .owned_land_provinces(t?)
                .filter(|&id| w.is_city(id))
                .count() as i64,
            NumOfCities => w.owned_land_provinces(t?).count() as i64,
            TotalDevelopment => w
                .owned_land_provinces(t?)
                .filter_map(|id| w.province(id)?.development.total())
                .sum::<u64>() as i64,
            Opinion(r) => w.opinion_milli(t?, c.resolve(w, r)?.country()?)?.into(),
            Trust(r) => milli(w.diplomatic_trust(t?, c.resolve(w, r)?.country()?)?)?,
            OwesFavors(r) => {
                let debtor = t?;
                let creditor = c.resolve(w, r)?.country()?;
                w.country(debtor)?;
                if debtor == creditor {
                    return None;
                }
                w.diplomacy().favors_owed_milli(debtor, creditor).into()
            }
            BaseTax => d()?.tax?.into(),
            BaseProduction => d()?.production?.into(),
            BaseManpower => d()?.manpower?.into(),
            Development => d()?.total()? as i64,
            LocalAutonomy => w.province(p?)?.local_autonomy_milli.into(),
            Nationalism => w.separatism_milli(p?).into(),
            NumOfRebelArmies => {
                let tag = t?;
                w.rebels
                    .army_factions
                    .values()
                    .filter(|id| {
                        w.rebels
                            .factions
                            .get(id)
                            .is_some_and(|f| f.owner_country == tag)
                    })
                    .count() as i64
            }
            NumOfRebelControlledProvinces => w
                .owned_land_provinces(t?)
                .filter(|id| w.rebels.province_occupiers.contains_key(id))
                .count() as i64,
            Unrest => milli(w.province_unrest(p?, self.date)?)?,
            GovernmentReformProgress => {
                if !w.has_government_content() {
                    return None;
                }
                a()?.reform_progress_milli
            }
            RevolutionSpread => {
                if let Some(id) = p {
                    i64::from(w.revolution_progress(id).points().0)
                } else {
                    let c = w.revolution_coverage(t?).states;
                    (c.completed * 100000 / c.eligible.max(1)) as i64
                }
            }
            PowerProjection => i64::from(w.power_projection(t?)),
            GreatPowerRank => w.great_power_rank(t?)? as i64,
            NumOfGreatPowers => w.num_of_great_powers()? as i64,
            GovernmentRank => w.effective_rank(t?)?.into(),
            ReformLevel => i64::try_from(w.reform_level(t?)?).ok()?,
            GlobalModifierValue(key) => {
                let value = w.country_modifier_breakdown(t?, *key)?;
                let flat = value.flat_total.checked_mul(Money::from(1_000_000))?;
                i64::try_from(flat.trunc())
                    .ok()?
                    .checked_add(value.permille_total.checked_mul(1_000)?)?
            }
        })
    }

    /// A subscriber with an unknown guard is not selected. Within an effect
    /// chain that same result must abort the chain instead of entering else.
    pub(super) fn select_branch<'b>(
        &self,
        c: &ScopeContext,
        branches: &'b [(TriggerExpr, Vec<EffectStmt>)],
        otherwise: &'b [EffectStmt],
        on_unknown: impl FnOnce(&TriggerExpr) -> Result<&'b [EffectStmt], ScriptError>,
    ) -> Result<&'b [EffectStmt], ScriptError> {
        for (limit, branch) in branches {
            match self.eval_tri(c, limit) {
                TriBool::True => return Ok(branch),
                TriBool::False => {}
                TriBool::Unknown => return on_unknown(limit),
            }
        }
        Ok(otherwise)
    }

    /// Only the condition being evaluated can determine the failure domain.
    pub(super) fn effect_condition(
        &self,
        c: &ScopeContext,
        condition: &TriggerExpr,
    ) -> Result<bool, ScriptError> {
        match self.eval_tri(c, condition) {
            TriBool::True => Ok(true),
            TriBool::False => Ok(false),
            TriBool::Unknown => Err(Self::unknown_condition(condition)),
        }
    }

    pub(super) fn unknown_condition(condition: &TriggerExpr) -> ScriptError {
        use TriggerExpr::*;
        let mut leaf = condition;
        while let Not(inner) | HiddenTrigger(inner) | ScriptDescription(_, inner) = leaf {
            leaf = inner;
        }
        match leaf {
            HasActivePolicy(_) => crate::PolicyBlock::Unknown.into(),
            HasGovernmentPower { .. } | HasGovernmentMechanic(_) => {
                ScriptError::Mechanic(crate::MechanicBlock::UnsupportedTrigger)
            }
            UsesFaithResource(_)
            | HasActiveFervor(_)
            | HasAspect(..)
            | AspectCount(_)
            | IsReformationCenter
            | Compare(Metric::FaithResource(_) | Metric::Isolationism, ..) => {
                crate::FaithBlock::UnknownCondition.into()
            }
            _ => ScriptError::Unavailable,
        }
    }

    fn scaled(&self, c: &ScopeContext, base: u64, mods: &[Factor]) -> u64 {
        self.scale_factors(c, base, mods, false)
            .expect("optional weights ignore unknown modifiers")
    }

    pub(super) fn effect_weight_milli(
        &self,
        c: &ScopeContext,
        w: &WeightSpec,
    ) -> Result<u64, ScriptError> {
        self.scale_factors(c, w.base_milli, &w.modifiers, true)
    }

    fn scale_factors(
        &self,
        c: &ScopeContext,
        base: u64,
        mods: &[Factor],
        required: bool,
    ) -> Result<u64, ScriptError> {
        let mut n = u128::from(base);
        for f in mods {
            if n == 0 {
                break;
            }
            let applies = if required {
                self.effect_condition(c, &f.trigger)?
            } else {
                self.eval_bool(c, &f.trigger)
            };
            if applies {
                if f.factor_milli == 0 {
                    return Ok(0);
                }
                n = (n.saturating_mul(f.factor_milli.into()) / 1000).max(1)
            }
        }
        Ok(n.min(u64::MAX.into()) as u64)
    }

    pub fn eval_disaster_progress_milli(
        &self,
        c: &ScopeContext,
        rules: &[crate::DisasterProgressRule],
    ) -> i32 {
        rules
            .iter()
            .filter(|rule| self.eval_bool(c, &rule.trigger))
            .fold(0i32, |sum, rule| sum.saturating_add(rule.monthly_milli))
    }
    pub fn eval_weight_milli(&self, c: &ScopeContext, w: &WeightSpec) -> u64 {
        self.scaled(c, w.base_milli, &w.modifiers)
    }

    pub fn eval_mtth_days(&self, c: &ScopeContext, m: &MtthSpec) -> u64 {
        let milli = self.scaled(c, m.base_days_milli, &m.modifiers);
        if milli == 0 { 0 } else { (milli / 1000).max(1) }
    }
}

fn province_units(
    w: &World,
    province: u32,
    owner: &str,
    kind: ProvinceUnit,
    limit: usize,
) -> usize {
    match kind {
        ProvinceUnit::Land(kind) => w
            .army_rows()
            .values()
            .filter(|army| army.province == province && army.country == owner)
            .flat_map(|army| &army.regiments)
            .filter(|regiment| regiment.kind == kind)
            .take(limit)
            .count(),
        ProvinceUnit::Ship(kind) => w
            .fleets()
            .values()
            .filter(|fleet| fleet.province == province && fleet.country == owner)
            .flat_map(|fleet| fleet.ships.values())
            .filter(|model| {
                w.ship_definition(model)
                    .is_some_and(|ship| ship.kind == kind)
            })
            .take(limit)
            .count(),
    }
}

impl CompareOp {
    fn matches(self, a: i64, b: i64) -> bool {
        match self {
            Self::Eq => a == b,
            Self::Ne => a != b,
            Self::Gt => a > b,
            Self::Ge => a >= b,
            Self::Lt => a < b,
            Self::Le => a <= b,
        }
    }
}

fn subject_modifier_fact(expr: &TriggerExpr) -> bool {
    use TriggerExpr::*;
    match expr {
        Compare(metric, ..) | CompareCountry(metric, ..) => matches!(
            metric,
            Metric::Year
                | Metric::Month
                | Metric::Treasury
                | Metric::Stability
                | Metric::Prestige
                | Metric::Legitimacy
                | Metric::Inflation
                | Metric::WarExhaustion
                | Metric::AdmTech
                | Metric::DipTech
                | Metric::MilTech
                | Metric::NumOfCities
                | Metric::TotalDevelopment
                | Metric::NumOfSubjects
                | Metric::NumOfNonTributarySubjects
                | Metric::ArmySize
                | Metric::NavySize
                | Metric::AdmPower
                | Metric::DipPower
                | Metric::MilPower
                | Metric::BaseTax
                | Metric::BaseProduction
                | Metric::BaseManpower
                | Metric::Development
        ),
        And(_)
        | Or(_)
        | Not(_)
        | FirstMatch(_)
        | TriggerIf { .. }
        | ScriptDescription(..)
        | HiddenTrigger(_)
        | CalcTrueIf { .. }
        | Scope(..)
        | AnyOwnedProvince(_)
        | AllOwnedProvince(_)
        | AnySubjectCountry(_)
        | AllSubjectCountry(_)
        | CountOwned { .. }
        | NumOfOwnedProvincesWith { .. }
        | Always(_)
        | Tag(_)
        | TagScope(_)
        | Exists(_)
        | HasCountryFlag(_)
        | HadCountryFlag(..)
        | HasProvinceFlag(_)
        | HasGlobalFlag(_)
        | HasCountryModifier(_)
        | HasProvinceModifier(_)
        | HasDlc(_)
        | HasEstatePrivilege(_)
        | DevelopmentOfOverlordFraction(..)
        | HasGovernmentAttribute(_)
        | HasReform(_)
        | Government(_)
        | Religion(_)
        | ReligionGroup(_)
        | PrimaryCulture(_)
        | SamePrimaryCulture(_)
        | CultureGroup(_)
        | TechnologyGroup(_)
        | IsSubject
        | IsSubjectOfType(_)
        | IsSubjectOfTypeWithOverlord(..)
        | HasSubjectOfType(_)
        | SameOverlord(_)
        | IsColonialNation
        | IsColonialNationOf(_)
        | HasColonialParent
        | SubjectType(_)
        | SubjectOf(..)
        | OverlordOf(_)
        | IsAtWar
        | WarWith(_)
        | OwnedBy(_)
        | CheckVariable(..) => true,
        _ => false,
    }
}
