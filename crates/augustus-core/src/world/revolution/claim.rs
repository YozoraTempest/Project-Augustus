// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeSet;

use super::target::{Countries, TargetChange, TargetFacts};
use crate::{
    DirtyDomains as D, GameDate, World,
    revolution_types::{CountryInstance, MilliPoints, RevolutionBlock as Block, TargetChangeCause},
};

impl World {
    pub fn revolution_target(&self) -> Option<&CountryInstance> {
        self.revolution.history.target.holder()
    }
    pub fn is_revolution_target(&self, tag: &str) -> bool {
        self.revolution_target()
            .is_some_and(|target| target.tag == tag && target == &self.revolution_instance(tag))
    }

    /// 根据已重放的国家历史，在 `date` 当日登记首个仍有土地和革命政体的声明国。
    /// `tags` 是开局日有效的声明，多个合格标签按排序取首个。不会覆盖现任目标或触发革命过程。
    pub fn install_opening_revolution_target(&mut self, tags: &BTreeSet<String>, date: GameDate) {
        if self.revolution_target().is_some()
            || !(self.revolution_enabled() || self.legacy_revolution_enabled())
        {
            return;
        }
        for tag in tags {
            if self
                .install_first_target(tag, date, TargetChangeCause::Script)
                .is_ok()
            {
                break;
            }
        }
    }

    pub(super) fn target_facts<'a>(&self, tags: impl IntoIterator<Item = &'a str>) -> Countries {
        tags.into_iter()
            .filter(|t| self.owned_land.contains_key(*t))
            .map(|t| {
                (
                    self.revolution_instance(t),
                    TargetFacts {
                        revolutionary: self.is_revolutionary(t) == Some(true),
                        great_power: self.is_great_power(t) == Some(true),
                        zeal: self.revolutionary_zeal(t).unwrap_or(MilliPoints(0)),
                    },
                )
            })
            .collect()
    }
    pub(super) fn target_changed(&mut self, change: TargetChange) {
        for id in change.old.iter().chain(&change.new) {
            self.change_log.country(
                D::REVOLUTION | D::MODIFIERS | D::DIPLOMACY | D::MISSIONS,
                &id.tag,
            );
        }
        self.modifier_keys.sources.take();
    }
    pub(crate) fn reconcile_revolution_target(&mut self, date: GameDate) {
        if self.revolution.in_transition {
            return;
        }
        let Some(holder) = self.revolution_target() else {
            return;
        };
        let claim_min_zeal = if self.revolution_enabled() {
            self.revolution.rules.map(|rules| rules.claim_min_zeal)
        } else if self.legacy_revolution_enabled() {
            None
        } else {
            return;
        };
        let facts = self.target_facts([holder.tag.as_str()]);
        if let Some(change) =
            self.revolution
                .history
                .target
                .reconcile_with_claim_min(date, &facts, claim_min_zeal)
        {
            self.target_changed(change);
        }
    }
    pub(super) fn install_first_target(
        &mut self,
        tag: &str,
        date: GameDate,
        cause: TargetChangeCause,
    ) -> Result<(), Block> {
        let mut facts = self.target_facts([tag]);
        let id = self.revolution_instance(tag);
        // The active on-action sets ROOT before the reform. The candidate is
        // validated against its effective flags before it can leave the transaction.
        if cause == TargetChangeCause::Embrace {
            facts.get_mut(&id).ok_or(Block::StaleCountry)?.revolutionary = true;
        }
        let change = self
            .revolution
            .history
            .target
            .change(None, Some(&id), cause, date, &facts)?;
        self.target_changed(change);
        Ok(())
    }
    pub fn claim_revolution_target(
        &mut self,
        expected: &CountryInstance,
        challengers: &[CountryInstance],
        date: GameDate,
    ) -> Result<CountryInstance, Block> {
        if !self.revolution_enabled() {
            return Err(Block::Unavailable);
        }
        let rules = self.revolution.rules.unwrap();
        let facts = self.target_facts(
            std::iter::once(expected.tag.as_str())
                .chain(challengers.iter().map(|c| c.tag.as_str())),
        );
        self.revolution_transaction(|next| {
            let change = next.revolution.history.target.claim(
                expected,
                challengers,
                date,
                &facts,
                &rules,
            )?;
            let winner = change.new.clone().ok_or(Block::StaleCountry)?;
            next.target_changed(change);
            if next.has_reform(&winner.tag, "junior_revolutionary_republic_reform") == Some(true) {
                next.revolution_reform(
                    &winner.tag,
                    "republic",
                    "revolutionary_republic_reform",
                    date,
                )?;
            }
            Ok(winner)
        })
    }
    pub fn dismantle_revolution(&mut self, tag: &str, date: GameDate) -> Result<(), Block> {
        if !self.revolution_enabled() || self.is_revolutionary(tag) != Some(true) {
            return Err(Block::StaleTarget);
        }
        self.revolution_transaction(|next| {
            let facts = next.target_facts([tag]);
            let old = next.revolution_target().cloned();
            next.revolution.in_transition = true;
            if next.has_reform(tag, "revolutionary_empire_reform") == Some(true) {
                next.revolution_effects(
                    tag,
                    &[crate::script::EffectStmt::RemoveGovernmentReform(
                        "revolutionary_empire_reform".into(),
                    )],
                    date,
                )?;
            }
            next.revolution_effects(
                tag,
                &[crate::script::EffectStmt::ChangeGovernment(
                    "monarchy".into(),
                )],
                date,
            )?;
            next.execute_revolution_ruler(tag);
            let country = next.revolution_instance(tag);
            next.revolution
                .history
                .courts
                .get_mut(&country)
                .unwrap()
                .remove(
                    super::france::exile::ExileRole::HeirOfFrance,
                    super::france::people::Departure::Execution,
                );
            next.bind_person(tag, crate::court::Role::Heir, None);
            if next.is_revolution_target(tag) {
                let change = next.revolution.history.target.change(
                    old.as_ref(),
                    None,
                    TargetChangeCause::Dismantled,
                    date,
                    &facts,
                )?;
                next.target_changed(change);
            }
            if let Some(center) = next.revolution.history.center.current()
                && next
                    .province_owner(center.province)
                    .is_some_and(|o| o.tag() == tag)
            {
                next.revolution.history.center.extinguish(center.province);
                next.record_global_revolution_flag("first_revolutionary_center_snuffed_out", date);
            }
            next.restore_french_exile(tag, false, date);
            next.restore_french_exile(tag, true, date);
            next.remove_terror(tag);
            next.set_revolution_flag(tag, "last_revolutionary_country", true, date);
            next.revolution.in_transition = false;
            next.converge_government_absolutism(tag);
            Ok(())
        })
    }
}
