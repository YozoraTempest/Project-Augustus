// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    DisasterDef, DisasterProgressRule, ModifierKey as K, ModifierValue,
    script::{EffectStmt as Effect, TriggerExpr as T},
};

pub fn crisis() -> DisasterDef {
    let step = |monthly_milli| DisasterProgressRule {
        monthly_milli,
        trigger: T::Always(true),
    };
    DisasterDef {
        id: "storm".into(),
        potential: T::Tag("AAA".into()),
        can_start: T::Not(Box::new(T::HasHadGoldenAge)),
        can_stop: T::Always(false),
        progress: vec![step(50_000)],
        down_progress: vec![step(25_000)],
        can_end: T::HasHadGoldenAge,
        modifiers: vec![(K::Discipline, ModifierValue::Permille(-20))],
        on_start_event: Some("thunder".into()),
        on_end_event: Some("clear".into()),
        on_start_effect: vec![Effect::AddSplendor(7)],
        on_progress_effect: vec![],
        monthly_events: vec![],
        monthly_random_events: vec![],
        ended_by_rebel_break: true,
        stability_hit_on_war: false,
    }
}
