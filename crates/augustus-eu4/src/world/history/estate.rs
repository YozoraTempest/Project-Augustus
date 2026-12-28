// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    Error, ScriptDiagnostic,
    content::ContentFile,
    encoding::Utf8OrWindows1252,
    script::{Compiler, Field, Macros},
};
use augustus_core::script::{EffectStmt as E, TriggerExpr as T};
use jomini::text::ObjectReader;
use std::collections::BTreeSet;

fn leaf(key: &str) -> bool {
    matches!(
        key,
        "set_estate_privilege"
            | "remove_estate_privilege"
            | "add_estate_loyalty"
            | "change_estate_land_share"
    )
}

fn body(key: &str) -> bool {
    matches!(key, "if" | "else_if" | "else" | "hidden_effect" | "effect")
}

fn candidate(field: &Field, macros: &Macros) -> bool {
    leaf(&field.key)
        || macros.effects.contains_key(&field.key)
        || (body(&field.key) && field.fields.iter().any(|child| candidate(child, macros)))
}

/// 编译国家历史中可写入阶层的声明；同一 if 链保留空分支，避免错误进入下一个分支。
pub(super) fn read(
    file: &ContentFile,
    block: ObjectReader<'_, '_, Utf8OrWindows1252>,
    macros: &Macros,
    dlcs: &BTreeSet<String>,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> Result<Vec<E>, Error> {
    if !block.fields().any(|(key, _, _)| {
        let key = key.read_str();
        leaf(&key) || body(&key) || macros.effects.contains_key(key.as_ref())
    }) {
        return Ok(Vec::new());
    }
    let fields = Field::read(block, 0).map_err(|err| Error::invalid(&file.path, err))?;
    let mut history = Vec::new();
    let mut start = 0;
    while let Some(field) = fields.get(start) {
        let mut end = start + 1;
        if field.key == "if" {
            while fields.get(end).is_some_and(|arm| arm.key == "else_if") {
                end += 1;
            }
            if fields.get(end).is_some_and(|arm| arm.key == "else") {
                end += 1;
            }
        }
        let chain = &fields[start..end];
        if chain.iter().any(|field| candidate(field, macros)) {
            let mut issues = Vec::new();
            let mut compiler = Compiler {
                path: file.path.clone(),
                diagnostics: &mut issues,
                macros,
                calls: Vec::new(),
                depth: 0,
                macro_budget: None,
            };
            let effects = compiler.effects_fields(chain, &[]);
            let count = history.len();
            history.extend(
                effects
                    .into_iter()
                    .filter_map(|effect| estate_only(effect, dlcs)),
            );
            if history.len() != count || leaf(&field.key) {
                diagnostics.extend(issues);
            }
        }
        start = end;
    }
    Ok(history)
}

fn estate_only(effect: E, dlcs: &BTreeSet<String>) -> Option<E> {
    let retain = |effects: Vec<E>| {
        effects
            .into_iter()
            .filter_map(|effect| estate_only(effect, dlcs))
            .collect::<Vec<_>>()
    };
    match effect {
        E::SetEstatePrivilege(_)
        | E::RemoveEstatePrivilege(_)
        | E::AddEstateLoyalty { .. }
        | E::ChangeEstateLandShare { .. } => Some(effect),
        E::If {
            branches,
            otherwise,
        } => {
            let branches: Vec<_> = branches
                .into_iter()
                .map(|(mut limit, effects)| {
                    resolve_dlc(&mut limit, dlcs);
                    (limit, retain(effects))
                })
                .collect();
            let otherwise = retain(otherwise);
            (!otherwise.is_empty() || branches.iter().any(|(_, effects)| !effects.is_empty()))
                .then_some(E::If {
                    branches,
                    otherwise,
                })
        }
        // 其他系统的历史写入各自装配，不从阶层脚本重复执行。
        _ => None,
    }
}

/// 历史中的 DLC 是内容栈的事实，未启用的名称一律为假。
fn resolve_dlc(trigger: &mut T, dlcs: &BTreeSet<String>) {
    match trigger {
        T::HasDlc(id) => *trigger = T::Always(dlcs.contains(id)),
        T::And(terms) | T::Or(terms) | T::CalcTrueIf { terms, .. } => {
            for term in terms {
                resolve_dlc(term, dlcs);
            }
        }
        T::Not(term) | T::HiddenTrigger(term) | T::ScriptDescription(_, term) => {
            resolve_dlc(term, dlcs);
        }
        T::TriggerIf { limit, body } => {
            resolve_dlc(limit, dlcs);
            resolve_dlc(body, dlcs);
        }
        _ => {}
    }
}
