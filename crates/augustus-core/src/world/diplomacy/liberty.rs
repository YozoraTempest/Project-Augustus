// SPDX-License-Identifier: GPL-3.0-only

use std::{borrow::Borrow, collections::BTreeMap};

use crate::{ModifierKey, Money, World};

use super::SubjectArmyStrengths;

impl World {
    /// 返回直属属国当前自由渴望（0–100）；不是直属属国时返回空值。
    pub fn liberty_desire(&self, subject: &str) -> Option<u8> {
        let overlord = self.diplomacy.subject(subject)?.overlord.as_str();
        let class = self.liberty_power_class(subject);
        let (mut subjects, mut ruler) = (0, 0);
        if class != Some(0) {
            for army in self.all_armies() {
                let tag = army.country.as_str();
                if tag == overlord {
                    ruler += i128::from(army.strength());
                } else if tag == subject
                    || class != Some(1)
                        && self.diplomacy.subject(tag).is_some_and(|tie| {
                            tie.overlord == overlord
                                && (class.is_none() || self.liberty_power_class(tag) == class)
                        })
                {
                    subjects += i128::from(army.strength());
                }
            }
        }
        self.liberty_desire_from_strength(subject, overlord, subjects, ruler)
    }

    /// 用同一批陆军人数推算该属国的自由渴望（0–100）；其余输入按当前局面读取。
    pub(in crate::world) fn liberty_desire_with_strengths<Tag: Borrow<str> + Ord>(
        &self,
        subject: &str,
        strengths: &SubjectArmyStrengths<Tag>,
    ) -> Option<u8> {
        let overlord = self.diplomacy.subject(subject)?.overlord.as_str();
        let (subjects, ruler) = strengths.get(subject).copied().unwrap_or_default();
        self.liberty_desire_from_strength(subject, overlord, subjects, ruler)
    }

    /// 按属国登记其有效实力组和宗主的陆军人数（含舰上陆军）。
    pub(in crate::world) fn diplomatic_army_strength(&self) -> SubjectArmyStrengths<&str> {
        let mut countries = BTreeMap::<_, i128>::new();
        for army in self.all_armies() {
            *countries.entry(army.country.as_str()).or_default() += i128::from(army.strength());
        }
        self.subject_strengths_from_totals(&countries)
    }

    pub(in crate::world) fn subject_strengths_from_totals<'a, Tag: From<&'a str> + Ord>(
        &'a self,
        countries: &BTreeMap<&str, i128>,
    ) -> SubjectArmyStrengths<Tag> {
        let strength = |tag: &str| countries.get(tag).copied().unwrap_or_default();
        let mut groups = BTreeMap::<_, i128>::new();
        for (subject, tie) in &self.diplomacy.subjects {
            let overlord = tie.overlord.as_str();
            let own = strength(subject);
            *groups.entry((overlord, None)).or_default() += own;
            let class = self.liberty_power_class(subject);
            if !matches!(class, None | Some(0 | 1)) {
                *groups.entry((overlord, class)).or_default() += own;
            }
        }
        self.diplomacy
            .subjects
            .iter()
            .map(|(subject, tie)| {
                let overlord = tie.overlord.as_str();
                let subjects = match self.liberty_power_class(subject) {
                    Some(0) => 0,
                    Some(1) => strength(subject),
                    class => groups[&(overlord, class)],
                };
                (Tag::from(subject.as_str()), (subjects, strength(overlord)))
            })
            .collect()
    }

    fn liberty_power_class(&self, subject: &str) -> Option<i32> {
        self.subject_rules(subject)
            .map(|rules| rules.relative_power_class)
    }

    fn liberty_desire_from_strength(
        &self,
        subject: &str,
        overlord: &str,
        subjects: i128,
        ruler: i128,
    ) -> Option<u8> {
        let tie = self.diplomacy.subject(subject)?;
        let opinion = self.opinion_milli(subject, overlord)?;
        let rules = self.subject_rules(subject);
        let per_dev = rules.map_or_else(
            || {
                self.economy_rules
                    .liberty_desire_per_development
                    .get(&tie.kind)
                    .copied()
                    .unwrap_or_default()
            },
            |rules| rules.liberty_desire_development_ratio,
        );
        let dev_desire = if per_dev == Money::ZERO {
            Money::ZERO
        } else {
            let dev: i128 = self
                .owned_land_provinces(subject)
                .map(|id| i128::from(self.provinces[&id].development.total().unwrap_or_default()))
                .sum();
            let factor =
                self.country_factor(overlord, ModifierKey::LibertyDesireFromSubjectDevelopment);
            Money::from(dev) * per_dev * Money::new(factor, 3)
        };
        let mut direct = crate::ModifierAccumulator::new(ModifierKey::SubjectLibertyDesire);
        if self
            .modifier_sources(ModifierKey::SubjectLibertyDesire)
            .subject
        {
            self.collect_subject_benefits(subject, ModifierKey::SubjectLibertyDesire, &mut direct);
        }
        let upgrade = self.subject_upgrade_liberty_desire(subject)
            + direct.finish().flat_total
            + if tie.officers {
                self.economy_rules.officer_liberty
            } else {
                Money::ZERO
            };
        let mut reduction = self.country_flat(overlord, ModifierKey::ReducedLibertyDesire);
        let continent = |tag: &str| {
            let id = self.country(tag)?.capital?;
            self.script_geography.get(&id)?.continent.as_deref()
        };
        if continent(subject)
            .zip(continent(overlord))
            .is_some_and(|(a, b)| a == b)
        {
            reduction +=
                self.country_flat(overlord, ModifierKey::ReducedLibertyDesireOnSameContinent);
        }
        let base = if let Some(rules) = rules {
            let liberty = &self.diplomacy_rules.liberty;
            let subject_country = self.country(subject)?;
            let ruler_country = self.country(overlord)?;
            let power = match (subjects, ruler) {
                (0, _) => Money::ZERO,
                (_, 0) => liberty.relative_power,
                _ => liberty.relative_power * Money::from(subjects) / Money::from(ruler),
            };
            let opinion_factor = if opinion < 0 {
                liberty.negative_opinion
            } else {
                liberty.positive_opinion
            };
            let opinion_desire = Money::new(i64::from(opinion).abs(), 3) * opinion_factor;
            let ahead = subject_country
                .dip_tech
                .zip(ruler_country.dip_tech)
                .map_or(0, |(a, b)| a.saturating_sub(b));
            let same_dynasty = subject_country
                .monarch
                .as_ref()
                .zip(ruler_country.monarch.as_ref())
                .is_some_and(|(subject, ruler)| {
                    subject.dynasty.is_some() && subject.dynasty == ruler.dynasty
                });
            let mut desire = rules.base_liberty_desire
                + power
                + dev_desire
                + opinion_desire
                + Money::from(ahead) * liberty.diplomatic_technology
                + Money::new(i64::from(ruler_country.war_exhaustion_milli), 3)
                    * liberty.war_exhaustion
                + Money::new(-i64::from(ruler_country.prestige_milli.min(0)), 3)
                    * rules.liberty_desire_negative_prestige
                + upgrade
                - reduction;
            if liberty.diplomatic_reputation != Money::ZERO {
                desire += self.country_flat(overlord, ModifierKey::DiplomaticReputation)
                    * liberty.diplomatic_reputation;
            }
            if same_dynasty {
                desire += rules.liberty_desire_same_dynasty;
            }
            if self.diplomacy.historical_friend(subject, overlord) {
                desire += liberty.historical_friend;
            }
            if self.diplomacy.historical_rival(subject, overlord) {
                desire += liberty.historical_rival;
            }
            if self.diplomacy.annexations.contains_key(subject) {
                desire += liberty.annexation;
            }
            if self.diplomacy.married(subject, overlord) {
                desire += liberty.royal_marriage;
            }
            if rules.uses_tariffs {
                desire += Money::new(i64::from(ruler_country.mercantilism_milli), 3)
                    * liberty.mercantilism;
                if liberty.administrative_efficiency != Money::ZERO {
                    desire += Money::new(
                        self.country_rate(overlord, ModifierKey::AdministrativeEfficiency),
                        1,
                    ) * liberty.administrative_efficiency;
                }
            }
            desire
        } else {
            let power = match (subjects, ruler) {
                (0, _) => 0,
                (_, 0) => 100,
                _ => 100 * subjects / ruler,
            };
            let marriage = i128::from(self.diplomacy_rules.succession.liberty)
                * i128::from(self.diplomacy.married(subject, overlord));
            Money::from(power + marriage - i128::from(opinion) / 4_000) + dev_desire.trunc()
                - reduction.trunc()
                + upgrade
        };
        let base = base + self.country_flat(subject, ModifierKey::LibertyDesire);
        let max = Money::from(100);
        let result =
            (base.clamp(Money::ZERO, max) + Money::from(tie.liberty_delta)).clamp(Money::ZERO, max);
        Some(u8::try_from(result.trunc()).expect("liberty desire is within 0–100"))
    }
}
