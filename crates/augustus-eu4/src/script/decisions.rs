// SPDX-License-Identifier: GPL-3.0-only

use super::compiler::{Compiler, Field};
use augustus_core::script::{DecisionDef, ScriptCatalog};

pub(super) fn compile(c: &mut Compiler<'_>, root: &Field, out: &mut ScriptCatalog) {
    if root.key != "country_decisions" {
        c.unknown(root);
        return;
    }
    for d in &root.fields {
        if d.non_object {
            c.invalid(d);
            continue;
        }
        let id = &d.key;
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
