// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;

use super::CourtTitle;
use crate::{ScriptDiagnostic, content::ContentStack, script};
use augustus_core::script::TriggerExpr;

/// 一组政体称谓。按声明顺序匹配当前国家，再根据角色、性别和等级选择本地化键。
#[derive(Clone, Debug)]
pub(super) struct Rule {
    pub ranks: BTreeMap<u8, String>,
    pub titles: BTreeMap<(CourtTitle, bool, u8), String>,
    pub condition: TriggerExpr,
}

/// 从当前内容栈读取命名规则。缺少等级表的声明不参与匹配。
pub(super) fn load(
    stack: &ContentStack,
    macros: &script::Macros,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> Vec<Rule> {
    let mut rules = Vec::new();
    script::declarations(
        stack,
        "common/government_names",
        macros,
        diagnostics,
        |c, f| {
            let mut ranks = BTreeMap::new();
            let mut titles = BTreeMap::new();
            for block in &f.fields {
                let role = match block.key.as_str() {
                    "rank" => None,
                    "ruler_male" | "ruler_female" => Some(CourtTitle::Ruler),
                    "heir_male" | "heir_female" => Some(CourtTitle::Heir),
                    "consort_male" | "consort_female" => Some(CourtTitle::Consort),
                    _ => continue,
                };
                let female = block.key.ends_with("_female");
                for row in &block.fields {
                    let (Ok(rank), Some(key)) = (row.key.parse::<u8>(), &row.value) else {
                        continue;
                    };
                    if let Some(role) = role {
                        titles.insert((role, female, rank), key.clone());
                    } else {
                        ranks.insert(rank, key.clone());
                    }
                }
            }
            if !ranks.is_empty() {
                rules.push(Rule {
                    ranks,
                    titles,
                    condition: c.condition(f, "trigger"),
                });
            }
        },
    );
    rules
}
