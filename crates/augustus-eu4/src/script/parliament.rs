// SPDX-License-Identifier: GPL-3.0-only

//! 按可见声明流装配议会，脚本试编和来源报告均不运行效果。

use super::{
    Compiler, Field, Macros, ScriptDiagnostic, UnknownContext, compiler::FieldKind,
    event_modifiers::parse_modifier_value,
};
use crate::{
    Defines,
    content::{ContentStack, ordered_files},
    encoding::Eu4Tape,
};
use ParliamentGapCode::*;
use augustus_core::{
    script::{ScriptCatalog, ScriptSection},
    *,
};
use jomini::{TextTape, TextToken, text::Operator};
use std::collections::{BTreeMap, BTreeSet};

fn gap(s: &mut ParliamentSupport, code: ParliamentGapCode, path: &str, key: &str) {
    s.gaps.insert(ParliamentGap {
        code,
        path: path.into(),
        key: key.into(),
    });
}
fn amount(f: &Field) -> Option<Money> {
    (f.op == Operator::Equal).then_some(())?;
    f.value.as_ref()?.parse().ok()
}
fn whole(n: Money) -> Option<u32> {
    (n.trunc() == n).then_some(())?;
    i64::try_from(n).ok()?.try_into().ok()
}
fn milli(n: Money) -> Option<i64> {
    let v = n.checked_mul(1000.into())?;
    (v == v.trunc()).then_some(())?;
    v.try_into().ok()
}
fn percent(n: Money) -> Option<Money> {
    (Money::ZERO..=Money::from(100)).contains(&n).then_some(n)
}
fn fields(bytes: &[u8]) -> Result<Vec<Field>, String> {
    let tape = TextTape::from_slice(bytes).map_err(|e| e.to_string())?;
    Field::read(tape.eu4_reader(), 0)
}

// jomini 将裸语句参数读成数组或混合对象。只在议会局部副本中将其标成字段，
// 让通用展开器先处理可选参数、嵌套与预算，再解析实参。引号与注释由词法器区分。
const SLOT: &str = "__augustus_parliament_statement";
fn mark_slots(node: &mut Field) {
    for child in &mut node.fields {
        if child.key == SLOT {
            child.kind = FieldKind::Statement
        } else {
            mark_slots(child)
        }
    }
}

fn templates(
    stack: &ContentStack,
    diagnostics: &mut Vec<ScriptDiagnostic>,
    report: &mut ParliamentAssemblyReport,
) -> BTreeMap<String, Field> {
    let mut out = BTreeMap::new();
    for file in ordered_files(stack, "common/scripted_effects", "txt", false)
        .into_iter()
        .flatten()
    {
        let bytes = &file.bytes;
        let Ok(tape) = TextTape::from_slice(bytes) else {
            continue;
        };
        let Ok(defs) = Field::read(tape.eu4_reader(), 0) else {
            continue;
        };
        for (i, def) in defs.iter().enumerate() {
            out.remove(&def.key);
            report.macro_sources.insert(
                def.key.clone(),
                ParliamentSource {
                    file: file.virtual_path.to_string_lossy().replace('\\', "/"),
                    layer: file.layer_id.clone(),
                    ordinal: i + 1,
                },
            );
        }
        if tape.tokens().iter().any(|t| {
            t.as_scalar()
                .is_some_and(|v| v.as_bytes() == SLOT.as_bytes())
        }) {
            diagnostics.push(ScriptDiagnostic::File {
                path: file.virtual_path,
                message: "reserved parliament statement token".into(),
            });
            continue;
        }
        let mut marked = Vec::new();
        let mut cursor = 0;
        for token in tape.tokens() {
            let TextToken::Unquoted(s) = token else {
                continue;
            };
            let word = s.as_bytes();
            if word.len() < 3
                || !word.starts_with(b"$")
                || !word.ends_with(b"$")
                || word[1..word.len() - 1].contains(&b'$')
            {
                continue;
            }
            // TextTape 的未加引号标量借用文件切片，位置来自词法器，重复同名参数不会混淆。
            let start = word.as_ptr() as usize - bytes.as_ptr() as usize;
            let end = start + word.len();
            let prev = bytes[..start]
                .iter()
                .rev()
                .find(|c| !c.is_ascii_whitespace());
            let next = bytes[end..].iter().find(|c| !c.is_ascii_whitespace());
            if matches!(prev, Some(b'=' | b'<' | b'>')) || matches!(next, Some(b'=' | b'<' | b'>'))
            {
                continue;
            }
            marked.extend_from_slice(&bytes[cursor..start]);
            marked.extend_from_slice(SLOT.as_bytes());
            marked.extend_from_slice(b" = ");
            cursor = start;
        }
        if cursor == 0 {
            continue;
        }
        marked.extend_from_slice(&bytes[cursor..]);
        match fields(&marked) {
            Ok(defs) => {
                for mut f in defs {
                    mark_slots(&mut f);
                    out.insert(f.key.clone(), f);
                }
            }
            Err(message) => diagnostics.push(ScriptDiagnostic::File {
                path: file.virtual_path,
                message,
            }),
        }
    }
    out
}

fn fragment(f: &Field) -> Option<Field> {
    let value = f.value.as_deref()?;
    if value
        .bytes()
        .any(|c| !c.is_ascii_whitespace() && !c.is_ascii_alphanumeric() && !b"_.+-=".contains(&c))
        || value.matches('=').count() != 1
    {
        return None;
    }
    let mut nodes = fields(value.as_bytes()).ok()?;
    let node = nodes.pop()?;
    if !nodes.is_empty()
        || node.op != Operator::Equal
        || !node
            .key
            .bytes()
            .all(|x| x.is_ascii_alphanumeric() || x == b'_')
    {
        return None;
    }
    match node.key.as_str() {
        "add_dip_power" | "add_prestige" | "change_government_reform_progress"
            if amount(&node).and_then(milli).is_some() =>
        {
            Some(node)
        }
        _ => None,
    }
}

struct Trial<'a> {
    templates: &'a BTreeMap<String, Field>,
    calls: Vec<String>,
    support: ParliamentSupport,
}
impl<'a> Trial<'a> {
    fn expand(&mut self, c: &mut Compiler<'a>, block: &Field, trigger: bool, depth: u8) -> Field {
        let mut result = block.without_children();
        if depth > 64 {
            gap(&mut self.support, InvalidParameter, "depth", &block.key);
            result.non_object = true;
            return result;
        }
        for f in &block.fields {
            if f.kind == FieldKind::Statement && !trigger {
                if let Some(node) = fragment(f) {
                    result.fields.push(node)
                } else {
                    gap(&mut self.support, InvalidParameter, "fragment", &block.key);
                    result.fields.push(f.clone());
                }
                continue;
            }
            let def = if trigger {
                c.macros.triggers.get(&f.key)
            } else {
                self.templates
                    .get(&f.key)
                    .or_else(|| c.macros.effects.get(&f.key))
            };
            if let Some(def) = def {
                let positive = if trigger {
                    f.positive_call_for_negation()
                } else {
                    None
                };
                let call = positive.as_ref().unwrap_or(f);
                self.calls.push(f.key.clone());
                if let Some(mut body) = c.expand(call, def, |c, body| {
                    self.expand(c, body, trigger, depth + 1)
                }) && !body.non_object
                {
                    if trigger {
                        // NOT 会逐项排除子条件，须保留宏体原有的合取分组。
                        body.key = "AND".into();
                        if positive.is_some() {
                            let mut negated = body.without_children();
                            negated.key = "NOT".into();
                            negated.fields.push(body);
                            body = negated;
                        }
                        result.fields.push(body)
                    } else {
                        result.fields.extend(body.fields)
                    }
                    continue;
                }
                gap(&mut self.support, InvalidParameter, "macro", &f.key);
                result.fields.push(f.clone());
                continue;
            }
            let condition = trigger || matches!(f.key.as_str(), "limit" | "trigger");
            result.fields.push(self.expand(c, f, condition, depth + 1));
        }
        result
    }
}

fn operands(f: &Field, path: &str, out: &mut Vec<(String, String, Option<String>)>) {
    let name = format!("{path}/{}", f.key);
    out.push((name.clone(), f.op.symbol().into(), f.value.clone()));
    for (i, child) in f.fields.iter().enumerate() {
        operands(child, &format!("{name}/{i}"), out)
    }
}
fn diagnostics(s: &mut ParliamentSupport, path: &str, ds: &[ScriptDiagnostic]) {
    for d in ds {
        let (code, key) = match d {
            ScriptDiagnostic::UnknownStatement { context, key, .. } => (
                match context {
                    UnknownContext::Trigger => UnsupportedTrigger,
                    _ => UnsupportedEffect,
                },
                key,
            ),
            ScriptDiagnostic::InvalidValue { key, .. }
            | ScriptDiagnostic::DepthExceeded { key, .. } => (InvalidParameter, key),
            ScriptDiagnostic::MacroCycleOrDepthExceeded { name, .. }
            | ScriptDiagnostic::UnsupportedParameterizedMacro { name, .. } => {
                (InvalidParameter, name)
            }
            _ => continue,
        };
        gap(s, code, path, key);
    }
}
fn modifiers(
    g: &GovernmentRules,
    block: &Field,
    s: &mut ParliamentSupport,
) -> Vec<ParliamentModifier> {
    if block.non_object {
        gap(s, InvalidParameter, &block.key, &block.key)
    }
    block
        .fields
        .iter()
        .map(|f| {
            let value = amount(f);
            let linked = value.and_then(|_| parse_modifier_value(&f.key, f.value.as_deref()?));
            if value.is_none() {
                gap(s, InvalidParameter, &block.key, &f.key)
            }
            let generated = g.resolve_generated_power_key(&f.key).and_then(|k| {
                if super::event_modifiers::parse_modifier_key(&f.key).is_some() {
                    gap(s, InvalidParameter, &block.key, &f.key);
                    return None;
                }
                gap(s, MissingConsumer, &block.key, &f.key);
                Some(PowerModifierValue {
                    power_id: k.power_id,
                    kind: k.kind,
                    amount: super::parse_power_modifier_amount(f.value.as_deref()?)?,
                })
            });
            if linked.is_none() && generated.is_none() {
                gap(s, UnsupportedModifier, &block.key, &f.key)
            }
            ParliamentModifier {
                key: f.key.clone(),
                amount: value,
                linked,
                generated,
            }
        })
        .collect()
}
fn chance(c: &mut Compiler<'_>, block: &Field, s: &mut ParliamentSupport) -> ParliamentChance {
    let mut factor = |f: &Field| {
        let n = f.get("factor").and_then(amount);
        let reason = match n {
            _ if f.non_object || f.op != Operator::Equal || f.named("factor").count() > 1 => {
                Some("invalid_factor")
            }
            None if f.get("factor").is_none() => Some("missing_factor"),
            None => Some("invalid_factor"),
            Some(n) if n == Money::ZERO && block.key != "ai_will_do" => Some("zero_factor"),
            Some(n) if n < Money::ZERO => Some("negative_factor"),
            _ => None,
        };
        if let Some(reason) = reason {
            gap(s, InvalidParameter, &block.key, reason)
        }
        n
    };
    let base = factor(block);
    let modifiers = block
        .named("modifier")
        .map(|m| (factor(m), c.conditions(m, &["factor"], false)))
        .collect();
    for f in &block.fields {
        if !matches!(f.key.as_str(), "factor" | "modifier") {
            gap(s, UnsupportedTrigger, &block.key, &f.key)
        }
    }
    ParliamentChance {
        factor: base,
        modifiers,
    }
}

// 仅剥离有明确英国属性守卫的分支。外层费用条件仍保留在完整效果树中。
fn ordinary(nodes: &[Field]) -> Option<&Field> {
    match nodes {
        [only] if !only.non_object || only.value.is_some() => Some(only),
        [branch, other]
            if branch.key == "if"
                && other.key == "else"
                && !other.non_object
                && !branch.non_object
                && branch.op == Operator::Equal
                && other.op == Operator::Equal
                && branch.named("limit").count() == 1 =>
        {
            let limit = branch.get("limit")?;
            let [test] = limit.fields.as_slice() else {
                return None;
            };
            if limit.non_object
                || limit.op != Operator::Equal
                || test.key != "has_government_attribute"
                || test.op != Operator::Equal
                || test.value.as_deref() != Some("english_parliament")
            {
                return None;
            }
            ordinary(&other.fields)
        }
        _ => None,
    }
}
fn prices(block: &Field) -> Option<Vec<(String, i64)>> {
    let mut result = Vec::new();
    for (i, b) in block.fields.iter().enumerate() {
        let last = i + 1 == block.fields.len();
        if b.non_object
            || b.op != Operator::Equal
            || b.key
                != if i == 0 {
                    "if"
                } else if last {
                    "else"
                } else {
                    "else_if"
                }
        {
            return None;
        }
        let nodes = if last {
            &b.fields[..]
        } else {
            let (limit, nodes) = b.fields.split_first()?;
            if limit.key != "limit"
                || limit.op != Operator::Equal
                || limit.non_object
                || limit.fields.is_empty()
            {
                return None;
            }
            nodes
        };
        let payment = ordinary(nodes)?;
        if !matches!(
            payment.key.as_str(),
            "change_government_reform_progress" | "add_prestige"
        ) {
            return None;
        }
        let cost = milli(amount(payment)?)?.checked_neg()?;
        if cost <= 0 || result.first().is_some_and(|(key, _)| key != &payment.key) {
            return None;
        }
        result.push((payment.key.clone(), cost))
    }
    (result.len() >= 2).then_some(result)
}
fn ordinary_issue(
    f: &Field,
    allow: &script::TriggerExpr,
    modifiers: &[ParliamentModifier],
    chance: Option<&ParliamentChance>,
) -> bool {
    use script::{Metric, TriggerExpr as T};
    let estate = match allow {
        T::And(terms) if terms.is_empty() => None,
        T::HasEstate(id) if !id.is_empty() => Some(id.as_str()),
        _ => return false,
    };
    fn supported_weight(t: &T, estate: Option<&str>) -> bool {
        match t {
            T::HasIdeaGroup(id) => !id.is_empty(),
            T::Compare(Metric::NumOfLoans, ..) => true,
            T::EstateLoyalty { estate: id, .. }
            | T::Compare(Metric::EstateLoyaltyMetric(id), ..) => estate == Some(id.as_str()),
            T::Not(inner) => supported_weight(inner, estate),
            T::And(terms) | T::Or(terms) => terms.iter().all(|term| supported_weight(term, estate)),
            _ => false,
        }
    }
    if chance.is_some_and(|c| {
        c.modifiers
            .iter()
            .any(|(_, t)| !supported_weight(t, estate))
    }) {
        return false;
    }
    let only_modifier =
        |expected| matches!(modifiers, [m] if m.linked.is_some_and(|(key, _)| key == expected));
    match f.key.as_str() {
        "add_estate_loyalty" => {
            modifiers.is_empty()
                && estate.is_some()
                && f.op == Operator::Equal
                && f.fields.len() == 2
                && f.get("estate")
                    .is_some_and(|e| e.op == Operator::Equal && e.value.as_deref() == estate)
                && f.get("loyalty")
                    .and_then(amount)
                    .and_then(milli)
                    .is_some_and(|n| n > 0)
        }
        "add_dip_power" => {
            only_modifier(ModifierKey::DevelopmentCost)
                && amount(f).and_then(whole).is_some_and(|n| n > 0)
        }
        "change_government_reform_progress" => {
            only_modifier(ModifierKey::ReformProgressGrowth)
                && amount(f).and_then(milli).is_some_and(|n| n > 0)
        }
        _ => false,
    }
}

fn read_directory(
    stack: &ContentStack,
    dir: &str,
    ds: &mut Vec<ScriptDiagnostic>,
    report: &mut ParliamentDirectory,
) -> BTreeMap<String, Field> {
    let mut winners: BTreeMap<String, Field> = BTreeMap::new();
    for file in ordered_files(stack, dir, "txt", false) {
        let file = match file {
            Ok(f) => f,
            Err(e) => {
                report.failed.push(dir.into());
                ds.push(ScriptDiagnostic::File {
                    path: dir.into(),
                    message: e.to_string(),
                });
                continue;
            }
        };
        let path = file.virtual_path.to_string_lossy().replace('\\', "/");
        let list = match fields(&file.bytes) {
            Ok(fs) => fs,
            Err(message) => {
                report.failed.push(path);
                ds.push(ScriptDiagnostic::File {
                    path: file.virtual_path,
                    message,
                });
                continue;
            }
        };
        for f in list {
            report.inputs += 1;
            for item in &f.fields {
                *report.fields.entry(item.key.clone()).or_default() += 1
            }
            let source = ParliamentSource {
                file: path.clone(),
                layer: file.layer_id.clone(),
                ordinal: report.inputs,
            };
            if let Some(old) = report.winners.insert(f.key.clone(), source) {
                let signature = |node: &Field| {
                    let mut map = BTreeMap::<String, Vec<_>>::new();
                    for child in &node.fields {
                        operands(child, "", map.entry(child.key.clone()).or_default())
                    }
                    map
                };
                let a = signature(&winners[&f.key]);
                let b = signature(&f);
                let conflicts = a
                    .keys()
                    .chain(b.keys())
                    .filter(|k| a.get(*k) != b.get(*k))
                    .cloned()
                    .collect::<BTreeSet<_>>();
                report
                    .shadowed
                    .push((f.key.clone(), old, conflicts.into_iter().collect()))
            }
            winners.insert(f.key.clone(), f);
        }
    }
    winners
}

fn check_power(node: &Field, g: &GovernmentRules, s: &mut ParliamentSupport) {
    if node.key == "has_government_power" || node.key == "add_government_power" {
        let mechanic = node.text("mechanic_type").unwrap_or_default();
        let power = node.text("power_type").unwrap_or_default();
        let code = match g.mechanics.get(mechanic) {
            Some(m) if m.power(power).is_some() => UnknownGate,
            _ => MissingReference,
        };
        gap(s, code, &node.key, &format!("{mechanic}/{power}"));
    }
    for f in &node.fields {
        check_power(f, g, s)
    }
}
struct Assembly<'a> {
    catalog: &'a ScriptCatalog,
    templates: &'a BTreeMap<String, Field>,
    rules: ParliamentRules,
    report: ParliamentAssemblyReport,
}
impl<'a> Assembly<'a> {
    fn declaration<'b>(&mut self, c: &mut Compiler<'b>, decl: Field, issue: bool)
    where
        'a: 'b,
    {
        let id = decl.key.clone();
        let domain = if issue { "issue" } else { "bribe" };
        let owner = format!("{domain}/{id}");
        let gate_name = if issue { "allow" } else { "trigger" };
        let mut trial = Trial {
            templates: self.templates,
            calls: vec![],
            support: Default::default(),
        };
        let mut script = ParliamentScript::default();
        let mut gate = None;
        let mut taken = vec![];
        let mut mods = vec![];
        let mut scaled = vec![];
        let mut costs = vec![];
        let mut reward = None;
        let mut seen = BTreeSet::new();
        let mut valid = !decl.non_object && decl.op == Operator::Equal && !id.is_empty();
        for f in &decl.fields {
            let key = f.key.as_str();
            let start = c.diagnostics.len();
            if key == "ai_will_do" {
                let ai = self.report.ai.entry(owner.clone()).or_default();
                let mut weight = chance(c, f, ai);
                if script.ai_will_do.is_some()
                    || !f.items.is_empty()
                    || f.named("modifier").any(|m| !m.items.is_empty())
                {
                    gap(ai, InvalidParameter, key, "invalid_weight");
                }
                diagnostics(ai, key, &c.diagnostics[start..]);
                for (_, guard) in &weight.modifiers {
                    for g in self
                        .catalog
                        .audit_trigger(guard, ScriptSection::Trigger, key)
                    {
                        if g.code.is_blocking() {
                            gap(ai, UnsupportedTrigger, key, g.key.as_deref().unwrap_or(key));
                        }
                    }
                }
                self.report.ai_weights.insert(owner.clone(), weight.clone());
                if !ai.gaps.is_empty() {
                    weight.factor = None;
                }
                script.ai_will_do = Some(weight);
                continue;
            }
            if !seen.insert(key) || f.op != Operator::Equal {
                valid = false;
                gap(&mut trial.support, InvalidParameter, domain, key)
            }
            let mut expanded = None;
            match key {
                k if k == gate_name => {
                    let node = trial.expand(c, f, true, 0);
                    if node
                        .named("has_government_attribute")
                        .any(|g| g.value.as_deref() == Some("english_parliament"))
                    {
                        gap(
                            &mut trial.support,
                            SpecialVariant,
                            gate_name,
                            "english_parliament",
                        );
                    }
                    if !node.non_object {
                        gate = Some(c.conditions(&node, &[], false))
                    }
                    expanded = Some(node);
                }
                "effect" | "on_issue_taken" if key == "effect" || issue => {
                    let calls_before = trial.calls.len();
                    let node = trial.expand(c, f, false, 0);
                    if node.non_object {
                        valid = false;
                        gap(&mut trial.support, InvalidParameter, domain, key)
                    }
                    let stmts = c.effects(&node, &[]);
                    if key == "effect" {
                        script.effect = stmts;
                        if issue {
                            reward = ordinary(&node.fields).cloned()
                        } else {
                            costs = prices(&node).unwrap_or_default();
                            if !costs.is_empty() {
                                for name in ["halved_parliament_bribes", "has_expensive_debate"] {
                                    if trial.calls[calls_before..].iter().any(|call| call == name)
                                        && let Some(def) = c.macros.triggers.get(name)
                                    {
                                        script
                                            .price_conditions
                                            .insert(name.into(), c.conditions(def, &[], false));
                                    }
                                }
                            }
                        }
                    } else {
                        taken = stmts
                    }
                    expanded = Some(node);
                }
                "chance" => {
                    let node = trial.expand(c, f, true, 0);
                    script.chance = Some(chance(c, &node, &mut trial.support));
                    expanded = Some(node);
                }
                "modifier" if issue => {
                    mods = modifiers(&self.catalog.government_rules, f, &mut trial.support)
                }
                "influence_scaled_modifier" if issue => {
                    scaled = modifiers(&self.catalog.government_rules, f, &mut trial.support);
                    gap(&mut trial.support, SpecialVariant, domain, key)
                }
                "category" if issue => {}
                "effect_duration" if issue && amount(f).and_then(whole).is_some() => {
                    gap(&mut trial.support, SpecialVariant, domain, key)
                }
                "backing_percentage" if issue && amount(f).and_then(percent).is_some() => {
                    gap(&mut trial.support, SpecialVariant, domain, key)
                }
                "scale_estate_influence" if issue && f.value.is_some() => {
                    gap(&mut trial.support, SpecialVariant, domain, key)
                }
                "name" | "estate" if !issue && f.value.is_some() => {}
                _ => gap(&mut trial.support, InvalidParameter, domain, key),
            }
            let node = expanded.as_ref().unwrap_or(f);
            check_power(node, &self.catalog.government_rules, &mut trial.support);
            if key != "name" {
                operands(node, "", &mut script.operands);
            }
            diagnostics(&mut trial.support, key, &c.diagnostics[start..]);
        }
        self.report.expansions.insert(owner.clone(), trial.calls);
        if gate.is_none() {
            valid = false;
            gap(&mut trial.support, InvalidParameter, domain, gate_name)
        }
        if !issue && !seen.contains("effect") {
            valid = false;
            gap(&mut trial.support, InvalidParameter, domain, "effect")
        }
        let category = decl
            .get("category")
            .and_then(amount)
            .and_then(whole)
            .filter(|n| *n > 0);
        if issue && category.is_none() {
            valid = false;
            gap(&mut trial.support, InvalidParameter, domain, "category")
        }
        if !valid {
            gap(&mut trial.support, InvalidParameter, domain, &id)
        }
        let mut audits = self.catalog.audit_effects(&script.effect).gaps;
        audits.extend(self.catalog.audit_effects(&taken).gaps);
        if let Some(t) = &gate {
            audits.extend(
                self.catalog
                    .audit_trigger(t, ScriptSection::Trigger, gate_name),
            )
        }
        if let Some(chance) = &script.chance {
            for (_, guard) in &chance.modifiers {
                audits.extend(
                    self.catalog
                        .audit_trigger(guard, ScriptSection::Trigger, "chance"),
                )
            }
        }
        for g in &audits {
            if g.code.is_blocking() {
                let code = match g.code {
                    script::ScriptSupportCode::UnsupportedTrigger => UnsupportedTrigger,
                    script::ScriptSupportCode::UnsupportedEffect => UnsupportedEffect,
                    _ => MissingReference,
                };
                gap(
                    &mut trial.support,
                    code,
                    &g.path,
                    g.key.as_deref().unwrap_or(domain),
                )
            }
        }
        self.report.audits.insert(owner.clone(), audits);
        let candidate = if issue {
            reward
                .as_ref()
                .zip(gate.as_ref())
                .is_some_and(|(effect, allow)| {
                    ordinary_issue(effect, allow, &mods, script.chance.as_ref())
                })
        } else {
            !costs.is_empty()
        };
        if !candidate {
            gap(
                &mut trial.support,
                if reward.is_some() {
                    UnverifiedModel
                } else {
                    UnsupportedEffect
                },
                domain,
                "ordinary_path",
            )
        }
        gap(&mut trial.support, MissingConsumer, domain, "parliament");
        trial.support.structural_candidate = valid
            && candidate
            && decl
                .get("on_issue_taken")
                .is_none_or(|f| f.fields.is_empty())
            && !trial.support.gaps.iter().any(|g| {
                matches!(g.code, SpecialVariant | InvalidParameter)
                    || (issue && g.code == UnsupportedTrigger && g.path == "chance")
            });
        script.support = trial.support;
        let Some(trigger) = gate.filter(|_| valid) else {
            self.rules.disabled.insert(owner, script);
            return;
        };
        if issue {
            self.rules.issues.insert(
                id.clone(),
                IssueDef {
                    id,
                    category: category.expect("validated category"),
                    allow: trigger,
                    on_issue_taken: taken,
                    modifier: mods,
                    influence_scaled_modifier: scaled,
                    scale_estate_influence: decl.text("scale_estate_influence").map(str::to_owned),
                    effect_duration: decl.get("effect_duration").and_then(amount).and_then(whole),
                    backing_percentage: decl
                        .get("backing_percentage")
                        .and_then(amount)
                        .and_then(percent),
                    script,
                },
            );
        } else {
            self.rules.bribes.insert(
                id.clone(),
                BribeDef {
                    id,
                    name: decl.text("name").map(str::to_owned),
                    estate: decl.text("estate").map(str::to_owned),
                    trigger,
                    costs_milli: costs,
                    script,
                },
            );
        }
    }
}

fn parameters(d: &Defines, s: &mut ParliamentSupport) -> ParliamentParams {
    fn read<T>(
        d: &Defines,
        s: &mut ParliamentSupport,
        key: &str,
        convert: impl FnOnce(Money) -> Option<T>,
    ) -> Option<T> {
        match d.money("NCountry", key) {
            Ok(Some(value)) => {
                if let Some(n) = convert(value) {
                    return Some(n);
                } else {
                    gap(s, InvalidParameter, "NCountry", key)
                }
            }
            Ok(None) => gap(s, MissingReference, "NCountry", key),
            Err(_) => gap(s, InvalidParameter, "NCountry", key),
        }
        None
    }
    ParliamentParams {
        national_bribe_threshold: None,
        backing_pct: read(d, s, "PARLIAMENT_BACKING_PERCENTAGE", percent),
        debate_years: read(d, s, "PARLIAMENT_DEBATE_DURATION", whole),
        effect_years: read(d, s, "PARLIAMENT_EFFECT_DURATION", whole),
        issue_count: read(d, s, "NUM_PARLIAMENT_ISSUES", whole),
        issue_base: None,
        failure_prestige_milli: read(d, s, "PARLIAMENT_PRESTIGE_HIT", |n| {
            milli(n).filter(|v| *v <= 0)
        }),
        decision_pct: read(d, s, "PARLIAMENT_CHANCE_OF_DECISION", percent),
        reset_raw: read(d, s, "PARLIAMENT_RESET_COOLDOWN", whole),
        fallback_scale: read(d, s, "PARLIAMENT_SCALED_MODIFIER_DEFAULT_PERCENTAGE", |v| {
            (v >= Money::ZERO).then_some(v)
        }),
    }
}
fn references(f: &Field, path: &str, r: &mut ParliamentAssemblyReport) {
    let here = format!("{path}/{}", f.key);
    if f.key.contains("parliament")
        || matches!(
            f.key.as_str(),
            "has_active_debate"
                | "start_debate"
                | "end_current_debate"
                | "current_debate"
                | "current_bribe"
                | "back_current_issue"
                | "states_general_mechanic"
        )
    {
        r.sources
            .entry(f.key.clone())
            .or_default()
            .push((here.clone(), f.value.clone().unwrap_or_default()));
    }
    for x in &f.fields {
        references(x, &here, r)
    }
}
fn source_report(
    stack: &ContentStack,
    r: &mut ParliamentAssemblyReport,
    ds: &mut Vec<ScriptDiagnostic>,
) {
    for dir in [
        "history/provinces",
        "common/ages",
        "common/ideas",
        "common/government_reforms",
        "common/event_modifiers",
        "common/government_mechanics",
        "events",
        "decisions",
        "common/scripted_effects",
        "common/scripted_triggers",
    ] {
        for file in ordered_files(stack, dir, "txt", false)
            .into_iter()
            .flatten()
        {
            let text = crate::encoding::decode_eu4_text(&file.bytes);
            if ![
                "parliament",
                "debate",
                "current_bribe",
                "back_current_issue",
                "states_general_mechanic",
            ]
            .iter()
            .any(|k| text.contains(k))
            {
                continue;
            }
            let path = file.virtual_path.to_string_lossy().replace('\\', "/");
            let list = match fields(&file.bytes) {
                Ok(list) => list,
                Err(message) => {
                    ds.push(ScriptDiagnostic::File {
                        path: file.virtual_path,
                        message,
                    });
                    continue;
                }
            };
            for f in list {
                if dir == "history/provinces" {
                    if f.key == "seat_in_parliament" {
                        r.history
                            .push((path.clone(), None, f.value.unwrap_or_default()))
                    } else {
                        for op in f.named("seat_in_parliament") {
                            r.history.push((
                                path.clone(),
                                Some(f.key.clone()),
                                op.value.clone().unwrap_or_default(),
                            ))
                        }
                    }
                } else {
                    references(&f, &path, r)
                }
            }
        }
    }
}
fn capabilities(g: &GovernmentRules, r: &mut ParliamentRules) {
    for (id, reform) in &g.reforms {
        let mut attrs = reform.effective_custom_attributes();
        attrs.retain(|k, _| k.contains("parliament") || k == "states_general_mechanic");
        if let Some(value) = reform.effective_flags().has_parliament {
            attrs.insert("has_parliament".into(), value);
        }
        if reform.effective_states_general_mechanic() {
            attrs.insert("states_general_mechanic".into(), true);
        }
        let mut special: BTreeSet<_> = attrs
            .iter()
            .filter(|(k, v)| {
                **v && !matches!(k.as_str(), "has_parliament" | "halved_parliament_bribes")
            })
            .map(|(k, _)| k.clone())
            .collect();
        if !attrs.is_empty() {
            r.capabilities.insert(id.clone(), attrs);
        }
        special.extend(
            reform
                .unsupported_modifiers
                .iter()
                .filter(|k| k.contains("parliament"))
                .cloned(),
        );
        for cond in &reform.conditionals {
            if cond.gate.is_satisfied() {
                special.extend(
                    cond.unsupported_modifiers
                        .iter()
                        .filter(|k| k.contains("parliament"))
                        .cloned(),
                );
            }
            if cond.gate.is_dynamic()
                && (cond.flags.has_parliament.is_some()
                    || cond.states_general_mechanic
                    || cond
                        .custom_attributes
                        .iter()
                        .any(|(k, _)| k.contains("parliament"))
                    || cond
                        .unsupported_modifiers
                        .iter()
                        .any(|k| k.contains("parliament")))
            {
                gap(&mut r.support, UnknownGate, "reform", id);
                special.insert("conditional".into());
            }
        }
        if !special.is_empty() {
            r.special_sources.insert(id.clone(), special);
        }
    }
}
pub(crate) fn compile(
    stack: &ContentStack,
    macros: &Macros,
    d: &Defines,
    ds: &mut Vec<ScriptDiagnostic>,
    catalog: &mut ScriptCatalog,
) {
    let mut report = ParliamentAssemblyReport::default();
    let issues = read_directory(stack, "common/parliament_issues", ds, &mut report.issues);
    let bribes = read_directory(stack, "common/parliament_bribes", ds, &mut report.bribes);
    if issues.is_empty()
        && bribes.is_empty()
        && report.issues.failed.is_empty()
        && report.bribes.failed.is_empty()
    {
        catalog.parliament_report = report;
        return;
    }
    let templates = templates(stack, ds, &mut report);
    let mut a = Assembly {
        catalog,
        templates: &templates,
        report,
        rules: Default::default(),
    };
    let r = &mut a.rules;
    if !a.report.issues.failed.is_empty() || !a.report.bribes.failed.is_empty() {
        gap(
            &mut r.support,
            InvalidParameter,
            "directory",
            "unreadable_declaration",
        );
    }
    r.params = parameters(d, &mut r.support);
    // 数值触发器的普通等号与 >= 同义。复合宏不能当成一个简单的席数门。
    if let Some(gate) = macros.triggers.get("has_reached_seat_threshold") {
        r.params.national_bribe_threshold = match gate.fields.as_slice() {
            [size]
                if gate.items.is_empty()
                    && !gate.non_object
                    && size.key == "current_size_of_parliament"
                    && matches!(size.op, Operator::Equal | Operator::GreaterThanEqual) =>
            {
                size.value
                    .as_deref()
                    .and_then(|s| s.parse().ok())
                    .and_then(whole)
            }
            _ => None,
        };
        if r.params.national_bribe_threshold.is_none() {
            gap(
                &mut r.support,
                InvalidParameter,
                "scripted_triggers",
                &gate.key,
            );
        }
    }
    capabilities(&catalog.government_rules, r);
    source_report(stack, &mut a.report, ds);
    let mut statics = BTreeMap::new();
    super::for_file(stack, "common/static_modifiers", ds, |_, fs, _| {
        for f in fs {
            if matches!(
                f.key.as_str(),
                "seat_in_parliament" | "no_debate_in_parliament" | "base_values"
            ) {
                statics.insert(f.key.clone(), f);
            }
        }
    });
    for key in [
        "base_values",
        "seat_in_parliament",
        "no_debate_in_parliament",
    ] {
        let Some(f) = statics.get(key) else {
            gap(&mut r.support, MissingReference, "static_modifiers", key);
            continue;
        };
        match key {
            "base_values" => {
                r.params.issue_base = f
                    .get("num_of_parliament_issues")
                    .and_then(amount)
                    .and_then(whole);
                if f.get("num_of_parliament_issues").is_some() && r.params.issue_base.is_none() {
                    gap(
                        &mut r.support,
                        InvalidParameter,
                        key,
                        "num_of_parliament_issues",
                    )
                }
            }
            "seat_in_parliament" => {
                r.seat_modifiers = modifiers(&catalog.government_rules, f, &mut r.support)
            }
            _ => {
                r.idle_modifiers = modifiers(&catalog.government_rules, f, &mut r.support);
                if f.get("yearly_corruption").is_some() {
                    gap(&mut r.support, MissingConsumer, key, "yearly_corruption")
                }
            }
        }
    }
    for (issue, defs) in [(true, issues), (false, bribes)] {
        for (id, f) in defs {
            let directory = if issue {
                &a.report.issues
            } else {
                &a.report.bribes
            };
            let mut c = Compiler {
                path: directory.winners[&id].file.clone().into(),
                diagnostics: ds,
                macros,
                calls: vec![],
                depth: 0,
                macro_budget: None,
            };
            a.declaration(&mut c, f, issue);
        }
    }
    super::for_file(stack, "common/on_actions", ds, |path, list, ds| {
        for f in list
            .into_iter()
            .filter(|x| x.key.starts_with("on_parliament_"))
        {
            let mut c = Compiler {
                path: path.clone(),
                diagnostics: ds,
                macros,
                calls: vec![],
                depth: 0,
                macro_budget: None,
            };
            let mut trial = Trial {
                templates: &templates,
                calls: vec![],
                support: Default::default(),
            };
            let start = c.diagnostics.len();
            let node = trial.expand(&mut c, &f, false, 0);
            let effect = c.effects(&node, &[]);
            references(
                &node,
                &path.to_string_lossy().replace('\\', "/"),
                &mut a.report,
            );
            diagnostics(&mut trial.support, &f.key, &c.diagnostics[start..]);
            if node.non_object || node.op != Operator::Equal {
                gap(&mut trial.support, InvalidParameter, "on_actions", &f.key)
            } else if !node.fields.is_empty() {
                gap(&mut trial.support, UnknownGate, "on_actions", &f.key)
            }
            let mut script = ParliamentScript {
                effect,
                support: trial.support,
                ..Default::default()
            };
            operands(&node, "", &mut script.operands);
            a.report
                .audits
                .entry(f.key.clone())
                .or_default()
                .extend(catalog.audit_effects(&script.effect).gaps);
            a.report
                .expansions
                .entry(f.key.clone())
                .or_default()
                .extend(trial.calls);
            for (path, _, value) in &script.operands {
                if path.ends_with("/has_government_mechanic")
                    && let Some(id) = value
                {
                    a.rules.hook_mechanics.insert(id.clone());
                }
            }
            a.rules.hooks.entry(f.key).or_default().push(script);
        }
    });
    let Assembly { report, rules, .. } = a;
    catalog.parliament_report = report;
    catalog.parliament_rules = rules;
}

pub(crate) fn link(
    catalog: &mut ScriptCatalog,
    ideas: &IdeaRules,
    stack: &ContentStack,
    ds: &mut Vec<ScriptDiagnostic>,
) {
    let r = &mut catalog.parliament_rules;
    if r.issues.is_empty() && r.bribes.is_empty() {
        return;
    }
    let mut estates = BTreeSet::new();
    super::for_file(stack, "common/estates", ds, |_, list, _| {
        estates.extend(list.into_iter().map(|f| f.key))
    });
    let ids: BTreeSet<_> = r.issues.keys().cloned().collect();
    for script in r
        .issues
        .values_mut()
        .map(|i| &mut i.script)
        .chain(r.bribes.values_mut().map(|b| &mut b.script))
        .chain(r.hooks.values_mut().flatten())
    {
        for (path, _, value) in &script.operands {
            let key = path.rsplit('/').next().unwrap_or_default();
            if key.eq_ignore_ascii_case("FROM") {
                gap(&mut script.support, UnsupportedScope, path, key)
            }
            let Some(v) = value else { continue };
            match key {
                "has_idea_group" | "full_idea_group" if !ideas.groups.contains_key(v) => {
                    gap(&mut script.support, MissingReference, path, v)
                }
                "current_debate" if !ids.contains(v) => {
                    gap(&mut script.support, MissingReference, path, v)
                }
                "has_dlc" if !catalog.enabled_dlcs.contains(v) => {
                    gap(&mut script.support, UnknownGate, path, v)
                }
                "estate" | "has_estate" | "scale_estate_influence" if !estates.contains(v) => {
                    gap(&mut script.support, MissingReference, path, v)
                }
                _ => {}
            }
        }
    }
    catalog.parliament_report.linked = true;
}
