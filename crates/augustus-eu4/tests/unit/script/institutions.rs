// SPDX-License-Identifier: GPL-3.0-only

use crate::script::{compile_institutions, trade_investments::trade_overlay};
use crate::{ScriptDiagnostic, content::ContentStack};
use augustus_core::Money;

#[test]
fn institution_efficiency_distinguishes_absent_zero_and_invalid_values() {
    let (_dir, stack) = trade_overlay(
        &ContentStack::from_layers(vec![]),
        &[(
            "common/institutions/ideas.txt",
            r#"
            paper = { history = { is_year = 1400 } trade_company_efficiency = 1.0625 }
            ink = { history = { is_year = 1410 } trade_company_efficiency = 0 }
            chalk = { history = { is_year = 1420 } }
            reed = { history = { is_year = 1430 } trade_company_efficiency = bad }
        "#,
        )],
    );
    let (definitions, issues) = compile_institutions(&stack);
    let values: Vec<_> = definitions
        .iter()
        .map(|d| d.trade_company_efficiency)
        .collect();
    assert_eq!(
        values,
        [Some(Money::new(10625, 4)), Some(Money::ZERO), None, None]
    );
    assert!(
        matches!(issues.as_slice(), [ScriptDiagnostic::InvalidValue {key, ..}] if key == "trade_company_efficiency")
    );
}
