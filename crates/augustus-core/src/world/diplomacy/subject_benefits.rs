// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    ModifierAccumulator, ModifierEntry, ModifierKey, ModifierScope, ModifierSource, SubjectBenefit,
    World,
    script::{Evaluator, ScopeContext, ScopeTarget, TriBool, TriggerExpr},
};

impl World {
    pub(in crate::world) fn subject_conditions_met(
        &self,
        subject: &str,
        owner: &str,
        conditions: &[TriggerExpr],
    ) -> bool {
        if conditions.is_empty() || conditions.contains(&TriggerExpr::Always(true)) {
            return !conditions.is_empty();
        }
        let mut scope = ScopeContext::country(subject);
        scope.from = ScopeTarget::Country(owner.into());
        let eval = Evaluator::new(self, self.government_eval_date(), None);
        conditions
            .iter()
            .any(|expr| eval.eval_subject_modifier(&scope, expr) == TriBool::True)
    }

    fn benefit_count(&self, subject: &str, owner: &str, bonus: &SubjectBenefit) -> usize {
        if bonus.unconditional != 0 {
            return bonus.unconditional;
        }
        usize::from(self.subject_conditions_met(subject, owner, &bonus.conditions))
    }

    /// 以属国为入口核对指定一侧的命名段。普通属国扣减另由 subject_nation_kind 判定。
    pub fn subject_benefit_active(&self, subject: &str, overlord_side: bool, name: &str) -> bool {
        let Some((owner, ty)) = self.subject_tie(subject) else {
            return false;
        };
        let Some(pair) = self.economy_rules.subject_benefits.get(ty) else {
            return false;
        };
        let side = if overlord_side {
            &pair.overlord
        } else {
            &pair.subject
        };
        side.get(name)
            .is_some_and(|bonus| self.benefit_count(subject, owner, bonus) > 0)
    }

    pub(in crate::world) fn overlord_benefit_count(&self, tag: &str, name: &str) -> usize {
        let count = |subject: &str| {
            let (owner, ty) = self.subject_tie(subject)?;
            if owner != tag {
                return None;
            }
            let bonus = self
                .economy_rules
                .subject_benefits
                .get(ty)?
                .overlord
                .get(name)?;
            Some(self.benefit_count(subject, owner, bonus))
        };
        self.diplomacy
            .subjects
            .keys()
            .chain(self.diplomacy.tributary_overlords.keys())
            .filter_map(|subject| count(subject))
            .sum()
    }

    pub(in crate::world) fn collect_subject_benefits(
        &self,
        subject: &str,
        key: ModifierKey,
        modifiers: &mut ModifierAccumulator,
    ) {
        let Some((owner, ty)) = self.subject_tie(subject) else {
            return;
        };
        if let Some(&value) = self.economy_rules.officers.get(&key)
            && self
                .diplomacy
                .subject(subject)
                .is_some_and(|tie| tie.officers)
        {
            modifiers.push(ModifierEntry {
                scope: ModifierScope::Country,
                source: ModifierSource::SentOfficers {
                    overlord: owner.to_owned(),
                },
                value,
            });
        }
        let Some(pair) = self.economy_rules.subject_benefits.get(ty) else {
            return;
        };
        let Some(rules) = self.diplomacy_rules.subject_types.get(ty) else {
            return;
        };
        for bonus in pair.subject.values() {
            if let Some(&value) = bonus.values.get(&key)
                && self.benefit_count(subject, owner, bonus) > 0
            {
                modifiers.push(ModifierEntry {
                    scope: ModifierScope::Country,
                    source: ModifierSource::SubjectStatus { kind: rules.kind },
                    value,
                });
            }
        }
    }

    pub(in crate::world) fn collect_subject_overlord_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        modifiers: &mut ModifierAccumulator,
    ) {
        let mut add = |subject: &str, ty: &str| {
            let Some(rules) = self.diplomacy_rules.subject_types.get(ty) else {
                return;
            };
            let source = ModifierSource::SubjectStatus { kind: rules.kind };
            let Some(pair) = self.economy_rules.subject_benefits.get(ty) else {
                // 手工构造的世界可仅提供外交规则表。
                for &(entry, value) in &rules.modifier_overlord {
                    if entry == key {
                        modifiers.push(ModifierEntry {
                            scope: ModifierScope::Country,
                            source: source.clone(),
                            value,
                        });
                    }
                }
                return;
            };
            for (name, bonus) in &pair.overlord {
                if let Some(&value) = bonus.values.get(&key) {
                    for _ in 0..self.benefit_count(subject, tag, bonus) {
                        let source = if name == "large_colonial_nation" {
                            ModifierSource::LargeColonialNation {
                                colony_tag: subject.to_owned(),
                            }
                        } else {
                            source.clone()
                        };
                        modifiers.push(ModifierEntry {
                            scope: ModifierScope::Country,
                            source,
                            value,
                        });
                    }
                }
            }
        };
        for (subject, tie) in &self.diplomacy.subjects {
            if tie.overlord == tag {
                add(subject, tie.script_type_id());
            }
        }
        for (subject, owner) in &self.diplomacy.tributary_overlords {
            if owner == tag {
                add(subject, "tributary_state");
            }
        }
    }
}
