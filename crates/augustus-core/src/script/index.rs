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
        UsesFaithResource(_) | HasActiveFervor(_) | IsReformationCenter => true,
        Always(value) => *value == want,
        HasDlc(name) => dlcs.contains(name) == want,
        Not(e) => child(e, !want),
        And(xs) if want => xs.iter().all(|x| child(x, true)),
        And(xs) => xs.iter().any(|x| child(x, false)),
        Or(xs) if want => xs.iter().any(|x| child(x, true)),
        Or(xs) => xs.iter().all(|x| child(x, false)),
        TriggerIf { limit, body } if want => child(limit, false) || child(body, true),
        TriggerIf { limit, body } => child(limit, true) && child(body, false),
        Scope(_, body) | InstitutionOrigin(_, body) => child(body, want),
        CalcTrueIf { amount, terms } => {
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
        AnyOwnedProvince(body)
        | AnyCountry(body)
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
        | IsState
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
        _ => None,
    }
}

#[derive(Debug, Default)]
struct Buckets {
    common: BTreeSet<String>,
    tagged: BTreeMap<String, BTreeSet<String>>,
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
    pub(crate) celestial_modifiers:
        BTreeMap<crate::ModifierKey, Vec<(usize, crate::ModifierValue)>>,
}

impl ScriptIndex {
    pub(crate) fn new(catalog: &ScriptCatalog) -> Self {
        let mut index = Self::default();
        let dlcs = &catalog.enabled_dlcs;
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
            if possible(&d.potential, true, 0, dlcs)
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
            }
        }
        index
    }

    pub(super) fn decisions(&self, tag: &str) -> impl Iterator<Item = &String> {
        static EMPTY: BTreeSet<String> = BTreeSet::new();
        let common = &self.decisions.common;
        common.union(self.decisions.tagged.get(tag).unwrap_or(&EMPTY))
    }
}

/// Bounds the pulse's targets using only requirements on its original root.
fn restricted_targets<T: Ord>(
    expr: &TriggerExpr,
    depth: u8,
    dlcs: &BTreeSet<String>,
    target: impl Fn(&TriggerExpr) -> Option<T> + Copy,
) -> Option<Vec<T>> {
    if !possible(expr, true, depth, dlcs) {
        return Some(Vec::new());
    }
    match expr {
        TriggerExpr::And(xs) => xs
            .iter()
            .find_map(|x| restricted_targets(x, depth + 1, dlcs, target)),
        TriggerExpr::Or(xs) => {
            let mut targets = Vec::new();
            for x in xs {
                targets.extend(restricted_targets(x, depth + 1, dlcs, target)?);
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
        Not(x) => only_reads(x, leaf),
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
            | HasGlobalFlag(_)
            | HasSavedGlobalEventTarget(_)
            | IsInstitutionEnabled(_)
            | Exists(ScopeRef::CountryTag(_) | ScopeRef::ProvinceId(_))
            | Compare(Metric::Year | Metric::Month, _, _)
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
                | HasActiveFervor(_)
                | IsReformationCenter
                | IsRevolutionary
                | HasParliament
                | HasGovernmentAttribute(_)
                | HasDisabledEstate(_)
                | TechnologyGroup(_)
                | HasActivePolicy(_)
                | Religion(_)
                | ReligionGroup(_)
                | PrimaryCulture(_)
                | Culture(_)
                | CultureGroup(_)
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
    global: Vec<PulseTerm>,
    local: Vec<PulseTerm>,
}

/// Trigger results shared by the targets of one event until a transaction commits.
#[derive(Default)]
pub(super) struct PulseMemo {
    global: Option<bool>,
    owners: BTreeMap<usize, BTreeMap<String, bool>>,
}

impl PulsePlan {
    fn new(id: &str, kind: ScopeKind, expr: &TriggerExpr, dlcs: &BTreeSet<String>) -> Self {
        let mut plan = Self {
            id: id.to_owned(),
            tags: None,
            provinces: None,
            global: Vec::new(),
            local: Vec::new(),
        };
        match kind {
            ScopeKind::Country => {
                plan.tags = restricted_targets(expr, 0, dlcs, |e| match e {
                    TriggerExpr::Tag(t) => Some(t.clone()),
                    _ => None,
                })
            }
            ScopeKind::Province => {
                plan.provinces = restricted_targets(expr, 0, dlcs, |e| match e {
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

    pub(super) fn global_passes(&self, eval: Evaluator<'_>, memo: &mut PulseMemo) -> bool {
        self.global.is_empty()
            || *memo.global.get_or_insert_with(|| {
                let unused_root = ScopeContext::new(ScopeTarget::Province(0));
                self.global.iter().all(|term| {
                    eval.evaluate(&unused_root, &term.expr, term.depth) == TriBool::True
                })
            })
    }

    pub(super) fn local_passes(
        &self,
        eval: Evaluator<'_>,
        root: &ScopeContext,
        owner: &str,
        memo: &mut PulseMemo,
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
            owners.insert(owner.to_owned(), result);
            result
        })
    }
}
