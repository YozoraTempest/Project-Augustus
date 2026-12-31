// SPDX-License-Identifier: GPL-3.0-only

use super::{D, E, EventSink, GameDate, Money, World};
use crate::{court::Role, script::TimedModifier};

pub(in crate::world) const REVOKED: &str = "emperor_revoked_reform";

impl World {
    // 这是由神罗静态声明供值的限时国家修正，不能作为普通永久修正恢复。
    pub(in crate::world) fn valid_reform_revocation(
        &self,
        m: &TimedModifier,
        date: GameDate,
    ) -> bool {
        m.id == REVOKED
            && !m.hidden
            && m.expires_on.is_some_and(|end| {
                let remaining = date.days_until(end);
                remaining > 0 && remaining as u32 <= self.hre_rules.emperor_revoke_modifier_days
            })
    }

    pub(super) fn revoke_imperial_reform(
        &mut self,
        tag: &str,
        id: &str,
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
    ) -> Result<(), E> {
        let reform = self
            .enacted()
            .find(|r| r.id == id)
            .ok_or(E::ReformNotEnacted)?;
        if self
            .enacted()
            .any(|r| r.required_reform.as_deref() == Some(id))
        {
            return Err(E::ReformPrerequisiteMissing);
        }
        let ruler = self.officeholder(tag, Role::Ruler).ok_or(E::CannotRevoke)?;
        if ruler.office.flags.contains(REVOKED) {
            return Err(E::AlreadyRevoked);
        }
        let cost = i32::try_from(
            (self.hre_rules.emperor_revoke_authority_cost * Money::from(1000)).round(),
        )
        .map_err(|_| E::CannotRevoke)?;
        let days = self.hre_rules.emperor_revoke_modifier_days;
        if cost < 0 || days == 0 || self.script_catalog.modifiers.contains_key(REVOKED) {
            return Err(E::CannotRevoke);
        }
        if self.hre.authority_milli < cost {
            return Err(E::InsufficientAuthority);
        }
        let until = date.checked_add_days(days).ok_or(E::CannotRevoke)?;
        let effects = reform.off_effect.clone();
        self.country_effects(tag, &effects, date, humans, sink, |w| {
            w.modifier_keys.imperial.take();
            w.hre.enacted_reforms.retain(|r| r != id);
            w.adjust_authority(-cost);
            // 君主的撤回次数与国家声誉的到期日相互独立。
            w.set_ruler_flag(tag, REVOKED, true);
            let list = w
                .script_state
                .country_modifiers
                .entry(tag.into())
                .or_default();
            list.retain(|m| m.id != REVOKED);
            list.push(TimedModifier {
                id: REVOKED.into(),
                expires_on: Some(until),
                hidden: false,
            });
            w.change_log.country(D::SCRIPT | D::MODIFIERS, tag);
        })
        .map_err(|_| E::CannotRevoke)
    }
}
