// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    ModifierAccumulator, ModifierEntry, ModifierKey, ModifierScope, ModifierSource, ModifierValue,
    Money, World,
};

impl World {
    pub(super) fn collect_daimyo_peace(
        &self,
        tag: &str,
        key: ModifierKey,
        out: &mut ModifierAccumulator,
    ) {
        if !matches!(
            key,
            ModifierKey::YearlyLegitimacy | ModifierKey::StabilityCostModifier
        ) {
            return;
        }
        let get = |id: &str| self.economy_rules.daimyo_peace.get(id)?.get(&key).copied();
        let Some(each) = get("overlord_daimyo_at_peace") else {
            return;
        };
        if self.has_government_mechanic(tag, "shogunate_mechanic") != Some(true)
            || self.owned_land_provinces(tag).next().is_none()
        {
            return;
        }
        let count = self
            .diplomacy
            .subjects
            .iter()
            .filter(|(subject, tie)| {
                tie.overlord == tag
                    && tie
                        .established_on
                        .is_none_or(|day| Some(day) <= self.modifier_date)
                    && self
                        .economy_rules
                        .subject_benefits
                        .get(tie.script_type_id())
                        .is_some_and(|b| b.gives_daimyo_bonuses)
                    && self.owned_land_provinces(subject).next().is_some()
                    && self.wars_of(subject).next().is_none()
            })
            .count();
        if count == 0 {
            return;
        }
        let mut value = match each {
            ModifierValue::Flat(n) => ModifierValue::Flat(n * Money::from(count)),
            ModifierValue::Permille(n) => ModifierValue::Permille(n.saturating_mul(count as i64)),
        };
        for (id, lower) in [
            ("overlord_daimyo_at_peace_min", true),
            ("overlord_daimyo_at_peace_max", false),
        ] {
            if let Some(limit) = get(id) {
                value = if lower {
                    value.max(limit)
                } else {
                    value.min(limit)
                };
            }
        }
        out.push(ModifierEntry {
            scope: ModifierScope::Country,
            source: ModifierSource::DaimyoAtPeace { count },
            value,
        });
    }
}

// 只认可本国触发器直接覆盖的首笔正统扣款。执行仍使用原效果，
// 其余效果（包括嵌套扣款和延迟事件）继续逐项检查。
impl crate::government::MechanicInteraction {
    pub(crate) fn effects_after_shogunate_cost(
        &self,
        mechanic: &str,
    ) -> &[crate::script::EffectStmt] {
        use crate::script::{CompareOp, EffectStmt, Metric, TriggerExpr};
        if mechanic == "shogunate_mechanic"
            && matches!(self.id.as_str(), "sankin_kotai" | "expel_ronin" | "sword_hunt")
            && let [EffectStmt::AddLegitimacy(delta), rest @ ..] = self.effect.as_slice()
            && *delta < 0
            && let TriggerExpr::And(terms) = &self.trigger
            && terms.iter().any(|term| matches!(term, TriggerExpr::Compare(Metric::Legitimacy, CompareOp::Ge, bound) if *bound >= -i64::from(*delta)))
            && terms.iter().any(|term| matches!(term, TriggerExpr::AnySubjectCountry(inner) if matches!(inner.as_ref(), TriggerExpr::IsSubjectOfType(id) if id == "daimyo_vassal")))
        {
            return rest;
        }
        &self.effect
    }
}
