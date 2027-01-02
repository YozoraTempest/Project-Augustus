// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    Assault, Command, CommandError,
    combat::{PHASE_DAYS, dice_scale},
};

impl World {
    fn assault_width(&self, id: u32) -> u64 {
        u64::from(self.province_garrison(id).unwrap_or_default())
            * u64::from(self.military_rules.war_costs.assault_width.unwrap_or(5))
    }

    fn assault_infantry(&self, tag: &str, id: u32) -> u64 {
        self.assault_infantry_from(tag, id, self.army_rows().values())
    }

    pub(super) fn assault_infantry_from<'a>(
        &self,
        tag: &str,
        id: u32,
        armies: impl Iterator<Item = &'a Army>,
    ) -> u64 {
        let Some(controller) = self.provinces[&id].controller.as_deref() else {
            return 0;
        };
        armies
            .filter(|a| a.country == tag && self.can_besiege(a, id, controller))
            .flat_map(|a| &a.regiments)
            .filter(|r| r.kind == UnitKind::Infantry && r.morale != 0)
            .map(|r| u64::from(r.strength))
            .sum()
    }

    pub fn quote_assault(&self, tag: &str, id: u32) -> Option<u32> {
        let siege = self.province_siege(id)?;
        let cost = self.military_rules.war_costs.assault_cost.unwrap_or(5);
        (siege.besieger == tag
            && siege.assault.is_none()
            && siege.breaches > 0
            && self.province_fort_level(id) > 0
            && self.assault_width(id) > 0
            && self.battle_in_province(id).is_none()
            && self.country(tag)?.monarch_power.mil >= cost
            && self.assault_infantry(tag, id) > 0)
            .then_some(cost)
    }

    pub(crate) fn start_assault(&mut self, tag: &str, id: u32) -> Result<(), CommandError> {
        let cost = self
            .quote_assault(tag, id)
            .ok_or(CommandError::Unavailable)?;
        let p = self.provinces.get_mut(&id).unwrap();
        p.siege.as_mut().unwrap().assault = Some(Assault {
            controller: p.controller.clone().unwrap(),
            remaining: 0,
            attack: 0,
            defense: 0,
        });
        self.countries.get_mut(tag).unwrap().monarch_power.mil -= cost;
        self.change_log.country(D::MONARCH_PWR, tag);
        self.change_log
            .province(D::MILITARY, id, p.owner.as_deref());
        Ok(())
    }

    pub(in crate::world) fn direct_assault(&mut self, tag: &str, date: GameDate, armies: &[u32]) {
        let target = armies
            .iter()
            .filter_map(|id| self.army_rows().get(id))
            .map(|a| a.province)
            .find(|&id| {
                self.quote_assault(tag, id).is_some()
                    && self.assault_infantry(tag, id) >= self.assault_width(id)
            });
        if let Some(province) = target {
            let _ = self.execute(
                Command::AssaultFort {
                    country: tag.into(),
                    province,
                },
                date,
            );
        }
    }

    // 每三日重掷。按军号与团序分配进攻宽度，守方可反击宽度外的步兵。
    // 公开参数未给出原版内部战损式，沿用本项目野战骰基数，每日合计后扣守军。
    pub(super) fn resolve_assault(
        &mut self,
        id: u32,
        tag: &str,
        mut phase: Assault,
        armies: &ArmiesByProvince,
    ) -> bool {
        if phase.remaining == 0 {
            phase.attack = self.military.siege_random.dice();
            phase.defense = self.military.siege_random.dice();
            phase.remaining = PHASE_DAYS as u8;
        }
        phase.remaining -= 1;
        let rules = &self.military_rules.war_costs;
        let besiegers = armies
            .at(self, id)
            .filter(|a| a.country == tag && self.can_besiege(a, id, &phase.controller));
        let pips = besiegers
            .clone()
            .filter_map(|a| self.army_general(a.id()))
            .map(|general| i32::from(general.siege))
            .max()
            .unwrap_or_default();
        let policy = self.siege_policy(Some(tag), self.trade_graph.province_node(id));
        let ability = self.siege_ability(Some(tag), id, policy, armies.at(self, id));
        let defense = self
            .province_modifier_breakdown(id, ModifierKey::Defensiveness)
            .unwrap()
            .permille_total;
        let factor = |v: i64| Money::new(1000i64.saturating_add(v).max(0), 3);
        let attack = Money::from(dice_scale(phase.attack.into(), pips) / 5)
            * rules.assault_defender_loss.unwrap_or(Money::new(5, 2))
            * factor(ability);
        let margin = rules.assault_dice.unwrap_or(5).min(21) as i32;
        let counter = Money::from(dice_scale(phase.defense.into(), margin) / 5)
            * rules.assault_attacker_loss.unwrap_or(Money::ONE)
            * factor(defense);
        let mut width = self.assault_width(id);
        let mut damage = Money::ZERO;
        let mut losses = Vec::new();
        for a in besiegers {
            let key = a.id();
            for (slot, r) in a.regiments.iter().enumerate() {
                if r.kind != UnitKind::Infantry || r.strength == 0 || r.morale == 0 {
                    continue;
                }
                let engaged = width.min(u64::from(r.strength));
                width -= engaged;
                let effect = self.regiment_effects(r.class);
                damage += attack * Money::from(engaged) * factor(effect.assault_fort_ability)
                    / Money::from(REGIMENT_STRENGTH);
                losses.push((key, slot, men_lost(counter * factor(effect.shock_received))));
            }
        }
        let mut depleted = Vec::new();
        for (key, slot, loss) in losses {
            let a = self.military.armies.get_mut(&key).unwrap();
            let r = &mut a.regiments[slot];
            r.strength = r.strength.saturating_sub(loss);
            if r.strength == 0 && depleted.last() != Some(&key) {
                depleted.push(key);
            }
            self.change_log.army(D::MILITARY | D::TREASURY, key, tag);
        }
        for key in depleted {
            let a = self.military.armies.get_mut(&key).unwrap();
            a.regiments.retain(|r| r.strength > 0);
            if a.regiments.is_empty() {
                self.military.armies.remove(&key);
                self.end_mercenary(key);
            }
        }
        let keep = self.assault_infantry_from(tag, id, armies.at(self, id)) > 0;
        let p = self.provinces.get_mut(&id).unwrap();
        let g = p.garrison.as_mut().unwrap();
        *g = g.saturating_sub(men_lost(damage));
        p.siege.as_mut().unwrap().assault = keep.then_some(phase);
        self.change_log
            .province(D::MILITARY, id, p.owner.as_deref());
        *g == 0 || (*g < SIEGE_GARRISON_SURRENDER && keep)
    }
}
fn men_lost(value: Money) -> u32 {
    u32::try_from(value.max(Money::ZERO).trunc()).unwrap_or(u32::MAX)
}
