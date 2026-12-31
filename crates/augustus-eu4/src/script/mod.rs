// SPDX-License-Identifier: GPL-3.0-only

//! 复用 jomini 的脚本读取器，只解释当前功能需要的字段。
use crate::encoding::{Eu4Tape, Utf8OrWindows1252};
mod action_declarations;
pub(crate) mod ages;
pub(crate) mod campaign;
pub(crate) mod celestial;
mod church_aspects;
mod compiler;
pub mod covert_actions;
mod custom_gui;
mod decisions;
mod diplomatic_actions;
pub(crate) mod disasters;
mod effects;
pub(crate) mod estates;
mod event_modifiers;
mod events;
pub(crate) mod faith_resources;
#[cfg(test)]
mod formations;
pub(crate) mod government_mechanics;
pub(crate) mod governments;
pub(crate) mod hre;
mod institutions;
pub mod lua_defines;
mod mercenaries;
pub(crate) mod missions;
pub(crate) mod papacy;
pub(crate) mod parliament;
mod peace_treaties;
mod political_rates;
use political_rates::scan_uncovered_power_modifier_keys;
pub(crate) mod personalities;
pub(crate) mod policies;
pub mod revolution;
pub(crate) mod rivalry;
mod ruler_personalities;
#[cfg(test)]
#[path = "../../tests/unit/script.rs"]
mod tests;
pub mod trade_investments;
pub mod trading_policies;
mod tributaries;
mod triggers;
use crate::{
    Error,
    content::{ContentFile, ContentStack, LayerKind},
};
pub use action_declarations::{DiplomaticActionAlert, DiplomaticAlerts};
use augustus_core::script::ScriptCatalog;
pub(crate) use compiler::{Compiler, Field, Macros};
pub use compiler::{ScriptDiagnostic, UnknownContext};
pub(crate) use event_modifiers::{
    is_fixed_faith_income_key, modifier_value, parse_modifier_key, parse_modifier_value,
};
use jomini::{
    TextTape,
    common::Date,
    text::{ObjectReader, Operator, ValueReader},
};
use std::path::PathBuf;
pub use trade_investments::{
    TradeCatalog, TradeClause, TradeDeclaration, TradeFile, TradeIssue, TradeModifier,
    TradeSupport, compile_trade_investments,
};
pub use trading_policies::{compile_policy_conversions, compile_trading_policies};

/// Read institution definitions independently of an opening or live world.
pub fn compile_institutions(
    stack: &ContentStack,
) -> (Vec<augustus_core::InstitutionDef>, Vec<ScriptDiagnostic>) {
    let mut diagnostics = vec![];
    let (_, definitions) = load_macros_and_institutions(stack, &mut diagnostics);
    (definitions, diagnostics)
}

pub fn compile_script_catalog(stack: &ContentStack) -> (ScriptCatalog, Vec<ScriptDiagnostic>) {
    let mut diagnostics = vec![];
    let (mut macros, _) = load_macros_and_institutions(stack, &mut diagnostics);
    use augustus_core::script::GeoKind::*;
    for (path, kind) in [
        ("map/area.txt", Area),
        ("map/region.txt", Region),
        ("map/superregion.txt", Superregion),
        ("map/continent.txt", Continent),
    ] {
        if let Ok(file) = stack.read(path) {
            match parse(&file)
                .map_err(|e| e.to_string())
                .and_then(|t| Field::read(t.eu4_reader(), 0))
            {
                Ok(fields) => macros.geography.extend(
                    fields
                        .into_iter()
                        .filter(|f| f.value.is_none())
                        .map(|f| (f.key, kind)),
                ),
                Err(message) => diagnostics.push(ScriptDiagnostic::File {
                    path: path.into(),
                    message,
                }),
            }
        }
    }
    let defines = match crate::Defines::load(stack) {
        Ok(defines) => defines,
        Err(error) => {
            diagnostics.push(ScriptDiagnostic::File {
                path: PathBuf::from("common/defines.lua"),
                message: error.to_string(),
            });
            crate::Defines::parse_base_and_patches(
                (std::path::Path::new("common/defines.lua"), &[]),
                &[],
            )
            .expect("empty defines table is valid")
        }
    };
    let (catalog, _) = compile_with_macros(stack, &macros, &defines, &mut diagnostics);
    (catalog, diagnostics)
}
pub(crate) fn compile_with_macros(
    stack: &ContentStack,
    macros: &Macros,
    defines: &crate::Defines,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> (ScriptCatalog, DiplomaticAlerts) {
    let mut alerts = DiplomaticAlerts::default();
    let mut catalog = ScriptCatalog {
        monarch_skill_bounds: effects::monarch_skill_bounds(defines, diagnostics),
        ruler_personalities: ruler_personalities::compile(stack, macros, defines, diagnostics),
        leader_traits: personalities::compile(stack, macros, defines, diagnostics),
        mercenaries: mercenaries::compile(stack, macros, defines, diagnostics),
        ..Default::default()
    };
    let dlcs = load_dlcs(stack, diagnostics, Some(&mut catalog.known_dlcs));
    let (government_rules, government_report) =
        governments::compile(stack, macros, &dlcs, defines, diagnostics);
    declarations(stack, "decisions", macros, diagnostics, |c, f| {
        decisions::compile(c, f, &mut catalog);
    });
    declarations(stack, "events", macros, diagnostics, |c, f| {
        events::compile(c, f, &mut catalog);
    });
    declarations(stack, "common/on_actions", macros, diagnostics, |c, f| {
        events::on_action(c, f, &mut catalog);
        if f.key == "on_mandate_reform_passed" {
            celestial::reform_hook(c, f, &mut catalog);
        }
    });
    declarations(stack, "common/custom_gui", macros, diagnostics, |c, f| {
        custom_gui::compile(c, f, &mut catalog);
    });
    declarations(
        stack,
        "common/event_modifiers",
        macros,
        diagnostics,
        |c, f| {
            event_modifiers::compile(c, f, &mut catalog, &government_rules);
        },
    );
    let (mut faith_rules, mut faith_report) =
        faith_resources::compile(stack, macros, defines, diagnostics);
    let mut referenced_static = referenced_static_modifiers(&government_rules);
    referenced_static.extend(TRADITIONS.map(str::to_owned));
    let refusal = augustus_core::FaithResourceRules::DEFENDER_REFUSAL;
    referenced_static.insert(refusal.into());
    referenced_static.insert("trade_company_strong".into());
    referenced_static.insert("over_extension".into());
    referenced_static.insert("over_governing_capacity_modifier".into());
    declarations(
        stack,
        "common/diplomatic_actions",
        macros,
        diagnostics,
        |c, f| {
            diplomatic_actions::compile(c, f, &mut catalog);
        },
    );
    declarations(
        stack,
        "common/new_diplomatic_actions",
        macros,
        diagnostics,
        |c, f| {
            action_declarations::compile(c, f, &mut catalog, &mut alerts);
        },
    );
    declarations(
        stack,
        "common/peace_treaties",
        macros,
        diagnostics,
        |c, f| {
            peace_treaties::compile(c, f, &mut catalog);
        },
    );
    for action in catalog.diplomatic_action_scripts.values() {
        collect_effect_modifier_names(&action.pre_effect, &mut referenced_static);
        collect_effect_modifier_names(&action.effect, &mut referenced_static);
    }
    for action in catalog.scripted_diplomatic_actions.values() {
        collect_effect_modifier_names(&action.on_accept, &mut referenced_static);
        collect_effect_modifier_names(&action.on_decline, &mut referenced_static);
    }
    for treaty in catalog.scripted_peace_treaties.values() {
        collect_effect_modifier_names(&treaty.effect, &mut referenced_static);
    }
    // 两个换帝钩子可分别引用事件修正和静态修正，必须在静态声明筛选前收集。
    if dlcs.contains("Mandate of Heaven")
        && let Some(war) = celestial::mandate::compile(stack, macros, defines, diagnostics)
    {
        collect_effect_modifier_names(&war.lost, &mut referenced_static);
        collect_effect_modifier_names(&war.gained, &mut referenced_static);
        catalog.celestial_rules.mandate_war = Some(war);
    }
    referenced_static.extend(faith_resources::static_modifier_references(&faith_rules));
    let mut static_compiled: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    declarations(
        stack,
        "common/static_modifiers",
        macros,
        diagnostics,
        |c, f| {
            let name = f.key.as_str();
            if !matches!(
                name,
                "non_accepted_culture"
                    | "same_culture_group"
                    | "non_accepted_culture_republic"
                    | "merchants_slandered"
                    | "recent_uprising"
            ) && !is_country_power_source(name)
                && !referenced_static.contains(name)
            {
                return;
            }
            if !static_compiled.contains(name) && catalog.modifiers.contains_key(name) {
                catalog.ambiguous_modifiers.insert(name.to_owned());
                c.diagnostics.push(ScriptDiagnostic::InvalidValue {
                    path: c.path.clone(),
                    key: name.to_owned(),
                    value: "ambiguous_cross_directory_modifier".into(),
                });
                return;
            }
            if is_country_power_source(name) && !referenced_static.contains(name) {
                compile_power_fields(c, f, &mut catalog, &government_rules);
            } else {
                event_modifiers::compile(c, f, &mut catalog, &government_rules);
            }
            static_compiled.insert(name.to_owned());
        },
    );
    catalog.enabled_dlcs.clone_from(&dlcs);
    catalog.uncovered_power_modifier_keys = scan_uncovered_power_modifier_keys(
        stack,
        macros,
        diagnostics,
        &government_rules,
        &static_compiled,
        &mut catalog,
    );
    link_static_power_sources(&mut catalog, &static_compiled);
    // 同名事件不能代替静态拒绝段。跨目录冲突保留原有生成键阻断。
    if !static_compiled.contains(refusal)
        && let Some(rules) = &mut faith_rules.defender_of_faith
    {
        rules.refusal_penalty_days = None;
    }
    let ambiguous_fixed_keys: std::collections::BTreeSet<String> = diagnostics
        .iter()
        .filter_map(|diagnostic| match diagnostic {
            ScriptDiagnostic::InvalidValue { key, value, .. }
                if value == "ambiguous_faith_income_key" =>
            {
                Some(key.clone())
            }
            _ => None,
        })
        .collect();
    faith_resources::link(
        &mut faith_rules,
        &mut faith_report,
        &catalog,
        diagnostics,
        &ambiguous_fixed_keys,
    );
    catalog.government_rules = government_rules;
    catalog.government_report = government_report;
    catalog.faith_rules = faith_rules;
    catalog.faith_report = faith_report;
    catalog.enabled_dlcs = dlcs;
    custom_gui::assign_province_scopes(stack, &mut catalog);
    let (mut policy_rules, mut policy_report) =
        policies::compile(stack, macros, defines, diagnostics);
    policies::link(&mut policy_rules, &mut policy_report, Some(&catalog), None);
    catalog.policy_rules = policy_rules;
    catalog.policy_report = policy_report;
    celestial::compile(stack, macros, defines, diagnostics, &mut catalog);
    catalog.tributary_rules = tributaries::compile(stack, macros, defines, diagnostics);
    parliament::compile(stack, macros, defines, diagnostics, &mut catalog);
    (catalog, alerts)
}

fn collect_effect_modifier_names(
    effects: &[augustus_core::script::EffectStmt],
    out: &mut std::collections::BTreeSet<String>,
) {
    visit_modifier_effects(effects, |id, _, _| {
        out.insert(id.to_owned());
    });
}

/// 遍历编译后的添加、撤销和君主修正。第三个参数表示途中经过作用域切换，
/// 不能再从入口推断接收方。遍历所有分支，不判定触发条件或展开待调度事件。
pub fn visit_modifier_effects(
    effects: &[augustus_core::script::EffectStmt],
    mut visit: impl FnMut(&str, &augustus_core::script::EffectStmt, bool),
) {
    use augustus_core::script::EffectStmt;
    fn walk(effects: &[EffectStmt], scoped: bool, visit: &mut impl FnMut(&str, &EffectStmt, bool)) {
        use augustus_core::script::EffectStmt::*;
        for effect in effects {
            match effect {
                AddModifier { id, .. } | RemoveModifier(id) | RulerModifier(id, _) => {
                    visit(id, effect, scoped);
                }
                Scope(_, body) => walk(body, true, visit),
                If {
                    branches,
                    otherwise,
                } => {
                    for (_, body) in branches {
                        walk(body, scoped, visit);
                    }
                    walk(otherwise, scoped, visit);
                }
                Random { body, .. } | While { body, .. } => walk(body, scoped, visit),
                Iterate { body, .. }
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
                | EveryElector { body, .. } => walk(body, true, visit),
                RandomList(items) => {
                    for (_, body) in items {
                        walk(body, scoped, visit);
                    }
                }
                _ => {}
            }
        }
    }

    walk(effects, false, &mut visit);
}

pub(crate) fn referenced_static_modifiers(
    rules: &augustus_core::GovernmentRules,
) -> std::collections::BTreeSet<String> {
    let mut names = std::collections::BTreeSet::new();
    for mechanic in rules.mechanics.values() {
        for interaction in &mechanic.interactions {
            collect_effect_modifier_names(&interaction.effect, &mut names);
        }
        for power in &mechanic.powers {
            collect_effect_modifier_names(&power.on_max_reached, &mut names);
            collect_effect_modifier_names(&power.on_min_reached, &mut names);
        }
    }
    for reform in rules.reforms.values() {
        collect_effect_modifier_names(&reform.effect, &mut names);
        collect_effect_modifier_names(&reform.removed_effect, &mut names);
        collect_effect_modifier_names(&reform.post_removed_effect, &mut names);
    }
    names
}

use augustus_core::government::mechanics::COUNTRY_POWER_SOURCES;

fn country_power_basis(id: &str) -> Option<augustus_core::script::CountryPowerBasis> {
    use augustus_core::script::CountryPowerBasis::*;
    Some(match id {
        "religious_unity" => ReligiousUnity,
        "defender_of_faith" => DefenderOfFaith,
        "tolerance_own" => ToleranceOwn,
        "culturally_influencing_countries" => OverlordBenefit,
        "scaled_trade_league_leader" => TradeLeagueMembers,
        "average_global_autonomy" => AverageAutonomy,
        "reverse_average_global_autonomy" => InverseAverageAutonomy,
        "average_subject_liberty_desire" => AverageSubjectLibertyDesire,
        "reverse_average_overseas_subject_liberty_desire" => InverseOverseasSubjectLibertyDesire,
        _ => return None,
    })
}

fn is_country_power_source(id: &str) -> bool {
    COUNTRY_POWER_SOURCES.contains(&id) || country_power_basis(id).is_some()
}

const TRADITIONS: [&str; 2] = ["army_tradition", "navy_tradition"];

fn link_static_power_sources(
    catalog: &mut ScriptCatalog,
    compiled: &std::collections::BTreeSet<String>,
) {
    catalog.country_power_modifiers = compiled
        .iter()
        .filter(|id| is_country_power_source(id) && !catalog.ambiguous_modifiers.contains(*id))
        .cloned()
        .collect();
    catalog.country_power_bases = catalog
        .country_power_modifiers
        .iter()
        .filter_map(|id| Some((id.clone(), country_power_basis(id)?)))
        .collect();
    // 同段的税收、水手等仍是省份效果，只有生成键按所有者汇总。
    let culture = "non_accepted_culture";
    if compiled.contains(culture)
        && !catalog.ambiguous_modifiers.contains(culture)
        && catalog
            .modifiers
            .get(culture)
            .is_some_and(|def| !def.power_values.is_empty() || !def.invalid_keys.is_empty())
    {
        catalog.country_power_bases.insert(
            culture.into(),
            augustus_core::script::CountryPowerBasis::OtherGroupProvinces,
        );
    }
    catalog.tradition_modifiers.clear();
    for id in TRADITIONS {
        if !compiled.contains(id) || catalog.ambiguous_modifiers.contains(id) {
            continue;
        }
        catalog.tradition_modifiers.insert(id.into());
        for value in &catalog.modifiers[id].power_values {
            if value.kind == augustus_core::PowerModifierValueKind::Gain && value.amount != 0 {
                catalog
                    .uncovered_power_modifier_keys
                    .insert(format!("{}_gain_modifier", value.power_id));
            }
        }
    }
}

// 普通数值归各领域读取，不能因载入资源而把整段变成可施加的普通修正。
fn compile_power_fields(
    c: &mut Compiler<'_>,
    block: &Field,
    catalog: &mut ScriptCatalog,
    rules: &augustus_core::GovernmentRules,
) {
    let mut generated = block.without_children();
    generated.fields.extend(
        block
            .fields
            .iter()
            .filter(|f| rules.resolve_generated_power_key(&f.key).is_some())
            .cloned(),
    );
    event_modifiers::compile(c, &generated, catalog, rules);
}

pub(crate) fn compile_static_power_sources(
    stack: &ContentStack,
    macros: &Macros,
    diagnostics: &mut Vec<ScriptDiagnostic>,
    catalog: &mut ScriptCatalog,
    rules: &augustus_core::GovernmentRules,
) {
    let mut compiled = std::collections::BTreeSet::new();
    declarations(
        stack,
        "common/static_modifiers",
        macros,
        diagnostics,
        |c, f| {
            if f.key == augustus_core::FaithResourceRules::DEFENDER_REFUSAL
                || TRADITIONS.contains(&f.key.as_str())
                || matches!(
                    f.key.as_str(),
                    "over_extension"
                        | "non_accepted_culture"
                        | "over_governing_capacity_modifier"
                        | "merchants_slandered"
                        | "trade_company_strong"
                )
            {
                event_modifiers::compile(c, f, catalog, rules);
            } else if is_country_power_source(&f.key) {
                compile_power_fields(c, f, catalog, rules);
            } else {
                return;
            }
            compiled.insert(f.key.clone());
        },
    );
    catalog.uncovered_power_modifier_keys =
        scan_uncovered_power_modifier_keys(stack, macros, diagnostics, rules, &compiled, catalog);
    link_static_power_sources(catalog, &compiled);
}

pub(crate) fn enabled_dlcs(
    stack: &ContentStack,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> std::collections::BTreeSet<String> {
    load_dlcs(stack, diagnostics, None)
}

fn load_dlcs(
    stack: &ContentStack,
    diagnostics: &mut Vec<ScriptDiagnostic>,
    mut known: Option<&mut std::collections::BTreeSet<String>>,
) -> std::collections::BTreeSet<String> {
    let mut dlcs = std::collections::BTreeSet::new();
    dlcs.extend(
        stack
            .layers()
            .iter()
            .filter(|l| l.kind == LayerKind::Dlc)
            .map(|l| l.id.clone()),
    );
    if !dlcs.is_empty() || known.is_some() {
        for dir in ["builtin_dlc", "dlc"] {
            for file in crate::content::ordered_files(stack, dir, "dlc", true) {
                match file.and_then(|f| crate::assets::parse_dlc_bytes(&f.path, &f.bytes)) {
                    Ok(entry) => {
                        let short_name = entry.name.trim_start_matches("Expansion - ");
                        if let Some(known) = known.as_deref_mut() {
                            known.insert(short_name.to_owned());
                            known.insert(entry.name.clone());
                        }
                        if let Some(archive) = entry.archive
                            && dlcs.contains(&archive.replace('\\', "/").to_ascii_lowercase())
                        {
                            dlcs.insert(short_name.to_owned());
                            dlcs.insert(entry.name);
                        }
                    }
                    Err(e) => diagnostics.push(ScriptDiagnostic::File {
                        path: dir.into(),
                        message: e.to_string(),
                    }),
                }
            }
        }
    }
    dlcs
}

fn scaled_define<T: TryFrom<i64> + Default>(
    defines: &crate::Defines,
    section: &str,
    key: &str,
    scale: i64,
) -> Result<T, Error> {
    scaled_define_or(defines, section, key, scale, T::default())
}

pub(crate) fn scaled_define_or<T: TryFrom<i64>>(
    defines: &crate::Defines,
    section: &str,
    key: &str,
    scale: i64,
    default: T,
) -> Result<T, Error> {
    let Some(n) = defines.money(section, key)? else {
        return Ok(default);
    };
    n.checked_mul(scale.into())
        .and_then(|x| i64::try_from(x.round()).ok())
        .and_then(|x| T::try_from(x).ok())
        .ok_or_else(|| {
            Error::invalid(
                defines.source_path(section, key),
                format!("{key} outside supported range"),
            )
        })
}

pub(crate) fn declarations(
    stack: &ContentStack,
    dir: &str,
    macros: &Macros,
    diagnostics: &mut Vec<ScriptDiagnostic>,
    mut visit: impl FnMut(&mut Compiler<'_>, &Field),
) {
    for_file(stack, dir, diagnostics, |path, fields, diagnostics| {
        let mut c = Compiler {
            path,
            diagnostics,
            macros,
            calls: vec![],
            depth: 0,
            macro_budget: None,
        };
        for field in fields {
            visit(&mut c, &field);
        }
    });
}

impl Compiler<'_> {
    pub(crate) fn modifiers(
        &mut self,
        block: &Field,
    ) -> Vec<(augustus_core::ModifierKey, augustus_core::ModifierValue)> {
        self.modifiers_with_unsupported(block).0
    }
    pub(crate) fn modifiers_with_unsupported(
        &mut self,
        block: &Field,
    ) -> (
        Vec<(augustus_core::ModifierKey, augustus_core::ModifierValue)>,
        Vec<String>,
    ) {
        let mut parsed = Vec::new();
        let mut unsupported = Vec::new();
        for f in &block.fields {
            if f.key == "num_of_age_rewards" {
                continue;
            }
            let value = f
                .value
                .as_deref()
                .and_then(|raw| parse_modifier_value(&f.key, raw));
            if let Some(value) = value {
                parsed.push(value);
            } else if event_modifiers::parse_modifier_key(&f.key).is_some() {
                self.invalid(f);
                unsupported.push(f.key.clone());
            } else {
                self.unknown(f);
                unsupported.push(f.key.clone());
            }
        }
        (parsed, unsupported)
    }
    #[allow(clippy::type_complexity)]
    pub(crate) fn modifiers_with_power_values(
        &mut self,
        block: &Field,
        rules: &augustus_core::GovernmentRules,
    ) -> (
        Vec<(augustus_core::ModifierKey, augustus_core::ModifierValue)>,
        Vec<augustus_core::PowerModifierValue>,
        Vec<String>,
        Vec<String>,
    ) {
        let mut parsed = Vec::new();
        let mut power_values = Vec::new();
        let mut unsupported = Vec::new();
        let mut invalid = Vec::new();
        for f in &block.fields {
            if f.key == "num_of_age_rewards"
                || (block.key == "recent_uprising" && f.key == "picture")
            {
                continue;
            }
            if f.op != Operator::Equal {
                self.invalid(f);
                unsupported.push(f.key.clone());
                invalid.push(f.key.clone());
                continue;
            }
            if block.key == "subject_expel_ronin" && f.key == "liberty_desire" {
                if let Some(amount) = f.value.as_deref().and_then(|raw| raw.parse().ok()) {
                    parsed.push((
                        augustus_core::ModifierKey::LibertyDesire,
                        augustus_core::ModifierValue::Flat(amount),
                    ));
                } else {
                    self.invalid(f);
                    invalid.push(f.key.clone());
                }
                continue;
            }
            if let Some(generated) = rules.resolve_generated_power_key(&f.key) {
                if event_modifiers::parse_modifier_key(&f.key)
                    .is_some_and(event_modifiers::is_fixed_faith_income_key)
                {
                    self.diagnostics.push(ScriptDiagnostic::InvalidValue {
                        path: self.path.clone(),
                        key: f.key.clone(),
                        value: "ambiguous_faith_income_key".into(),
                    });
                    unsupported.push(f.key.clone());
                    invalid.push(f.key.clone());
                    continue;
                }
                let amount = f.value.as_deref().and_then(parse_power_modifier_amount);
                match amount {
                    Some(amount) => power_values.push(augustus_core::PowerModifierValue {
                        power_id: generated.power_id,
                        kind: generated.kind,
                        amount,
                    }),
                    None => {
                        self.invalid(f);
                        unsupported.push(f.key.clone());
                        invalid.push(f.key.clone());
                    }
                }
                continue;
            }
            let value = f.value.as_deref().and_then(|raw| {
                if TRADITIONS.contains(&block.key.as_str()) {
                    crate::world::static_modifiers::parse_value(&f.key, raw)
                } else {
                    parse_modifier_value(&f.key, raw)
                }
            });
            if let Some(value) = value {
                parsed.push(value);
            } else if event_modifiers::parse_modifier_key(&f.key).is_some() {
                self.invalid(f);
                unsupported.push(f.key.clone());
                invalid.push(f.key.clone());
            } else {
                self.unknown(f);
                unsupported.push(f.key.clone());
            }
        }
        (parsed, power_values, unsupported, invalid)
    }
    fn effect_block(&mut self, f: &Field, key: &str) -> Vec<augustus_core::script::EffectStmt> {
        f.get(key).map(|b| self.effects(b, &[])).unwrap_or_default()
    }
}

/// 生成资源修正使用六位定点值，读取和声明导出共享同一精度限制。
pub fn parse_power_modifier_amount(raw: &str) -> Option<i64> {
    let value = raw.parse::<augustus_core::Money>().ok()?;
    let scaled = value.checked_mul(augustus_core::Money::from(
        augustus_core::POWER_MICRO_PER_POINT,
    ))?;
    if scaled != scaled.trunc() {
        return None;
    }
    i64::try_from(scaled).ok()
}
pub(crate) fn for_file(
    stack: &ContentStack,
    dir: &str,
    diagnostics: &mut Vec<ScriptDiagnostic>,
    mut visit: impl FnMut(std::path::PathBuf, Vec<Field>, &mut Vec<ScriptDiagnostic>),
) {
    for_source_file(stack, dir, diagnostics, |file, fields, diagnostics| {
        visit(file.virtual_path, fields, diagnostics);
    });
}

fn for_source_file(
    stack: &ContentStack,
    dir: &str,
    diagnostics: &mut Vec<ScriptDiagnostic>,
    mut visit: impl FnMut(ContentFile, Vec<Field>, &mut Vec<ScriptDiagnostic>),
) {
    for file in crate::content::ordered_files(stack, dir, "txt", false) {
        let file = match file {
            Ok(f) => f,
            Err(e) => {
                diagnostics.push(ScriptDiagnostic::File {
                    path: dir.into(),
                    message: e.to_string(),
                });
                continue;
            }
        };
        match parse(&file)
            .map_err(|e| e.to_string())
            .and_then(|tape| Field::read(tape.eu4_reader(), 0))
        {
            Ok(fields) => visit(file, fields, diagnostics),
            Err(message) => diagnostics.push(ScriptDiagnostic::File {
                path: file.virtual_path,
                message,
            }),
        }
    }
}

pub(crate) fn parse(file: &ContentFile) -> Result<TextTape<'_>, Error> {
    TextTape::from_slice(&file.bytes).map_err(|error| Error::invalid(&file.path, error.to_string()))
}

pub(crate) fn equal(
    file: &ContentFile,
    operator: Option<Operator>,
    field: &str,
) -> Result<(), Error> {
    if operator.is_some_and(|operator| operator != Operator::Equal) {
        return Err(Error::invalid(&file.path, format!("{field}: expected '='")));
    }
    Ok(())
}

pub(crate) fn content_path(
    value: &ValueReader<'_, '_, Utf8OrWindows1252>,
    file: &ContentFile,
) -> Result<String, Error> {
    let scalar = value
        .read_scalar()
        .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
    // 解码器会移除反斜杠；路径在解码之前统一分隔符，兼容 Windows 格式引用。
    let bytes: Vec<_> = scalar
        .as_bytes()
        .iter()
        .map(|&b| if b == b'\\' { b'/' } else { b })
        .collect();
    Ok(crate::encoding::decode_eu4_text(&bytes).into_owned())
}

pub(crate) fn province_list(
    value: &ValueReader<'_, '_, Utf8OrWindows1252>,
    file: &ContentFile,
) -> Result<Vec<u32>, Error> {
    let array = value
        .read_array()
        .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
    array
        .values()
        .map(|value| {
            let scalar = value
                .read_scalar()
                .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
            scalar
                .to_u64()
                .ok()
                .and_then(|id| u32::try_from(id).ok())
                .filter(|&id| id > 0)
                .ok_or_else(|| Error::invalid(&file.path, "expected a positive province ID"))
        })
        .collect()
}

/// 国家和省份共用日期规则：先初始值，再按日期稳定排序，包含目标当天。
pub(crate) fn history_blocks<'data, 'tokens>(
    file: &ContentFile,
    tape: &'tokens TextTape<'data>,
    at: Date,
) -> Result<Vec<ObjectReader<'data, 'tokens, Utf8OrWindows1252>>, Error> {
    let mut blocks = vec![tape.eu4_reader()];
    blocks.extend(
        dated_blocks(file, tape)?
            .into_iter()
            .take_while(|(date, _)| *date <= at)
            .map(|(_, b)| b),
    );
    Ok(blocks)
}

/// 保留同日的书写顺序，供历史世界与即时地图按同一顺序应用日期块。
pub(crate) fn dated_blocks<'data, 'tokens>(
    file: &ContentFile,
    tape: &'tokens TextTape<'data>,
) -> Result<Vec<(Date, ObjectReader<'data, 'tokens, Utf8OrWindows1252>)>, Error> {
    let root = tape.eu4_reader();
    let mut dated = Vec::new();
    for (key, operator, value) in root.fields() {
        let name = key.read_str();
        if !name.as_bytes().first().is_some_and(u8::is_ascii_digit) || !name.contains('.') {
            continue;
        }
        equal(file, operator, &name)?;
        let date = Date::parse(name.as_bytes())
            .map_err(|_| Error::invalid(&file.path, format!("invalid history date: {name}")))?;
        dated.push((
            date,
            value
                .read_object()
                .map_err(|error| Error::invalid(&file.path, error.to_string()))?,
        ));
    }
    dated.sort_by_key(|(date, _)| *date);
    Ok(dated)
}

pub(crate) fn load_macros_and_institutions(
    stack: &ContentStack,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> (Macros, Vec<augustus_core::InstitutionDef>) {
    let mut macros = Macros::default();
    if let Ok(file) = stack.read("common/technology.txt")
        && let Ok(tape) = parse(&file)
        && let Ok(fields) = Field::read(tape.eu4_reader(), 0)
        && let Some(groups) = fields.iter().find(|f| f.key == "groups")
    {
        macros.primitive_groups = groups
            .fields
            .iter()
            .filter(|g| g.yes("is_primitive"))
            .map(|g| g.key.clone())
            .collect();
    }
    // Only content without either script library can use the stand-alone
    // compatibility primitives. Even an empty replacement hides the original.
    macros.synthetic = true;
    for (dir, table) in [
        ("common/scripted_triggers", &mut macros.triggers),
        ("common/scripted_effects", &mut macros.effects),
    ] {
        macros.synthetic = macros.synthetic && !stack.declares_tree(dir);
        let start = diagnostics.len();
        for_source_file(stack, dir, diagnostics, |file, fields, diagnostics| {
            macros.synthetic = false;
            if dir == "common/scripted_effects" {
                for (i, field) in fields.iter().enumerate() {
                    macros.statement_effects.remove(&field.key);
                    macros.effect_sources.insert(
                        field.key.clone(),
                        augustus_core::ParliamentSource {
                            layer: file.layer_id.clone(),
                            file: file.virtual_path.to_string_lossy().replace('\\', "/"),
                            ordinal: i + 1,
                        },
                    );
                }
                match compiler::statement_templates(&file.bytes) {
                    Ok(templates) => {
                        for field in templates {
                            macros.statement_effects.insert(field.key.clone(), field);
                        }
                    }
                    Err(message) => diagnostics.push(ScriptDiagnostic::File {
                        path: file.virtual_path,
                        message,
                    }),
                }
            }
            for f in fields {
                table.insert(f.key.clone(), f);
            }
        });
        macros.synthetic &= diagnostics.len() == start;
    }
    for_file(
        stack,
        "common/colonial_regions",
        diagnostics,
        |_, fields, _| {
            macros.geography.extend(
                fields
                    .into_iter()
                    .map(|f| (f.key, augustus_core::script::GeoKind::ColonialRegion)),
            );
        },
    );
    for_file(stack, "common/advisortypes", diagnostics, |_, fields, _| {
        macros
            .advisor_types
            .extend(fields.into_iter().map(|f| f.key));
    });
    for_file(stack, "common/ideas", diagnostics, |_, fields, _| {
        macros.idea_groups.extend(
            fields
                .into_iter()
                .filter(|f| f.get("category").is_some())
                .map(|f| f.key),
        );
    });
    for_file(
        stack,
        "common/subject_types",
        diagnostics,
        |_, fields, _| {
            macros.subject_types.extend(
                fields
                    .into_iter()
                    .filter(|f| !f.non_object && f.op == Operator::Equal && f.key != "default")
                    .map(|f| f.key),
            );
        },
    );
    for_file(stack, "common/buildings", diagnostics, |_, fields, _| {
        macros.buildings.extend(
            fields
                .into_iter()
                .filter(|f| !f.non_object && f.op == Operator::Equal)
                .map(|f| f.key),
        );
    });
    let definitions = institutions::compile(stack, &mut macros, diagnostics);
    (macros, definitions)
}
