// SPDX-License-Identifier: GPL-3.0-only

use super::{
    Evaluator, GeographicTarget, MAX_SCOPE_DEPTH, Metric, ScopeContext, ScopeKind, ScopeRef,
    ScopeTarget, ScriptCatalog, TriBool, TriggerExpr,
};
use std::collections::{BTreeMap, BTreeSet};

/// Can the expression produce the requested *definite* value? Unknown is
/// neither true nor false, even under NOT. Dynamic leaves are conservative.
fn possible(expr: &TriggerExpr, want: bool, depth: u8, dlcs: &BTreeSet<String>) -> bool {
    use TriggerExpr::*;
    if depth > MAX_SCOPE_DEPTH {
        return false;
    }
    let child = |e, value| possible(e, value, depth + 1, dlcs);
    match expr {
        Unsupported => false,
        UsesFaithResource(_) | HasAspect(..) | AspectCount(_) | HasActiveFervor(_)
        | IsReformationCenter => true,
        Always(value) => *value == want,
        HasDlc(name) => dlcs.contains(name) == want,
        Not(e) => child(e, !want),
        And(xs) if want => xs.iter().all(|x| child(x, true)),
        And(xs) => xs.iter().any(|x| child(x, false)),
        Or(xs) if want => xs.iter().any(|x| child(x, true)),
        Or(xs) => xs.iter().all(|x| child(x, false)),
        TriggerIf { limit, body } if want => child(limit, false) || child(body, true),
        TriggerIf { limit, body } => child(limit, true) && child(body, false),
        Scope(_, body)
        | InstitutionOrigin(_, body)
        | ScriptDescription(_, body)
        | HiddenTrigger(body) => child(body, want),
        CalcTrueIf { amount, terms } => {
            if matches!(
                terms.as_slice(),
                [AllTradeNode(_) | AllTradeNodeMemberProvince(_)]
            ) {
                return true;
            }
            let n = terms.iter().filter(|x| child(x, want)).count();
            if want {
                n >= *amount
            } else {
                terms.len() - n < *amount
            }
        }
        GeoScope { body, all, .. } if *all != want => child(body, want),
        NumOfOwnedProvincesWith { value, body } | CountOwned { value, body, .. } if want => {
            *value == 0 || child(body, true)
        }
        AnyActiveTradeNode(body)
        | AnyCountryActiveInNode(body)
        | AnyTradeNodeMemberProvince(body)
        | AnyOwnedProvince(body)
        | AnyCountry(body)
        | AnyKnownCountry(body)
        | AnyAlly(body)
        | AnyProvince(body)
        | AnyNeighborCountry(body)
        | AnyFriendlyCoastBorderProvince(body)
        | AnyNeighborProvince(body)
        | AnySubjectCountry(body)
            if want =>
        {
            child(body, true)
        }
        AllStateProvince(body)
        | AllSubjectCountry(body)
        | AllTradeNode(body)
        | AllTradeNodeMemberProvince(body)
        | AllOwnedProvince(body)
        | AllCountry(body)
        | AllNeighborCountry(body)
            if !want =>
        {
            child(body, false)
        }
        // Empty collections can satisfy all or falsify any. Saved targets
        // depend on the event chain and can change between pulses.
        IsEmpty
        | IsColony
        | ColonialRegion(_)
        | HasSpawnedRebels(_)
        | HasRebelFaction(_)
        | HasSavedEventTarget(_)
        | HasSavedGlobalEventTarget(_)
        | CheckVariable(..)
        | SubjectType(_)
        | SubjectOf(..)
        | OverlordOf(_)
        | Area(_)
        | Region(_)
        | Superregion(_)
        | Continent(_)
        | SameContinent(_)
        | Terrain(_)
        | InCapitalArea
        | HasPort
        | HasInstitution(_)
        | IsInstitutionEnabled(_)
        | TechnologyGroup(_)
        | Government(_)
        | HasReform(_)
        | HighestValueTradeNode
        | StrongestInHighestNode
        | ProvinceHasCenterOfTradeOfLevel(_)
        | HasTradeCompanyInvestmentInArea(..)
        | NumInvestmentsInTradeCompanyRegion(..)
        | IsState
        | IsStateCore(_)
        | IsTerritorialCore(_)
        | IsCore(_)
        | IsIsland
        | IsSea => true,
        // 政策启用状态随命令、月结与资格清理变化，不能视为静态常量。
        HasActivePolicy(_) => true,
        _ => true,
    }
}

// Never descend into another scope, OR or NOT to infer a root tag.
fn required_tag(expr: &TriggerExpr) -> Option<&str> {
    match expr {
        TriggerExpr::Tag(t) => Some(t),
        TriggerExpr::And(xs) => xs.iter().find_map(required_tag),
        TriggerExpr::ScriptDescription(_, body) | TriggerExpr::HiddenTrigger(body) => {
            required_tag(body)
        }
        _ => None,
    }
}

#[derive(Debug, Default)]
struct Buckets {
    common: BTreeSet<String>,
    tagged: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Debug, Default)]
struct DecisionGates {
    required: Vec<(u8, TriggerExpr)>,
    local_vetoes: Vec<TriggerExpr>,
    vetoes: Vec<TriggerExpr>,
}

impl Buckets {
    fn insert(&mut self, id: &str, tag: Option<&str>) {
        let bucket = match tag {
            Some(t) => self.tagged.entry(t.to_owned()).or_default(),
            None => &mut self.common,
        };
        bucket.insert(id.to_owned());
    }
}

/// Derived only from the catalog. Share it across snapshots without changing
/// the catalog's serialized representation or save format.
#[derive(Debug, Default)]
pub(crate) struct ScriptIndex {
    pub(super) pulses: Vec<PulsePlan>,
    decisions: Buckets,
    decision_gates: BTreeMap<String, DecisionGates>,
    pub(crate) reform_keys: BTreeSet<crate::ModifierKey>,
    pub(crate) rank_keys: BTreeSet<crate::ModifierKey>,
    pub(crate) mechanic_keys: BTreeSet<crate::ModifierKey>,
    pub(crate) celestial_modifiers:
        BTreeMap<crate::ModifierKey, Vec<(usize, crate::ModifierValue)>>,
}

impl ScriptIndex {
    pub(crate) fn new(catalog: &ScriptCatalog) -> Self {
        let mut index = Self::default();
        let dlcs = &catalog.enabled_dlcs;
        // 规则决定可产出的键，国家和日期决定具体值。只索引前者。
        let rules = &catalog.government_rules;
        for reform in rules.reforms.values() {
            index
                .reform_keys
                .extend(reform.modifiers.iter().map(|m| m.0));
            for conditional in &reform.conditionals {
                index
                    .reform_keys
                    .extend(conditional.modifiers.iter().map(|m| m.0));
            }
        }
        for rank in rules.ranks.values() {
            index.rank_keys.extend(rank.modifiers.iter().map(|m| m.0));
        }
        for power in rules.mechanics.values().flat_map(|m| &m.powers) {
            for window in &power.modifiers {
                index
                    .mechanic_keys
                    .extend(window.values.iter().map(|m| m.0));
            }
        }
        for (i, item) in catalog.celestial_rules.static_modifiers.iter().enumerate() {
            if catalog.celestial_rules.enabled
                || matches!(
                    item.id.as_str(),
                    "corruption" | "over_extension" | "inverse_religious_unity"
                )
            {
                for clause in &item.clauses {
                    if let crate::CelestialClause::Modifier {
                        value: crate::CelestialModifier::Mapped(k, v),
                        ..
                    } = clause
                    {
                        index
                            .celestial_modifiers
                            .entry(*k)
                            .or_default()
                            .push((i, *v));
                    }
                }
            }
        }
        for (id, d) in &catalog.events {
            if d.is_triggered_only || d.mtth.is_none() || !possible(&d.trigger, true, 0, dlcs) {
                continue;
            }
            // 新信仰词法会让此前因触发器未知而沉睡的事件重新可达；这类事件必须
            // 先通过整树静态审计，不能带着未支持伴随写或残缺分支进入脉冲计划。
            if d.references_faith_lexeme()
                && !catalog
                    .audit_event(id)
                    .is_some_and(|audit| audit.dispatchable())
            {
                continue;
            }
            index
                .pulses
                .push(PulsePlan::new(id, d.kind, &d.trigger, dlcs));
        }
        for (id, d) in &catalog.decisions {
            if d.ai_will_do.base_milli != 0
                && possible(&d.potential, true, 0, dlcs)
                && possible(&d.allow, true, 0, dlcs)
                && (!d.references_faith_lexeme()
                    || catalog
                        .audit_decision(id)
                        .is_some_and(|audit| audit.is_supported()))
            {
                index.decisions.insert(
                    id,
                    required_tag(&d.potential).or_else(|| required_tag(&d.allow)),
                );
                let mut gates = DecisionGates::default();
                collect_guards(&d.potential, 0, &mut gates.required);
                collect_guards(&d.allow, 0, &mut gates.required);
                // 先排除本地零倍率。跨国搜索等到决议条件通过后再做。
                (gates.local_vetoes, gates.vetoes) = d
                    .ai_will_do
                    .modifiers
                    .iter()
                    .filter(|factor| factor.factor_milli == 0)
                    .map(|factor| factor.trigger.clone())
                    .partition(|trigger| {
                        only_reads(trigger, |e| {
                            use TriggerExpr::*;
                            scope_free(e) || matches!(e, Tag(_) | Ai | HasCountryFlag(_) | IsAtWar)
                        })
                    });
                index.decision_gates.insert(id.clone(), gates);
            }
        }
        index
    }

    pub(super) fn decisions(&self, tag: &str) -> impl Iterator<Item = &String> {
        static EMPTY: BTreeSet<String> = BTreeSet::new();
        let common = &self.decisions.common;
        common.union(self.decisions.tagged.get(tag).unwrap_or(&EMPTY))
    }

    /// AI 只判断意愿是否为正。便宜的必要条件和本地否决优先，完整条件沿用原作用域。
    pub(super) fn eligible(
        &self,
        id: &str,
        decision: &super::DecisionDef,
        eval: Evaluator<'_>,
        root: &ScopeContext,
    ) -> bool {
        let gates = &self.decision_gates[id];
        gates
            .required
            .iter()
            .all(|(depth, expr)| eval.evaluate(root, expr, *depth) == TriBool::True)
            && !gates.local_vetoes.iter().any(|v| eval.eval_bool(root, v))
            && eval.eval_bool(root, &decision.potential)
            && eval.eval_bool(root, &decision.allow)
            && !gates.vetoes.iter().any(|v| eval.eval_bool(root, v))
    }
}

/// AI needs both visibility and permission. Test cheap mandatory terms from either
/// tree before projecting trade or missions, retaining their original scope depth.
fn collect_guards(expr: &TriggerExpr, depth: u8, out: &mut Vec<(u8, TriggerExpr)>) {
    if depth > MAX_SCOPE_DEPTH {
        return;
    }
    if let TriggerExpr::And(terms) = expr {
        for term in terms {
            collect_guards(term, depth + 1, out);
        }
    } else if only_reads(expr, cheap_local)
        || matches!(expr, TriggerExpr::Scope(ScopeRef::ProvinceId(_), body) if only_reads(body, cheap_local))
    {
        out.push((depth, expr.clone()));
    }
}

/// Bounds the pulse's targets using only requirements on its original root.
fn restricted_targets<T: Ord>(
    expr: &TriggerExpr,
    depth: u8,
    possible_true: impl Fn(&TriggerExpr, u8) -> bool + Copy,
    target: impl Fn(&TriggerExpr) -> Option<T> + Copy,
) -> Option<Vec<T>> {
    if depth > MAX_SCOPE_DEPTH || !possible_true(expr, depth) {
        return Some(Vec::new());
    }
    match expr {
        TriggerExpr::And(xs) => xs
            .iter()
            .find_map(|x| restricted_targets(x, depth + 1, possible_true, target)),
        TriggerExpr::Or(xs) => {
            let mut targets = Vec::new();
            for x in xs {
                targets.extend(restricted_targets(x, depth + 1, possible_true, target)?);
            }
            targets.sort_unstable();
            targets.dedup();
            Some(targets)
        }
        _ => target(expr).map(|x| vec![x]),
    }
}

fn only_reads(expr: &TriggerExpr, leaf: fn(&TriggerExpr) -> bool) -> bool {
    use TriggerExpr::*;
    match expr {
        And(xs) | Or(xs) => xs.iter().all(|x| only_reads(x, leaf)),
        Not(x) | ScriptDescription(_, x) | HiddenTrigger(x) => only_reads(x, leaf),
        TriggerIf { limit, body } => only_reads(limit, leaf) && only_reads(body, leaf),
        CalcTrueIf { terms, .. } => terms.iter().all(|x| only_reads(x, leaf)),
        _ => leaf(expr),
    }
}

fn scope_free(e: &TriggerExpr) -> bool {
    use TriggerExpr::*;
    matches!(
        e,
        Unsupported
            | Always(_)
            | HasDlc(_)
            | HadGlobalFlag(..)
            | RevolutionTargetExists
            | HasGlobalFlag(_)
            | HasSavedGlobalEventTarget(_)
            | IsInstitutionEnabled(_)
            | Exists(ScopeRef::CountryTag(_) | ScopeRef::ProvinceId(_))
            | Compare(
                Metric::Year | Metric::Month | Metric::NumOfGreatPowers,
                _,
                _
            )
    )
}

fn owner_local(e: &TriggerExpr) -> bool {
    use TriggerExpr::*;
    scope_free(e)
        || matches!(
            e,
            Tag(_)
                | Ai
                | HasCountryFlag(_)
                | HasCountryModifier(_)
                | IsGreatPower
                | IsSubject
                | SubjectType(_)
                | IsSubjectOfType(_)
                | IsColonialNation
                | HasColonialParent
                | HasInstitution(_)
                | Religion(_)
                | ReligionGroup(_)
                | PrimaryCulture(_)
                | CultureGroup(_)
                | AcceptedCulture(_)
                | Government(_)
                | HasReform(_)
                | HaveHadReform(_)
                | HasReformOnLevel(_)
                | HasGovernmentMechanic(_)
                | HasUnlockedGovernmentReform(_)
                | UsesFaithResource(_)
                | HasAspect(..)
                | AspectCount(_)
                | HasActiveFervor(_)
                | IsRevolutionary
                | HasParliament
                | HasActiveDebate
                | CurrentDebate(_)
                | HasGovernmentAttribute(_)
                | HasDisabledEstate(_)
                | TechnologyGroup(_)
                | IsAtWar
                | IsBankrupt
                | HasIdea(_)
                | HasIdeaGroup(_)
                | HasActivePolicy(_)
                | FullIdeaGroup(_)
                | MissionCompleted(_)
        )
        || matches!(
            e,
            Compare(
                Metric::NumOfRebelControlledProvinces
                    | Metric::CurrentSizeOfParliament
                    | Metric::OverextensionPercentage
                    | Metric::WarExhaustion
                    | Metric::Stability
                    | Metric::Adm
                    | Metric::Dip
                    | Metric::Mil
                    | Metric::AdmTech
                    | Metric::DipTech
                    | Metric::MilTech
                    | Metric::GovernmentReformProgress
                    | Metric::GreatPowerRank
                    | Metric::GovernmentRank
                    | Metric::ReformLevel
                    | Metric::FaithResource(_),
                _,
                _
            )
        )
}

fn cheap_local(e: &TriggerExpr) -> bool {
    use TriggerExpr::*;
    scope_free(e)
        || matches!(
            e,
            Tag(_)
                | ProvinceId(_)
                | IsState
                | IsCore(ScopeRef::Owner | ScopeRef::CountryTag(_))
                | IsStateCore(ScopeRef::Owner | ScopeRef::CountryTag(_))
                | IsTerritorialCore(ScopeRef::Owner | ScopeRef::CountryTag(_))
                | FullIdeaGroup(_)
                | OwnedBy(_)
                | IsAtWar
                | Ai
                | HasCountryFlag(_)
                | HasProvinceFlag(_)
                | HasCountryModifier(_)
                | HasProvinceModifier(_)
                | Government(_)
                | HasReform(_)
                | HaveHadReform(_)
                | HasReformOnLevel(_)
                | HasGovernmentMechanic(_)
                | HasUnlockedGovernmentReform(_)
                | UsesFaithResource(_)
                | HasAspect(..)
                | AspectCount(_)
                | HasActiveFervor(_)
                | IsReformationCenter
                | IsRevolutionary
                | HasParliament
                | HasGovernmentAttribute(_)
                | HasDisabledEstate(_)
                | TechnologyGroup(_)
                | HasActivePolicy(_)
                | HasEstate(_)
                | HasEstateAgenda(_)
                | EstateLoyalty { .. }
                | Religion(_)
                | ReligionGroup(_)
                | PrimaryCulture(_)
                | Culture(_)
                | CultureGroup(_)
                | IsGreatPower
                | IsSubject
                | SubjectType(_)
                | TradeGoods(_)
                | HasBuilding(_)
                | Area(GeographicTarget::Name(_))
                | Region(GeographicTarget::Name(_))
                | Superregion(GeographicTarget::Name(_))
                | Continent(GeographicTarget::Name(_))
                | Terrain(_)
                | IsColony
                | Compare(
                    Metric::Stability
                        | Metric::AdmTech
                        | Metric::DipTech
                        | Metric::MilTech
                        | Metric::BaseTax
                        | Metric::BaseProduction
                        | Metric::BaseManpower
                        | Metric::Development
                        | Metric::GovernmentReformProgress
                        | Metric::GreatPowerRank
                        | Metric::GovernmentRank
                        | Metric::ReformLevel
                        | Metric::FaithResource(_),
                    _,
                    _
                )
        )
}

/// Order pure Boolean branches in the compiled copy. A cheap tag or year guard
/// can rule out a branch before it needs to assemble missions or visit provinces.
fn order_guards(expr: &mut TriggerExpr) {
    use TriggerExpr::*;
    match expr {
        And(terms) | Or(terms) => {
            for term in terms.iter_mut() {
                order_guards(term);
            }
            terms.sort_by_cached_key(|term| !only_reads(term, cheap_local));
        }
        Not(inner) => order_guards(inner),
        _ => {}
    }
}

/// 提取必须在世界中存在的属国类型；只沿必需条件和要求至少一个目标的作用域查找。
fn required_subject_kind(expr: &TriggerExpr) -> Option<crate::SubjectKind> {
    use TriggerExpr::*;
    match expr {
        And(terms) => terms.iter().find_map(required_subject_kind),
        Scope(_, body)
        | AnyCountry(body)
        | AnyKnownCountry(body)
        | AnyAlly(body)
        | AnyProvince(body)
        | AnyNeighborCountry(body)
        | AnySubjectCountry(body)
        | ScriptDescription(_, body)
        | HiddenTrigger(body) => required_subject_kind(body),
        IsColonialNation => Some(crate::SubjectKind::Colony),
        IsSubjectOfType(kind) => crate::SubjectKind::from_script_name(kind),
        SubjectType(kind) => Some(*kind),
        _ => None,
    }
}

/// 从任务系列的原始国家作用域推导任务的候选标签。槽位覆盖和动态资格仍由求值器处理。
pub(super) struct PulseMissionBounds<'a>(BTreeMap<&'a str, Option<BTreeSet<String>>>);

impl<'a> PulseMissionBounds<'a> {
    /// 为 `referenced` 中的任务索引候选国家标签。系列引用的任务定义不全时返回 `None`。
    pub(super) fn new<'b>(
        missions: &'a crate::MissionCatalog,
        referenced: impl Iterator<Item = &'b str>,
    ) -> Option<Self> {
        let referenced = referenced.collect::<BTreeSet<_>>();
        let mut bounds = BTreeMap::new();
        for series in &missions.series {
            let mut tags = None;
            for key in &series.mission_ids {
                let id = missions.missions.get(key)?.id.as_str();
                if !referenced.contains(id) {
                    continue;
                }
                let tags = tags.get_or_insert_with(|| {
                    restricted_targets(
                        &series.potential,
                        0,
                        |_, _| true,
                        |expr| match expr {
                            TriggerExpr::Tag(tag) => Some(tag.clone()),
                            _ => None,
                        },
                    )
                });
                let entry = bounds.entry(id).or_insert_with(|| Some(BTreeSet::new()));
                match (entry.as_mut(), tags.as_ref()) {
                    (Some(all), Some(tags)) => all.extend(tags.iter().cloned()),
                    (_, None) => *entry = None,
                    _ => {}
                }
            }
        }
        Some(Self(bounds))
    }

    /// 查询已登记任务的候选标签；没有同名任务时返回空集合，无界时返回 `None`。
    pub(super) fn tags(&self, mission: &str) -> Option<&BTreeSet<String>> {
        static EMPTY: BTreeSet<String> = BTreeSet::new();
        self.0.get(mission).map_or(Some(&EMPTY), Option::as_ref)
    }
}

#[derive(Debug)]
struct PulseTerm {
    expr: TriggerExpr,
    depth: u8,
    owner_only: bool,
}

/// Reuses the bounds and trigger plan across pulses; mutable inputs are evaluated at execution.
#[derive(Debug)]
pub(super) struct PulsePlan {
    pub(super) id: String,
    pub(super) tags: Option<Vec<String>>,
    pub(super) provinces: Option<Vec<u32>>,
    pub(super) subject_kind: Option<crate::SubjectKind>,
    global: Vec<PulseTerm>,
    local: Vec<PulseTerm>,
}

/// Trigger results shared by the targets of one event until a transaction commits.
#[derive(Default)]
pub(super) struct PulseMemo<'a> {
    global: Option<bool>,
    owners: BTreeMap<usize, BTreeMap<&'a str, bool>>,
}

impl PulsePlan {
    fn new(id: &str, kind: ScopeKind, expr: &TriggerExpr, dlcs: &BTreeSet<String>) -> Self {
        let mut plan = Self {
            id: id.to_owned(),
            tags: None,
            provinces: None,
            subject_kind: required_subject_kind(expr),
            global: Vec::new(),
            local: Vec::new(),
        };
        let possible_true = |e: &TriggerExpr, depth| possible(e, true, depth, dlcs);
        match kind {
            ScopeKind::Country => {
                plan.tags = restricted_targets(expr, 0, possible_true, |e| match e {
                    TriggerExpr::Tag(t) => Some(t.clone()),
                    _ => None,
                })
            }
            ScopeKind::Province => {
                plan.provinces = restricted_targets(expr, 0, possible_true, |e| match e {
                    TriggerExpr::ProvinceId(p) => Some(*p),
                    _ => None,
                })
            }
        }
        fn collect(plan: &mut PulsePlan, expr: &TriggerExpr, kind: ScopeKind, depth: u8) {
            if let TriggerExpr::And(xs) = expr
                && depth <= MAX_SCOPE_DEPTH
            {
                for x in xs {
                    collect(plan, x, kind, depth + 1);
                }
                return;
            }
            let owner_only = kind == ScopeKind::Province
                && matches!(expr, TriggerExpr::Scope(ScopeRef::Owner, body) if only_reads(body, owner_local));
            let mut compiled = expr.clone();
            order_guards(&mut compiled);
            let term = PulseTerm {
                expr: compiled,
                depth,
                owner_only,
            };
            if only_reads(expr, scope_free) {
                plan.global.push(term);
            } else {
                plan.local.push(term);
            }
        }
        collect(&mut plan, expr, kind, 0);
        // A pulse needs every root AND term to be true, regardless of their order.
        plan.local.sort_by_cached_key(|term| {
            if only_reads(&term.expr, cheap_local) {
                0
            } else if term.owner_only {
                1
            } else {
                2
            }
        });
        plan
    }

    /// 提取国家根作用域的必需任务，供任务标签索引排除不可能拥有它的目标。
    pub(super) fn required_mission(&self) -> Option<&str> {
        self.local.iter().find_map(|term| match &term.expr {
            TriggerExpr::HasMission(id) => Some(id.as_str()),
            _ => None,
        })
    }

    pub(super) fn global_passes(&self, eval: Evaluator<'_>, memo: &mut PulseMemo<'_>) -> bool {
        self.global.is_empty()
            || *memo.global.get_or_insert_with(|| {
                let unused_root = ScopeContext::new(ScopeTarget::Province(0));
                self.global.iter().all(|term| {
                    eval.evaluate(&unused_root, &term.expr, term.depth) == TriBool::True
                })
            })
    }

    /// 以原条件深度判定根目标是否合格。只依赖所有者的条件按国家复用。
    pub(super) fn local_passes<'a>(
        &self,
        eval: Evaluator<'_>,
        root: &ScopeContext,
        owner: &'a str,
        memo: &mut PulseMemo<'a>,
    ) -> bool {
        self.local.iter().enumerate().all(|(slot, term)| {
            let read = || eval.evaluate(root, &term.expr, term.depth) == TriBool::True;
            if !term.owner_only {
                return read();
            }
            let owners = memo.owners.entry(slot).or_default();
            if let Some(&cached) = owners.get(owner) {
                return cached;
            }
            let result = read();
            owners.insert(owner, result);
            result
        })
    }
}

#[cfg(test)]
mod pulse_tests {
    use super::*;
    use crate::{MissionCatalog, MissionDef, MissionSeriesDef, SubjectKind};

    #[test]
    fn mission_scope_combines_series_and_preserves_unbounded_alternatives() {
        use TriggerExpr::*;
        let series = |key: &str, potential| MissionSeriesDef {
            id: key.into(),
            slot: 0,
            generic: false,
            ai: false,
            has_country_shield: false,
            potential,
            mission_ids: vec![key.into()],
        };
        let mission = |key: &str| MissionDef {
            id: "same_mission".into(),
            series_id: key.into(),
            slot: 0,
            position: 1,
            art_key: String::new(),
            required_missions: Vec::new(),
            provinces_to_highlight: None,
            trigger: Always(true),
            effect: Vec::new(),
        };
        let mut catalog = MissionCatalog {
            series: vec![
                series(
                    "first",
                    And(vec![
                        HasGlobalFlag("gate".into()),
                        Or(vec![Tag("AAA".into()), Tag("BBB".into())]),
                    ]),
                ),
                series("second", Tag("CCC".into())),
            ],
            missions: BTreeMap::from([
                ("first".into(), mission("first")),
                ("second".into(), mission("second")),
            ]),
            ..Default::default()
        };
        let bounds =
            PulseMissionBounds::new(&catalog, ["same_mission", "absent"].into_iter()).unwrap();
        let tags = bounds.tags("same_mission").unwrap();
        assert_eq!(
            tags,
            &BTreeSet::from(["AAA".to_owned(), "BBB".to_owned(), "CCC".to_owned()])
        );
        assert!(bounds.tags("absent").unwrap().is_empty());

        catalog.series[1].potential = Or(vec![Tag("CCC".into()), HasGlobalFlag("bypass".into())]);
        let bounds = PulseMissionBounds::new(&catalog, ["same_mission"].into_iter()).unwrap();
        assert!(bounds.tags("same_mission").is_none());
    }

    #[test]
    fn subject_gate_requires_positive_mandatory_existence() {
        use TriggerExpr::*;
        let neighbor_has_colony =
            AnyNeighborCountry(Box::new(AnySubjectCountry(Box::new(IsColonialNation))));
        assert_eq!(
            required_subject_kind(&neighbor_has_colony),
            Some(SubjectKind::Colony)
        );
        assert_eq!(
            required_subject_kind(&Or(vec![neighbor_has_colony.clone(), Always(true)])),
            None
        );
        assert_eq!(
            required_subject_kind(&Not(Box::new(neighbor_has_colony))),
            None
        );
        assert_eq!(
            required_subject_kind(&AllSubjectCountry(Box::new(IsColonialNation))),
            None
        );
    }
}
