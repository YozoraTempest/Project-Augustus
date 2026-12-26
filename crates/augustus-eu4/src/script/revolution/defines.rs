// SPDX-License-Identifier: GPL-3.0-only

use super::{BTreeMap, ContentStack, Money, PathBuf, Report, ScriptDiagnostic};
use crate::Defines;

#[derive(Debug)]
pub struct Define {
    pub section: &'static str,
    pub value: Money,
    pub source: PathBuf,
}

const DIPLOMACY: &[&str] = &[
    "NUM_OF_GREAT_POWERS",
    "LEAVING_GREAT_POWER_YEARS",
    "GREAT_POWER_YEARS_TO_DROP",
    "GREAT_POWER_SUBJECT_CONTRIBUTION",
    "PO_DISMANTLE_REVOLUTION_PRESTIGE",
    "PO_SPREAD_REVOLUTION_PRESTIGE",
    "PEACE_COST_DISMANTLE_REVOLUTION",
    "PEACE_COST_SPREAD_REVOLUTION",
    "PO_SPREAD_REVOLUTION_POWER_GAIN",
    "PO_SPREAD_REVOLUTION_MAX_POWER_GAIN",
];
const COUNTRY: &[&str] = &[
    "MIN_DEV_FOR_OLD_GREAT_POWER",
    "REVOLUTION_TARGET_SCORE_BOOST",
    "REVOLUTION_SPREAD_COUNT",
    "REVOLUTION_DAILY_SPREAD",
    "REVOLUTION_EMBRACE_MIN_SPREAD",
    "REVOLUTION_EMBRACE_MIN_DEV",
    "REVOLUTIONARY_ZEAL_GAIN_SPREAD",
    "REVOLUTIONARY_ZEAL_GAIN_STRENGTHEN_GOVERNMENT",
    "REVOLUTIONARY_ZEAL_LOST_WAR",
    "REVOLUTIONARY_ZEAL_SUPPORT_REBELS_WAR",
    "REVOLUTIONARY_ZEAL_SUPPORT_REBELS",
    "REVOLUTION_CLAIM_MIN_ZEAL",
    "REVOLUTION_CLAIM_COOLDOWN",
];
const MILITARY: &[&str] = &[
    "REVOLUTIONARY_GUARD_MAXIMUM_RATIO",
    "BASE_COST_MODIFIER",
    "REVOLUTIONARY_GUARD_BASE_COST_MODIFIER",
    "REVOLUTIONARY_GUARD_STARTING_STRENGTH",
    "REVOLUTIONARY_GUARD_USES_CONSTRUCTION",
];

pub(super) fn load(stack: &ContentStack, report: &mut Report) -> BTreeMap<String, Define> {
    let mut values = BTreeMap::new();
    let lua = match Defines::load(stack) {
        Ok(lua) => lua,
        Err(error) => {
            report.diagnostics.push(ScriptDiagnostic::File {
                path: "common/defines.lua".into(),
                message: error.to_string(),
            });
            return values;
        }
    };
    let mut grace_declared = false;
    for (section, keys) in [
        ("NDiplomacy", DIPLOMACY),
        ("NCountry", COUNTRY),
        ("NMilitary", MILITARY),
    ] {
        for &key in keys {
            let source = lua.source_path(section, key).to_owned();
            let grace = matches!(
                key,
                "LEAVING_GREAT_POWER_YEARS" | "GREAT_POWER_YEARS_TO_DROP"
            );
            let result = lua.money(section, key);
            // Only Ok(None) denotes absence. A type error still has a writer.
            grace_declared |= grace && !matches!(result, Ok(None));
            match result {
                Ok(Some(value)) => {
                    values.insert(
                        key.into(),
                        Define {
                            section,
                            source,
                            value,
                        },
                    );
                }
                Ok(None) if grace => {}
                Ok(None) => report.missing.push(format!("{section}.{key}")),
                Err(error) => report.diagnostics.push(ScriptDiagnostic::File {
                    path: source,
                    message: error.to_string(),
                }),
            }
        }
    }
    // 1.37.5 names the grace period LEAVING_GREAT_POWER_YEARS. Keep the actual
    // name (and both writers if content explicitly declares both).
    if !grace_declared {
        report
            .missing
            .push("NDiplomacy.LEAVING_GREAT_POWER_YEARS".into());
    }
    values
}
