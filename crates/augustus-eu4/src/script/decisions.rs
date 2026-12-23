// SPDX-License-Identifier: GPL-3.0-only

use super::compiler::{Compiler, Field};
use augustus_core::script::{DecisionDef, ScriptCatalog};

pub(super) fn compile(c: &mut Compiler<'_>, root: &Field, out: &mut ScriptCatalog) {
    if root.key != "country_decisions" {
        c.invalid(root);
        return;
    }
    for d in &root.fields {
        if d.non_object {
            c.invalid(d);
            continue;
        }
        let id = &d.key;
        if let Some(rgb) = d.get("color").and_then(|field| parse_rgb(&field.items)) {
            out.decision_colors.insert(id.clone(), rgb);
        } else {
            // 同名声明整条覆盖，省略 color 会恢复默认条幅颜色。
            out.decision_colors.remove(id);
            if let Some(field) = d.get("color") {
                c.invalid(field);
            }
        }
        out.decisions.insert(
            id.clone(),
            DecisionDef {
                id: id.clone(),
                title_key: format!("{id}_title"),
                desc_key: format!("{id}_desc"),
                major: d.yes("major"),
                potential: c.condition(d, "potential"),
                allow: c.condition(d, "allow"),
                effect: d.named("effect").flat_map(|e| c.effects(e, &[])).collect(),
                ai_will_do: c.weight(d.get("ai_will_do")),
            },
        );
    }
}

fn parse_rgb(items: &[String]) -> Option<[u8; 3]> {
    let [r, g, b] = items else { return None };
    Some([r.parse().ok()?, g.parse().ok()?, b.parse().ok()?])
}
