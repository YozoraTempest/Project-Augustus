// SPDX-License-Identifier: GPL-3.0-only

use super::compiler::{Compiler, Field};
use augustus_core::{
    ModifierKey, ModifierValue, Money,
    script::{ModifierDef, ScriptCatalog},
};

pub(crate) fn parse_modifier_key(key: &str) -> Option<ModifierKey> {
    use ModifierKey::*;
    Some(match key {
        "local_tax_modifier" => LocalTaxModifier,
        "global_tax_modifier" => GlobalTaxModifier,
        "local_production_efficiency" => LocalProductionEfficiency,
        "production_efficiency" => ProductionEfficiency,
        "trade_efficiency" => TradeEfficiency,
        "global_tariffs" => GlobalTariffs,
        "vassal_income" => VassalIncome,
        "local_manpower_modifier" => LocalManpowerModifier,
        "global_manpower_modifier" => GlobalManpowerModifier,
        "local_unrest" => LocalUnrest,
        "global_unrest" => GlobalUnrest,
        "interest" | "interest_rate" => InterestRate,
        "fort_maintenance_modifier" => FortMaintenanceModifier,
        "local_autonomy" | "monthly_autonomy_change" => MonthlyAutonomyChange,
        "local_autonomy_effect" => LocalAutonomyEffect,
        "land_morale" => LandMoraleModifier,
        "core_creation" => CoreCreationCost,
        "garrison_size" | "garrison_size_modifier" => GarrisonSizeModifier,
        "land_forcelimit" | "land_forcelimit_flat" => LandForcelimitFlat,
        _ => return None,
    })
}

pub(super) fn compile(c: &mut Compiler<'_>, f: &Field, out: &mut ScriptCatalog) {
    use ModifierKey::*;
    let mut values = std::collections::BTreeMap::new();
    for x in &f.fields {
        let Some(key) = parse_modifier_key(&x.key) else {
            c.unknown(x);
            continue;
        };
        let amount = match key {
            // EU4 interest is in percentage points, like BASE_INTERESTS.
            InterestRate if x.key == "interest" => x.number(10).map(ModifierValue::Permille),
            LocalUnrest | GlobalUnrest | MonthlyAutonomyChange | LandForcelimitFlat => x
                .value
                .as_ref()
                .and_then(|v| v.parse::<Money>().ok())
                .map(ModifierValue::Flat),
            _ => x.number(1000).map(ModifierValue::Permille),
        };
        if let Some(amount) = amount {
            values.insert(key, amount);
        } else {
            c.invalid(x)
        }
    }
    out.modifiers.insert(
        f.key.clone(),
        ModifierDef {
            id: f.key.clone(),
            values,
        },
    );
}
