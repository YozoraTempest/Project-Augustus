// SPDX-License-Identifier: GPL-3.0-only

use super::{
    cache::{EvaluationCache, IncomeCache, ScriptProjections},
    index::{PulseMemo, PulsePlan},
    *,
};
use crate::world::TradeLedger;
use crate::{
    Command, CommandOutcome, DirtyDomains as D, EventKind, EventSink, GameDate, MechanicBlock,
    MechanicError, Money, PowerChange, PowerChangeOutcome, PowerEdge, World,
};
use crate::{InteractionExpectation, InteractionPaymentExpectation};
use std::collections::{BTreeMap, BTreeSet};

#[path = "formations.rs"]
mod formations;
#[path = "hooks.rs"]
pub mod hooks;
pub use formations::FormationHooks;
use formations::formation_action;

pub const MAX_EFFECT_STEPS: usize = 4096;
const PULSE_DAYS: i32 = 20;
const SCALE: u64 = 1_000_000;
const LN2_MILLIONTHS: u64 = 693_147;
type Result<T = ()> = std::result::Result<T, ScriptError>;

fn aspect_error(error: ScriptError) -> crate::FaithBlock {
    match error {
        ScriptError::Faith(block) => block,
        ScriptError::InvalidDate => crate::FaithBlock::Overflow,
        _ => crate::FaithBlock::UnsupportedEffect,
    }
}

fn faith_support_error(code: ScriptSupportCode) -> ScriptError {
    use ScriptSupportCode::*;
    ScriptError::Faith(match code {
        UnsupportedTrigger | UnknownTriggerReference => crate::FaithBlock::UnknownCondition,
        UnknownFocus => crate::FaithBlock::UnknownFocus,
        InvalidFaithEffect | UnsupportedReligionTarget => crate::FaithBlock::InvalidValue,
        _ => crate::FaithBlock::UnsupportedEffect,
    })
}

fn effects_have_faith_lexeme(effects: &[EffectStmt]) -> bool {
    effects.iter().any(EffectStmt::references_faith_lexeme)
}

fn effect_trees_have_cross_country_faith_batch(effects: &[EffectStmt]) -> bool {
    fn walk(effect: &EffectStmt) -> bool {
        use EffectStmt::*;
        match effect {
            Scope(_, body) => body.iter().any(walk),
            If {
                branches,
                otherwise,
            } => {
                branches.iter().any(|(_, body)| body.iter().any(walk)) || otherwise.iter().any(walk)
            }
            Random { body, .. } => body.iter().any(walk),
            RandomList(items) => items.iter().any(|(_, body)| body.iter().any(walk)),
            While { body, .. }
            | Iterate { body, .. }
            | GeoEffect { body, .. }
            | EveryProvince { body, .. }
            | EveryOwnedProvince { body, .. }
            | RandomOwnedProvince { body, .. }
            | EveryCountry { body, .. }
            | RandomCountry { body, .. }
            | EveryNeighborCountry { body, .. }
            | EveryNeighborProvince { body, .. }
            | EverySubjectCountry { body, .. }
            | RelatedCountries { body, .. }
            | EveryElector { body, .. } => effects_have_faith_lexeme(body) || body.iter().any(walk),
            _ => false,
        }
    }
    effects.iter().any(walk)
}

fn linear_faith_effect(effect: &EffectStmt) -> bool {
    use EffectStmt::*;
    match effect {
        AddFaithResource { .. }
        | ChangeReligion(_)
        | ChangeReligionScoped(_)
        | InvalidFaithEffect(_) => true,
        Scope(_, body) => body.iter().all(linear_faith_effect),
        If { .. }
        | Random { .. }
        | RandomList(_)
        | While { .. }
        | Iterate { .. }
        | GeoEffect { .. }
        | EveryProvince { .. }
        | EveryOwnedProvince { .. }
        | RandomOwnedProvince { .. }
        | EveryCountry { .. }
        | RandomCountry { .. }
        | EveryNeighborCountry { .. }
        | EveryNeighborProvince { .. }
        | EverySubjectCountry { .. }
        | RelatedCountries { .. }
        | EveryElector { .. }
        | SaveEventTargetAs(_)
        | SaveGlobalEventTargetAs(_)
        | ClearGlobalEventTarget(_) => false,
        _ => !effect.references_faith_lexeme(),
    }
}

struct FaithPreflightSim<'a> {
    world: &'a World,
    religion: BTreeMap<String, String>,
    reset: BTreeSet<String>,
    province_religion: BTreeMap<u32, String>,
}

impl<'a> FaithPreflightSim<'a> {
    fn new(world: &'a World) -> Self {
        Self {
            world,
            religion: BTreeMap::new(),
            reset: BTreeSet::new(),
            province_religion: BTreeMap::new(),
        }
    }

    fn effective_religion(&self, tag: &str) -> Option<String> {
        if let Some(religion) = self.religion.get(tag) {
            Some(religion.clone())
        } else {
            self.world.country(tag)?.religion.clone()
        }
    }

    fn effective_province_religion(&self, id: u32) -> Option<String> {
        if let Some(religion) = self.province_religion.get(&id) {
            Some(religion.clone())
        } else {
            self.world.province(id)?.religion.clone()
        }
    }

    fn check_resource(&self, tag: &str, kind: crate::FaithResourceKind) -> Result {
        if self.world.country(tag).is_none() {
            return Err(crate::FaithBlock::InvalidScope.into());
        }
        if self.religion.contains_key(tag) || self.reset.contains(tag) {
            let religion = self
                .effective_religion(tag)
                .filter(|religion| !religion.is_empty())
                .ok_or(crate::FaithBlock::Inactive)?;
            self.world
                .check_faith_resource_for_religion(tag, &religion, kind)?;
        } else {
            self.world.faith_resource(tag, kind)?;
        }
        Ok(())
    }

    fn apply_religion(&mut self, c: &ScopeContext, target: &str) -> Result {
        match &c.current {
            ScopeTarget::Country(tag) => {
                if self.world.country(tag).is_none() {
                    return Err(crate::FaithBlock::InvalidScope.into());
                }
                if self.effective_religion(tag).as_deref() != Some(target) {
                    self.religion.insert(tag.clone(), target.to_owned());
                    self.reset.insert(tag.clone());
                }
            }
            ScopeTarget::Province(id) => {
                let Some(province) = self.world.province(*id) else {
                    return Err(crate::FaithBlock::InvalidScope.into());
                };
                if province.kind != crate::ProvinceKind::Land {
                    return Err(crate::FaithBlock::InvalidScope.into());
                }
                self.province_religion.insert(*id, target.to_owned());
            }
        }
        Ok(())
    }

    fn simulate(&mut self, c: &mut ScopeContext, effects: &[EffectStmt], depth: u8) -> Result {
        if depth > MAX_SCOPE_DEPTH {
            return Err(ScriptError::StepLimit);
        }
        for effect in effects {
            match effect {
                EffectStmt::AddFaithResource { kind, .. } => {
                    let tag = c.current.country().ok_or(crate::FaithBlock::InvalidScope)?;
                    self.check_resource(tag, *kind)?;
                }
                EffectStmt::ChangeReligion(target) => {
                    self.world.validate_script_religion_target(target)?;
                    self.apply_religion(c, target)?;
                }
                EffectStmt::ChangeReligionScoped(reference) => {
                    let target = c
                        .resolve(self.world, reference)
                        .ok_or(crate::FaithBlock::InvalidScope)?;
                    let religion = match target {
                        ScopeTarget::Country(tag) => self.effective_religion(&tag),
                        ScopeTarget::Province(id) => self.effective_province_religion(id),
                    }
                    .filter(|religion| !religion.is_empty())
                    .ok_or(crate::FaithBlock::InvalidValue)?;
                    self.world.validate_script_religion_target(&religion)?;
                    self.apply_religion(c, &religion)?;
                }
                EffectStmt::InvalidFaithEffect(_) => {
                    return Err(crate::FaithBlock::InvalidValue.into());
                }
                EffectStmt::Scope(reference, body) => match c.resolve(self.world, reference) {
                    Some(target) => {
                        let mut child = c.enter(target).ok_or(ScriptError::StepLimit)?;
                        self.simulate(&mut child, body, depth + 1)?;
                        c.current = child.prev.ok_or(ScriptError::InvalidScope)?;
                        c.root = child.root;
                        c.from = child.from;
                        c.event_targets = child.event_targets;
                    }
                    None if body.iter().any(EffectStmt::references_faith_lexeme) => {
                        return Err(crate::FaithBlock::InvalidScope.into());
                    }
                    None => {}
                },
                _ => {}
            }
        }
        Ok(())
    }
}

fn faith_preflight_effects(
    world: &World,
    catalog: &ScriptCatalog,
    date: GameDate,
    humans: Option<&[&str]>,
    context: &ScopeContext,
    slices: &[&[EffectStmt]],
) -> Result {
    let mut any_faith = false;
    for slice in slices {
        let audit = catalog.audit_effects(slice);
        if let Some(code) = audit.first_block() {
            return Err(faith_support_error(code));
        }
        any_faith |= effects_have_faith_lexeme(slice);
    }
    if !any_faith {
        return Ok(());
    }
    if slices
        .iter()
        .any(|slice| effect_trees_have_cross_country_faith_batch(slice))
    {
        return Err(ScriptError::Faith(crate::FaithBlock::UnsupportedEffect));
    }
    if slices
        .iter()
        .all(|slice| slice.iter().all(linear_faith_effect))
    {
        let mut simulation = FaithPreflightSim::new(world);
        let mut scope = context.clone();
        for slice in slices {
            simulation.simulate(&mut scope, slice, 0)?;
        }
        return Ok(());
    }
    // 复合控制流与有序切域在候选世界试跑，丢弃全部副作用与随机进度。
    let mut candidate = world.clone();
    let mut scope = context.clone();
    let mut runner = Runner {
        world: &mut candidate,
        date,
        humans,
        sink: None,
        remaining: MAX_EFFECT_STEPS,
        income: IncomeCache::default(),
        cache: None,
        government_removal_stack: Vec::new(),
        government_action_executed: false,
        unsupported_government_action: false,
        mechanic_endpoint_stack: Vec::new(),
        preflight_mode: true,
        faith_strict: true,
        migrations: Vec::new(),
        formation_strict: false,
        policy_strict: false,
        released_liberty: BTreeMap::new(),
    };
    for slice in slices {
        runner.run(&mut scope, slice, 0)?;
    }
    Ok(())
}

fn effects_have_policy_lexeme(effects: &[EffectStmt]) -> bool {
    effects
        .iter()
        .any(EffectStmt::references_domestic_lexeme::<true>)
}

fn policy_error_for_gap(gap: &ScriptSupportGap) -> ScriptError {
    if gap.key.as_deref().is_some_and(unsupported_parliament_write) {
        return ScriptError::Debate(crate::DebateBlock::Unsupported);
    }
    if gap
        .detail
        .as_deref()
        .is_some_and(|d| d.starts_with("unknown_issue:"))
    {
        return ScriptError::Debate(crate::DebateBlock::BrokenReference);
    }
    let block = match gap.code {
        ScriptSupportCode::UnknownTriggerReference => crate::PolicyBlock::Unknown,
        ScriptSupportCode::UnsupportedTrigger
            if gap
                .detail
                .as_deref()
                .is_some_and(|detail| detail.starts_with("unknown_policy:")) =>
        {
            crate::PolicyBlock::Unknown
        }
        _ => crate::PolicyBlock::Unsupported,
    };
    ScriptError::Policy(block)
}

fn first_policy_gap_error(gaps: &[ScriptSupportGap]) -> Option<ScriptError> {
    gaps.iter()
        .find(|gap| gap.code.is_blocking())
        .map(policy_error_for_gap)
}

fn gap_is_policy_related(gap: &ScriptSupportGap) -> bool {
    gap.detail.as_deref().is_some_and(|detail| {
        detail.starts_with("unknown_policy:")
            || detail.starts_with("policy_unsupported:")
            || detail.starts_with("policy_disabled:")
            || detail.starts_with("effect_policy_trigger:")
            || detail.starts_with("policy_gate_trigger:")
    })
}

fn audit_tree_error(
    faith_relevant: bool,
    policy_relevant: bool,
    gaps: &[ScriptSupportGap],
) -> ScriptError {
    if let Some(gap) = gaps.iter().find(|gap| gap.code.is_blocking()) {
        if policy_relevant && (gap_is_policy_related(gap) || !faith_relevant) {
            return policy_error_for_gap(gap);
        }
        return faith_support_error(gap.code);
    }
    if policy_relevant {
        ScriptError::Policy(crate::PolicyBlock::Unsupported)
    } else {
        faith_support_error(ScriptSupportCode::UnsupportedEffect)
    }
}

/// 政策和议会相关效果树的整笔预检：先静态审计全部切片，再在候选世界试跑，
/// 确保未知条件不被当作假走入收益分支。
fn policy_preflight_effects(
    world: &World,
    catalog: &ScriptCatalog,
    date: GameDate,
    humans: Option<&[&str]>,
    context: &ScopeContext,
    slices: &[&[EffectStmt]],
) -> Result {
    for slice in slices {
        let audit = catalog.audit_effects(slice);
        if let Some(gap) = audit.gaps.iter().find(|gap| gap.code.is_blocking()) {
            return Err(policy_error_for_gap(gap));
        }
    }
    let mut candidate = world.clone();
    let mut scope = context.clone();
    let mut runner = Runner {
        world: &mut candidate,
        date,
        humans,
        sink: None,
        remaining: MAX_EFFECT_STEPS,
        income: IncomeCache::default(),
        cache: None,
        government_removal_stack: Vec::new(),
        government_action_executed: false,
        unsupported_government_action: false,
        mechanic_endpoint_stack: Vec::new(),
        preflight_mode: true,
        faith_strict: false,
        migrations: Vec::new(),
        formation_strict: false,
        policy_strict: true,
        released_liberty: BTreeMap::new(),
    };
    for slice in slices {
        runner.run(&mut scope, slice, 0)?;
    }
    Ok(())
}

fn policy_trigger_support_failure(
    trigger: &TriggerExpr,
    gaps: &[ScriptSupportGap],
) -> Option<ScriptError> {
    if trigger.support_status() != TriggerSupport::Clean
        || gaps.iter().any(|gap| gap.code.is_blocking())
    {
        return Some(
            first_policy_gap_error(gaps)
                .unwrap_or(ScriptError::Policy(crate::PolicyBlock::Unsupported)),
        );
    }
    None
}

fn trigger_support_failure(
    trigger: &TriggerExpr,
    gaps: &[ScriptSupportGap],
) -> Option<ScriptError> {
    if trigger.support_status() != TriggerSupport::Clean
        || gaps.iter().any(|gap| gap.code.is_blocking())
    {
        let code = gaps
            .iter()
            .find(|gap| gap.code.is_blocking())
            .map(|gap| gap.code)
            .unwrap_or(ScriptSupportCode::UnsupportedTrigger);
        return Some(faith_support_error(code));
    }
    None
}

fn context(province: Option<u32>, tag: &str, from: Option<&str>) -> ScopeContext {
    let mut c = ScopeContext::new(
        province.map_or_else(|| ScopeTarget::Country(tag.into()), ScopeTarget::Province),
    );
    if let Some(t) = from {
        c.from = ScopeTarget::Country(t.into())
    }
    c
}

impl PendingEvent {
    pub fn context(&self) -> ScopeContext {
        let mut c = context(
            self.target_province,
            &self.target_country,
            self.from_country.as_deref(),
        );
        c.event_targets.clone_from(&self.event_targets);
        c
    }
}

impl Evaluator<'_> {
    pub fn decision_status(&self, t: &str, d: &DecisionDef) -> (bool, bool) {
        let c = ScopeContext::country(t);
        let visible = self.world.country(t).is_some() && self.eval_bool(&c, &d.potential);
        // 复合效果预检可能复制整个世界试跑，仅对满足触发条件的决议执行。
        if !visible || !self.eval_bool(&c, &d.allow) {
            return (visible, false);
        }
        let catalog = &self.world.script_catalog;
        let mut executable = government_tree_preflight(catalog, &d.effect).is_ok();
        let faith_relevant = d.references_faith_lexeme();
        let policy_relevant = d.references_domestic_lexeme::<true>();
        if executable && (faith_relevant || policy_relevant) {
            let audit_ok = catalog
                .audit_decision(&d.id)
                .is_some_and(|audit| audit.is_supported());
            executable = audit_ok
                && (!faith_relevant
                    || faith_preflight_effects(
                        self.world,
                        catalog,
                        self.date,
                        self.humans,
                        &c,
                        &[d.effect.as_slice()],
                    )
                    .is_ok())
                && (!policy_relevant
                    || policy_preflight_effects(
                        self.world,
                        catalog,
                        self.date,
                        self.humans,
                        &c,
                        &[d.effect.as_slice()],
                    )
                    .is_ok());
        }
        if executable && formation_action(&d.effect) {
            executable = self
                .world
                .stage_country_action(self.date, self.humans, |r| {
                    r.run(&mut ScopeContext::country(t), &d.effect, 0)
                })
                .is_ok();
        }
        (visible, executable)
    }

    pub fn legal_options(&self, p: &PendingEvent) -> Vec<usize> {
        let catalog = &self.world.script_catalog;
        let Some(def) = catalog.events.get(&p.event_id) else {
            return vec![];
        };
        if let Some(legal) = self.world.company_event_options(p, self.date) {
            return legal;
        }
        if let Some(legal) = self.world.revolution_options(p, def, self.date) {
            return legal;
        }
        let c = p.context();
        let formation_ok = |o: &EventOptionDef| {
            if !formation_action(&o.effect) && !formation_action(&def.after) {
                return true;
            }
            self.world
                .stage_country_action(self.date, self.humans, |runner| {
                    runner.formation_strict = true;
                    let mut scope = c.clone();
                    runner.run(&mut scope, &o.effect, 0)?;
                    runner.run(&mut scope, &def.after, 0)
                })
                .is_ok()
        };
        let faith_relevant = def.references_faith_lexeme();
        let policy_relevant = def.references_domestic_lexeme::<true>();
        if faith_relevant || policy_relevant {
            let Some(audit) = catalog.audit_event(&p.event_id) else {
                return vec![];
            };
            if !audit.immediate.is_supported() || !audit.after.is_supported() {
                return vec![];
            }
            let mut legal = Vec::new();
            for (i, option) in def.options.iter().enumerate() {
                let Some(option_audit) = audit.options.get(i) else {
                    continue;
                };
                if !option_audit.executable() || !self.eval_bool(&c, &option.trigger) {
                    continue;
                }
                if faith_relevant
                    && faith_preflight_effects(
                        self.world,
                        catalog,
                        self.date,
                        self.humans,
                        &c,
                        &[option.effect.as_slice(), def.after.as_slice()],
                    )
                    .is_err()
                {
                    continue;
                }
                if policy_relevant
                    && policy_preflight_effects(
                        self.world,
                        catalog,
                        self.date,
                        self.humans,
                        &c,
                        &[option.effect.as_slice(), def.after.as_slice()],
                    )
                    .is_err()
                {
                    continue;
                }
                if formation_ok(option) {
                    legal.push(i);
                }
            }
            return legal;
        }
        let after_ok = government_tree_preflight(catalog, &def.after).is_ok();
        def.options
            .iter()
            .enumerate()
            .filter_map(|(i, o)| {
                (self.eval_bool(&c, &o.trigger)
                    && after_ok
                    && government_tree_preflight(catalog, &o.effect).is_ok()
                    && formation_ok(o))
                .then_some(i)
            })
            .collect()
    }

    pub fn custom_gui_status(
        &self,
        actor: &str,
        def: &CustomGuiDef,
        country: Option<&str>,
        province: Option<u32>,
    ) -> Result<(ScopeContext, bool, bool)> {
        let tag = country.unwrap_or(actor);
        if self.world.country(actor).is_none()
            || self.world.country(tag).is_none()
            || province.is_some_and(|p| self.world.province(p).is_none())
            || province.is_some() != (def.kind == ScopeKind::Province)
        {
            return Err(ScriptError::InvalidScope);
        }
        let c = context(province, tag, Some(actor));
        let visible = self.eval_bool(&c, &def.visible);
        if !visible || !self.eval_bool(&c, &def.enabled) {
            return Ok((c, visible, false));
        }
        let mut enabled = true;
        let faith_relevant = def.references_faith_lexeme();
        let policy_relevant = def.references_domestic_lexeme::<true>();
        if faith_relevant || policy_relevant {
            let catalog = &self.world.script_catalog;
            enabled = catalog
                .audit_custom_gui(&def.widget_name)
                .is_some_and(|audit| audit.is_supported())
                && (!faith_relevant
                    || faith_preflight_effects(
                        self.world,
                        catalog,
                        self.date,
                        self.humans,
                        &c,
                        &[def.effect.as_slice()],
                    )
                    .is_ok())
                && (!policy_relevant
                    || policy_preflight_effects(
                        self.world,
                        catalog,
                        self.date,
                        self.humans,
                        &c,
                        &[def.effect.as_slice()],
                    )
                    .is_ok());
        }
        Ok((c, visible, enabled))
    }
}

fn effect_has_government_write(effect: &EffectStmt) -> bool {
    use EffectStmt::*;
    match effect {
        GovernmentPowerChange { .. }
        | AddLocalAutonomyNoAuthorityEffect(_)
        | UnsupportedGovernment(_)
        | InvalidGovernmentEffect(_) => true,
        Scope(_, body) => effects_have_government_write(body),
        If {
            branches,
            otherwise,
        } => {
            branches
                .iter()
                .any(|(_, body)| effects_have_government_write(body))
                || effects_have_government_write(otherwise)
        }
        Random { body, .. }
        | While { body, .. }
        | Iterate { body, .. }
        | GeoEffect { body, .. }
        | EveryProvince { body, .. }
        | EveryOwnedProvince { body, .. }
        | RandomOwnedProvince { body, .. }
        | EveryCountry { body, .. }
        | RandomCountry { body, .. }
        | EveryNeighborCountry { body, .. }
        | EveryNeighborProvince { body, .. }
        | EverySubjectCountry { body, .. }
        | RelatedCountries { body, .. }
        | EveryElector { body, .. } => effects_have_government_write(body),
        RandomList(items) => items
            .iter()
            .any(|(_, body)| effects_have_government_write(body)),
        _ => false,
    }
}

pub(crate) fn effects_have_government_write(effects: &[EffectStmt]) -> bool {
    effects.iter().any(effect_has_government_write)
}

fn preflight_trigger(catalog: &ScriptCatalog, limit: &TriggerExpr) -> Result {
    if limit.support_status() == TriggerSupport::Blocked {
        return Err(ScriptError::Mechanic(MechanicBlock::UnsupportedTrigger));
    }
    let _ = catalog;
    Ok(())
}

fn preflight_effect(catalog: &ScriptCatalog, effect: &EffectStmt) -> Result {
    use EffectStmt::*;
    match effect {
        GovernmentPowerChange {
            mechanic_id,
            power_id,
            ..
        } => {
            let rules = &catalog.government_rules;
            let Some(def) = rules.mechanic(mechanic_id) else {
                return Err(MechanicError::UnknownMechanic {
                    mechanic: mechanic_id.clone(),
                }
                .into());
            };
            if def.is_ambiguous_power(power_id) {
                return Err(MechanicError::AmbiguousPower {
                    mechanic: mechanic_id.clone(),
                    power: power_id.clone(),
                }
                .into());
            }
            if def.power(power_id).is_none() {
                return Err(MechanicError::UnknownPower {
                    mechanic: mechanic_id.clone(),
                    power: power_id.clone(),
                }
                .into());
            }
            Ok(())
        }
        UnsupportedGovernment(_) => Err(crate::GovernmentReformBlock::CompanionUnsupported.into()),
        InvalidGovernmentEffect(_) => Err(crate::GovernmentReformBlock::InvalidEffect.into()),
        InvalidFaithEffect(_) => Err(crate::FaithBlock::InvalidValue.into()),
        ChurchAspect(_) | AddFaithResource { .. } | ChangeReligion(_) | ChangeReligionScoped(_) => {
            Ok(())
        }
        Unsupported => Err(crate::GovernmentReformBlock::CompanionUnsupported.into()),
        UnsupportedNamed(_) => Err(crate::GovernmentReformBlock::CompanionUnsupported.into()),
        Scope(_, body) => {
            for effect in body {
                preflight_effect(catalog, effect)?;
            }
            Ok(())
        }
        If {
            branches,
            otherwise,
        } => {
            for (limit, body) in branches {
                preflight_trigger(catalog, limit)?;
                for effect in body {
                    preflight_effect(catalog, effect)?;
                }
            }
            for effect in otherwise {
                preflight_effect(catalog, effect)?;
            }
            Ok(())
        }
        Random { body, .. } => {
            for effect in body {
                preflight_effect(catalog, effect)?;
            }
            Ok(())
        }
        RandomList(items) => {
            for (weights, body) in items {
                for factor in &weights.modifiers {
                    preflight_trigger(catalog, &factor.trigger)?;
                }
                for effect in body {
                    preflight_effect(catalog, effect)?;
                }
            }
            Ok(())
        }
        While { limit, body }
        | Iterate { limit, body, .. }
        | GeoEffect { limit, body, .. }
        | EveryProvince { limit, body }
        | EveryOwnedProvince { limit, body }
        | RandomOwnedProvince { limit, body }
        | EveryCountry { limit, body }
        | RandomCountry { limit, body }
        | EveryNeighborCountry { limit, body }
        | EveryNeighborProvince { limit, body }
        | EverySubjectCountry { limit, body }
        | RelatedCountries { limit, body, .. }
        | EveryElector { limit, body } => {
            preflight_trigger(catalog, limit)?;
            for effect in body {
                preflight_effect(catalog, effect)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// 进入含政府机制写入的事务前，递归核对未支持伴随写与缺定义。
pub(crate) fn government_tree_preflight(catalog: &ScriptCatalog, effects: &[EffectStmt]) -> Result {
    if !effects_have_government_write(effects) {
        return Ok(());
    }
    for effect in effects {
        preflight_effect(catalog, effect)?;
    }
    Ok(())
}

/// 交互命令在扣费前递归核对效果树、政府钩子与动态端点的可执行性。
pub(crate) fn interaction_effects_preflight(
    catalog: &ScriptCatalog,
    effects: &[EffectStmt],
) -> Result {
    if effects_have_faith_lexeme(effects) {
        let audit = catalog.audit_effects(effects);
        if let Some(code) = audit.first_block() {
            return Err(faith_support_error(code));
        }
    }
    if effects_have_policy_lexeme(effects) {
        let audit = catalog.audit_effects(effects);
        if let Some(gap) = audit.gaps.iter().find(|gap| gap.code.is_blocking()) {
            return Err(policy_error_for_gap(gap));
        }
    }
    fn walk(
        catalog: &ScriptCatalog,
        effect: &EffectStmt,
        depth: u8,
        visiting: &mut Vec<String>,
    ) -> Result {
        if depth > 8 {
            return Err(ScriptError::StepLimit);
        }
        preflight_effect(catalog, effect)?;
        let rules = &catalog.government_rules;
        match effect {
            EffectStmt::Scope(_, body) => {
                for nested in body {
                    walk(catalog, nested, depth + 1, visiting)?;
                }
            }
            EffectStmt::If {
                branches,
                otherwise,
            } => {
                for (limit, body) in branches {
                    preflight_trigger(catalog, limit)?;
                    for nested in body {
                        walk(catalog, nested, depth + 1, visiting)?;
                    }
                }
                for nested in otherwise {
                    walk(catalog, nested, depth + 1, visiting)?;
                }
            }
            EffectStmt::Random { body, .. }
            | EffectStmt::While { body, .. }
            | EffectStmt::Iterate { body, .. }
            | EffectStmt::GeoEffect { body, .. }
            | EffectStmt::EveryProvince { body, .. }
            | EffectStmt::EveryOwnedProvince { body, .. }
            | EffectStmt::RandomOwnedProvince { body, .. }
            | EffectStmt::EveryCountry { body, .. }
            | EffectStmt::RandomCountry { body, .. }
            | EffectStmt::EveryNeighborCountry { body, .. }
            | EffectStmt::EveryNeighborProvince { body, .. }
            | EffectStmt::EverySubjectCountry { body, .. }
            | EffectStmt::RelatedCountries { body, .. }
            | EffectStmt::EveryElector { body, .. } => {
                for nested in body {
                    walk(catalog, nested, depth + 1, visiting)?;
                }
            }
            EffectStmt::RandomList(items) => {
                for (weights, body) in items {
                    for factor in &weights.modifiers {
                        preflight_trigger(catalog, &factor.trigger)?;
                    }
                    for nested in body {
                        walk(catalog, nested, depth + 1, visiting)?;
                    }
                }
            }
            EffectStmt::GovernmentPowerChange {
                mechanic_id,
                power_id,
                ..
            } => {
                let def = rules
                    .mechanic(mechanic_id)
                    .ok_or(ScriptError::Mechanic(MechanicBlock::UnknownMechanic))?;
                if def.is_ambiguous_power(power_id) {
                    return Err(ScriptError::Mechanic(MechanicBlock::AmbiguousPower));
                }
                let power = def
                    .power(power_id)
                    .ok_or(ScriptError::Mechanic(MechanicBlock::UnknownPower))?;
                for (edge, endpoint) in [
                    ("max", &power.on_max_reached),
                    ("min", &power.on_min_reached),
                ] {
                    if endpoint.is_empty() {
                        continue;
                    }
                    let key = format!("endpoint:{mechanic_id}:{power_id}:{edge}");
                    if visiting.contains(&key) {
                        return Err(ScriptError::Mechanic(MechanicBlock::Cycle));
                    }
                    visiting.push(key);
                    for nested in endpoint {
                        walk(catalog, nested, depth + 1, visiting)?;
                    }
                    visiting.pop();
                }
            }
            EffectStmt::AddGovernmentReform(id) => {
                let support = rules
                    .reform_hook_support(id)
                    .ok_or(ScriptError::Mechanic(MechanicBlock::UnsupportedEffect))?;
                if !support.effect_supported {
                    return Err(ScriptError::Mechanic(MechanicBlock::UnsupportedEffect));
                }
                let Some(reform) = rules.reform(id) else {
                    return Err(ScriptError::Mechanic(MechanicBlock::UnsupportedEffect));
                };
                let key = format!("add_reform:{id}");
                if !visiting.contains(&key) {
                    visiting.push(key);
                    for nested in &reform.effect {
                        walk(catalog, nested, depth + 1, visiting)?;
                    }
                    visiting.pop();
                }
            }
            EffectStmt::RemoveGovernmentReform(id) => {
                let Some(reform) = rules.reform(id) else {
                    return Err(ScriptError::Mechanic(MechanicBlock::UnsupportedEffect));
                };
                let support = rules
                    .reform_hook_support(id)
                    .ok_or(ScriptError::Mechanic(MechanicBlock::UnsupportedEffect))?;
                if !support.removed_effect_supported || !support.post_removed_effect_supported {
                    return Err(ScriptError::Mechanic(MechanicBlock::UnsupportedEffect));
                }
                let key = format!("remove_reform:{id}");
                if !visiting.contains(&key) {
                    visiting.push(key);
                    for nested in &reform.removed_effect {
                        walk(catalog, nested, depth + 1, visiting)?;
                    }
                    for nested in &reform.post_removed_effect {
                        walk(catalog, nested, depth + 1, visiting)?;
                    }
                    visiting.pop();
                }
            }
            EffectStmt::ChangeGovernment(kind)
                if kind == "native_sponsor_scope" || rules.government(kind).is_none() =>
            {
                return Err(ScriptError::Mechanic(MechanicBlock::UnsupportedEffect));
            }
            _ => {}
        }
        Ok(())
    }
    let mut visiting = Vec::new();
    for effect in effects {
        walk(catalog, effect, 0, &mut visiting)?;
    }
    Ok(())
}

pub(crate) fn weighted(
    rng: &mut augustus_engine::rng::RandomStream,
    weights: &[u64],
) -> Option<usize> {
    let total = weights.iter().copied().map(u128::from).sum::<u128>();
    if total == 0 {
        return None;
    }
    let mut n = if total > u64::MAX.into() {
        (u128::from(rng.next_u64()) << 64) | u128::from(rng.next_u64())
    } else {
        rng.next_u64().into()
    } % total;
    weights.iter().position(|&w| {
        if n < u128::from(w) {
            true
        } else {
            n -= u128::from(w);
            false
        }
    })
}

/// 决议在效果列表中读取收入时，先把已经执行的前缀同步到账本。
/// `revision` 指向最近一次同步的位置；事务失败会连同试算分账一起丢弃。
struct DecisionTrade<'a> {
    ledger: &'a mut TradeLedger,
    revision: u64,
}

struct Runner<'a> {
    world: &'a mut World,
    date: GameDate,
    humans: Option<&'a [&'a str]>,
    remaining: usize,
    income: IncomeCache<'a>,
    cache: Option<EvaluationCache<'a>>,
    sink: Option<&'a mut EventSink>,
    government_removal_stack: Vec<String>,
    government_action_executed: bool,
    unsupported_government_action: bool,
    mechanic_endpoint_stack: Vec<(String, String, String, PowerEdge)>,
    preflight_mode: bool,
    faith_strict: bool,
    migrations: Vec<(String, String)>,
    formation_strict: bool,
    policy_strict: bool,
    // 跨嵌套作用域保留同一效果链中先独立、再建属的国家意愿。
    released_liberty: BTreeMap<String, u8>,
}

impl Runner<'_> {
    fn eval(&self) -> Evaluator<'_> {
        Evaluator {
            world: self.world,
            history: None,
            income: Some(&self.income),
            cache: self.cache.as_ref(),
            discovery: None,
            trade_rank: None,
            date: self.date,
            humans: self.humans,
        }
    }

    fn emit(&mut self, event: EventKind) {
        if let Some(s) = self.sink.as_deref_mut() {
            s.push(self.date, event)
        }
    }
    // Automatic actions use the same all-or-nothing semantics as player commands.
    fn attempt(&mut self, action: impl FnOnce(&mut Runner<'_>) -> Result) -> Result {
        let (next, staged) =
            World::stage_country_action(self.world, self.date, self.humans, action)?;
        self.commit_attempt(next, staged);
        Ok(())
    }

    /// 日结脚本只追加变更。暂存当天较早的记录，失败时恢复，成功时由调用方合并增量。
    fn stage_daily(
        &mut self,
        action: impl FnOnce(&mut Runner<'_>) -> Result,
    ) -> Result<(World, EventSink, crate::WorldChangeLog)> {
        let accumulated = self.world.take_change_log();
        match self
            .world
            .stage_country_action(self.date, self.humans, action)
        {
            Ok((next, staged)) => Ok((next, staged, accumulated)),
            Err(err) => {
                self.world.change_log = accumulated;
                Err(err)
            }
        }
    }

    fn attempt_daily(&mut self, action: impl FnOnce(&mut Runner<'_>) -> Result) -> Result {
        let (mut next, staged, accumulated) = self.stage_daily(action)?;
        next.commit_change_log(accumulated, None);
        self.commit_attempt(next, staged);
        Ok(())
    }

    fn commit_attempt(&mut self, next: World, mut staged: EventSink) {
        *self.world = next;
        self.clear_script_caches();
        for event in staged.drain() {
            self.emit(event.kind)
        }
    }

    fn reconcile_faith_gates(&mut self) -> bool {
        let changed = self.world.reconcile_active_faith_focus_gates(
            self.date,
            self.humans,
            self.sink.as_deref_mut(),
        );
        if changed {
            self.clear_script_caches();
        }
        changed
    }

    fn reconcile_policy_gates(&mut self) -> bool {
        let changed = self.world.reconcile_active_policy_gates(
            self.date,
            self.humans,
            self.sink.as_deref_mut(),
        );
        if changed {
            self.clear_script_caches();
        }
        changed
    }

    fn step(&mut self) -> Result {
        self.remaining = self
            .remaining
            .checked_sub(1)
            .ok_or(ScriptError::StepLimit)?;
        Ok(())
    }

    fn clear_script_caches(&mut self) {
        self.income.clear();
        if let Some(cache) = &mut self.cache {
            *cache = EvaluationCache::default();
        }
    }

    fn ensure_no_unsupported_companion(&self) -> Result {
        if self.unsupported_government_action {
            return Err(ScriptError::from(crate::GovernmentError::from(
                crate::GovernmentReformBlock::CompanionUnsupported,
            )));
        }
        Ok(())
    }

    fn run_mechanic_endpoint(
        &mut self,
        tag: &str,
        mechanic_id: &str,
        power_id: &str,
        edge: PowerEdge,
        depth: u8,
    ) -> Result {
        if self.world.country(tag).is_none() {
            return Err(MechanicError::Inactive {
                mechanic: mechanic_id.to_owned(),
                power: power_id.to_owned(),
            }
            .into());
        }
        let effects = {
            let catalog = self.world.script_catalog.clone();
            let power = catalog
                .government_rules
                .mechanic(mechanic_id)
                .and_then(|def| def.power(power_id))
                .ok_or_else(|| MechanicError::UnknownPower {
                    mechanic: mechanic_id.to_owned(),
                    power: power_id.to_owned(),
                })?;
            match edge {
                PowerEdge::Max => power.on_max_reached.clone(),
                PowerEdge::Min => power.on_min_reached.clone(),
            }
        };
        if effects.is_empty() {
            return Ok(());
        }
        let key = (
            tag.to_owned(),
            mechanic_id.to_owned(),
            power_id.to_owned(),
            edge,
        );
        if self.mechanic_endpoint_stack.contains(&key) {
            return Err(MechanicError::Cycle {
                mechanic: mechanic_id.to_owned(),
                power: power_id.to_owned(),
            }
            .into());
        }
        self.mechanic_endpoint_stack.push(key.clone());
        let mut context = ScopeContext::country(tag);
        let result = self.run(&mut context, &effects, depth);
        if self.mechanic_endpoint_stack.last() == Some(&key) {
            self.mechanic_endpoint_stack.pop();
        }
        self.clear_script_caches();
        result
    }

    fn apply_power_change_with_endpoints(
        &mut self,
        tag: &str,
        mechanic_id: &str,
        power_id: &str,
        change: PowerChange,
        depth: u8,
    ) -> Result<PowerChangeOutcome> {
        let date = self.date;
        let humans = self.humans;
        let outcome = self.world.apply_government_power_change_raw(
            tag,
            mechanic_id,
            power_id,
            change,
            date,
            humans,
        )?;
        if outcome.changed {
            self.clear_script_caches();
            if let Some(edge) = outcome.edge {
                self.run_mechanic_endpoint(tag, mechanic_id, power_id, edge, depth)?;
            }
        }
        Ok(outcome)
    }

    fn reconcile_estates(&mut self, c: &mut ScopeContext, tag: &str, depth: u8) -> Result {
        let plan = self
            .world
            .reconcile_estates_after_government(tag, self.date)
            .map_err(ScriptError::from)?;
        self.clear_script_caches();
        for (_, effect) in &plan.effects {
            self.run(c, std::slice::from_ref(effect), depth + 1)?;
            self.clear_script_caches();
        }
        Ok(())
    }

    fn finish_government_transaction(
        &mut self,
        c: &mut ScopeContext,
        tag: &str,
        depth: u8,
    ) -> Result {
        self.reconcile_estates(c, tag, depth)?;
        self.world.invalidate_government_mechanic_scope(tag);
        self.world.converge_government_absolutism(tag);
        self.world
            .verify_government_invariants(tag)
            .map_err(ScriptError::from)?;
        self.world
            .reconcile_policies_with_events(
                tag,
                self.date,
                crate::PolicyChangeReason::Ineligible,
                self.humans,
                self.sink.as_deref_mut(),
            )
            .map_err(ScriptError::from)?;
        self.clear_script_caches();
        Ok(())
    }

    fn run_add_government_reform(
        &mut self,
        c: &mut ScopeContext,
        reform_id: &str,
        depth: u8,
    ) -> Result {
        let tag = c
            .current
            .country()
            .ok_or(crate::GovernmentReformBlock::InvalidScope)?
            .to_owned();
        let Some(plan) = self
            .world
            .plan_select_government_reform(&tag, reform_id, self.date, false)
            .map_err(ScriptError::from)?
        else {
            return Ok(());
        };
        let baseline = self.government_removal_stack.len();
        let result = (|| -> Result {
            if let Some(previous) = &plan.previous {
                if self.government_removal_stack.contains(previous) {
                    return Err(ScriptError::from(
                        crate::GovernmentReformBlock::RecursionCycle,
                    ));
                }
                self.government_removal_stack.push(previous.clone());
                if !plan.removed_effect.is_empty() {
                    self.run(c, &plan.removed_effect, depth + 1)?;
                }
                self.clear_script_caches();
            }
            let Some(change) = self
                .world
                .commit_selected_reform_state(&tag, reform_id, self.date)
                .map_err(ScriptError::from)?
            else {
                return Ok(());
            };
            self.clear_script_caches();
            self.reconcile_estates(c, &tag, depth)?;
            self.emit(EventKind::GovernmentReformChanged {
                country: tag.clone(),
                tier_id: change.tier_key,
                previous: change.previous,
                current: Some(reform_id.to_owned()),
            });
            if !plan.effect.is_empty() {
                self.run(c, &plan.effect, depth + 1)?;
                self.clear_script_caches();
            }
            if !plan.post_removed_effect.is_empty() {
                self.run(c, &plan.post_removed_effect, depth + 1)?;
                self.clear_script_caches();
            }
            self.finish_government_transaction(c, &tag, depth)?;
            Ok(())
        })();
        while self.government_removal_stack.len() > baseline {
            self.government_removal_stack.pop();
        }
        result
    }

    fn enact_government_reform(
        &mut self,
        country: &str,
        reform_id: &str,
        expected_government: Option<&str>,
        expected_current: Option<&str>,
        expected_cost_milli: Option<i64>,
    ) -> Result {
        use crate::GovernmentReformBlock as Block;
        let block = |block: Block| ScriptError::from(crate::GovernmentError::from(block));
        if !self.world.is_playable_country(country) {
            return Err(block(Block::NoPermission));
        }
        let quote = self
            .world
            .quote_government_reform(country, reform_id, self.date, self.humans);
        if let Some(reason) = quote.reason {
            match reason {
                Block::UnknownCountry
                | Block::NoGovernment
                | Block::UnknownGovernment
                | Block::UnknownReform
                | Block::NotApplicable
                | Block::LegacyNotSelectable
                | Block::LegacyConversionUnsupported
                | Block::Hidden => return Err(block(reason)),
                _ => {}
            }
        }
        if quote.expected_government.as_deref() != expected_government
            || quote.expected_current.as_deref() != expected_current
            || quote.expected_cost_milli != expected_cost_milli
        {
            return Err(block(Block::QuoteChanged));
        }
        if let Some(reason) = quote.reason {
            return Err(block(reason));
        }
        let cost = quote.cost_milli.ok_or_else(|| block(Block::InvalidCost))?;
        let Some(plan) = self
            .world
            .plan_select_government_reform(country, reform_id, self.date, true)
            .map_err(ScriptError::from)?
        else {
            return Err(block(Block::AlreadySelected));
        };
        self.world
            .deduct_reform_progress(country, cost)
            .map_err(ScriptError::from)?;
        self.clear_script_caches();
        let baseline = self.government_removal_stack.len();
        let result = (|| -> Result {
            let mut c = ScopeContext::country(country);
            if let Some(previous) = &plan.previous {
                if self.government_removal_stack.contains(previous) {
                    return Err(block(Block::RecursionCycle));
                }
                self.government_removal_stack.push(previous.clone());
                if !plan.removed_effect.is_empty() {
                    self.run(&mut c, &plan.removed_effect, 1)?;
                }
                self.clear_script_caches();
            }
            let Some(change) = self
                .world
                .commit_selected_reform_state(country, reform_id, self.date)
                .map_err(ScriptError::from)?
            else {
                return Ok(());
            };
            self.clear_script_caches();
            self.reconcile_estates(&mut c, country, 1)?;
            self.emit(EventKind::GovernmentReformChanged {
                country: country.to_owned(),
                tier_id: change.tier_key,
                previous: change.previous,
                current: Some(reform_id.to_owned()),
            });
            if !plan.effect.is_empty() {
                self.run(&mut c, &plan.effect, 1)?;
                self.clear_script_caches();
            }
            if !plan.post_removed_effect.is_empty() {
                self.run(&mut c, &plan.post_removed_effect, 1)?;
                self.clear_script_caches();
            }
            self.finish_government_transaction(&mut c, country, 1)?;
            Ok(())
        })();
        while self.government_removal_stack.len() > baseline {
            self.government_removal_stack.pop();
        }
        result
    }

    fn run_remove_government_reform(
        &mut self,
        c: &mut ScopeContext,
        reform_id: &str,
        depth: u8,
    ) -> Result {
        let tag = c
            .current
            .country()
            .ok_or(crate::GovernmentReformBlock::InvalidScope)?
            .to_owned();
        let Some(plan) = self
            .world
            .plan_remove_government_reform(&tag, reform_id, self.date)
            .map_err(ScriptError::from)?
        else {
            return Ok(());
        };
        if self.government_removal_stack.contains(&plan.reform_id) {
            return Err(ScriptError::from(
                crate::GovernmentReformBlock::RecursionCycle,
            ));
        }
        let baseline = self.government_removal_stack.len();
        self.government_removal_stack.push(plan.reform_id.clone());
        let result = (|| -> Result {
            if !plan.removed_effect.is_empty() {
                self.run(c, &plan.removed_effect, depth + 1)?;
                self.clear_script_caches();
            }
            let Some((tier_key, previous)) = self
                .world
                .commit_removed_reform_state(&tag, &plan.reform_id)
                .map_err(ScriptError::from)?
            else {
                return Ok(());
            };
            self.clear_script_caches();
            self.reconcile_estates(c, &tag, depth)?;
            self.emit(EventKind::GovernmentReformChanged {
                country: tag.clone(),
                tier_id: tier_key,
                previous: Some(previous),
                current: None,
            });
            if !plan.post_removed_effect.is_empty() {
                self.run(c, &plan.post_removed_effect, depth + 1)?;
                self.clear_script_caches();
            }
            self.finish_government_transaction(c, &tag, depth)?;
            Ok(())
        })();
        while self.government_removal_stack.len() > baseline {
            self.government_removal_stack.pop();
        }
        result
    }

    fn run_change_government(&mut self, c: &mut ScopeContext, kind: &str, depth: u8) -> Result {
        let tag = c
            .current
            .country()
            .ok_or(crate::GovernmentReformBlock::InvalidScope)?
            .to_owned();
        let Some(plan) = self
            .world
            .plan_change_government(&tag, kind, self.date)
            .map_err(ScriptError::from)?
        else {
            return Ok(());
        };
        if plan
            .lost
            .iter()
            .any(|hook| self.government_removal_stack.contains(&hook.id))
        {
            return Err(ScriptError::from(
                crate::GovernmentReformBlock::RecursionCycle,
            ));
        }
        let baseline = self.government_removal_stack.len();
        let result = (|| -> Result {
            for hook in &plan.lost {
                self.government_removal_stack.push(hook.id.clone());
                if !hook.removed_effect.is_empty() {
                    self.run(c, &hook.removed_effect, depth + 1)?;
                    self.clear_script_caches();
                }
            }
            self.world
                .commit_change_government_state(&tag, &plan)
                .map_err(ScriptError::from)?;
            self.clear_script_caches();
            self.reconcile_estates(c, &tag, depth)?;
            self.emit(EventKind::GovernmentChanged {
                country: tag.clone(),
                previous: plan.previous_kind.clone(),
                current: plan.new_kind.clone(),
            });
            for hook in &plan.lost {
                if !hook.post_removed_effect.is_empty() {
                    self.run(c, &hook.post_removed_effect, depth + 1)?;
                    self.clear_script_caches();
                }
            }
            self.finish_government_transaction(c, &tag, depth)?;
            Ok(())
        })();
        while self.government_removal_stack.len() > baseline {
            self.government_removal_stack.pop();
        }
        result
    }

    fn use_government_interaction(
        &mut self,
        country: &str,
        mechanic_id: &str,
        interaction_id: &str,
        expected: &InteractionExpectation,
    ) -> Result {
        if !self.world.is_playable_country(country) {
            return Err(MechanicError::NoPermission.into());
        }
        let catalog = self.world.script_catalog.clone();
        let rules = &catalog.government_rules;
        let def = rules
            .mechanic(mechanic_id)
            .ok_or_else(|| MechanicError::UnknownMechanic {
                mechanic: mechanic_id.to_owned(),
            })?;
        if def.is_ambiguous_interaction(interaction_id) {
            return Err(MechanicError::AmbiguousInteraction {
                mechanic: mechanic_id.to_owned(),
                interaction: interaction_id.to_owned(),
            }
            .into());
        }
        let interaction = def
            .interaction(interaction_id)
            .ok_or_else(|| MechanicError::UnknownInteraction {
                mechanic: mechanic_id.to_owned(),
                interaction: interaction_id.to_owned(),
            })?
            .clone();
        let quote = self
            .world
            .quote_government_interaction(
                country,
                mechanic_id,
                interaction_id,
                self.date,
                self.humans,
            )
            .map_err(ScriptError::from)?;
        if quote.eligible == Some(false) {
            return Err(MechanicError::Inactive {
                mechanic: mechanic_id.to_owned(),
                power: interaction_id.to_owned(),
            }
            .into());
        }
        if quote.eligible.is_none() {
            return Err(MechanicError::UnknownGate {
                mechanic: mechanic_id.to_owned(),
                power: interaction_id.to_owned(),
            }
            .into());
        }
        if !quote.supported {
            let block = quote.block.unwrap_or(MechanicBlock::UnsupportedEffect);
            return Err(MechanicError::Blocked {
                mechanic: mechanic_id.to_owned(),
                interaction: interaction_id.to_owned(),
                block,
            }
            .into());
        }
        let current = quote.expected.ok_or_else(|| MechanicError::Blocked {
            mechanic: mechanic_id.to_owned(),
            interaction: interaction_id.to_owned(),
            block: MechanicBlock::StaleQuote,
        })?;
        let mut normalized = expected.clone();
        if normalized
            .ready_on
            .is_some_and(|ready_on| !(self.date < ready_on))
        {
            normalized.ready_on = None;
        }
        if normalized != current {
            return Err(MechanicError::StaleQuote {
                mechanic: mechanic_id.to_owned(),
                interaction: interaction_id.to_owned(),
            }
            .into());
        }
        if let Some(block) = quote.block {
            return Err(match block {
                MechanicBlock::TriggerFailed => MechanicError::TriggerFailed {
                    mechanic: mechanic_id.to_owned(),
                    interaction: interaction_id.to_owned(),
                },
                MechanicBlock::Cooldown => MechanicError::Cooldown {
                    mechanic: mechanic_id.to_owned(),
                    interaction: interaction_id.to_owned(),
                    ready_on: quote.ready_on.unwrap_or(self.date),
                },
                MechanicBlock::InsufficientPower => {
                    let (required_milli, available_micro) = match &current.payment {
                        InteractionPaymentExpectation::Power {
                            cost_milli,
                            balance_milli,
                            remainder_micro,
                            ..
                        } => (
                            *cost_milli,
                            balance_milli
                                .checked_mul(crate::POWER_MICRO_PER_MILLI)
                                .and_then(|value| value.checked_add(i64::from(*remainder_micro)))
                                .unwrap_or(i64::MAX),
                        ),
                        InteractionPaymentExpectation::None => (0, 0),
                    };
                    MechanicError::InsufficientPower {
                        required_milli,
                        available_micro,
                    }
                }
                other => MechanicError::Blocked {
                    mechanic: mechanic_id.to_owned(),
                    interaction: interaction_id.to_owned(),
                    block: other,
                },
            }
            .into());
        }
        let cooldown_years = interaction.cooldown_years.ok_or(ScriptError::Mechanic(
            MechanicBlock::MissingCooldownSemantics,
        ))?;
        let months = cooldown_years
            .checked_mul(12)
            .ok_or(MechanicError::Overflow)?;
        let ready_on = if cooldown_years == 0 {
            None
        } else {
            Some(
                self.date
                    .checked_add_months(months)
                    .ok_or(MechanicError::Overflow)?,
            )
        };
        let token = interaction
            .cooldown_token
            .clone()
            .unwrap_or_else(|| interaction.id.clone());
        let next_serial = self
            .world
            .country(country)
            .map(|country| country.government_mechanics.interaction_serial)
            .unwrap_or(0)
            .checked_add(1)
            .ok_or(MechanicError::Overflow)?;
        interaction_effects_preflight(&catalog, &interaction.effect).map_err(
            |error| match error {
                ScriptError::Mechanic(_) | ScriptError::Policy(_) => error,
                _ => ScriptError::Mechanic(MechanicBlock::UnsupportedEffect),
            },
        )?;
        let faith_interaction = effects_have_faith_lexeme(&interaction.effect);
        if faith_interaction {
            faith_preflight_effects(
                &*self.world,
                &catalog,
                self.date,
                self.humans,
                &ScopeContext::country(country),
                &[interaction.effect.as_slice()],
            )
            .map_err(|error| match error {
                ScriptError::Mechanic(_) => error,
                _ => ScriptError::Mechanic(MechanicBlock::UnsupportedEffect),
            })?;
        }
        let policy_interaction = effects_have_policy_lexeme(&interaction.effect);
        if policy_interaction {
            policy_preflight_effects(
                &*self.world,
                &catalog,
                self.date,
                self.humans,
                &ScopeContext::country(country),
                &[interaction.effect.as_slice()],
            )
            .map_err(|error| match error {
                ScriptError::Mechanic(_) | ScriptError::Policy(_) => error,
                _ => ScriptError::Mechanic(MechanicBlock::UnsupportedEffect),
            })?;
        }
        let payment_edge = match &current.payment {
            InteractionPaymentExpectation::Power {
                power_id,
                cost_milli,
                ..
            } => {
                let outcome = self.world.apply_government_power_change_raw(
                    country,
                    mechanic_id,
                    power_id,
                    PowerChange::SpendMilli(*cost_milli),
                    self.date,
                    self.humans,
                )?;
                if outcome.changed {
                    self.clear_script_caches();
                    outcome.edge.map(|edge| (power_id.clone(), edge))
                } else {
                    None
                }
            }
            InteractionPaymentExpectation::None => None,
        };
        {
            let entry = self
                .world
                .country_mut(country)
                .ok_or(MechanicError::UnknownCountry)?;
            if let Some(ready_on) = ready_on {
                entry.government_mechanics.cooldowns.insert(token, ready_on);
            }
            entry.government_mechanics.interaction_serial = next_serial;
        }
        self.world
            .change_log
            .country(D::GOVERNMENT_MECHANICS | D::SCRIPT, country);
        let effect_revision = self.world.change_log.revision;
        let countries_before: BTreeSet<String> =
            self.world.change_log.countries.iter().cloned().collect();
        if let Some((power_id, edge)) = payment_edge {
            self.run_mechanic_endpoint(country, mechanic_id, &power_id, edge, 0)?;
        }
        let mut c = ScopeContext::country(country);
        if faith_interaction {
            self.faith_strict = true;
        }
        if policy_interaction {
            self.policy_strict = true;
        }
        self.run(&mut c, &interaction.effect, 0)?;
        if self.world.change_log.revision <= effect_revision {
            return Err(MechanicError::NoObservableEffect {
                mechanic: mechanic_id.to_owned(),
                interaction: interaction_id.to_owned(),
            }
            .into());
        }
        self.finish_government_transaction(&mut c, country, 0)?;
        let affected: Vec<String> = self
            .world
            .change_log
            .countries
            .iter()
            .filter(|tag| *tag != country && !countries_before.contains(*tag))
            .cloned()
            .collect();
        for tag in affected {
            self.world.invalidate_government_mechanic_scope(&tag);
            self.world.converge_government_absolutism(&tag);
            self.world
                .verify_government_invariants(&tag)
                .map_err(ScriptError::from)?;
        }
        self.clear_script_caches();
        self.emit(EventKind::GovernmentInteractionUsed {
            country: country.to_owned(),
            mechanic_id: mechanic_id.to_owned(),
            interaction_id: interaction_id.to_owned(),
        });
        Ok(())
    }

    fn set_fervor_focus(
        &mut self,
        country: &str,
        focus_id: &str,
        active: bool,
        expected: &crate::FervorExpectation,
    ) -> Result {
        if self.world.country(country).is_none() {
            return Err(crate::FaithBlock::UnknownCountry.into());
        }
        if !self.world.is_playable_country(country) {
            return Err(crate::FaithBlock::Inactive.into());
        }
        if expected.focus_id != focus_id || expected.active != active {
            return Err(crate::FaithBlock::InvalidValue.into());
        }
        let quote =
            self.world
                .quote_fervor_focus(country, focus_id, active, self.date, self.humans)?;
        let current = quote
            .expected
            .clone()
            .ok_or(crate::FaithBlock::StaleQuote)?;
        if current != *expected {
            return Err(crate::FaithBlock::StaleQuote.into());
        }
        if let Some(block) = quote.block {
            return Err(block.into());
        }
        if !quote.available {
            return Err(crate::FaithBlock::UnsupportedRule.into());
        }
        self.world
            .apply_fervor_focus_change(country, focus_id, active, self.date)?;
        self.clear_script_caches();
        self.emit(EventKind::FervorFocusChanged {
            country: country.to_owned(),
            focus_id: focus_id.to_owned(),
            active,
            reason: crate::FervorFocusChangeReason::Manual,
        });
        Ok(())
    }

    fn set_policy(
        &mut self,
        country: &str,
        policy_id: &str,
        active: bool,
        expected: &crate::PolicyExpectation,
    ) -> Result {
        self.world.apply_policy_command(
            country,
            policy_id,
            active,
            expected,
            self.date,
            self.humans,
        )?;
        self.clear_script_caches();
        self.emit(EventKind::PolicyChanged {
            country: country.to_owned(),
            policy_id: policy_id.to_owned(),
            active,
            reason: crate::PolicyChangeReason::Manual,
        });
        Ok(())
    }

    fn roll(&mut self) -> u64 {
        self.world.script_state.rng.next_u64()
    }

    fn weighted(&mut self, weights: &[u64]) -> Option<usize> {
        weighted(&mut self.world.script_state.rng, weights)
    }

    fn run_in_scope(
        &mut self,
        c: &mut ScopeContext,
        target: ScopeTarget,
        body: &[EffectStmt],
        depth: u8,
    ) -> Result {
        let mut child = c.enter(target).ok_or(ScriptError::StepLimit)?;
        let start = self.migrations.len();
        self.run(&mut child, body, depth + 1)?;
        // A nested change may also affect an ancestor's PREV, absent from the child.
        for (old, new) in &self.migrations[start..] {
            c.follow_country(old, new);
        }
        c.event_targets = child.event_targets;
        Ok(())
    }

    fn spawn_attribute(
        &self,
        c: &ScopeContext,
        raw: &Option<String>,
        country: fn(&crate::Country) -> &Option<String>,
        province: fn(&crate::Province) -> &Option<String>,
    ) -> Option<String> {
        let target = match raw.as_deref()? {
            "ROOT" | "root" => &c.root,
            "PREV" | "prev" => c.prev.as_ref()?,
            "FROM" | "from" => &c.from,
            _ => return raw.clone(),
        };
        match target {
            ScopeTarget::Country(tag) => country(self.world.country(tag)?).clone(),
            ScopeTarget::Province(id) => province(self.world.province(*id)?).clone(),
        }
    }
    fn aspect(
        &mut self,
        tag: &str,
        action: &crate::AspectChange,
        revision: Option<u64>,
        depth: u8,
    ) -> Result<i64> {
        use crate::AspectChange::*;
        let mut context = ScopeContext::country(tag);
        if let Unlock(id) = action
            && revision.is_none()
        {
            self.world.script_change(
                &context,
                &EffectStmt::SetCountryFlag(crate::world::legacy_aspect_flag(id)),
                self.date,
                self.sink.as_deref_mut(),
            )?;
            self.clear_script_caches();
            return Ok(0);
        }
        let cost = self
            .world
            .select_aspect(tag, action, revision, self.date, self.humans)?;
        self.clear_script_caches();
        // EU4's add_church_aspect assigns the permanent aspect only. The
        // purchase effect (including any cleanup) belongs to paid selections.
        if revision.is_some()
            && let Add(id) | Replace { new: id, .. } = action
        {
            let catalog = self.world.script_catalog.clone();
            let effects = &catalog.faith_rules.church.aspects[id].effect;
            if let Some(code) = catalog.audit_effects(effects).first_block() {
                return Err(faith_support_error(code));
            }
            let strict = self.faith_strict;
            self.faith_strict = true;
            let result = self.run(&mut context, effects, depth);
            self.faith_strict = strict;
            result?;
        }
        Ok(cost)
    }

    fn run(&mut self, c: &mut ScopeContext, body: &[EffectStmt], depth: u8) -> Result {
        self.run_effects(c, body, depth, None)
    }

    fn run_effects(
        &mut self,
        c: &mut ScopeContext,
        body: &[EffectStmt],
        depth: u8,
        mut trade: Option<&mut DecisionTrade<'_>>,
    ) -> Result {
        use EffectStmt::*;
        if depth > MAX_SCOPE_DEPTH {
            return Err(ScriptError::StepLimit);
        }
        if depth == 0 {
            self.released_liberty.clear();
        }
        government_tree_preflight(&self.world.script_catalog, body)?;
        let faith_relevant = self.faith_strict || effects_have_faith_lexeme(body);
        let policy_relevant = self.policy_strict || effects_have_policy_lexeme(body);
        if !self.preflight_mode && faith_relevant {
            let catalog = self.world.script_catalog.clone();
            faith_preflight_effects(self.world, &catalog, self.date, self.humans, c, &[body])?;
        }
        if !self.preflight_mode && policy_relevant {
            let catalog = self.world.script_catalog.clone();
            policy_preflight_effects(self.world, &catalog, self.date, self.humans, c, &[body])?;
        }
        let strict_government = effects_have_government_write(body);
        let inherited_strict = self.formation_strict;
        self.formation_strict |= formation_action(body);
        let strict_faith = faith_relevant;
        let strict_policy = policy_relevant;
        for (pos, stmt) in body.iter().enumerate() {
            self.step()?;
            match stmt {
                ChangeTag(_)
                | Inherit(_)
                | SwapFreeIdeaGroup
                | SwapNonGenericMissions
                | SetGovernmentRank(_)
                | CompleteMission(_)
                | ReverseOpinion { .. } => self.formation_effect(c, stmt)?,
                Presentation(_) => {}
                Release(r) => {
                    let t = c.current.country().ok_or(ScriptError::InvalidScope)?;
                    let Some(ScopeTarget::Country(new)) = c.resolve(self.world, r) else {
                        return Err(ScriptError::InvalidScope);
                    };
                    if new == t || self.world.owned_land_provinces(&new).next().is_some() {
                        return Err(ScriptError::Unavailable);
                    }
                    let ids: Vec<_> = self
                        .world
                        .owned_land_provinces(t)
                        .filter(|id| {
                            self.world
                                .province(*id)
                                .is_some_and(|p| p.cores.contains(&new))
                        })
                        .collect();
                    if ids.is_empty() {
                        return Err(ScriptError::Unavailable);
                    }
                    for id in ids {
                        self.step()?;
                        self.world.transfer_script_province(
                            id,
                            &new,
                            true,
                            self.date,
                            self.sink.as_deref_mut(),
                        );
                        self.after_transfer(id, Some(t), depth)?;
                    }
                    self.clear_script_caches();
                }
                MonarchPowerCost(kind, cost) => {
                    let tag = c.current.country().ok_or(ScriptError::InvalidScope)?;
                    let pool = &mut self
                        .world
                        .country_mut(tag)
                        .ok_or(ScriptError::InvalidScope)?
                        .monarch_power;
                    if *cost < 0 {
                        pool.gain(*kind, cost.unsigned_abs());
                    } else if *cost > 0 {
                        pool.spend(*kind, cost.unsigned_abs())
                            .map_err(|_| ScriptError::Unavailable)?;
                    } else {
                        continue;
                    }
                    self.world.change_log.country(D::MONARCH_PWR, tag);
                    self.clear_script_caches();
                }
                AddArmyTradition(delta) | AddNavyTradition(delta) => {
                    use crate::tradition::{Branch, MICRO_PER_POINT, TraditionSource};
                    let Some(tag) = c.current.country() else {
                        continue;
                    };
                    let branch = if matches!(stmt, AddArmyTradition(_)) {
                        Branch::Army
                    } else {
                        Branch::Navy
                    };
                    let points = (*delta).clamp(Money::from(-100), Money::from(100));
                    let micro = i64::try_from((points * Money::from(MICRO_PER_POINT)).trunc())
                        .expect("bounded tradition change");
                    if self
                        .world
                        .change_tradition(tag, branch, micro, TraditionSource::Script, self.date)
                        .is_some_and(|change| change != 0)
                    {
                        self.clear_script_caches();
                    }
                }
                AddArmyProfessionalism(delta) => {
                    if let Some(tag) = c.current.country()
                        && self.world.change_army_professionalism(tag, *delta)
                    {
                        self.clear_script_caches();
                    }
                }
                ChangePersonality(role, key, add) => {
                    self.world.change_personality(
                        c.current.country().ok_or(ScriptError::InvalidScope)?,
                        *role,
                        key,
                        *add,
                        self.date,
                    );
                    self.clear_script_caches();
                }
                RulerFlag(key, set) => self.world.set_ruler_flag(
                    c.current.country().ok_or(ScriptError::InvalidScope)?,
                    key,
                    *set,
                ),
                RulerModifier(key, days) => {
                    let expires_on = if *days < 0 {
                        None
                    } else {
                        Some(
                            self.date
                                .checked_add_days(*days as u32)
                                .ok_or(ScriptError::InvalidDate)?,
                        )
                    };
                    self.world.ruler_modifier(
                        c.current.country().ok_or(ScriptError::InvalidScope)?,
                        TimedModifier {
                            id: key.clone(),
                            expires_on,
                            hidden: false,
                        },
                    );
                    self.clear_script_caches();
                }
                DefinePerson(role, def) => {
                    let tag = c.current.country().ok_or(ScriptError::InvalidScope)?;
                    self.world.define_person(tag, c, *role, def, self.date)?;
                    self.clear_script_caches();
                    if *role == crate::court::Role::Ruler && self.world.in_succession(tag) {
                        continue;
                    }
                    let action = if *role == crate::court::Role::Heir {
                        OnAction::NewHeir
                    } else {
                        OnAction::NewMonarch
                    };
                    self.dispatch(action, ScopeContext::country(tag), depth + 1)?;
                }
                AddYearsOfIncome(years) if trade.is_some() && c.current.country().is_some() => {
                    let tag = c.current.country().unwrap();
                    let cursor = trade.as_mut().unwrap();
                    if pos != 0 {
                        cursor.ledger.transaction_committed(
                            self.world,
                            cursor.revision,
                            tag,
                            &body[..pos],
                        );
                    }
                    cursor.revision = self.world.change_log.revision;
                    self.world
                        .script_years_of_income(tag, *years, Some(cursor.ledger));
                    self.income.clear();
                }
                AddEstateLoyalty {
                    estate,
                    value_milli,
                } => {
                    if let Some(tag) = c.current.country()
                        && let Some(state) = self.world.estates.countries.get_mut(tag)
                    {
                        for (id, slot) in &mut state.slots {
                            if estate == "all" || estate == id {
                                slot.loyalty_milli = slot
                                    .loyalty_milli
                                    .saturating_add_signed(*value_milli)
                                    .min(100_000);
                            }
                        }
                        self.world
                            .change_log
                            .country(D::ESTATES | D::MODIFIERS, tag);
                    }
                }
                AddEstateLoyaltyModifier {
                    estate,
                    desc_key,
                    value_milli,
                    duration_days,
                }
                | AddEstateInfluenceModifier {
                    estate,
                    desc_key,
                    value_milli,
                    duration_days,
                } => {
                    if let Some(tag) = c.current.country()
                        && let Some(state) = self.world.estates.countries.get_mut(tag)
                    {
                        let expires_on = self
                            .date
                            .checked_add_days(*duration_days)
                            .ok_or(ScriptError::InvalidDate)?;
                        for (id, slot) in &mut state.slots {
                            if estate != "all" && estate != id {
                                continue;
                            }
                            let target = if matches!(stmt, AddEstateLoyaltyModifier { .. }) {
                                &mut slot.loyalty_modifiers
                            } else {
                                &mut slot.influence_modifiers
                            };
                            target.retain(|m| m.desc_key != *desc_key);
                            target.push(crate::TimedEstateModifier {
                                desc_key: desc_key.clone(),
                                value_milli: *value_milli,
                                expires_on,
                            });
                        }
                        self.world
                            .change_log
                            .country(D::ESTATES | D::MODIFIERS, tag);
                    }
                }
                ChangeEstateLandShare {
                    estate,
                    share_milli,
                } => {
                    if let Some(tag) = c.current.country()
                        && let Some(state) = self.world.estates.countries.get_mut(tag)
                    {
                        state.transfer_land(&self.world.estate_rules, estate, *share_milli);
                        self.world
                            .change_log
                            .country(D::ESTATES | D::MODIFIERS, tag);
                    }
                }
                SetEstatePrivilege(id) | RemoveEstatePrivilege(id) => {
                    let Some(tag) = c.current.country() else {
                        continue;
                    };
                    let rules = self.world.estate_rules.clone();
                    let Some(def) = rules.privileges.get(id) else {
                        continue;
                    };
                    let Some(state) = self.world.estates.countries.get_mut(tag) else {
                        continue;
                    };
                    let Some(slot) = state.slots.get_mut(&def.estate_id) else {
                        continue;
                    };
                    let grant = matches!(stmt, SetEstatePrivilege(_));
                    let granted = slot.privileges.iter().any(|p| p.id == *id);
                    if granted == grant {
                        continue;
                    }
                    let effects = if grant {
                        if def.land_share_milli > state.crown_land_milli as i32 {
                            continue;
                        }
                        let cooldown_until = if def.cooldown_years == 0 {
                            None
                        } else {
                            Some(
                                self.date
                                    .checked_add_months(u32::from(def.cooldown_years) * 12)
                                    .ok_or(ScriptError::InvalidDate)?,
                            )
                        };
                        slot.privileges.push(crate::GrantedPrivilege {
                            id: id.clone(),
                            granted_on: self.date,
                            cooldown_until,
                        });
                        state.transfer_land(&rules, &def.estate_id, def.land_share_milli);
                        &def.on_granted
                    } else {
                        slot.privileges.retain(|p| p.id != *id);
                        &def.on_revoked
                    };
                    self.world
                        .change_log
                        .country(D::ESTATES | D::MODIFIERS, tag);
                    self.run(c, effects, depth + 1)?;
                }
                AddYearsOfEstateLandIncome(years) => {
                    if let Some(tag) = c.current.country()
                        && let Some(state) = self.world.estates.countries.get(tag)
                        && let Some(budget) = self.world.country_monthly_budget(tag)
                    {
                        let share = crate::Money::new(
                            i64::from(100_000u32.saturating_sub(state.crown_land_milli)),
                            5,
                        );
                        let income = budget.total_income()
                            * crate::Money::new(i64::from(*years) * 12, 3)
                            * share;
                        if let Some(country) = self.world.country_mut(tag) {
                            country.finances.refund(income);
                        }
                        self.world.change_log.country(D::TREASURY, tag);
                    }
                }
                AutoCompleteEstateAgenda => {
                    self.world.script_change(
                        c,
                        &SetCountryFlag("auto_complete_estate_agenda_all".into()),
                        self.date,
                        self.sink.as_deref_mut(),
                    )?;
                }

                AddImperialInfluence(delta) => {
                    let h = &mut self.world.hre;
                    h.authority_milli = h.authority_milli.saturating_add(*delta).clamp(0, 100_000);
                    self.world.change_log.mark(D::HRE);
                }
                SetTradeCenter(level) => {
                    let id = c.current.province().ok_or(ScriptError::InvalidScope)?;
                    self.world
                        .set_trade_center_level(id, *level)
                        .map_err(|_| ScriptError::Unavailable)?;
                }
                AddTradeCenterLevel(delta) => {
                    let id = c.current.province().ok_or(ScriptError::InvalidScope)?;
                    let level = self
                        .world
                        .trade_center_level(id)
                        .saturating_add_signed(*delta)
                        .min(3);
                    self.world
                        .set_trade_center_level(id, level)
                        .map_err(|_| ScriptError::Unavailable)?;
                }
                SetCapital(reference) => {
                    let id = c
                        .resolve(self.world, reference)
                        .and_then(|s| s.province())
                        .ok_or(ScriptError::InvalidScope)?;
                    let tag = c.current.country().ok_or(ScriptError::InvalidScope)?;
                    self.world
                        .set_capital(tag, id)
                        .map_err(|_| ScriptError::Unavailable)?;
                }
                SetInEmpire(join) => {
                    if let Some(id) = c.current.geographic_province(self.world) {
                        self.world.set_in_empire(id, *join);
                    }
                }
                Elector(grant) => {
                    if let Some(tag) = c.current.country() {
                        let h = &mut self.world.hre;
                        if *grant {
                            h.electors.insert(tag.into());
                        } else {
                            h.electors.remove(tag);
                            h.elector_votes.remove(tag);
                            h.vote_cooldowns.remove(tag);
                        }
                        self.world.change_log.country(D::HRE | D::MODIFIERS, tag);
                    }
                }
                SetHreReligionTreaty(_)
                | ImperialBanAllowed(_)
                | InternalHreCb(_)
                | HreInheritable(_)
                | EnableImperialRealmWar(_) => {
                    let h = &mut self.world.hre;
                    match stmt {
                        SetHreReligionTreaty(v) => h.religion_treaty = *v,
                        ImperialBanAllowed(v) => h.imperial_ban_allowed = *v,
                        InternalHreCb(v) => h.internal_peace = !*v,
                        HreInheritable(v) => h.inheritable = *v,
                        EnableImperialRealmWar(v) => h.realm_war_enabled = *v,
                        _ => unreachable!(),
                    }
                    self.world.change_log.mark(D::HRE | D::DIPLOMACY);
                }
                AddPapalInfluence(delta) => {
                    if let Some(tag) = c.current.country() {
                        let slot = self.world.papacy.countries.entry(tag.into()).or_default();
                        slot.influence_milli = slot
                            .influence_milli
                            .saturating_add_signed(*delta)
                            .min(self.world.papacy_rules.max_papal_influence_milli);
                        self.world.change_log.country(D::PAPACY, tag);
                    }
                }
                AddPowerProjection(key, delta) => {
                    if let Some(a) = c.current.country() {
                        self.world.add_power_projection(a, key, *delta)
                    }
                }
                AddMercantilism(delta) => {
                    if let Some(tag) = c.current.country()
                        && let Some(country) = self.world.country_mut(tag)
                    {
                        country.mercantilism_milli = country
                            .mercantilism_milli
                            .saturating_add_signed(*delta)
                            .min(100_000);
                        self.world
                            .change_log
                            .country(D::TRADE | D::PROVINCE_ECO, tag);
                    }
                }
                AddReformDesire(delta) => {
                    let p = &mut self.world.papacy;
                    p.reform_desire_milli = p.reform_desire_milli.saturating_add_signed(*delta);
                    self.world.change_log.mark(D::PAPACY);
                }
                AddReformDesireScale(delta) => {
                    let p = &mut self.world.papacy;
                    p.reform_desire_scale_permille =
                        p.reform_desire_scale_permille.saturating_add_signed(*delta);
                    self.world.change_log.mark(D::PAPACY);
                }
                AddCuriaTreasury(delta) => {
                    let p = &mut self.world.papacy;
                    p.curia_treasury =
                        (p.curia_treasury + crate::Money::from(*delta)).max(crate::Money::ZERO);
                    self.world.change_log.mark(D::PAPACY);
                }
                AddReformCenter(religion) => {
                    if let Some(id) = c.current.geographic_province(self.world)
                        && !self.world.reformation_over()
                        && !self.world.papacy.reformation_centers.contains_key(&id)
                        && self
                            .world
                            .papacy
                            .reformation_centers
                            .values()
                            .filter(|r| *r == religion)
                            .count()
                            < self.world.papacy_rules.max_christian_reform_centers
                    {
                        self.world
                            .papacy
                            .reformation_centers
                            .insert(id, religion.clone());
                        self.world.change_log.province(
                            D::PAPACY | D::MAP_CONTROL,
                            id,
                            self.world
                                .province(id)
                                .and_then(|p| p.owner.clone())
                                .as_deref(),
                        );
                    }
                }
                AddAbsolutism(delta) => {
                    if let Some(tag) = c.current.country()
                        && self.world.is_absolutism_active()
                    {
                        let cap = self.world.max_absolutism(tag) * 1000;
                        if let Some(country) = self.world.country_mut(tag) {
                            country.absolutism_milli = country
                                .absolutism_milli
                                .saturating_add_signed(*delta)
                                .min(cap);
                            self.world.change_log.country(D::AGES | D::MODIFIERS, tag);
                        }
                    }
                }
                AddSplendor(delta) => {
                    if let Some(tag) = c.current.country() {
                        let state = self.world.ages.countries.entry(tag.into()).or_default();
                        state.splendor = state.splendor.saturating_add_signed(*delta);
                        self.world.change_log.country(D::AGES, tag);
                    }
                }
                AddDisasterProgress { id, value_milli } => {
                    if let Some(tag) = c.current.country() {
                        let progress = self
                            .world
                            .disasters
                            .progress
                            .entry(tag.into())
                            .or_default()
                            .entry(id.clone())
                            .or_default();
                        *progress = progress.saturating_add_signed(*value_milli).min(100_000);
                        self.world.change_log.country(D::DISASTERS, tag);
                    }
                }
                EndDisaster(id) => {
                    if let Some(tag) = c.current.country()
                        && self
                            .world
                            .disasters
                            .active
                            .get(tag)
                            .is_some_and(|d| d.id == *id)
                    {
                        self.world.disasters.active.remove(tag);
                        if let Some(row) = self.world.disasters.progress.get_mut(tag) {
                            row.remove(id);
                        }
                        self.world
                            .change_log
                            .country(D::DISASTERS | D::MODIFIERS, tag);
                        self.emit(EventKind::DisasterEnded {
                            country: tag.into(),
                            disaster_id: id.clone(),
                        });
                    }
                }
                EnableReligion(id) => {
                    if self.world.enabled_religions.insert(id.clone()) {
                        self.world.change_log.mark(D::AGES);
                    }
                }
                CedeProvince(_) => {
                    let id = c.current.province();
                    let previous = id.and_then(|p| self.world.province(p)?.owner.clone());
                    self.world
                        .script_change(c, stmt, self.date, self.sink.as_deref_mut())?;
                    if let Some(id) = id {
                        self.after_transfer(id, previous.as_deref(), depth)?;
                    }
                }
                CreateColony(n) => {
                    if let Some(id) = c.current.province()
                        && let Some(owner) = c
                            .prev
                            .as_ref()
                            .and_then(|p| p.country())
                            .or_else(|| c.root.owner(self.world))
                            .map(str::to_owned)
                    {
                        let previous = self.world.province(id).and_then(|p| p.owner.clone());
                        self.world.create_colony(
                            &owner,
                            id,
                            *n,
                            self.date,
                            self.sink.as_deref_mut(),
                        );
                        self.after_transfer(id, previous.as_deref(), depth)?;
                    }
                }
                AddColonysize(n) => {
                    if let Some(id) = c.current.province() {
                        self.world
                            .change_colony_size(id, *n, self.date, self.sink.as_deref_mut());
                    }
                }
                AddNationalism(years) => {
                    if let Some(p) = c.current.province() {
                        self.world.add_nationalism(p, *years);
                    }
                }
                SpawnRebels {
                    kind,
                    size,
                    friend,
                    leader,
                    religion,
                    culture,
                    win,
                    separatists_target,
                } => {
                    let resolve = |r: &Option<ScopeRef>| {
                        c.resolve(self.world, r.as_ref()?)?
                            .owner(self.world)
                            .map(str::to_owned)
                    };
                    if let Some(p) = c
                        .current
                        .province()
                        .or_else(|| self.world.country(c.current.country()?)?.capital)
                    {
                        self.world.spawn_script_rebels(
                            p,
                            crate::RebelFaction {
                                kind: kind.clone(),
                                friend: resolve(friend),
                                leader: leader.clone(),
                                religion: self.spawn_attribute(
                                    c,
                                    religion,
                                    |c| &c.religion,
                                    |p| &p.religion,
                                ),
                                culture: self.spawn_attribute(
                                    c,
                                    culture,
                                    |c| &c.primary_culture,
                                    |p| &p.culture,
                                ),
                                target_tag: resolve(separatists_target),
                                ..Default::default()
                            },
                            *size,
                            *win,
                            self.date,
                        );
                    }
                }
                AddModifier { id, .. }
                    if self.formation_strict
                        && !self.world.script_catalog.modifiers.contains_key(id) =>
                {
                    return Err(ScriptError::Unavailable);
                }
                AddOpinion { who, .. }
                    if self.formation_strict
                        && !matches!(c.resolve(self.world, who), Some(ScopeTarget::Country(_))) =>
                {
                    return Err(ScriptError::InvalidScope);
                }
                ChurchAspect(action) => {
                    self.aspect(
                        c.current.country().ok_or(ScriptError::InvalidScope)?,
                        action,
                        None,
                        depth + 1,
                    )?;
                }
                ScriptDescription(_) | PreviewEffects(_) => {}
                Unsupported | UnsupportedNamed(_) | UnsupportedGovernment(_)
                    if self.formation_strict =>
                {
                    return Err(ScriptError::Unavailable);
                }
                Unsupported => {
                    if strict_faith {
                        return Err(crate::FaithBlock::UnsupportedEffect.into());
                    }
                    if strict_policy {
                        return Err(ScriptError::Policy(crate::PolicyBlock::Unsupported));
                    }
                }
                Scope(r, body) => {
                    if let Some(t) = c.resolve(self.world, r) {
                        self.run_in_scope(c, t, body, depth)?
                    } else if self.formation_strict && !body.is_empty() {
                        return Err(ScriptError::InvalidScope);
                    } else if strict_faith && body.iter().any(EffectStmt::references_faith_lexeme) {
                        return Err(crate::FaithBlock::InvalidScope.into());
                    } else if strict_policy
                        && body
                            .iter()
                            .any(EffectStmt::references_domestic_lexeme::<true>)
                    {
                        return Err(ScriptError::Policy(crate::PolicyBlock::Unknown));
                    }
                }
                If {
                    branches,
                    otherwise,
                } => {
                    let mut chosen = None;
                    for (limit, branch) in branches {
                        match self.eval().eval_tri(c, limit) {
                            TriBool::True => {
                                chosen = Some(branch);
                                break;
                            }
                            TriBool::False => {}
                            TriBool::Unknown if strict_government => {
                                return Err(ScriptError::Mechanic(
                                    MechanicBlock::UnsupportedTrigger,
                                ));
                            }
                            TriBool::Unknown if strict_faith => {
                                return Err(crate::FaithBlock::UnknownCondition.into());
                            }
                            TriBool::Unknown if strict_policy => {
                                return Err(ScriptError::Policy(crate::PolicyBlock::Unknown));
                            }
                            TriBool::Unknown if self.formation_strict => {
                                return Err(ScriptError::Unavailable);
                            }
                            TriBool::Unknown => {}
                        }
                    }
                    let chosen = chosen.unwrap_or(otherwise);
                    self.run(c, chosen, depth + 1)?
                }
                Random { chance_milli, body } => {
                    if self.roll() % 1000 < *chance_milli {
                        self.run(c, body, depth + 1)?
                    }
                }
                RandomList(items) => {
                    if strict_faith {
                        for (weight, _) in items {
                            for factor in &weight.modifiers {
                                if self.eval().eval_tri(c, &factor.trigger) == TriBool::Unknown {
                                    return Err(crate::FaithBlock::UnknownCondition.into());
                                }
                            }
                        }
                    }
                    if strict_policy {
                        for (weight, _) in items {
                            for factor in &weight.modifiers {
                                if self.eval().eval_tri(c, &factor.trigger) == TriBool::Unknown {
                                    return Err(ScriptError::Policy(crate::PolicyBlock::Unknown));
                                }
                            }
                        }
                    }
                    let weights: Vec<_> = items
                        .iter()
                        .map(|(w, _)| self.eval().eval_weight_milli(c, w))
                        .collect();
                    if let Some(i) = self.weighted(&weights) {
                        self.run(c, &items[i].1, depth + 1)?
                    }
                }
                SaveEventTargetAs(name) => {
                    c.event_targets.insert(name.clone(), c.current.clone());
                }
                SaveGlobalEventTargetAs(name) => {
                    self.world
                        .script_state
                        .global_event_targets
                        .insert(name.clone(), c.current.clone());
                    self.world.change_log.mark(D::SCRIPT);
                }
                ClearGlobalEventTarget(name) => {
                    self.world.script_state.global_event_targets.remove(name);
                    self.world.change_log.mark(D::SCRIPT);
                }
                While { limit, body } => {
                    for step in 0..=256 {
                        self.step()?;
                        match self.eval().eval_tri(c, limit) {
                            TriBool::False => break,
                            TriBool::Unknown => return Err(ScriptError::Unavailable),
                            TriBool::True if step == 256 => return Err(ScriptError::StepLimit),
                            TriBool::True => self.run(c, body, depth + 1)?,
                        }
                    }
                }
                EveryProvince { limit, body }
                | Iterate { limit, body, .. }
                | GeoEffect { limit, body, .. }
                | EveryOwnedProvince { limit, body }
                | RandomOwnedProvince { limit, body }
                | EveryElector { limit, body }
                | EveryCountry { limit, body }
                | RandomCountry { limit, body }
                | EveryNeighborCountry { limit, body }
                | EveryNeighborProvince { limit, body }
                | EverySubjectCountry { limit, body }
                | RelatedCountries { limit, body, .. } => {
                    let w = &*self.world;
                    let candidates: Vec<_> = match stmt {
                        Iterate { selection, .. } => {
                            use Selection::*;
                            match selection {
                                EveryCore => {
                                    let t = c.current.country().ok_or(ScriptError::InvalidScope)?;
                                    w.active_land()
                                        .filter(|&id| {
                                            w.province(id).is_some_and(|p| p.cores.contains(t))
                                        })
                                        .map(ScopeTarget::Province)
                                        .collect()
                                }
                                RandomNeighborProvince => neighbor_provinces(
                                    w,
                                    c.current.province().ok_or(ScriptError::InvalidScope)?,
                                )
                                .map(ScopeTarget::Province)
                                .collect(),
                                RandomSubject => subject_countries(
                                    w,
                                    c.current.country().ok_or(ScriptError::InvalidScope)?,
                                )
                                .collect(),
                                RandomNeighborCountry => neighbor_countries(
                                    w,
                                    c.current.country().ok_or(ScriptError::InvalidScope)?,
                                )
                                .collect(),
                                EveryKnown | RandomKnown => known_tags(
                                    w,
                                    c.current.country().ok_or(ScriptError::InvalidScope)?,
                                )
                                .cloned()
                                .map(ScopeTarget::Country)
                                .collect(),
                            }
                        }
                        EveryProvince { .. } => {
                            w.active_land().map(ScopeTarget::Province).collect()
                        }
                        GeoEffect { kind, name, .. } if !w.has_script_region(*kind, name) => {
                            return Err(ScriptError::InvalidScope);
                        }
                        GeoEffect { kind, name, .. } => w
                            .region_provinces(*kind, name)
                            .iter()
                            .copied()
                            .map(ScopeTarget::Province)
                            .collect(),
                        EveryElector { .. } => w
                            .hre
                            .electors
                            .iter()
                            .cloned()
                            .map(ScopeTarget::Country)
                            .collect(),
                        EveryCountry { .. } | RandomCountry { .. } => active_countries(w).collect(),
                        EveryNeighborProvince { .. } => {
                            let Some(id) = c.current.province() else {
                                continue;
                            };
                            neighbor_provinces(w, id)
                                .map(ScopeTarget::Province)
                                .collect()
                        }
                        _ => {
                            let Some(tag) = c.current.country() else {
                                continue;
                            };
                            match stmt {
                                EveryNeighborCountry { .. } => neighbor_countries(w, tag).collect(),
                                EverySubjectCountry { .. } => subject_countries(w, tag).collect(),
                                RelatedCountries { kind, .. } => match kind {
                                    RelatedCountryKind::Allies => w
                                        .diplomacy()
                                        .allies_of(tag)
                                        .map(|ally| ScopeTarget::Country(ally.into()))
                                        .collect(),
                                    RelatedCountryKind::WarEnemies => war_enemy_countries(w, tag),
                                    RelatedCountryKind::RandomSubject => {
                                        subject_countries(w, tag).collect()
                                    }
                                },
                                _ => w
                                    .owned_land_provinces(tag)
                                    .map(ScopeTarget::Province)
                                    .collect(),
                            }
                        }
                    };
                    // Evaluate all limits before any body can change ownership.
                    let mut targets = Vec::new();
                    for target in candidates {
                        self.step()?;
                        let n = c.enter(target).ok_or(ScriptError::StepLimit)?;
                        match self.eval().eval_tri(&n, limit) {
                            TriBool::True => targets.push(n.current),
                            TriBool::False => {}
                            TriBool::Unknown if strict_government => {
                                return Err(ScriptError::Mechanic(
                                    MechanicBlock::UnsupportedTrigger,
                                ));
                            }
                            TriBool::Unknown if strict_faith => {
                                return Err(crate::FaithBlock::UnknownCondition.into());
                            }
                            TriBool::Unknown if strict_policy => {
                                return Err(ScriptError::Policy(crate::PolicyBlock::Unknown));
                            }
                            TriBool::Unknown if self.formation_strict => {
                                return Err(ScriptError::Unavailable);
                            }
                            TriBool::Unknown => {}
                        }
                    }
                    if matches!(
                        stmt,
                        RandomOwnedProvince { .. }
                            | RandomCountry { .. }
                            | Iterate {
                                selection: Selection::RandomKnown
                                    | Selection::RandomNeighborCountry
                                    | Selection::RandomNeighborProvince
                                    | Selection::RandomSubject,
                                ..
                            }
                            | RelatedCountries {
                                kind: RelatedCountryKind::RandomSubject,
                                ..
                            }
                    ) && !targets.is_empty()
                    {
                        let i = (self.roll() % targets.len() as u64) as usize;
                        targets.swap(0, i);
                        targets.truncate(1)
                    }
                    for target in targets {
                        self.run_in_scope(c, target, body, depth)?
                    }
                }
                ScheduleEvent {
                    kind,
                    id,
                    days,
                    random,
                } => {
                    if self
                        .world
                        .script_catalog
                        .events
                        .get(id)
                        .is_none_or(|d| d.kind != *kind)
                    {
                        if self.formation_strict {
                            return Err(ScriptError::UnknownEvent);
                        }
                        continue;
                    }
                    let Some(tag) = c.current.owner(self.world).map(str::to_owned) else {
                        continue;
                    };
                    let province = match kind {
                        ScopeKind::Country => None,
                        ScopeKind::Province => {
                            if c.current.province().is_none() {
                                continue;
                            }
                            c.current.province()
                        }
                    };
                    let jitter = if *random == 0 {
                        0
                    } else {
                        (self.roll() % (u64::from(*random) + 1)) as u32
                    };
                    let fire_on = self
                        .date
                        .checked_add_days(days.saturating_add(jitter))
                        .ok_or(ScriptError::InvalidDate)?;
                    let from_country = c.root.owner(self.world).map(str::to_owned);
                    let s = &mut self.world.script_state;
                    let sequence = s.next_scheduled_seq;
                    s.next_scheduled_seq = sequence.checked_add(1).ok_or(ScriptError::StepLimit)?;
                    let event = ScheduledEvent {
                        fire_on,
                        sequence,
                        event_id: id.clone(),
                        target_country: tag,
                        target_province: province,
                        from_country,
                        event_targets: c.event_targets.clone(),
                    };
                    let pos = s.scheduled_events.partition_point(|e| e.fire_on <= fire_on);
                    s.scheduled_events.insert(pos, event);
                }
                AddGovernmentReform(reform_id) => {
                    self.ensure_no_unsupported_companion()?;
                    self.run_add_government_reform(c, reform_id, depth)?;
                    self.clear_script_caches();
                    self.government_action_executed = true;
                }
                RemoveGovernmentReform(reform_id) => {
                    self.ensure_no_unsupported_companion()?;
                    self.run_remove_government_reform(c, reform_id, depth)?;
                    self.clear_script_caches();
                    self.government_action_executed = true;
                }
                ChangeGovernment(kind) => {
                    self.ensure_no_unsupported_companion()?;
                    self.run_change_government(c, kind, depth)?;
                    self.clear_script_caches();
                    self.government_action_executed = true;
                }
                ChangeGovernmentReformProgress(delta) => {
                    self.ensure_no_unsupported_companion()?;
                    let Some(tag) = c.current.country() else {
                        return Err(ScriptError::from(
                            crate::GovernmentReformBlock::InvalidScope,
                        ));
                    };
                    let changed = self
                        .world
                        .apply_government_progress_delta(tag, *delta)
                        .map_err(ScriptError::from)?;
                    if changed {
                        self.clear_script_caches();
                    }
                    self.government_action_executed = true;
                }
                UnlockGovernmentReform(reform_id) => {
                    self.ensure_no_unsupported_companion()?;
                    let Some(tag) = c.current.country() else {
                        return Err(ScriptError::from(
                            crate::GovernmentReformBlock::InvalidScope,
                        ));
                    };
                    let changed = self
                        .world
                        .unlock_government_reform_state(tag, reform_id)
                        .map_err(ScriptError::from)?;
                    if changed {
                        self.clear_script_caches();
                    }
                    self.government_action_executed = true;
                }
                GovernmentPowerChange {
                    mechanic_id,
                    power_id,
                    change,
                } => {
                    self.ensure_no_unsupported_companion()?;
                    let Some(tag) = c.current.country().map(str::to_owned) else {
                        return Err(MechanicError::InvalidScope.into());
                    };
                    self.apply_power_change_with_endpoints(
                        &tag,
                        mechanic_id,
                        power_id,
                        *change,
                        depth,
                    )?;
                    self.clear_script_caches();
                    self.government_action_executed = true;
                }
                AddLocalAutonomyNoAuthorityEffect(delta) => {
                    let Some(id) = c.current.province() else {
                        return Err(MechanicError::InvalidScope.into());
                    };
                    if self.world.adjust_local_autonomy_no_authority(id, *delta) {
                        self.clear_script_caches();
                    }
                }
                AddCorruption(delta_micro) => {
                    if let Some(tag) = c.current.country()
                        && self.world.adjust_corruption(tag, *delta_micro)
                    {
                        self.clear_script_caches();
                    }
                }
                GrantIndependenceKeepingLiberty => {
                    let subject = c.current.country().ok_or(ScriptError::InvalidScope)?;
                    let desire = self
                        .world
                        .liberty_desire(subject)
                        .ok_or(ScriptError::Unavailable)?;
                    self.world.script_change(
                        c,
                        &GrantIndependence,
                        self.date,
                        self.sink.as_deref_mut(),
                    )?;
                    if self.world.diplomacy().subject(subject).is_some()
                        || self.world.diplomacy().tributary_overlord(subject).is_some()
                    {
                        return Err(ScriptError::Unavailable);
                    }
                    self.released_liberty.insert(subject.into(), desire);
                    self.clear_script_caches();
                }
                CreateSubject { target, .. } | CreateVassal(target) | CreateUnion(target)
                    if !self.released_liberty.is_empty() =>
                {
                    let target = c.resolve(self.world, target);
                    self.world
                        .script_change(c, stmt, self.date, self.sink.as_deref_mut())?;
                    if let Some(ScopeTarget::Country(subject)) = target
                        && let Some(previous) = self.released_liberty.remove(&subject)
                        && let CreateSubject {
                            type_id,
                            keep_liberty_desire: true,
                            ..
                        } = stmt
                    {
                        let tie = self
                            .world
                            .diplomacy()
                            .subject(&subject)
                            .ok_or(ScriptError::Unavailable)?;
                        if Some(tie.overlord.as_str()) != c.current.country()
                            || tie.script_type_id() != type_id.as_str()
                        {
                            return Err(ScriptError::Unavailable);
                        }
                        self.world.restore_script_liberty(&subject, previous);
                    }
                    self.clear_script_caches();
                }
                JoinWarsOf { .. }
                | WhitePeace(_)
                | HistoricalFriend(..)
                | AddFavors { .. }
                | AddTrust { .. } => {
                    self.world
                        .script_change(c, stmt, self.date, self.sink.as_deref_mut())?;
                    self.clear_script_caches();
                }
                InvalidGovernmentEffect(_) => {
                    return Err(ScriptError::from(
                        crate::GovernmentReformBlock::InvalidEffect,
                    ));
                }
                InvalidFaithEffect(_) => {
                    return Err(crate::FaithBlock::InvalidValue.into());
                }
                UnsupportedNamed(_) => {
                    if strict_faith {
                        return Err(crate::FaithBlock::UnsupportedEffect.into());
                    }
                    if strict_policy {
                        return Err(ScriptError::Policy(crate::PolicyBlock::Unsupported));
                    }
                }
                UnsupportedGovernment(_) => {
                    if self.government_action_executed {
                        return Err(ScriptError::from(
                            crate::GovernmentReformBlock::CompanionUnsupported,
                        ));
                    }
                    self.unsupported_government_action = true;
                }
                _ => {
                    self.world
                        .script_change(c, stmt, self.date, self.sink.as_deref_mut())?;
                    // The next branch can observe this effect's changes.
                    self.income.clear();
                }
            }
        }
        self.formation_strict = inherited_strict;
        Ok(())
    }

    fn enact(&mut self, t: &str, d: &DecisionDef, trade: Option<&mut DecisionTrade<'_>>) -> Result {
        let catalog = self.world.script_catalog.clone();
        let visible = self.world.country(t).is_some()
            && self
                .eval()
                .eval_bool(&ScopeContext::country(t), &d.potential);
        let allowed = visible && self.eval().eval_bool(&ScopeContext::country(t), &d.allow);
        if !allowed {
            return Err(ScriptError::Unavailable);
        }
        let faith_relevant = d.references_faith_lexeme();
        let policy_relevant = d.references_domestic_lexeme::<true>();
        if faith_relevant || policy_relevant {
            let audit = catalog
                .audit_decision(&d.id)
                .ok_or(ScriptError::Unavailable)?;
            if !audit.is_supported() {
                let blocking = audit
                    .potential_gaps
                    .iter()
                    .chain(audit.allow_gaps.iter())
                    .chain(audit.effect.gaps.iter())
                    .find(|gap| gap.code.is_blocking());
                return Err(match blocking {
                    Some(gap) if policy_relevant && gap_is_policy_related(gap) => {
                        policy_error_for_gap(gap)
                    }
                    Some(gap) if faith_relevant => faith_support_error(gap.code),
                    Some(gap) => policy_error_for_gap(gap),
                    None if policy_relevant => ScriptError::Policy(crate::PolicyBlock::Unsupported),
                    None => faith_support_error(ScriptSupportCode::UnsupportedTrigger),
                });
            }
            if faith_relevant {
                faith_preflight_effects(
                    self.world,
                    &catalog,
                    self.date,
                    self.humans,
                    &ScopeContext::country(t),
                    &[d.effect.as_slice()],
                )?;
                self.faith_strict = true;
            }
            if policy_relevant {
                policy_preflight_effects(
                    self.world,
                    &catalog,
                    self.date,
                    self.humans,
                    &ScopeContext::country(t),
                    &[d.effect.as_slice()],
                )?;
                self.policy_strict = true;
            }
        }
        government_tree_preflight(&catalog, &d.effect)?;
        let mut scope = ScopeContext::country(t);
        self.run_effects(&mut scope, &d.effect, 0, trade)?;
        let t = scope.root.country().ok_or(ScriptError::InvalidScope)?;
        self.world.record_enacted_decision(t, &d.id);
        self.world.change_log.country(D::SCRIPT, t);
        self.emit(EventKind::DecisionEnacted {
            country: t.into(),
            decision_id: d.id.clone(),
        });
        Ok(())
    }

    fn fire(
        &mut self,
        d: &EventDef,
        tag: &str,
        province: Option<u32>,
        from: Option<&str>,
        event_targets: std::collections::BTreeMap<String, ScopeTarget>,
        force: bool,
    ) -> Result {
        if self.world.country(tag).is_none()
            || province.is_some() != (d.kind == ScopeKind::Province)
            || province.is_some_and(|p| self.world.province(p).is_none())
        {
            return Err(ScriptError::InvalidScope);
        }
        let mut c = context(province, tag, from);
        c.event_targets = event_targets;
        let relevant = d.references_faith_lexeme();
        let policy_relevant = d.references_domestic_lexeme::<true>();
        let catalog = self.world.script_catalog.clone();
        let audit = if relevant || policy_relevant {
            catalog.audit_event(&d.id)
        } else {
            None
        };
        if !force
            && policy_relevant
            && let Some(audit) = &audit
            && let Some(error) = policy_trigger_support_failure(&d.trigger, &audit.trigger_gaps)
        {
            return Err(error);
        }
        if !force
            && (!self
                .world
                .company_event_trigger(tag, &d.id, self.date)
                .or_else(|| {
                    self.world
                        .revolution_event_trigger(tag, &d.id, province, self.date)
                })
                .unwrap_or_else(|| self.eval().eval_bool(&c, &d.trigger))
                || self.world.script_state.fired_unique_events.contains(&d.id))
        {
            return Ok(());
        }
        if relevant || policy_relevant {
            let Some(audit) = audit.as_ref() else {
                return Err(ScriptError::UnknownEvent);
            };
            if !force {
                if relevant
                    && let Some(error) = trigger_support_failure(&d.trigger, &audit.trigger_gaps)
                {
                    return Err(error);
                }
                if policy_relevant
                    && let Some(error) =
                        policy_trigger_support_failure(&d.trigger, &audit.trigger_gaps)
                {
                    return Err(error);
                }
                if !audit.trigger_clean() {
                    if policy_relevant {
                        return Err(ScriptError::Policy(crate::PolicyBlock::Unsupported));
                    }
                    return Err(faith_support_error(ScriptSupportCode::UnsupportedTrigger));
                }
            }
            if !audit.immediate.is_supported() {
                return Err(audit_tree_error(
                    relevant,
                    policy_relevant,
                    &audit.immediate.gaps,
                ));
            }
            if !audit.after.is_supported() {
                return Err(audit_tree_error(
                    relevant,
                    policy_relevant,
                    &audit.after.gaps,
                ));
            }
            if relevant && (!audit.options.is_empty() && !audit.has_executable_option()) {
                let code = audit
                    .options
                    .iter()
                    .flat_map(|option| option.effect.gaps.iter().chain(option.trigger_gaps.iter()))
                    .find(|gap| gap.code.is_blocking())
                    .map(|gap| gap.code)
                    .unwrap_or(ScriptSupportCode::UnsupportedTrigger);
                return Err(faith_support_error(code));
            }
            if relevant {
                self.faith_strict = true;
            }
            if policy_relevant {
                self.policy_strict = true;
            }
        }
        let auto_resolve_on = self
            .date
            .checked_add_days(120)
            .ok_or(ScriptError::InvalidDate)?;
        let s = &mut self.world.script_state;
        let instance_id = s.next_event_instance_id;
        s.next_event_instance_id = instance_id.checked_add(1).ok_or(ScriptError::StepLimit)?;
        if d.fire_only_once {
            s.fired_unique_events.insert(d.id.clone());
        }
        self.world.change_log.country(D::SCRIPT, tag);
        self.emit(EventKind::ScriptEventFired {
            country: tag.into(),
            event_id: d.id.clone(),
            instance_id,
            province,
        });
        if d.id == "mercs.1" && self.world.script_catalog.mercenaries.discontent.is_some() {
            let roll = self.roll();
            self.world
                .select_company_target(tag, self.date, instance_id, roll, &mut c)
                .ok_or(ScriptError::Unavailable)?;
        } else if !self
            .world
            .revolution_immediate(tag, &d.id, province, self.date, instance_id)?
        {
            self.run(&mut c, &d.immediate, 0)?;
        }
        if d.id == "french_revolution.5"
            && self.world.revolution_enabled()
            && let Some(host) = self.world.exile_host(tag)
        {
            c.event_targets.insert("flee_to_country".into(), host);
        }
        if d.id == "french_revolution.6"
            && self.world.revolution_enabled()
            && let Some((first, second)) = self.world.trial_provinces(tag)
        {
            c.event_targets
                .insert("first_province".into(), ScopeTarget::Province(first));
            c.event_targets
                .insert("second_province".into(), ScopeTarget::Province(second));
        }
        let tag = c
            .root
            .owner(self.world)
            .ok_or(ScriptError::InvalidScope)?
            .to_owned();
        let tag = tag.as_str();
        let p = PendingEvent {
            instance_id,
            event_id: d.id.clone(),
            target_country: tag.into(),
            target_province: province,
            from_country: from.and_then(|_| c.from.country().map(str::to_owned)),
            event_targets: c.event_targets.clone(),
            triggered_on: self.date,
            auto_resolve_on,
        };
        if d.options.is_empty() {
            self.world.release_revolution_event(instance_id);
            return self.run(&mut c, &d.after, 0);
        }
        let legal = self.eval().legal_options(&p);
        if d.hidden {
            if let Some(&i) = legal.first() {
                return self.choose(&p, d, i);
            }
            if policy_relevant {
                if let Some(gap) = audit.as_ref().and_then(|audit| {
                    audit
                        .options
                        .iter()
                        .flat_map(|option| {
                            option.effect.gaps.iter().chain(option.trigger_gaps.iter())
                        })
                        .find(|gap| gap.code.is_blocking())
                }) {
                    return Err(policy_error_for_gap(gap));
                }
                return Err(ScriptError::Policy(crate::PolicyBlock::Unknown));
            }
            if relevant {
                return Err(crate::FaithBlock::ConditionFailed.into());
            }
            return self.run(&mut c, &d.after, 0);
        }
        if relevant {
            if legal.is_empty() {
                return Err(crate::FaithBlock::ConditionFailed.into());
            }
            self.world.script_state.pending_events.push(p.into());
            return Ok(());
        }
        if policy_relevant {
            if legal.is_empty() {
                self.world.push_policy_diagnostic(
                    tag,
                    self.date,
                    "policy.option_unavailable",
                    format!(
                        "event `{}` has no legal option; kept pending for resolution",
                        d.id
                    ),
                );
            }
            self.world.script_state.pending_events.push(p.into());
            return Ok(());
        }
        let context = p.context();
        let only_unexecutable_options = legal.is_empty()
            && d.options.iter().any(|option| {
                self.eval().eval_bool(&context, &option.trigger)
                    && (government_tree_preflight(&self.world.script_catalog, &option.effect)
                        .is_err()
                        || government_tree_preflight(&self.world.script_catalog, &d.after).is_err())
            });
        if only_unexecutable_options {
            self.world.push_government_diagnostic(
                tag,
                self.date,
                "mechanic.option_unsupported",
                format!(
                    "event `{}` has no executable option; option selection withheld",
                    d.id
                ),
            );
            return self.run(&mut c, &d.after, 0);
        }
        self.world.script_state.pending_events.push(p.into());
        Ok(())
    }

    fn choose(&mut self, p: &PendingEvent, d: &EventDef, index: usize) -> Result {
        let mut c = p.context();
        let faith_relevant = d.references_faith_lexeme();
        let policy_relevant = d.references_domestic_lexeme::<true>();
        if policy_relevant {
            let catalog = self.world.script_catalog.clone();
            policy_preflight_effects(
                self.world,
                &catalog,
                self.date,
                self.humans,
                &c,
                &[d.options[index].effect.as_slice(), d.after.as_slice()],
            )?;
        }
        if faith_relevant {
            self.faith_strict = true;
        }
        if policy_relevant {
            self.policy_strict = true;
        }
        self.formation_strict |=
            formation_action(&d.options[index].effect) || formation_action(&d.after);
        if !self.world.company_event_choice(p, index)
            && !self
                .world
                .revolution_choice(p, d, index, self.date)
                .map_err(|_| ScriptError::Unavailable)?
        {
            self.run(&mut c, &d.options[index].effect, 0)?;
        }
        self.run(&mut c, &d.after, 0)?;
        let actor = c
            .root
            .owner(self.world)
            .unwrap_or(&p.target_country)
            .to_owned();
        self.world.change_log.country(D::SCRIPT, &actor);
        self.emit(EventKind::EventOptionResolved {
            country: actor,
            event_id: p.event_id.clone(),
            instance_id: p.instance_id,
            option_index: index,
        });
        Ok(())
    }

    fn resolve(&mut self, t: &str, id: u64, requested: Option<usize>) -> Result {
        let pos = self
            .world
            .script_state
            .pending_events
            .iter()
            .position(|p| p.instance_id == id && p.target_country == t)
            .ok_or(ScriptError::UnknownEvent)?;
        let p = self.world.script_state.pending_events[pos].clone();
        let catalog = self.world.script_catalog.clone();
        let d = &catalog.events[&p.event_id];
        let relevant = d.references_faith_lexeme();
        let policy_relevant = d.references_domestic_lexeme::<true>();
        let legal = self.eval().legal_options(&p);
        let index = if let Some(i) = requested {
            if !legal.contains(&i) {
                return Err(ScriptError::InvalidOption);
            }
            i
        } else if legal.is_empty() {
            self.world.release_revolution_event(p.instance_id);
            self.world.script_state.pending_events.remove(pos);
            self.world.change_log.country(D::SCRIPT, t);
            if policy_relevant {
                self.world.push_policy_diagnostic(
                    t,
                    self.date,
                    "policy.option_unavailable",
                    format!(
                        "pending event `{}` has no legal option; resolving without option",
                        p.event_id
                    ),
                );
                self.policy_strict = true;
                return self.run(&mut p.context(), &d.after, 0);
            }
            if relevant {
                return Ok(());
            }
            return self.run(&mut p.context(), &d.after, 0);
        } else if self.eval().is_ai(t) {
            let weights: Vec<_> = legal
                .iter()
                .map(|&i| {
                    self.world
                        .revolution_ai_weight(t, &d.id, i, d.options.len())
                        .unwrap_or_else(|| {
                            self.eval()
                                .eval_weight_milli(&p.context(), &d.options[i].ai_chance)
                        })
                })
                .collect();
            legal[self.weighted(&weights).unwrap_or(0)]
        } else {
            legal[0]
        };
        self.world.script_state.pending_events.remove(pos);
        self.choose(&p, d, index)
    }

    /// 在同一版世界筛选 `catalog` 中的脉冲计划。只有有序提交阶段抽取随机数，零阈值也抽取。
    fn run_pulses(
        &mut self,
        catalog: &ScriptCatalog,
        plans: &[PulsePlan],
        ledger: &mut TradeLedger,
    ) {
        use super::index::PulseMissionBounds;
        use crate::compute::{BatchSize, map_batch};

        // Ownership may change during a pulse; the order of tags and land IDs cannot.
        let countries: Vec<_> = self
            .world
            .country_tags()
            .map(|tag| ScopeContext::country(tag))
            .collect();
        let land = self.world.active_land().collect::<Vec<_>>();
        let missions = self.world.mission_catalog.clone();
        let mission_bounds = std::sync::OnceLock::new();
        let mut subject_kinds = std::sync::OnceLock::new();
        let mut cursor = 0;
        let mut resume = 0;
        let mut projections = ScriptProjections::default();
        let mut rank = std::sync::OnceLock::new();
        'prepare: while cursor < plans.len() {
            let world = &*self.world;
            let date = self.date;
            let humans = self.humans;
            let batch = &plans[cursor..(cursor + 64).min(plans.len())];
            // 同一版世界只查一次有领土的国家和有主省份。保留原序号供提交后续跑。
            let live_countries = std::sync::OnceLock::new();
            let live_land = std::sync::OnceLock::new();
            let trials = map_batch(batch, 4, BatchSize::Heavy, |plan| {
                let d = &catalog.events[&plan.id];
                let mut eligible = Vec::new();
                if world.script_state.fired_unique_events.contains(&d.id)
                    || plan.subject_kind.is_some_and(|kind| {
                        !subject_kinds
                            .get_or_init(|| {
                                world
                                    .diplomacy()
                                    .subjects
                                    .values()
                                    .map(|s| s.kind)
                                    .collect::<BTreeSet<_>>()
                            })
                            .contains(&kind)
                    })
                {
                    return eligible;
                }
                let income = IncomeCache::for_pulses(ledger, &projections);
                let cache = EvaluationCache::with_projections(&projections);
                let eval = Evaluator {
                    income: Some(&income),
                    cache: Some(&cache),
                    trade_rank: Some(&rank),
                    ..Evaluator::new(world, date, humans)
                };
                let mut memo = PulseMemo::default();
                if !plan.global_passes(eval, &mut memo) {
                    return eligible;
                }
                let start = if plan.id == batch[0].id { resume } else { 0 };
                let mtth = d.mtth.as_ref().expect("indexed MTTH event");
                let mut evaluate = |index, scope: &ScopeContext, owner| {
                    if plan.local_passes(eval, scope, owner, &mut memo) {
                        let days = eval.eval_mtth_days(scope, mtth);
                        let chance = (PULSE_DAYS as u64 * LN2_MILLIONTHS).checked_div(days);
                        if let Some(threshold) = chance {
                            eligible.push((index, scope.current.province(), threshold.min(SCALE)));
                        }
                    }
                };
                match d.kind {
                    ScopeKind::Country => {
                        if let Some(tags) = &plan.tags {
                            for (i, tag) in tags.iter().enumerate().skip(start) {
                                if world.owned_land_provinces(tag).next().is_some() {
                                    evaluate(i, &ScopeContext::country(tag), tag.as_str());
                                }
                            }
                        } else {
                            let mission_tags = plan.required_mission().and_then(|id| {
                                mission_bounds
                                    .get_or_init(|| {
                                        PulseMissionBounds::new(
                                            &missions,
                                            plans.iter().filter_map(PulsePlan::required_mission),
                                        )
                                    })
                                    .as_ref()?
                                    .tags(id)
                            });
                            let live = live_countries.get_or_init(|| {
                                countries
                                    .iter()
                                    .enumerate()
                                    .filter(|(_, scope)| {
                                        world
                                            .owned_land_provinces(scope.current.country().unwrap())
                                            .next()
                                            .is_some()
                                    })
                                    .collect::<Vec<_>>()
                            });
                            for &(i, scope) in &live[live.partition_point(|(i, _)| *i < start)..] {
                                let tag = scope.current.country().unwrap();
                                if mission_tags.is_none_or(|tags| tags.contains(tag)) {
                                    evaluate(i, scope, tag);
                                }
                            }
                        }
                    }
                    ScopeKind::Province => {
                        let owner = |p| world.province(p).and_then(|v| v.owner.as_deref());
                        if let Some(provinces) = &plan.provinces {
                            for (i, &p) in provinces.iter().enumerate().skip(start) {
                                if land.binary_search(&p).is_ok()
                                    && let Some(tag) = owner(p)
                                {
                                    evaluate(i, &ScopeContext::new(ScopeTarget::Province(p)), tag);
                                }
                            }
                        } else {
                            let live = live_land.get_or_init(|| {
                                land.iter()
                                    .enumerate()
                                    .filter_map(|(i, &p)| Some((i, p, owner(p)?)))
                                    .collect::<Vec<_>>()
                            });
                            for &(i, p, tag) in &live[live.partition_point(|(i, ..)| *i < start)..]
                            {
                                evaluate(i, &ScopeContext::new(ScopeTarget::Province(p)), tag);
                            }
                        }
                    }
                }
                eligible
            });
            for (plan, targets) in batch.iter().zip(trials) {
                let d = &catalog.events[&plan.id];
                for (offset, province, threshold) in targets {
                    if self.roll() % SCALE >= threshold {
                        continue;
                    }
                    // 只有抽中的事件需要持有标签。成功写入会立即重建下一批。
                    let tag = if let Some(p) = province {
                        self.world.province(p).unwrap().owner.clone().unwrap()
                    } else if let Some(tags) = &plan.tags {
                        tags[offset].clone()
                    } else {
                        countries[offset].current.country().unwrap().to_owned()
                    };
                    if self
                        .attempt_daily(|r| {
                            r.fire(d, &tag, province, None, Default::default(), false)
                        })
                        .is_ok()
                    {
                        // A successful effect can invalidate every later target,
                        // including a previously ineligible one in this very event.
                        resume = offset + 1;
                        *ledger = TradeLedger::default();
                        projections = ScriptProjections::default();
                        rank = std::sync::OnceLock::new();
                        subject_kinds = std::sync::OnceLock::new();
                        continue 'prepare;
                    }
                }
                resume = 0;
                cursor += 1;
            }
        }
    }

    // All eligible audiences of a table share one draw, including the empty outcome.
    fn named_pulse(&mut self, name: &str, table: &[(u64, String)]) {
        fn supported(trigger: &TriggerExpr) -> bool {
            match trigger {
                TriggerExpr::And(xs) => xs.iter().any(supported),
                TriggerExpr::AnySubjectCountry(x) => supported(x),
                TriggerExpr::Compare(Metric::TariffValue | Metric::LibertyDesire, ..) => true,
                _ => false,
            }
        }
        let catalog = self.world.script_catalog.clone();
        let events: Vec<_> = table
            .iter()
            .filter_map(|(weight, id)| {
                let d = catalog.events.get(id)?;
                (d.kind == ScopeKind::Country
                    && d.is_triggered_only
                    && ((supported(&d.trigger)
                        && d.trigger.support_status() == TriggerSupport::Clean)
                        || (self.world.revolution_enabled()
                            && matches!(
                                d.id.as_str(),
                                "napoleon.1"
                                    | "napoleon.2"
                                    | "french_revolution.302"
                                    | "french_revolution.303"
                            ))))
                .then_some((*weight, d))
            })
            .collect();
        if events.is_empty() {
            return;
        }
        let empty = table
            .iter()
            .filter(|(_, id)| id == "0")
            .map(|(w, _)| *w)
            .fold(0u64, u64::saturating_add);
        let colonial = self
            .world
            .diplomacy()
            .subjects
            .iter()
            .filter(|(_, tie)| tie.kind == crate::SubjectKind::Colony)
            .flat_map(|(tag, tie)| [tag.clone(), tie.overlord.clone()])
            .collect::<std::collections::BTreeSet<_>>();
        let mut tags = colonial.clone();
        if self.world.revolution_enabled() {
            tags.extend(self.world.landed_country_tags().cloned());
        }
        for tag in tags {
            let c = ScopeContext::country(&tag);
            let mut weights = Vec::new();
            for &(weight, d) in &events {
                let valid = (colonial.contains(&tag) || self.world.revolution_event(&d.id))
                    && self
                        .world
                        .revolution_event_trigger(&tag, &d.id, None, self.date)
                        .unwrap_or_else(|| self.eval().eval_bool(&c, &d.trigger))
                    && !self.world.script_state.fired_unique_events.contains(&d.id);
                let days = if valid {
                    d.mtth
                        .as_ref()
                        .map_or(1, |m| self.eval().eval_mtth_days(&c, m))
                } else {
                    0
                };
                weights.push(
                    weight
                        .saturating_mul(1000)
                        .checked_div(days)
                        .unwrap_or_default(),
                );
            }
            if weights.iter().all(|w| *w == 0) {
                continue;
            }
            if self.world.revolution_enabled()
                && !self.world.take_revolution_pulse(&tag, name, self.date)
            {
                continue;
            }
            weights.push(empty.saturating_mul(1000));
            if let Some(i) = self.weighted(&weights)
                && let Some((_, d)) = events.get(i)
            {
                let _ =
                    self.attempt_daily(|r| r.fire(d, &tag, None, None, Default::default(), false));
            }
        }
    }

    fn ai_decisions(
        &mut self,
        catalog: &ScriptCatalog,
        index: &super::ScriptIndex,
        tags: &[String],
        ledger: &mut TradeLedger,
    ) {
        use crate::compute::{BatchSize, map_batch};

        let eligible = |id: &str, eval: Evaluator<'_>, scope: &ScopeContext| {
            index.eligible(id, &catalog.decisions[id], eval, scope)
        };
        let mut projections = ScriptProjections::default();
        let mut start = 0;
        // 首批按最小并行组试探。写入密集时，避免第一次提交就作废几十国的收入预估。
        let mut window = 4;
        while start < tags.len() {
            let batch = &tags[start..(start + window).min(tags.len())];
            let world = &*self.world;
            let date = self.date;
            let humans = self.humans;
            // 工作者只读同一时点。成功事务会使未消费的候选失效。
            let prices = &*ledger;
            let candidates = map_batch(batch, 4, BatchSize::Heavy, |tag| {
                let eval = Evaluator::new(world, date, humans);
                if !eval.is_ai(tag) || world.owned_land_provinces(tag).next().is_none() {
                    return None;
                }
                let income = IncomeCache::with_ledger(Some(prices));
                let cache = EvaluationCache::with_projections(&projections);
                let eval = Evaluator {
                    income: Some(&income),
                    cache: Some(&cache),
                    ..eval
                };
                let scope = ScopeContext::country(tag);
                let first = index.decisions(tag).find(|id| eligible(id, eval, &scope))?;
                Some((first, income.into_transaction()))
            });
            let mut committed = false;
            let mut consumed = 0;
            for (tag, first) in batch.iter().zip(candidates) {
                consumed += 1;
                let Some((first, estimate)) = first else {
                    continue;
                };
                let scope = ScopeContext::country(tag);
                let mut estimate = Some(estimate);
                // Finish this country's suffix against the current world, even if
                // the first action transferred its last province.
                for id in index.decisions(tag).skip_while(|&id| id < first) {
                    let checked = if let Some(income) = estimate.take() {
                        income
                    } else {
                        let income = IncomeCache::with_ledger(Some(ledger));
                        let eval = Evaluator {
                            income: Some(&income),
                            ..self.eval()
                        };
                        if !eligible(id, eval, &scope) {
                            continue;
                        }
                        income.into_transaction()
                    };
                    committed |= self.try_ai_decision(tag, &catalog.decisions[id], checked, ledger);
                }
                if committed {
                    break;
                }
            }
            start += consumed;
            // Any commit can change another country's eligibility. Limit the next
            // lookahead to the rate we just consumed; grow again as writes thin out.
            if committed {
                projections = ScriptProjections::default();
                window = (consumed * 2).clamp(4, 128);
            } else {
                window = (window * 2).min(128);
            }
        }
    }

    /// Recheck `d` in a rollback boundary and publish its history and events only
    /// after the decision for `tag` and all follow-up checks succeed.
    fn try_ai_decision(
        &mut self,
        tag: &str,
        d: &DecisionDef,
        checked: IncomeCache<'static>,
        ledger: &mut TradeLedger,
    ) -> bool {
        let mut trade = DecisionTrade {
            ledger,
            revision: self.world.change_log.revision,
        };
        let Ok((mut next, staged, accumulated)) = self.stage_daily(|r| {
            r.income = checked;
            r.enact(tag, d, Some(&mut trade))
        }) else {
            *ledger = TradeLedger::default();
            return false;
        };

        trade
            .ledger
            .transaction_committed(&next, trade.revision, tag, &d.effect);
        next.commit_change_log(accumulated, Some(trade.ledger));
        self.commit_attempt(next, staged);
        true
    }

    fn center_pulse(&mut self, catalog: &ScriptCatalog, plans: &[PulsePlan]) {
        // The common index omits a declaration if a required trigger is outside
        // its AST. The center chain supplies those predicates for the backup.
        for id in ["center_of_revolution.1000", "center_of_revolution.1001"] {
            if plans.iter().any(|p| p.id == id)
                || self.world.script_state.fired_unique_events.contains(id)
            {
                continue;
            }
            let Some(d) = catalog.events.get(id).filter(|d| !d.is_triggered_only) else {
                continue;
            };
            let Some(mtth) = d.mtth.as_ref() else {
                continue;
            };
            let sites = self
                .world
                .active_land()
                .filter_map(|p| {
                    let tag = self.world.province_owner(p)?.tag();
                    if self
                        .world
                        .revolution_event_trigger(tag, id, Some(p), self.date)
                        != Some(true)
                    {
                        return None;
                    }
                    let days = self
                        .eval()
                        .eval_mtth_days(&ScopeContext::new(ScopeTarget::Province(p)), mtth);
                    Some((
                        p,
                        tag.to_owned(),
                        (PULSE_DAYS as u64 * LN2_MILLIONTHS).checked_div(days)?,
                    ))
                })
                .collect::<Vec<_>>();
            for (p, tag, threshold) in sites {
                if self.roll() % SCALE < threshold
                    && self
                        .attempt_daily(|r| {
                            r.fire(d, &tag, Some(p), None, Default::default(), false)
                        })
                        .is_ok()
                {
                    break;
                }
            }
        }
    }

    fn day(&mut self, decision_tags: &[String]) -> TradeLedger {
        let catalog = self.world.script_catalog.clone();
        // Detach the due batch so zero-delay chains cannot recurse within a day.
        let count = self
            .world
            .script_state
            .scheduled_events
            .partition_point(|e| e.fire_on <= self.date);
        let due: Vec<_> = if count == 0 {
            Vec::new()
        } else {
            self.world.change_log.mark(D::SCRIPT);
            self.world
                .script_state
                .scheduled_events
                .drain(..count)
                .collect()
        };
        for e in due {
            let result = self.attempt_daily(|r| {
                if !r.world.revolution_due(&e) {
                    return Ok(());
                }
                r.fire(
                    catalog
                        .events
                        .get(&e.event_id)
                        .ok_or(ScriptError::UnknownEvent)?,
                    &e.target_country,
                    e.target_province,
                    e.from_country.as_deref(),
                    e.event_targets.clone(),
                    false,
                )
            });
            if let Err(error) = result
                && self.world.revolution_event(&e.event_id)
            {
                self.world.push_government_diagnostic(
                    &e.target_country,
                    self.date,
                    error.error_code(),
                    format!("delayed event {} failed: {error}", e.event_id),
                );
                let queue = &mut self.world.script_state.scheduled_events;
                let pos = queue.partition_point(|other| {
                    (other.fire_on, other.sequence) < (e.fire_on, e.sequence)
                });
                queue.insert(pos, e);
                continue;
            }
            if let Err(ScriptError::Policy(block)) = result {
                self.world.push_policy_diagnostic(
                    &e.target_country,
                    self.date,
                    block.error_code(),
                    format!(
                        "delayed event `{}` withheld by policy preflight: {block}",
                        e.event_id
                    ),
                );
            }
        }
        if self.date.day() == 1 && self.date.month() == 1 && self.date.year() % 4 == 0 {
            let tables = self.world.revolution.four_year.clone();
            if !self.world.revolution_enabled() || tables.is_empty() {
                self.named_pulse("on_four_year_pulse", &catalog.four_year_events);
            } else {
                for (index, table) in tables.iter().enumerate() {
                    self.named_pulse(&format!("on_four_year_pulse.{index}"), table);
                }
            }
        }
        let mut ledger = TradeLedger::default();
        if self.date.day() == 1 && self.date.month() == 1 {
            for (period, hook) in [
                (2, OnAction::BiYearlyPulse),
                (2, OnAction::BiYearlyPulse2),
                (2, OnAction::BiYearlyPulse3),
                (2, OnAction::BiYearlyPulse4),
                (2, OnAction::BiYearlyPulse5),
                (3, OnAction::ThriYearlyPulse),
                (3, OnAction::ThriYearlyPulse2),
                (3, OnAction::ThriYearlyPulse3),
                (3, OnAction::ThriYearlyPulse4),
                (4, OnAction::FourYearPulse2),
                (4, OnAction::FourYearPulse4),
                (5, OnAction::FiveYearPulse),
                (5, OnAction::FiveYearPulse2),
                (5, OnAction::FiveYearPulse3),
                (5, OnAction::FiveYearPulse4),
                (1, OnAction::ColonialPulse),
                (1, OnAction::OverextensionPulse),
            ] {
                if self.date.year() % period != 0 {
                    continue;
                }
                if self.world.has_hook(hook) {
                    let tags: Vec<_> = self.world.landed_country_tags().cloned().collect();
                    for tag in tags {
                        if hook == OnAction::ColonialPulse
                            && !self
                                .world
                                .colonies()
                                .active_colonies
                                .values()
                                .any(|colony| colony.owner == tag)
                        {
                            continue;
                        }
                        if hook == OnAction::OverextensionPulse
                            && self.world.country_overextension_permille(&tag).unwrap_or(0) <= 1000
                        {
                            continue;
                        }
                        ledger.sync(self.world);
                        if let Err(e) = self
                            .stage_daily(|r| {
                                r.dispatch_with_ledger(
                                    hook,
                                    ScopeContext::country(&tag),
                                    0,
                                    Some(&ledger),
                                )
                            })
                            .map(|(mut next, staged, accumulated)| {
                                ledger.sync(&next);
                                next.commit_change_log(accumulated, Some(&mut ledger));
                                self.commit_attempt(next, staged);
                            })
                        {
                            self.world.push_policy_diagnostic(
                                &tag,
                                self.date,
                                e.error_code(),
                                format!("{}: {e}", hook.key()),
                            );
                        }
                    }
                } else if hook == OnAction::BiYearlyPulse4 && self.world.revolution_enabled() {
                    let tables = self.world.revolution.biennial.clone();
                    for (i, table) in tables.iter().enumerate() {
                        self.named_pulse(&format!("on_bi_yearly_pulse_4.{i}"), table);
                    }
                }
            }
        }
        let index = self.world.script_index.clone();
        let epoch = GameDate::new(1, 1, 1).unwrap();
        ledger.sync(self.world);
        if epoch.days_until(self.date) % PULSE_DAYS == 0 {
            if self.world.revolution_enabled() {
                self.center_pulse(&catalog, &index.pulses);
            }
            if !index.pulses.is_empty() {
                self.run_pulses(&catalog, &index.pulses, &mut ledger);
            }
        }
        let auto: Vec<_> = self
            .world
            .script_state
            .pending_events
            .iter()
            .filter(|p| {
                if self.world.revolution_event(&p.event_id)
                    || self.world.french_idea_event(&p.target_country, &p.event_id)
                {
                    self.world
                        .can_auto_revolution_event(&p.target_country, self.humans)
                } else {
                    self.eval().is_ai(&p.target_country) || p.auto_resolve_on <= self.date
                }
            })
            .map(|p| (p.target_country.clone(), p.instance_id))
            .collect();
        for (t, id) in auto {
            let _ = self.attempt_daily(|r| r.resolve(&t, id, None));
        }
        self.world
            .revolutionary_ai(decision_tags, self.date, self.humans);
        ledger.sync(self.world);
        if !decision_tags.is_empty() && self.humans.is_some() && !catalog.decisions.is_empty() {
            self.ai_decisions(&catalog, &index, decision_tags, &mut ledger);
        }
        ledger
    }
}

impl World {
    pub(crate) fn record_enacted_decision(&mut self, tag: &str, id: &str) {
        if !self
            .script_state
            .enacted_decisions
            .get(tag)
            .is_some_and(|history| history.contains(id))
        {
            self.script_state
                .enacted_decisions
                .row(tag)
                .insert(id.into());
        }
    }

    pub(crate) fn settle_scripts(
        &mut self,
        date: GameDate,
        decision_tags: &[String],
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
    ) -> TradeLedger {
        let _ = self.advance_revolution_day(date);
        Runner {
            world: self,
            date,
            humans,
            sink,
            remaining: MAX_EFFECT_STEPS,
            income: IncomeCache::default(),
            cache: Some(EvaluationCache::default()),
            government_removal_stack: Vec::new(),
            government_action_executed: false,
            unsupported_government_action: false,
            mechanic_endpoint_stack: Vec::new(),
            preflight_mode: false,
            faith_strict: false,
            migrations: Vec::new(),
            formation_strict: false,
            policy_strict: false,
            released_liberty: BTreeMap::new(),
        }
        .day(decision_tags)
    }

    fn country_runner<'a>(
        &'a mut self,
        date: GameDate,
        humans: Option<&'a [&'a str]>,
        sink: Option<&'a mut EventSink>,
    ) -> Runner<'a> {
        Runner {
            world: self,
            date,
            humans,
            sink,
            remaining: MAX_EFFECT_STEPS,
            income: IncomeCache::per_country(),
            cache: None,
            government_removal_stack: Vec::new(),
            government_action_executed: false,
            unsupported_government_action: false,
            mechanic_endpoint_stack: Vec::new(),
            preflight_mode: false,
            faith_strict: false,
            migrations: Vec::new(),
            formation_strict: false,
            policy_strict: false,
            released_liberty: BTreeMap::new(),
        }
    }

    // 命令或月结已持有候选世界和暂存事件，成功收益在同一事务内执行一次。
    pub(crate) fn run_debate_effects(
        &mut self,
        tag: &str,
        effects: &[EffectStmt],
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
    ) -> Result {
        self.country_runner(date, humans, sink)
            .run(&mut ScopeContext::country(tag), effects, 0)
    }

    pub(crate) fn commit_parliament_vote(
        &mut self,
        tag: &str,
        passed: bool,
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
    ) -> Result {
        self.country_runner(date, humans, sink).attempt(|r| {
            r.world
                .finish_parliament_vote(tag, passed, date, humans, r.sink.as_deref_mut())
                .map_err(ScriptError::Debate)
        })
    }

    // 报价与执行共享相同的候选世界、事件缓冲及跨系统收尾。只有执行方可以提交。
    fn stage_country_action(
        &self,
        date: GameDate,
        humans: Option<&[&str]>,
        action: impl FnOnce(&mut Runner<'_>) -> Result,
    ) -> Result<(World, EventSink)> {
        let mut next = self.clone();
        let mut staged = EventSink::for_commit();
        {
            let mut runner = next.country_runner(date, humans, Some(&mut staged));
            action(&mut runner)?;
            runner.reconcile_faith_gates();
            runner.reconcile_policy_gates();
            runner
                .world
                .reconcile_parliament_transactions(date, humans, runner.sink.as_deref_mut())
                .map_err(ScriptError::Parliament)?;
        }
        Ok((next, staged))
    }

    pub fn quote_church_aspect(
        &self,
        tag: &str,
        action: &crate::AspectChange,
        revision: u64,
        date: GameDate,
    ) -> std::result::Result<i64, crate::FaithBlock> {
        self.quote_aspect_for(tag, action, revision, date, None)
    }

    pub(crate) fn quote_aspect_for(
        &self,
        tag: &str,
        action: &crate::AspectChange,
        revision: u64,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> std::result::Result<i64, crate::FaithBlock> {
        let mut cost = 0;
        self.stage_country_action(date, humans, |r| {
            cost = r.aspect(tag, action, Some(revision), 0)?;
            Ok(())
        })
        .map_err(aspect_error)?;
        Ok(cost)
    }

    pub fn change_church_aspect(
        &mut self,
        tag: &str,
        action: crate::AspectChange,
        revision: u64,
        date: GameDate,
    ) -> std::result::Result<(), crate::FaithBlock> {
        self.execute_aspect(tag, action, Some(revision), date, None, None)
            .map_err(aspect_error)
    }

    pub(crate) fn execute_aspect(
        &mut self,
        tag: &str,
        action: crate::AspectChange,
        revision: Option<u64>,
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
    ) -> Result {
        self.country_runner(date, humans, sink).attempt(|r| {
            r.aspect(tag, &action, revision, 0)?;
            if revision.is_some() {
                r.emit(EventKind::ChurchChanged {
                    country: tag.into(),
                });
            }
            Ok(())
        })
    }

    /// 两个钩子共用一次脚本事务，任何一方失败时丢弃全部事件和状态。
    pub(crate) fn plan_mandate_transfer(
        &self,
        old: &str,
        new: &str,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<(World, EventSink)> {
        let catalog = &self.script_catalog;
        let rules = catalog
            .celestial_rules
            .mandate_war
            .as_ref()
            .ok_or(ScriptError::Unavailable)?;
        self.stage_country_action(date, humans, |runner| {
            let mut lost = ScopeContext::country(old);
            lost.from = ScopeTarget::Country(new.into());
            runner.run(&mut lost, &rules.lost, 0)?;
            runner.world.install_mandate(old, new, rules)?;
            runner.clear_script_caches();
            let mut gained = ScopeContext::country(new);
            gained.from = ScopeTarget::Country(old.into());
            runner.run(&mut gained, &rules.gained, 0)?;
            if runner.world.celestial_emperor() != Some(new) || !runner.world.uses_meritocracy(new)
            {
                return Err(ScriptError::Unavailable);
            }
            Ok(())
        })
    }

    pub(crate) fn diplomatic_script_effects(
        &mut self,
        context: &mut ScopeContext,
        effects: &[EffectStmt],
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
    ) -> Result {
        self.country_runner(date, humans, sink)
            .run(context, effects, 0)
    }

    pub(crate) fn country_effects(
        &mut self,
        tag: &str,
        effects: &[EffectStmt],
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
        prepare: impl FnOnce(&mut World),
    ) -> Result {
        if effects.is_empty() {
            prepare(self);
            return Ok(());
        }
        self.country_runner(date, humans, sink).attempt_daily(|r| {
            prepare(r.world);
            r.run(&mut ScopeContext::country(tag), effects, 0)
        })
    }

    pub(crate) fn fire_revolution_event(
        &mut self,
        tag: &str,
        id: &str,
        province: Option<u32>,
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
    ) -> Result {
        let catalog = self.script_catalog.clone();
        let def = catalog.events.get(id).ok_or(ScriptError::UnknownEvent)?;
        self.country_runner(date, humans, sink)
            .attempt_daily(|r| r.fire(def, tag, province, None, Default::default(), false))
    }

    pub(crate) fn trigger_country_event(
        &mut self,
        tag: &str,
        id: &str,
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
    ) {
        let catalog = self.script_catalog.clone();
        let Some(def) = catalog.events.get(id) else {
            return;
        };
        if id.is_empty()
            || self
                .script_state
                .pending_events
                .iter()
                .any(|p| p.target_country == tag && p.event_id == id)
            || self
                .script_state
                .scheduled_events
                .iter()
                .any(|p| p.target_country == tag && p.event_id == id)
        {
            return;
        }
        let _ = Runner {
            world: self,
            date,
            humans,
            sink,
            remaining: MAX_EFFECT_STEPS,
            income: IncomeCache::default(),
            cache: None,
            government_removal_stack: Vec::new(),
            government_action_executed: false,
            unsupported_government_action: false,
            mechanic_endpoint_stack: Vec::new(),
            preflight_mode: false,
            faith_strict: false,
            migrations: Vec::new(),
            formation_strict: false,
            policy_strict: false,
            released_liberty: BTreeMap::new(),
        }
        .attempt(|r| r.fire(def, tag, None, None, Default::default(), false));
    }

    pub(crate) fn rebel_effects(
        &mut self,
        date: GameDate,
        target: ScopeTarget,
        effects: &[EffectStmt],
    ) -> bool {
        let mut context = ScopeContext::new(target);
        Runner {
            world: self,
            date,
            humans: None,
            sink: None,
            remaining: MAX_EFFECT_STEPS,
            income: IncomeCache::default(),
            cache: None,
            government_removal_stack: Vec::new(),
            government_action_executed: false,
            unsupported_government_action: false,
            mechanic_endpoint_stack: Vec::new(),
            preflight_mode: false,
            faith_strict: false,
            migrations: Vec::new(),
            formation_strict: false,
            policy_strict: false,
            released_liberty: BTreeMap::new(),
        }
        .attempt(|r| r.run(&mut context, effects, 0))
        .is_ok()
    }
    pub(crate) fn debug_event(
        &mut self,
        id: &str,
        tag: &str,
        province: Option<u32>,
        date: GameDate,
    ) -> Result {
        let catalog = self.script_catalog.clone();
        let def = catalog.events.get(id).ok_or(ScriptError::UnknownEvent)?;
        Runner {
            world: self,
            date,
            humans: None,
            sink: None,
            remaining: MAX_EFFECT_STEPS,
            income: IncomeCache::default(),
            cache: None,
            government_removal_stack: Vec::new(),
            government_action_executed: false,
            unsupported_government_action: false,
            mechanic_endpoint_stack: Vec::new(),
            preflight_mode: false,
            faith_strict: false,
            migrations: Vec::new(),
            formation_strict: false,
            policy_strict: false,
            released_liberty: BTreeMap::new(),
        }
        .attempt(|r| r.fire(def, tag, province, None, Default::default(), true))
    }

    pub(crate) fn script_command(
        &mut self,
        command: Command,
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
    ) -> Result<CommandOutcome> {
        let catalog = self.script_catalog.clone();
        // Commands commit only after the entire bounded effect succeeds.
        let mut next = self.clone();
        let mut staged = EventSink::for_commit();
        let mut r = Runner {
            world: &mut next,
            date,
            humans,
            sink: sink.is_some().then_some(&mut staged),
            remaining: MAX_EFFECT_STEPS,
            income: IncomeCache::default(),
            cache: None,
            government_removal_stack: Vec::new(),
            government_action_executed: false,
            unsupported_government_action: false,
            mechanic_endpoint_stack: Vec::new(),
            preflight_mode: false,
            faith_strict: false,
            migrations: Vec::new(),
            formation_strict: false,
            policy_strict: false,
            released_liberty: BTreeMap::new(),
        };
        match command {
            Command::CompleteMission {
                country,
                mission_id,
            } => {
                let missions = self.mission_catalog.clone();
                if !r.eval().mission_available(&country, &mission_id) {
                    return Err(ScriptError::Unavailable);
                }
                let def = &missions.missions[&mission_id];
                let faith_relevant = def.trigger.references_faith_lexeme()
                    || def
                        .provinces_to_highlight
                        .as_ref()
                        .is_some_and(TriggerExpr::references_faith_lexeme)
                    || def.effect.iter().any(EffectStmt::references_faith_lexeme);
                let policy_relevant = def.trigger.references_domestic_lexeme::<true>()
                    || def
                        .provinces_to_highlight
                        .as_ref()
                        .is_some_and(TriggerExpr::references_domestic_lexeme::<true>)
                    || def
                        .effect
                        .iter()
                        .any(EffectStmt::references_domestic_lexeme::<true>);
                if faith_relevant || policy_relevant {
                    let gaps = catalog.audit_trigger(
                        &def.trigger,
                        ScriptSection::Trigger,
                        "mission.trigger",
                    );
                    if faith_relevant
                        && let Some(error) = trigger_support_failure(&def.trigger, &gaps)
                    {
                        return Err(error);
                    }
                    if policy_relevant
                        && let Some(error) = policy_trigger_support_failure(&def.trigger, &gaps)
                    {
                        return Err(error);
                    }
                    if let Some(highlight) = &def.provinces_to_highlight {
                        let gaps = catalog.audit_trigger(
                            highlight,
                            ScriptSection::Trigger,
                            "mission.provinces_to_highlight",
                        );
                        if faith_relevant
                            && let Some(error) = trigger_support_failure(highlight, &gaps)
                        {
                            return Err(error);
                        }
                        if policy_relevant
                            && let Some(error) = policy_trigger_support_failure(highlight, &gaps)
                        {
                            return Err(error);
                        }
                    }
                    let audit = catalog.audit_effects(&def.effect);
                    if let Some(gap) = audit.gaps.iter().find(|gap| gap.code.is_blocking()) {
                        if policy_relevant && (gap_is_policy_related(gap) || !faith_relevant) {
                            return Err(policy_error_for_gap(gap));
                        }
                        return Err(faith_support_error(gap.code));
                    }
                    if faith_relevant {
                        faith_preflight_effects(
                            &*r.world,
                            &catalog,
                            date,
                            humans,
                            &ScopeContext::country(&country),
                            &[def.effect.as_slice()],
                        )?;
                        r.faith_strict = true;
                    }
                    if policy_relevant {
                        policy_preflight_effects(
                            &*r.world,
                            &catalog,
                            date,
                            humans,
                            &ScopeContext::country(&country),
                            &[def.effect.as_slice()],
                        )?;
                        r.policy_strict = true;
                    }
                }
                r.world
                    .missions
                    .completed
                    .entry(country.clone())
                    .or_default()
                    .insert(mission_id);
                r.run(&mut ScopeContext::country(&country), &def.effect, 0)?;
                r.world
                    .change_log
                    .country(D::MISSIONS | D::SCRIPT, &country);
            }
            Command::EnactDecision {
                country,
                decision_id,
            } => {
                let def = catalog
                    .decisions
                    .get(&decision_id)
                    .ok_or(ScriptError::UnknownDecision)?;
                r.enact(&country, def, None)?;
            }
            Command::ResolveEventOption {
                country,
                instance_id,
                option_index,
            } => r.resolve(&country, instance_id, Some(option_index))?,
            Command::TriggerCustomGui {
                country,
                widget_name,
                scope_country,
                scope_province,
            } => {
                let def = catalog
                    .custom_guis
                    .get(&widget_name)
                    .ok_or(ScriptError::UnknownWidget)?;
                let (mut c, _, enabled) = r.eval().custom_gui_status(
                    &country,
                    def,
                    scope_country.as_deref(),
                    scope_province,
                )?;
                if !enabled {
                    return Err(ScriptError::Unavailable);
                }
                if def.references_faith_lexeme() {
                    r.faith_strict = true;
                }
                if def.references_domestic_lexeme::<true>() {
                    r.policy_strict = true;
                }
                r.run(&mut c, &def.effect, 0)?;
                r.world.change_log.country(D::SCRIPT, &country);
                r.emit(EventKind::CustomGuiTriggered {
                    country,
                    widget_name,
                })
            }
            Command::UpgradeGovernmentRank { country, expected } => {
                if !r.world.is_playable_country(&country) || expected.country != country {
                    return Err(crate::GovernmentReformBlock::NoPermission.into());
                }
                r.world.upgrade_government_rank(
                    &country,
                    expected,
                    date,
                    humans,
                    r.sink.as_deref_mut(),
                )?;
            }
            Command::EnactGovernmentReform {
                country,
                reform_id,
                expected_government,
                expected_current,
                expected_cost_milli,
            } => r.enact_government_reform(
                &country,
                &reform_id,
                expected_government.as_deref(),
                expected_current.as_deref(),
                expected_cost_milli,
            )?,
            Command::UseGovernmentInteraction {
                country,
                mechanic_id,
                interaction_id,
                expected,
            } => {
                r.use_government_interaction(&country, &mechanic_id, &interaction_id, &expected)?
            }
            Command::ChangeChurchAspect {
                country,
                action,
                revision,
            } => {
                r.aspect(&country, &action, Some(revision), 0)?;
                r.emit(EventKind::ChurchChanged { country });
            }
            Command::SetFervorFocus {
                country,
                focus_id,
                active,
                expected,
            } => r.set_fervor_focus(&country, &focus_id, active, &expected)?,
            Command::StartParliamentDebate {
                country,
                issue_id,
                expected,
            } => r
                .world
                .start_parliament_debate(
                    &country,
                    &issue_id,
                    &expected,
                    date,
                    humans,
                    r.sink.as_deref_mut(),
                )
                .map_err(ScriptError::Debate)?,
            Command::ConcedeParliamentSeat {
                country,
                province,
                bribe_id,
                expected,
            } => {
                if expected.province != province || expected.bribe_id != bribe_id {
                    return Err(ScriptError::Debate(crate::DebateBlock::StaleQuote));
                }
                r.world
                    .prepare_parliament_concession(
                        &country,
                        &expected,
                        date,
                        humans,
                        r.sink.as_deref_mut(),
                    )
                    .map_err(ScriptError::Debate)?
            }
            Command::AssignParliamentSeat {
                country,
                province,
                expected,
            } => r
                .world
                .assign_parliament_seat(
                    &country,
                    province,
                    &expected,
                    date,
                    humans,
                    r.sink.as_deref_mut(),
                )
                .map_err(ScriptError::Parliament)?,
            Command::SetPolicy {
                country,
                policy_id,
                active,
                expected,
            } => r.set_policy(&country, &policy_id, active, &expected)?,
            _ => unreachable!(),
        }
        r.reconcile_faith_gates();
        r.reconcile_policy_gates();
        r.world
            .reconcile_parliament_transactions(r.date, r.humans, r.sink.as_deref_mut())
            .map_err(ScriptError::Parliament)?;
        *self = next;
        if let Some(sink) = sink {
            for event in staged.drain() {
                sink.push(event.date, event.kind);
            }
        }
        Ok(CommandOutcome::Applied)
    }
}

impl World {
    /// 权威资源写入原语：覆盖脚本效果与内部支付，统一回滚并执行端点回调。
    #[allow(clippy::too_many_arguments)]
    pub fn change_government_power(
        &mut self,
        tag: &str,
        mechanic_id: &str,
        power_id: &str,
        change: PowerChange,
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
    ) -> Result<PowerChangeOutcome> {
        let mut runner = Runner {
            world: self,
            date,
            humans,
            sink,
            remaining: MAX_EFFECT_STEPS,
            income: IncomeCache::default(),
            cache: Some(EvaluationCache::default()),
            government_removal_stack: Vec::new(),
            government_action_executed: false,
            unsupported_government_action: false,
            mechanic_endpoint_stack: Vec::new(),
            preflight_mode: false,
            faith_strict: false,
            migrations: Vec::new(),
            formation_strict: false,
            policy_strict: false,
            released_liberty: BTreeMap::new(),
        };
        let mut outcome = None;
        runner.attempt(|r| {
            let result =
                r.apply_power_change_with_endpoints(tag, mechanic_id, power_id, change, 0)?;
            outcome = Some(result);
            Ok(())
        })?;
        outcome.ok_or(ScriptError::Unavailable)
    }
}

/// 月结计划中含端点的国家整组通过 Runner::attempt 提交；失败时回滚整国资源与暂存事件。
pub(crate) fn settle_monthly_mechanic_plan_with_endpoints(
    world: &mut World,
    date: GameDate,
    humans: Option<&[&str]>,
    sink: Option<&mut EventSink>,
    tag: &str,
    writes: &[crate::world::PlannedPowerWrite],
    endpoints: &[(String, String, PowerEdge)],
) -> Result<()> {
    let mut runner = Runner {
        world,
        date,
        humans,
        sink,
        remaining: MAX_EFFECT_STEPS,
        income: IncomeCache::default(),
        cache: Some(EvaluationCache::default()),
        government_removal_stack: Vec::new(),
        government_action_executed: false,
        unsupported_government_action: false,
        mechanic_endpoint_stack: Vec::new(),
        preflight_mode: false,
        faith_strict: false,
        migrations: Vec::new(),
        formation_strict: false,
        policy_strict: false,
        released_liberty: BTreeMap::new(),
    };
    runner.attempt(|r| {
        r.world.install_monthly_plan(tag, writes);
        for (mechanic_id, power_id, edge) in endpoints {
            r.run_mechanic_endpoint(tag, mechanic_id, power_id, *edge, 0)?;
        }
        Ok(())
    })
}
