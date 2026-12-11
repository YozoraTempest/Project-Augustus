// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    Conversion, ConversionError as E, DirtyDomains as D, Faith, GameDate, Money, ReligionRules,
    TimedTask,
};

impl super::World {
    pub fn with_religion_rules(mut self, rules: ReligionRules) -> Self {
        self.religion_rules = rules.into();
        self
    }

    fn faith_pair(&self, tag: &str, id: u32) -> Option<(&Faith, &Faith, usize)> {
        let state = self.country(tag)?.religion.as_ref()?;
        let local = self.province(id)?.religion.as_ref()?;
        let faiths = &self.religion_rules.faiths;
        let (a, b) = (faiths.get(state)?, faiths.get(local)?);
        let kind = if state == local {
            0
        } else if a.group == b.group {
            1
        } else {
            2
        };
        Some((a, b, kind))
    }

    pub fn province_tolerance(&self, id: u32) -> Option<i32> {
        let (faith, _, kind) = self.faith_pair(self.province(id)?.owner.as_deref()?, id)?;
        let tolerance = self.religion_rules.base_tolerance[kind] + faith.tolerance[kind];
        Some(if kind == 0 {
            tolerance
        } else {
            tolerance.min(3)
        })
    }

    pub(super) fn intolerance_tax(&self, id: u32) -> i64 {
        i64::from(self.province_tolerance(id).unwrap_or(0).min(0))
            * self.religion_rules.intolerance_tax_permille
    }

    fn unity_weight(&self, id: u32, tag: &str) -> u32 {
        match self.faith_pair(tag, id) {
            None | Some((_, _, 0)) => 1_000,
            Some(_) => match self.province_tolerance(id).unwrap_or_default() {
                3.. => 1_000,
                2 => 750,
                1 => 500,
                0 => 250,
                _ => 0,
            },
        }
    }

    pub fn religious_unity_permille(&self, tag: &str) -> Option<u32> {
        let state = self.country(tag)?.religion.as_ref()?;
        let faith = self.religion_rules.faiths.get(state)?;
        let (weighted, total) = self.owned_land_provinces(tag).fold((0, 0), |(w, t), id| {
            let dev = self.provinces[&id].development.total().unwrap();
            (w + dev * u64::from(self.unity_weight(id, tag)), t + dev)
        });
        let base = weighted.checked_div(total).unwrap_or(1_000);
        Some((base as i64 + i64::from(faith.unity_permille)).clamp(0, 1_000) as u32)
    }

    pub fn missionaries(&self, tag: &str) -> Option<(u32, u32)> {
        let state = self.country(tag)?.religion.as_ref()?;
        let faith = self.religion_rules.faiths.get(state)?;
        let used = self
            .conversions
            .iter()
            .filter(|id| self.provinces[id].conversion.as_ref().unwrap().country == tag)
            .count() as u32;
        Some((
            (self.religion_rules.base_missionaries + faith.missionaries).max(0) as u32,
            used,
        ))
    }

    pub fn quote_conversion(&self, tag: &str, id: u32, date: GameDate) -> Result<Conversion, E> {
        let province = self
            .province(id)
            .filter(|p| self.is_active_land(id) && p.owner.as_deref() == Some(tag))
            .ok_or(E::Ownership)?;
        if province.controller.as_deref() != Some(tag) {
            return Err(E::Occupied);
        }
        if province.conversion.is_some() {
            return Err(E::AlreadyAssigned);
        }
        let (faith, local, kind) = self.faith_pair(tag, id).ok_or(E::UnknownFaith)?;
        if kind == 0 {
            return Err(E::SameFaith);
        }
        let (capacity, used) = self.missionaries(tag).ok_or(E::UnknownFaith)?;
        if used >= capacity {
            return Err(E::Capacity);
        }
        let dev = province.development.total().unwrap();
        // Thousandths of monthly progress. The signed strength also includes
        // the province faith's resistance and the development penalty.
        let strength = i64::from(self.religion_rules.base_strength_permille)
            + i64::from(faith.strength_permille)
            + i64::from(faith.other_strength_permille[kind - 1])
            - i64::from(local.resistance_permille)
            - dev as i64 * i64::from(self.religion_rules.strength_penalty_per_dev);
        if strength <= 0 {
            return Err(E::Strength);
        }
        let days = 30_000_u32.div_ceil(strength.min(30_000) as u32);
        let task = TimedTask::append(date, None, days).ok_or(E::Date)?;
        // Deterministic linear maintenance approximation, prepaid at the quoted
        // rate. Paused days do not cost anything, and unused days are refundable.
        let monthly = Money::new(dev.min(30) as i64 * 5, 2)
            * (Money::ONE + Money::new(i64::from(province.local_autonomy_milli) * 75, 5))
            * (Money::ONE + Money::new(i64::from(faith.maintenance_permille), 3)).max(Money::ZERO);
        let paid = (monthly * Money::from(days) / Money::from(30)).trunc_with_scale(3);
        let country = &self.countries[tag];
        if country.finances.treasury() < paid {
            return Err(E::Funds);
        }
        Ok(Conversion {
            country: tag.into(),
            target: country.religion.clone().unwrap(),
            task,
            paid,
        })
    }

    pub(crate) fn start_conversion(
        &mut self,
        tag: &str,
        id: u32,
        date: GameDate,
    ) -> Result<Money, E> {
        let project = self.quote_conversion(tag, id, date)?;
        let paid = project.paid;
        self.countries.get_mut(tag).unwrap().finances.spend(paid);
        self.provinces.get_mut(&id).unwrap().conversion = Some(project);
        self.conversions.insert(id);
        self.mark_conversion(id, tag);
        Ok(paid)
    }

    pub(crate) fn cancel_conversion(
        &mut self,
        tag: &str,
        id: u32,
        date: GameDate,
    ) -> Result<Money, E> {
        let project = self
            .province(id)
            .and_then(|p| p.conversion.as_ref())
            .filter(|p| p.country == tag)
            .ok_or(E::NotAssigned)?;
        let progress = project.task.progress(date);
        let refund = (project.paid * Money::from(progress.remaining_days)
            / Money::from(progress.total_days))
        .trunc_with_scale(3);
        self.countries.get_mut(tag).unwrap().finances.refund(refund);
        self.clear_conversion(id, tag);
        Ok(refund)
    }

    pub(super) fn clear_conversion(&mut self, id: u32, tag: &str) {
        self.provinces.get_mut(&id).unwrap().conversion = None;
        self.conversions.remove(&id);
        self.mark_conversion(id, tag);
    }

    fn mark_conversion(&mut self, id: u32, tag: &str) {
        self.change_log
            .province(D::PROVINCE_ECO | D::TREASURY | D::MODIFIERS, id, Some(tag));
    }

    pub(crate) fn advance_conversions(&mut self, date: GameDate) {
        for id in self.conversions.iter().copied().collect::<Vec<_>>() {
            let province = &self.provinces[&id];
            let project = province.conversion.as_ref().unwrap();
            if province.controller.as_deref() != Some(&project.country) {
                let project = self
                    .provinces
                    .get_mut(&id)
                    .unwrap()
                    .conversion
                    .as_mut()
                    .unwrap();
                project.task.defer_one_day();
            } else if project.task.is_complete(date) {
                let Conversion {
                    country, target, ..
                } = project.clone();
                self.provinces.get_mut(&id).unwrap().religion = Some(target);
                self.clear_conversion(id, &country);
            }
        }
    }

    pub(super) fn best_conversion(&self, tag: &str, date: GameDate, reserve: Money) -> Option<u32> {
        let (capacity, used) = self.missionaries(tag)?;
        if used >= capacity {
            return None;
        }
        let funds = self.countries[tag].finances.treasury() - reserve;
        self.owned_land_provinces(tag)
            .filter_map(|id| {
                let weight = 1_000 - self.unity_weight(id, tag);
                if weight == 0 && self.intolerance_tax(id) == 0 {
                    return None;
                }
                let quote = self.quote_conversion(tag, id, date).ok()?;
                let dev = self.provinces[&id].development.total().unwrap();
                (quote.paid <= funds).then_some((
                    std::cmp::Reverse(dev * u64::from(weight)),
                    quote.paid,
                    id,
                ))
            })
            .min()
            .map(|(_, _, id)| id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, CommandError, SaveCodec, SaveEnvelope, SavedGame, Simulation};

    fn fixture() -> (super::super::World, GameDate) {
        let mut world = crate::debug::tests::world();
        for (tag, faith) in [("AAA", "one"), ("BBB", "one")] {
            world.country_mut(tag).unwrap().religion = Some(faith.into());
            world
                .country_mut(tag)
                .unwrap()
                .finances
                .refund(Money::from(2000));
        }
        for (id, faith) in [
            (1, "one"),
            (2, "one"),
            (3, "two"),
            (4, "three"),
            (5, "three"),
        ] {
            world.provinces.get_mut(&id).unwrap().religion = Some(faith.into());
        }
        let rules = ReligionRules {
            faiths: [
                (
                    "one".into(),
                    Faith {
                        group: "a".into(),
                        strength_permille: 100,
                        ..Faith::default()
                    },
                ),
                (
                    "two".into(),
                    Faith {
                        group: "a".into(),
                        ..Faith::default()
                    },
                ),
                (
                    "three".into(),
                    Faith {
                        group: "b".into(),
                        ..Faith::default()
                    },
                ),
            ]
            .into(),
            ..ReligionRules::default()
        };
        (
            world.with_religion_rules(rules),
            crate::debug::tests::date(),
        )
    }

    fn start(id: u32) -> Command {
        Command::StartConversion {
            country: "AAA".into(),
            province: id,
        }
    }

    #[test]
    fn religion_consumers_and_missionary_lifecycle() {
        let (mut world, date) = fixture();
        world.transfer_debug_province(3, "AAA", true, date);
        assert_eq!(world.province_tolerance(3), Some(-2));
        assert_eq!(world.province_tolerance(4), Some(-3));
        // Equal development with different tolerance creates distinct local tax rates.
        assert_eq!(world.intolerance_tax(3), -200);
        assert_eq!(world.intolerance_tax(4), -300);
        assert_eq!(world.religious_unity_permille("AAA"), Some(333));
        assert_eq!(world.quote_conversion("AAA", 1, date), Err(E::SameFaith));
        let treasury = world.country("AAA").unwrap().finances.treasury();
        let quote = world.quote_conversion("AAA", 4, date).unwrap();
        let initial_tax = world.province_monthly_tax(4).unwrap();
        let stability_cost = world.quote_stability("AAA").unwrap();
        assert!(quote.paid > Money::ZERO);
        world.execute(start(4), date).unwrap();
        assert_eq!(
            world.country("AAA").unwrap().finances.treasury(),
            treasury - quote.paid
        );
        assert_eq!(world.missionaries("AAA"), Some((1, 1)));
        assert_eq!(
            world.execute(start(4), date),
            Err(CommandError::Conversion(E::AlreadyAssigned))
        );
        assert_eq!(
            world.execute(start(3), date),
            Err(CommandError::Conversion(E::Capacity))
        );
        world
            .execute(
                Command::CancelConversion {
                    country: "AAA".into(),
                    province: 4,
                },
                date,
            )
            .unwrap();
        assert_eq!(world.country("AAA").unwrap().finances.treasury(), treasury);
        world.execute(start(4), date).unwrap();
        world.advance_conversions(quote.task.completes_on);
        assert_eq!(world.province(4).unwrap().religion.as_deref(), Some("one"));
        assert!(world.province_monthly_tax(4).unwrap() > initial_tax);
        assert_eq!(world.religious_unity_permille("AAA"), Some(666));
        assert!(world.quote_stability("AAA").unwrap() < stability_cost);
        assert_eq!(world.missionaries("AAA"), Some((1, 0)));
        assert_eq!(
            world.country("AAA").unwrap().finances.treasury(),
            treasury - quote.paid
        );
    }

    #[test]
    fn affordability_and_partial_refund_use_the_quoted_contract() {
        let (mut world, date) = fixture();
        let quote = world.quote_conversion("AAA", 4, date).unwrap();
        let finances = &mut world.country_mut("AAA").unwrap().finances;
        let treasury = finances.treasury();
        finances.spend(treasury);
        assert_eq!(world.execute(start(4), date), Err(E::Funds.into()));
        world
            .country_mut("AAA")
            .unwrap()
            .finances
            .refund(quote.paid);
        world.execute(start(4), date).unwrap();
        let after = date.checked_add_days(20).unwrap();
        let refund = world.cancel_conversion("AAA", 4, after).unwrap();
        assert!(refund > Money::ZERO && refund < quote.paid);
        assert_eq!(world.country("AAA").unwrap().finances.treasury(), refund);
    }

    #[test]
    fn occupation_pauses_and_transfer_forfeits_unspent_payment() {
        let (mut world, date) = fixture();
        let quote = world.quote_conversion("AAA", 4, date).unwrap();
        world.execute(start(4), date).unwrap();
        let tomorrow = date.checked_add_days(1).unwrap();
        world.set_province_controller(4, "BBB");
        world.advance_conversions(tomorrow);
        let paused = world.province(4).unwrap().conversion.as_ref().unwrap();
        assert_eq!(paused.task.progress(tomorrow).elapsed_days, 0);
        assert_eq!(
            paused.task.completes_on,
            quote.task.completes_on.checked_add_days(1).unwrap()
        );
        assert_eq!(world.missionaries("AAA"), Some((1, 1)));
        let treasury = world.country("AAA").unwrap().finances.treasury();
        world.transfer_debug_province(4, "BBB", false, tomorrow);
        assert_eq!(world.missionaries("AAA"), Some((1, 0)));
        assert!(world.province(4).unwrap().conversion.is_none());
        assert_eq!(world.country("AAA").unwrap().finances.treasury(), treasury);
        assert_eq!(
            world.province(4).unwrap().religion.as_deref(),
            Some("three")
        );
    }

    #[test]
    fn ai_converts_and_v4_restore_continues_active_conversion() {
        let (mut world, date) = fixture();
        let content = world.clone();
        let mut sim = Simulation::new(date);
        sim.advance_days(&mut world, 40, Some("AAA"));
        let provinces: Vec<_> = [3, 5]
            .into_iter()
            .filter(|id| world.province(*id).unwrap().conversion.is_some())
            .collect();
        assert_eq!(provinces.len(), 1);
        let selected = provinces[0];
        let envelope = SaveEnvelope {
            schema_version: crate::SAVE_SCHEMA_VERSION,
            module_id: "synthetic".into(),
            content_root: String::new(),
            opening_date: date,
            debug_tainted: false,
            game: SavedGame::capture(&world, &sim, "AAA"),
        };
        let bytes = SaveCodec::encode_json(&envelope).unwrap();
        let mut restored = SaveCodec::decode_json(&bytes)
            .unwrap()
            .game
            .restore(&content)
            .unwrap();
        assert_eq!(restored.world.missionaries("BBB"), Some((1, 1)));
        sim.advance_days(&mut world, 300, Some("AAA"));
        restored
            .simulation
            .advance_days(&mut restored.world, 300, Some("AAA"));
        assert_eq!(
            world.province(selected).unwrap().religion.as_deref(),
            Some("one")
        );
        assert_eq!(
            serde_json::to_vec(&SavedGame::capture(&world, &sim, "AAA")).unwrap(),
            serde_json::to_vec(&SavedGame::capture(
                &restored.world,
                &restored.simulation,
                "AAA"
            ))
            .unwrap(),
        );
    }
}
