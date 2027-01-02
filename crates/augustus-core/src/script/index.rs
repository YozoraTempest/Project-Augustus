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
        | AnyRivalCountry(body)
        | AnyEnemyCountry(body)
        | AnyWarEnemyCountry(body)
        | AnySubjectCountry(body)
            if want =>
        {
            child(body, true)
        }
        AllStateProvince(body)
        | AllRivalCountry(body)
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
        | CompareModifiers(..)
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

/// Catalog order is execution order. Merge numeric slots without string lookups.
#[derive(Debug, Default)]
struct Buckets {
    common: BTreeSet<usize>,
    tagged: BTreeMap<String, BTreeSet<usize>>,
}

#[derive(Debug, Default)]
pub(super) struct DecisionGates {
    pub(super) id: String,
    required: Vec<(u8, TriggerExpr)>,
    remaining: Vec<(u8, TriggerExpr)>,
    local_vetoes: Vec<TriggerExpr>,
    vetoes: Vec<TriggerExpr>,
    income_start: usize,
}

/// Derived only from the catalog. Share it across snapshots without changing
/// the catalog's serialized representation or save format.
#[derive(Debug, Default)]
pub(crate) struct ScriptIndex {
    pub(super) pulses: Vec<PulsePlan>,
    decisions: Buckets,
    decision_gates: Vec<DecisionGates>,
    pub(crate) modifier_reforms: BTreeMap<crate::ModifierKey, BTreeSet<String>>,
    pub(crate) rank_keys: BTreeSet<crate::ModifierKey>,
    pub(crate) country_powers: BTreeMap<String, BTreeSet<String>>,
    pub(crate) tradition_powers: BTreeMap<String, BTreeSet<String>>,
    pub(crate) faction_keys: BTreeSet<crate::ModifierKey>,
    pub(crate) mechanic_reforms: BTreeMap<crate::ModifierKey, BTreeSet<String>>,
    pub(crate) celestial_modifiers:
        BTreeMap<crate::ModifierKey, Vec<(usize, crate::ModifierValue)>>,
}

impl ScriptIndex {
    pub(crate) fn new(catalog: &ScriptCatalog) -> Self {
        let mut index = Self::default();
        index.faction_keys.extend(
            catalog
                .faction_effects
                .values()
                .flatten()
                .map(|(key, _)| *key),
        );
        let dlcs = &catalog.enabled_dlcs;
        // 规则决定可产出的键，国家和日期决定具体值。只索引前者。
        let rules = &catalog.government_rules;
        for id in catalog.static_power_sources() {
            if let Some(def) = catalog.modifiers.get(id)
                && !catalog.ambiguous_modifiers.contains(id)
            {
                for value in &def.power_values {
                    index
                        .country_powers
                        .entry(value.power_id.clone())
                        .or_default()
                        .insert(id.clone());
                }
            }
        }
        for id in &catalog.tradition_modifiers {
            if let Some(def) = catalog.modifiers.get(id)
                && !catalog.ambiguous_modifiers.contains(id)
            {
                for value in &def.power_values {
                    if value.kind == crate::PowerModifierValueKind::Monthly {
                        index
                            .tradition_powers
                            .entry(value.power_id.clone())
                            .or_default()
                            .insert(id.clone());
                    }
                }
            }
        }
        // 按实际引用键关联声明，不依赖改革所属层或政体，也不预判条件、资格和余额。
        for (id, reform) in &rules.reforms {
            for (key, _) in reform
                .modifiers
                .iter()
                .chain(reform.conditionals.iter().flat_map(|c| &c.modifiers))
            {
                index
                    .modifier_reforms
                    .entry(*key)
                    .or_default()
                    .insert(id.clone());
            }
            for ability in reform.government_abilities.iter().chain(
                reform
                    .conditionals
                    .iter()
                    .flat_map(|c| &c.government_abilities),
            ) {
                let Some(mechanic) = rules.mechanic(ability) else {
                    continue;
                };
                for power in &mechanic.powers {
                    if mechanic.is_ambiguous_power(&power.id) {
                        continue;
                    }
                    for (key, _) in power.modifiers.iter().flat_map(|window| &window.values) {
                        index
                            .mechanic_reforms
                            .entry(*key)
                            .or_default()
                            .insert(id.clone());
                    }
                }
            }
        }
        for rank in rules.ranks.values() {
            index.rank_keys.extend(rank.modifiers.iter().map(|m| m.0));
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
            let Some(mtth) = &d.mtth else { continue };
            if d.is_triggered_only || !possible(&d.trigger, true, 0, dlcs) {
                continue;
            }
            // Eligibility belongs to the trigger. The runner validates effects as they execute.
            index
                .pulses
                .push(PulsePlan::new(id, d.kind, &d.trigger, mtth, dlcs));
        }
        for (id, d) in &catalog.decisions {
            if d.ai_will_do.base_milli != 0
                && possible(&d.potential, true, 0, dlcs)
                && possible(&d.allow, true, 0, dlcs)
            {
                let slot = index.decision_gates.len();
                let tags = [&d.potential, &d.allow].into_iter().find_map(|expr| {
                    restricted_targets(
                        expr,
                        0,
                        |_, _| true,
                        |mut e| {
                            while let TriggerExpr::ScriptDescription(_, inner)
                            | TriggerExpr::HiddenTrigger(inner) = e
                            {
                                e = inner;
                            }
                            match e {
                                TriggerExpr::Tag(tag) => Some(tag.clone()),
                                _ => None,
                            }
                        },
                    )
                });
                if let Some(tags) = tags {
                    for tag in tags {
                        index.decisions.tagged.entry(tag).or_default().insert(slot);
                    }
                } else {
                    index.decisions.common.insert(slot);
                }
                let mut gates = DecisionGates {
                    id: id.clone(),
                    ..Default::default()
                };
                // Precheck only the original mandatory guards. Residual
                // trees keep their own three-valued short circuits and the
                // visibility check must finish before permission is read.
                for expr in [&d.potential, &d.allow] {
                    if !gates.collect(expr, 0) {
                        gates.remaining.push((0, expr.clone()));
                    }
                }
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
                // Preserve the ordered suffix from the first income-based
                // veto. No threshold or truth value is inferred here.
                gates.income_start = gates
                    .vetoes
                    .iter()
                    .position(income_veto)
                    .unwrap_or(gates.vetoes.len());
                index.decision_gates.push(gates);
            }
        }
        index
    }

    pub(super) fn decisions(&self, tag: &str) -> impl Iterator<Item = &DecisionGates> {
        static EMPTY: BTreeSet<usize> = BTreeSet::new();
        self.decisions
            .common
            .union(self.decisions.tagged.get(tag).unwrap_or(&EMPTY))
            .map(|&slot| &self.decision_gates[slot])
    }
}

fn income_veto(expr: &TriggerExpr) -> bool {
    !only_reads(expr, |term| {
        !matches!(
            term,
            TriggerExpr::Compare(Metric::MonthlyIncome | Metric::YearsOfIncome, ..)
        )
    })
}

impl DecisionGates {
    // Return whether all mandatory terms are covered by the precheck.
    // Visit every conjunct at assembly, even after finding a residual.
    fn collect(&mut self, expr: &TriggerExpr, depth: u8) -> bool {
        if depth > MAX_SCOPE_DEPTH {
            return false;
        }
        if let TriggerExpr::And(terms) = expr {
            let mut covered = true;
            for term in terms {
                covered &= self.collect(term, depth + 1);
            }
            covered
        } else if only_reads(expr, cheap_local)
            || matches!(expr, TriggerExpr::Scope(ScopeRef::ProvinceId(_), body) if only_reads(body, cheap_local))
        {
            self.required.push((depth, expr.clone()));
            true
        } else {
            false
        }
    }

    pub(super) fn precheck(&self, eval: Evaluator<'_>, root: &ScopeContext) -> bool {
        let discovery = std::cell::OnceCell::new();
        let eval = Evaluator {
            discovery: Some(&discovery),
            ..eval
        };
        let passes =
            |(depth, expr): &(u8, TriggerExpr)| eval.evaluate(root, expr, *depth) == TriBool::True;
        self.required.iter().all(passes)
            && !self.local_vetoes.iter().any(|v| eval.eval_bool(root, v))
            && self.remaining.iter().all(passes)
            && !self.vetoes[..self.income_start]
                .iter()
                .any(|v| eval.eval_bool(root, v))
    }

    pub(super) fn awaits_income(&self) -> bool {
        self.income_start < self.vetoes.len()
    }

    pub(super) fn income_allows(&self, eval: Evaluator<'_>, root: &ScopeContext) -> bool {
        !self.vetoes[self.income_start..]
            .iter()
            .any(|v| eval.eval_bool(root, v))
    }

    pub(super) fn eligible(&self, eval: Evaluator<'_>, root: &ScopeContext) -> bool {
        self.precheck(eval, root) && self.income_allows(eval, root)
    }
}

/// Bounds targets only by mandatory conditions on the original root.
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

fn target_local(leaf: &TriggerExpr) -> bool {
    use TriggerExpr::*;

    owner_local(leaf)
        || matches!(
            leaf,
            ProvinceId(_)
                | HasProvinceFlag(_)
                | HasProvinceModifier(_)
                | TradeGoods(_)
                | HasBuilding(_)
                | Terrain(_)
                | Culture(_)
                | Area(GeographicTarget::Name(_))
                | Region(GeographicTarget::Name(_))
                | Superregion(GeographicTarget::Name(_))
                | Continent(GeographicTarget::Name(_))
        )
}

// Only fixed destinations and world-wide iterators start independently of
// the event target. Their bodies must never read ROOT, FROM or PREV.
fn independent_search(expr: &TriggerExpr) -> bool {
    use TriggerExpr::*;
    match expr {
        AnyCountry(body)
        | AllCountry(body)
        | AnyProvince(body)
        | Scope(ScopeRef::CountryTag(_) | ScopeRef::ProvinceId(_), body) => {
            only_reads(body, target_local)
        }
        _ => scope_free(expr),
    }
}

// At the first known-country hop from an owner, PREV is always that
// owner. A capital hop may inspect the capital itself, never the root.
fn owner_guard(expr: &TriggerExpr) -> bool {
    use TriggerExpr::*;
    match expr {
        AnyKnownCountry(body) => only_reads(body, |term| match term {
            WarWith(ScopeRef::Prev) => true,
            Scope(ScopeRef::Capital, capital) => only_reads(capital, target_local),
            _ => owner_local(term),
        }),
        _ => owner_local(expr),
    }
}

fn owner_local(e: &TriggerExpr) -> bool {
    use TriggerExpr::*;
    // ReligionRules::matches_group resolves this argument on the event root.
    if matches!(e, ReligionGroup(group) if group.eq_ignore_ascii_case("root")) {
        return false;
    }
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
                | HasHeir
                | IsPrimitive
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
                    | Metric::ArmyTradition
                    | Metric::NavyTradition
                    | Metric::ArmyProfessionalism
                    | Metric::CurrentSizeOfParliament
                    | Metric::OverextensionPercentage
                    | Metric::WarExhaustion
                    | Metric::Stability
                    | Metric::Adm
                    | Metric::Dip
                    | Metric::Mil
                    | Metric::HeirAdm
                    | Metric::HeirDip
                    | Metric::HeirMil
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
                | HasHeir
                | IsPrimitive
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
                        | Metric::ArmyTradition
                        | Metric::NavyTradition
                        | Metric::ArmyProfessionalism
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

// Scheduling hint only. A missed projection still runs through evaluate()
// with the same expression and depth, in the ordinary read-only pass.
fn needs_projection(expr: &TriggerExpr) -> bool {
    use TriggerExpr::*;
    !only_reads(expr, |term| match term {
        Compare(Metric::Unrest | Metric::MonthlyIncome | Metric::YearsOfIncome, ..)
        | AnyActiveTradeNode(_) => false,
        Scope(_, body)
        | AnyOwnedProvince(body)
        | AllOwnedProvince(body)
        | AnyCountry(body)
        | AnyProvince(body)
        | CountOwned { body, .. }
        | NumOfOwnedProvincesWith { body, .. } => !needs_projection(body),
        _ => true,
    })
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
        | AnyRivalCountry(body)
        | AnyEnemyCountry(body)
        | AnyWarEnemyCountry(body)
        | AnySubjectCountry(body)
        | ScriptDescription(_, body)
        | HiddenTrigger(body) => required_subject_kind(body),
        IsColonialNation => Some(crate::SubjectKind::Colony),
        IsSubjectOfType(_) | IsSubjectOfTypeWithOverlord(..) => None,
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
    independent: bool,
}

/// Reuses the bounds and trigger plan across pulses; mutable inputs are evaluated at execution.
#[derive(Debug)]
pub(super) struct PulsePlan {
    pub(super) id: String,
    pub(super) tags: Option<Vec<String>>,
    pub(super) provinces: Option<Vec<u32>>,
    pub(super) subject_kind: Option<crate::SubjectKind>,
    pub(super) requires_hire: bool,
    required_opinion: Option<String>,
    global: Vec<PulseTerm>,
    local: Vec<PulseTerm>,
    projected: Vec<PulseTerm>,
    projected_mtth: bool,
}

/// Trigger results shared by the targets of one event until a transaction commits.
#[derive(Default)]
pub(super) struct PulseMemo<'a> {
    searches: BTreeMap<usize, bool>,
    owners: BTreeMap<usize, BTreeMap<&'a str, bool>>,
}

// A required province fact cannot be True on a country or trade node.
// Follow only positive requirements. NOT, counters, dynamic scopes and
// universal quantifiers retain the interpreter's Unknown/empty-set rules.
fn pulse_scope_possible(expr: &TriggerExpr, province: bool) -> bool {
    use TriggerExpr::*;
    match expr {
        And(terms) => terms
            .iter()
            .all(|term| pulse_scope_possible(term, province)),
        Or(terms) => terms
            .iter()
            .any(|term| pulse_scope_possible(term, province)),
        HiddenTrigger(body) | ScriptDescription(_, body) => pulse_scope_possible(body, province),
        AnyCountry(body)
        | AnyKnownCountry(body)
        | AnyCountryActiveInNode(body)
        | AnyActiveTradeNode(body)
        | Scope(ScopeRef::Owner, body) => pulse_scope_possible(body, false),
        OwnedBy(_)
        | ControlledBy(_)
        | ProvinceId(_)
        | HasPort
        | IsCity
        | IsCapital
        | HasProvinceFlag(_)
        | Compare(Metric::Unrest, ..) => province,
        _ => true,
    }
}

impl PulsePlan {
    fn new(
        id: &str,
        kind: ScopeKind,
        expr: &TriggerExpr,
        mtth: &super::MtthSpec,
        dlcs: &BTreeSet<String>,
    ) -> Self {
        let mut plan = Self {
            id: id.to_owned(),
            tags: None,
            provinces: None,
            subject_kind: required_subject_kind(expr),
            requires_hire: false,
            required_opinion: None,
            global: Vec::new(),
            local: Vec::new(),
            projected: Vec::new(),
            projected_mtth: mtth
                .modifiers
                .iter()
                .any(|factor| needs_projection(&factor.trigger)),
        };
        // Preserve the plan and its position even when no root can qualify.
        let compatible = pulse_scope_possible(expr, kind == ScopeKind::Province);
        let possible_true = |e: &TriggerExpr, depth| compatible && possible(e, true, depth, dlcs);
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
            // Only direct root conjuncts require an occupied slot. A
            // candidate, a negation or an alternative is not such a proof.
            plan.requires_hire |= kind == ScopeKind::Country
                && matches!(
                    expr,
                    TriggerExpr::Advisor(_, true) | TriggerExpr::AdvisorSkill(..)
                );
            let owner_only = kind == ScopeKind::Province
                && matches!(expr, TriggerExpr::Scope(ScopeRef::Owner, body) if only_reads(body, owner_guard));
            let mut compiled = expr.clone();
            order_guards(&mut compiled);
            let term = PulseTerm {
                expr: compiled,
                depth,
                owner_only,
                independent: only_reads(expr, independent_search),
            };
            if only_reads(expr, scope_free) {
                plan.global.push(term);
            } else {
                plan.local.push(term);
            }
        }
        collect(&mut plan, expr, kind, 0);
        if plan.tags.is_none() && plan.provinces.is_none() && plan.required_mission().is_none() {
            plan.bound_known_countries(expr, 0);
        }
        // Keep the original pulse guard order. A cost hint can move the
        // execution boundary, never move a later read ahead of a short circuit.
        plan.local.sort_by_cached_key(|term| {
            if only_reads(&term.expr, cheap_local) {
                0
            } else if term.owner_only
                && matches!(&term.expr, TriggerExpr::Scope(ScopeRef::Owner, body) if only_reads(body, owner_local))
            {
                1
            } else {
                2
            }
        });
        let broad_country = kind == ScopeKind::Country && plan.tags.is_none();
        if let Some(first) = plan.local.iter().position(|term| {
            needs_projection(&term.expr)
                || (broad_country
                    && !only_reads(&term.expr, |leaf| {
                        !matches!(leaf, TriggerExpr::AnyKnownCountry(_))
                    }))
        }) {
            plan.projected = plan.local.split_off(first);
        }
        plan
    }

    // known_tags is a subset of landed_country_tags. A mandatory search
    // needs at least one landed country satisfying all its target-only
    // conjuncts. Keep the original search for visibility, ROOT, PREV and
    // relations. Never lift a requirement out of a disjunction or negation.
    fn bound_known_countries(&mut self, expr: &TriggerExpr, depth: u8) {
        use TriggerExpr::*;
        if depth >= MAX_SCOPE_DEPTH {
            return;
        }
        let body = match expr {
            And(terms) => {
                for term in terms {
                    self.bound_known_countries(term, depth + 1);
                }
                return;
            }
            Scope(ScopeRef::Owner, inner) | HiddenTrigger(inner) | ScriptDescription(_, inner) => {
                return self.bound_known_countries(inner, depth + 1);
            }
            AnyKnownCountry(body) => body.as_ref(),
            _ => return,
        };
        let terms = match body {
            And(terms) => terms.as_slice(),
            _ => std::slice::from_ref(body),
        };
        for term in terms {
            if let HasNamedOpinion { id, .. } = term {
                self.required_opinion.get_or_insert_with(|| id.clone());
            }
        }
        // Pay for one landed-country scan only for mandatory flags or
        // modifiers. Relations such as WarWith(PREV) have a narrower index.
        if !terms
            .iter()
            .any(|term| matches!(term, HasCountryFlag(_) | HasCountryModifier(_)))
        {
            return;
        }
        let local = match body {
            And(terms) => And(terms
                .iter()
                .filter(|term| matches!(term, HasCountryFlag(_) | HasCountryModifier(_)))
                .cloned()
                .collect()),
            _ => body.clone(),
        };
        self.global.push(PulseTerm {
            expr: AnyCountry(Box::new(local)),
            depth,
            owner_only: false,
            independent: false,
        });
    }

    /// 提取国家根作用域的必需任务，供任务标签索引排除不可能拥有它的目标。
    pub(super) fn required_mission(&self) -> Option<&str> {
        self.local
            .iter()
            .chain(&self.projected)
            .find_map(|term| match &term.expr {
                TriggerExpr::HasMission(id) => Some(id.as_str()),
                _ => None,
            })
    }

    pub(super) fn needs_target_pass(&self) -> bool {
        self.projected_mtth || !self.projected.is_empty()
    }

    pub(super) fn starts_with_trade_nodes(&self) -> bool {
        self.projected
            .first()
            .is_some_and(|term| matches!(term.expr, TriggerExpr::AnyActiveTradeNode(_)))
    }

    pub(super) fn projected_passes(&self, eval: Evaluator<'_>, root: &ScopeContext) -> bool {
        self.projected
            .iter()
            .all(|term| eval.evaluate(root, &term.expr, term.depth) == TriBool::True)
    }

    pub(super) fn global_passes(&self, eval: Evaluator<'_>) -> bool {
        if !self.global.is_empty() {
            let unused_root = ScopeContext::new(ScopeTarget::Province(0));
            if !self
                .global
                .iter()
                .all(|term| eval.evaluate(&unused_root, &term.expr, term.depth) == TriBool::True)
            {
                return false;
            }
        }
        // Only absence can reject the search. Direction, expiration and
        // value thresholds remain part of the original predicate.
        self.required_opinion.as_ref().is_none_or(|id| {
            eval.world.diplomacy().opinions.values().flatten().any(|opinion| {
                matches!(&opinion.kind, crate::OpinionModifierKind::Named { id: name, .. } if name == id)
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
            if term.independent {
                return *memo.searches.entry(slot).or_insert_with(read);
            }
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
#[path = "../../tests/unit/script/index.rs"]
mod pulse_tests;
