// SPDX-License-Identifier: GPL-3.0-only

use crate::{DisasterDef, GameDate, Money, REBEL_TAG, World, revolution_types::Progress};

pub(crate) struct RevolutionDisaster {
    pub potential: bool,
    pub can_start: bool,
    pub can_stop: bool,
    pub can_end: bool,
    pub contributions: Vec<(usize, i32)>,
}
impl RevolutionDisaster {
    pub fn monthly(&self) -> i32 {
        self.contributions.iter().map(|(_, v)| *v).sum()
    }
}

impl World {
    pub(super) fn revolution_flag(&self, tag: &str, flag: &str) -> bool {
        self.script_state
            .country_flags
            .get(tag)
            .is_some_and(|flags| flags.contains(flag))
    }
    pub(super) fn flag_age(&self, tag: &str, flag: &str, date: GameDate) -> Option<i64> {
        let since = self.script_state.country_flag_dates.get(tag)?.get(flag)?;
        self.revolution_flag(tag, flag)
            .then(|| i64::from(since.days_until(date)))
    }
    pub(crate) fn european_capital(&self, tag: &str) -> bool {
        self.country(tag)
            .and_then(|c| c.capital)
            .and_then(|id| self.script_geography.get(&id))
            .and_then(|g| g.continent.as_deref())
            == Some("europe")
    }
    fn strongest_european_power(&self, tag: &str) -> bool {
        if !self.european_capital(tag) {
            return false;
        }
        let strength = |t: &str| {
            let size: usize = self
                .army_rows()
                .values()
                .filter(|a| a.country == t)
                .map(|a| a.regiments.len())
                .sum();
            let dev = self.revolution_coverage(t).nationwide.eligible
                + self
                    .diplomacy()
                    .subjects
                    .iter()
                    .filter(|(_, tie)| tie.overlord == t)
                    .map(|(s, _)| self.revolution_coverage(s).nationwide.eligible)
                    .sum::<u128>();
            (size, dev)
        };
        let (army, dev) = strength(tag);
        self.owned_land
            .keys()
            .filter(|other| *other != tag && self.european_capital(other))
            .all(|other| {
                let (other_army, other_dev) = strength(other);
                army > other_army && dev > other_dev
            })
    }
    pub(crate) fn revolution_disaster(
        &self,
        tag: &str,
        def: &DisasterDef,
        date: GameDate,
    ) -> Option<RevolutionDisaster> {
        if self.legacy_revolution_enabled()
            && matches!(def.id.as_str(), "revolution" | "french_revolution")
        {
            let old =
                self.legacy_disaster(tag, def, date, true, self.strongest_european_power(tag))?;
            return Some(RevolutionDisaster {
                potential: old.potential,
                can_start: old.can_start,
                can_stop: old.can_stop,
                can_end: old.ending.is_some(),
                contributions: vec![(0, old.monthly_milli)],
            });
        }
        if !self.revolution_enabled()
            || !matches!(def.id.as_str(), "revolution" | "french_revolution")
        {
            return None;
        }
        let french = def.id == "french_revolution";
        let c = self.country(tag)?;
        let france = tag == "FRA" && self.government(tag).is_some_and(|g| g.kind == "monarchy");
        let age = self.ages.current_age == "age_of_revolutions";
        let spread = self.revolution_coverage(tag).states;
        let reaches = |pct| spread.eligible > 0 && spread.completed * 100 >= spread.eligible * pct;
        let capital = c
            .capital
            .is_some_and(|p| self.revolution_progress(p) == Progress::COMPLETE);
        let potential = france == french
            && !self.revolution_flag(tag, "had_revolution")
            && tag != "PAP"
            && !self.diplomacy().subjects.contains_key(tag)
            && self.is_revolutionary(tag) != Some(true)
            && self.government_flag(tag, "uses_doom") != Some(true)
            && self.is_great_power(tag) == Some(true)
            && (capital || self.european_capital(tag))
            && if french {
                self.has_reform(tag, "celestial_empire") != Some(true)
            } else {
                age && reaches(20)
            };
        let occupied = |id: u32| self.provinces[&id].controller.as_deref() == Some(REBEL_TAG);
        let rebels = self
            .owned_land_provinces(tag)
            .filter(|id| occupied(*id))
            .count();
        let army = |kind: Option<&str>| {
            self.rebels().factions.iter().any(|(id, f)| {
                f.owner_country == tag
                    && kind.is_none_or(|k| f.kind == k)
                    && self.rebels().has_army(*id)
            })
        };
        let capital_held = c.capital.is_some_and(occupied);
        let revolt = capital_held && rebels >= 8 && army(Some("revolutionary_rebels"));
        let loans = c.finances.loans().len();
        let bankrupt = c.finances.bankruptcy().is_some();
        let strongest = potential && self.strongest_european_power(tag);
        let other = self.disasters.active.contains_key(tag);
        let can_start = age
            && !other
            && (c.stability < 2 || revolt)
            && (c.stability < 0
                || reaches(50)
                || loans >= 50
                || (!french && bankrupt)
                || c.finances.inflation >= Money::from(10)
                || c.war_exhaustion_milli >= 10000
                || c.prestige_milli < 0
                || strongest
                || revolt);
        let can_end = rebels == 0
            && !army(None)
            && (c.stability >= 3
                || self
                    .flag_age(tag, "had_revolution", date)
                    .is_some_and(|days| days >= 7300)
                || (french && self.bonaparte(tag)));
        let conditions = [
            reaches(50) && !reaches(65),
            reaches(65) && !reaches(80),
            reaches(80),
            c.prestige_milli < 0,
            c.war_exhaustion_milli >= 5000,
            (10..25).contains(&loans),
            c.absolutism_milli >= 25000,
            c.absolutism_milli >= 40000,
            c.absolutism_milli >= 50000,
            c.absolutism_milli >= 60000,
            c.absolutism_milli >= 70000,
            c.absolutism_milli >= 80000,
            loans >= 25,
            capital_held,
            bankrupt,
            strongest,
            capital,
        ];
        let eval = crate::script::Evaluator::new(self, date, None);
        let scope = crate::script::ScopeContext::country(tag);
        let contributions = def
            .progress
            .iter()
            .enumerate()
            .filter_map(|(i, r)| {
                let pass = match eval.eval_tri(&scope, &r.trigger) {
                    crate::script::TriBool::True => true,
                    crate::script::TriBool::False => false,
                    crate::script::TriBool::Unknown => conditions.get(i).copied().unwrap_or(false),
                };
                pass.then_some((i, r.monthly_milli))
            })
            .collect();
        Some(RevolutionDisaster {
            potential,
            can_start,
            can_stop: other || c.stability >= 3,
            can_end,
            contributions,
        })
    }
}

#[cfg(test)]
mod f23_disaster {
    use super::super::examples::*;
    #[test]
    fn french_and_generic_disasters_keep_separate_spread_and_stability_gates() {
        let mut w = world();
        let french = disaster("french_revolution");
        let generic = disaster("revolution");
        w.country_mut("FRA").unwrap().stability = -1;
        let route = w.revolution_disaster("FRA", &french, date()).unwrap();
        assert!(route.potential && route.can_start);
        assert!(
            !w.revolution_disaster("FRA", &generic, date())
                .unwrap()
                .potential
        );
        assert!(
            !w.revolution_disaster("BBB", &generic, date())
                .unwrap()
                .potential
        );
        w.set_revolution_in_province(4, true, None);
        w.country_mut("BBB").unwrap().stability = 2;
        let route = w.revolution_disaster("BBB", &generic, date()).unwrap();
        assert!(route.potential && !route.can_start);
        w.country_mut("BBB").unwrap().stability = 1;
        assert!(
            w.revolution_disaster("BBB", &generic, date())
                .unwrap()
                .can_start
        );
    }
}
