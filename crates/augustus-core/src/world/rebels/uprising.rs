// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::script::EffectStmt;

impl World {
    // 派系进度触发或接受诉求时，使用现有省份限时修正。脚本直接生成的部队不走此入口。
    pub(super) fn recent_uprising(&mut self, id: u32, date: GameDate) {
        const NAME: &str = "recent_uprising";
        let months = self.rebel_rules.recent_uprising_months;
        let faction = &self.rebels.factions[&id];
        if months == 0
            || faction.kind == NATIVE_RAID_KIND
            || self.script_catalog.ambiguous_modifiers.contains(NAME)
            || !self.script_catalog.modifiers.get(NAME).is_some_and(|def| {
                def.invalid_keys.is_empty()
                    && def.unsupported_keys.is_empty()
                    && def.power_values.is_empty()
                    && def.values.len() == 1
                    && def.values.contains_key(&ModifierKey::LocalUnrest)
            })
        {
            return;
        }
        let Some(end) = date.checked_add_months(months) else {
            return;
        };
        let effect = EffectStmt::AddModifier {
            id: NAME.into(),
            duration: Some(date.days_until(end) as u32),
            hidden: false,
        };
        let supporters: Vec<_> = faction
            .provinces
            .iter()
            .copied()
            .filter(|&p| self.provinces[&p].owner.as_ref() == Some(&faction.owner_country))
            .collect();
        for p in supporters {
            self.script_change(
                &ScopeContext::new(ScopeTarget::Province(p)),
                &effect,
                date,
                None,
            )
            .expect("known timed province modifier with checked expiry");
        }
    }
}
