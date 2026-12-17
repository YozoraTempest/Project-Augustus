// SPDX-License-Identifier: GPL-3.0-only

//! 复用 jomini 的脚本读取器，只解释当前功能需要的字段。
use crate::encoding::{Eu4Tape, Utf8OrWindows1252};
pub(crate) mod ages;
mod compiler;
mod custom_gui;
mod decisions;
pub(crate) mod disasters;
mod effects;
pub(crate) mod estates;
mod event_modifiers;
mod events;
pub(crate) mod government_mechanics;
pub(crate) mod governments;
pub(crate) mod hre;
mod institutions;
pub mod lua_defines;
pub(crate) mod missions;
pub(crate) mod papacy;
#[cfg(test)]
mod tests;
mod triggers;
use crate::{
    Error,
    content::{ContentFile, ContentStack, LayerKind},
};
use augustus_core::script::ScriptCatalog;
pub(crate) use compiler::{Compiler, Field, Macros};
pub use compiler::{ScriptDiagnostic, UnknownContext};
pub(crate) use event_modifiers::parse_modifier_value;
use jomini::{
    TextTape,
    common::Date,
    text::{ObjectReader, Operator, ValueReader},
};

pub fn compile_script_catalog(stack: &ContentStack) -> (ScriptCatalog, Vec<ScriptDiagnostic>) {
    let mut diagnostics = vec![];
    let (macros, _) = load_macros_and_institutions(stack, &mut diagnostics);
    let catalog = compile_with_macros(stack, &macros, &mut diagnostics);
    (catalog, diagnostics)
}
pub(crate) fn compile_with_macros(
    stack: &ContentStack,
    macros: &Macros,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> ScriptCatalog {
    let dlcs = enabled_dlcs(stack, diagnostics);
    let mut catalog = ScriptCatalog::default();
    let (government_rules, government_report) =
        governments::compile(stack, macros, &dlcs, diagnostics);
    declarations(stack, "decisions", macros, diagnostics, |c, f| {
        decisions::compile(c, f, &mut catalog);
    });
    declarations(stack, "events", macros, diagnostics, |c, f| {
        events::compile(c, f, &mut catalog);
    });
    declarations(stack, "common/on_actions", macros, diagnostics, |c, f| {
        events::on_action(c, f, &mut catalog);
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
    declarations(
        stack,
        "common/static_modifiers",
        macros,
        diagnostics,
        |c, f| {
            if matches!(
                f.key.as_str(),
                "non_accepted_culture" | "same_culture_group"
            ) {
                event_modifiers::compile(c, f, &mut catalog, &government_rules);
            }
        },
    );
    catalog.government_rules = government_rules;
    catalog.government_report = government_report;
    catalog.enabled_dlcs = dlcs;
    custom_gui::assign_province_scopes(stack, &mut catalog);
    catalog
}

pub(crate) fn enabled_dlcs(
    stack: &ContentStack,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> std::collections::BTreeSet<String> {
    let mut dlcs = std::collections::BTreeSet::new();
    dlcs.extend(
        stack
            .layers()
            .iter()
            .filter(|l| l.kind == LayerKind::Dlc)
            .map(|l| l.id.clone()),
    );
    if !dlcs.is_empty() {
        for dir in ["builtin_dlc", "dlc"] {
            for file in crate::content::ordered_files(stack, dir, "dlc", true) {
                match file.and_then(|f| crate::assets::parse_dlc_bytes(&f.path, &f.bytes)) {
                    Ok(entry) => {
                        if let Some(archive) = entry.archive
                            && dlcs.contains(&archive.replace('\\', "/").to_ascii_lowercase())
                        {
                            dlcs.insert(entry.name.trim_start_matches("Expansion - ").to_owned());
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
    pub(crate) fn modifiers_with_power_values(
        &mut self,
        block: &Field,
        rules: &augustus_core::GovernmentRules,
    ) -> (
        Vec<(augustus_core::ModifierKey, augustus_core::ModifierValue)>,
        Vec<augustus_core::PowerModifierValue>,
        Vec<String>,
    ) {
        let mut parsed = Vec::new();
        let mut power_values = Vec::new();
        let mut unsupported = Vec::new();
        for f in &block.fields {
            if f.key == "num_of_age_rewards" {
                continue;
            }
            if f.op != Operator::Equal {
                self.invalid(f);
                unsupported.push(f.key.clone());
                continue;
            }
            if let Some(generated) = rules.resolve_generated_power_key(&f.key) {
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
                    }
                }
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
        (parsed, power_values, unsupported)
    }
    fn effect_block(&mut self, f: &Field, key: &str) -> Vec<augustus_core::script::EffectStmt> {
        f.get(key).map(|b| self.effects(b, &[])).unwrap_or_default()
    }
}

pub(crate) fn parse_power_modifier_amount(raw: &str) -> Option<i64> {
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
            Ok(fields) => visit(file.virtual_path, fields, diagnostics),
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
    for (dir, table) in [
        ("common/scripted_triggers", &mut macros.triggers),
        ("common/scripted_effects", &mut macros.effects),
    ] {
        for_file(stack, dir, diagnostics, |_, fields, _| {
            for f in fields {
                table.insert(f.key.clone(), f);
            }
        });
    }
    let definitions = institutions::compile(stack, &mut macros, diagnostics);
    (macros, definitions)
}
