// SPDX-License-Identifier: GPL-3.0-only

use super::World;
use crate::{
    CommandError, DirtyDomains as D, GameDate, ModifierAccumulator, ModifierEntry, ModifierKey,
    ModifierScope, ModifierSource, ModifierValue, MonarchPowerKind, Money, SaveError,
    TECHNOLOGY_BRANCHES,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Serialize)]
pub struct AdvisorType {
    pub power: MonarchPowerKind,
    pub generate: bool,
    pub modifiers: BTreeMap<ModifierKey, ModifierValue>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistoricalAdvisor {
    pub kind: String,
    pub name: String,
    pub skill: u32,
    pub location: u32,
    pub from: GameDate,
    pub until: GameDate,
    pub discounted: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct AdvisorRules {
    pub opening: GameDate,
    pub start_year: i16,
    pub base: Money,
    pub yearly: Money,
    pub discount: Money,
    pub max_skill: u32,
    pub types: BTreeMap<String, AdvisorType>,
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct Catalog {
    #[serde(skip)]
    expirations: BTreeMap<GameDate, Vec<(String, usize, u32)>>,
    rules: AdvisorRules,
    history: BTreeMap<String, [Vec<HistoricalAdvisor>; 3]>,
    generated: [Vec<String>; 3],
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Slot {
    // Scripted candidates use descending IDs, keeping historical and generated IDs stable.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    scripted: Vec<HistoricalAdvisor>,
    hired: Option<u32>,
    // 编号由开局内容决定。离职人员不能再次出现在候选中。
    retired: BTreeSet<u32>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct AdvisorAccounts {
    #[serde(deserialize_with = "crate::unique_map::deserialize")]
    countries: BTreeMap<String, [Slot; 3]>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Advisors {
    pub(super) catalog: Option<std::sync::Arc<Catalog>>,
    pub(super) accounts: super::Shared<AdvisorAccounts>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdvisorQuote {
    pub country: String,
    pub date: GameDate,
    pub power: MonarchPowerKind,
    /// 仅在同一开局、国家和点数类别内唯一。
    pub id: u32,
    pub revision: u64,
    /// 该类别的总名额，包含在任者。
    pub capacity: u32,
    pub kind: String,
    /// 只有历史记录带姓名，按规则补位的候选不借用历史姓名。
    pub name: Option<String>,
    pub skill: u32,
    pub monthly: Money,
    pub hiring: Money,
    pub employed: bool,
    pub can_hire: bool,
}

fn index(power: MonarchPowerKind) -> usize {
    match power {
        MonarchPowerKind::Adm => 0,
        MonarchPowerKind::Dip => 1,
        MonarchPowerKind::Mil => 2,
    }
}

struct Person<'a> {
    kind: &'a str,
    skill: u32,
    historical: Option<&'a HistoricalAdvisor>,
}

const SCRIPTED_FIRST: u32 = u32::MAX - 1;
impl Slot {
    fn person<'a>(&'a self, c: &'a Catalog, tag: &str, i: usize, id: u32) -> Option<Person<'a>> {
        if id < (1 << 31) {
            return c.person(tag, i, id);
        }
        let h = self
            .scripted
            .get(SCRIPTED_FIRST.checked_sub(id)? as usize)?;
        Some(Person {
            kind: &h.kind,
            skill: h.skill,
            historical: Some(h),
        })
    }
}
impl Catalog {
    fn person(&self, tag: &str, i: usize, id: u32) -> Option<Person<'_>> {
        let records = self
            .history
            .get(tag)
            .map_or(&[][..], |rows| rows[i].as_slice());
        if let Some(h) = records.get(id as usize) {
            return Some(Person {
                kind: &h.kind,
                skill: h.skill,
                historical: Some(h),
            });
        }
        let ordinal = id as usize - records.len();
        let types = &self.generated[i];
        if types.is_empty() {
            return None;
        }
        // 补位按稳定类别顺序轮换，避免查询消耗模拟随机流。
        let skill = 1 + (ordinal % self.rules.max_skill.min(3) as usize) as u32;
        Some(Person {
            kind: &types[ordinal % types.len()],
            skill,
            historical: None,
        })
    }

    fn price(&self, p: &Person<'_>, date: GameDate, factor: Money) -> (Money, Money) {
        let r = &self.rules;
        let years = (date.year() - r.start_year).max(0);
        let discount = if p.historical.is_some_and(|h| h.discounted) {
            r.discount
        } else {
            Money::ONE
        };
        let monthly = (Money::from(p.skill)
            * Money::from(p.skill)
            * r.base
            * (Money::ONE + r.yearly * Money::from(years))
            * factor
            * discount)
            .max(Money::ZERO)
            .round_dp(6);
        // 缺出生日期时按首次可用时三十岁估龄，签约倍率从十六个月降至十个月。
        let since = p.historical.map_or(r.opening, |h| h.from);
        let elapsed = (date.year() - since.year()).clamp(0, 30);
        (
            monthly,
            (monthly * (Money::from(16) - Money::new(i64::from(elapsed), 1) * Money::from(2)))
                .round_dp(6),
        )
    }
}

impl World {
    /// 仅在开局装配时按当日省主归档，后续领土变化不会搬迁已归属的人员。
    pub fn with_advisors(mut self, rules: AdvisorRules, records: Vec<HistoricalAdvisor>) -> Self {
        let mut catalog = Catalog {
            rules,
            history: BTreeMap::new(),
            expirations: BTreeMap::new(),
            generated: Default::default(),
        };
        let r = &catalog.rules;
        for (kind, def) in &r.types {
            if def.generate && r.max_skill > 0 {
                catalog.generated[index(def.power)].push(kind.clone());
            }
        }
        for h in records {
            if h.from <= r.opening
                && r.opening < h.until
                && (1..=r.max_skill).contains(&h.skill)
                && let Some(def) = r.types.get(&h.kind)
                && let Some(owner) = self.province_owner(h.location)
            {
                let i = index(def.power);
                let slot = &mut catalog.history.entry(owner.tag().to_owned()).or_default()[i];
                catalog.expirations.entry(h.until).or_default().push((
                    owner.tag().to_owned(),
                    i,
                    slot.len() as u32,
                ));
                slot.push(h);
            }
        }
        self.advisors.catalog = Some(catalog.into());
        self
    }

    pub(crate) fn define_script_advisor(&mut self, tag: &str, record: HistoricalAdvisor) -> bool {
        let Some(c) = self.advisors.catalog.as_ref() else {
            return false;
        };
        let Some(def) = c.rules.types.get(&record.kind) else {
            return false;
        };
        if !(1..=c.rules.max_skill).contains(&record.skill)
            || self.province(record.location).is_none()
        {
            return false;
        }
        let slot = &mut self
            .advisors
            .accounts
            .countries
            .entry(tag.to_owned())
            .or_default()[index(def.power)];
        slot.scripted.push(record);
        self.advisor_changed(tag);
        true
    }
    fn advisor_factor(&self, tag: &str, person: &Person<'_>) -> Money {
        let mut rate = self.country_factor(tag, ModifierKey::AdvisorCost);
        // Generated candidates are local. Historical candidates use their recruiting province.
        if let Some(country) = self.country(tag)
            && let Some(origin) = person
                .historical
                .map(|h| h.location)
                .or(country.capital)
                .and_then(|id| self.province(id))
        {
            if origin.religion.is_some() && origin.religion == country.religion {
                rate += self.country_factor(tag, ModifierKey::SameReligionAdvisorCost) - 1000;
            }
            if origin.culture.is_some() && origin.culture == country.primary_culture {
                rate += self.country_factor(tag, ModifierKey::SameCultureAdvisorCost) - 1000;
            }
        }
        Money::new(rate.max(100), 3)
    }

    pub(crate) fn advisor_quotes(&self, tag: &str, date: GameDate) -> Option<Vec<AdvisorQuote>> {
        if self.shadow_target.is_some() || !self.is_playable_country(tag) {
            return None;
        }
        let mut out = Vec::new();
        let Some(c) = self.advisors.catalog.as_deref() else {
            return Some(out);
        };
        let capacity = u32::try_from(
            self.country_flat(tag, ModifierKey::AdvisorPool)
                .max(Money::ZERO)
                .trunc(),
        )
        .ok()?;
        let cash = self.country(tag)?.finances.treasury();
        let empty = Default::default();
        let slots = self.advisors.accounts.countries.get(tag).unwrap_or(&empty);
        for (i, power) in TECHNOLOGY_BRANCHES.into_iter().enumerate() {
            let slot = &slots[i];
            let occupied = slot.hired.is_some();
            let revision = slot.retired.len() as u64 * 2 + u64::from(occupied);
            let mut remaining = capacity.saturating_sub(u32::from(occupied));
            for id in slot
                .hired
                .into_iter()
                .chain(
                    (0..slot.scripted.len())
                        .rev()
                        .map(|n| SCRIPTED_FIRST - n as u32)
                        .filter(|id| Some(*id) != slot.hired),
                )
                .chain((0..(1 << 31)).filter(|id| Some(*id) != slot.hired))
            {
                let employed = slot.hired == Some(id);

                if !employed && remaining == 0 {
                    break;
                }
                if slot.retired.contains(&id) {
                    continue;
                }
                let Some(p) = slot.person(c, tag, i, id) else {
                    break;
                };
                if p.historical.is_some_and(|h| date >= h.until) {
                    continue;
                }
                let (monthly, hiring) = c.price(&p, date, self.advisor_factor(tag, &p));
                out.push(AdvisorQuote {
                    country: tag.to_owned(),
                    date,
                    power,
                    id,
                    revision,
                    capacity,
                    kind: p.kind.to_owned(),
                    name: p.historical.map(|h| h.name.clone()),
                    skill: p.skill,
                    monthly,
                    hiring,
                    employed,
                    can_hire: !occupied && cash >= hiring,
                });
                if !employed {
                    remaining -= 1;
                }
            }
        }
        Some(out)
    }

    pub(crate) fn change_advisor(
        &mut self,
        tag: &str,
        date: GameDate,
        q: AdvisorQuote,
        hire: bool,
    ) -> Result<(), CommandError> {
        if q.employed == hire
            || (hire && !q.can_hire)
            || !self
                .advisor_quotes(tag, date)
                .is_some_and(|quotes| quotes.contains(&q))
        {
            return Err(CommandError::Unavailable);
        }
        if hire {
            self.country_mut(tag).unwrap().finances.spend(q.hiring);
        }
        let slot = &mut self
            .advisors
            .accounts
            .countries
            .entry(tag.into())
            .or_default()[index(q.power)];
        if hire {
            slot.hired = Some(q.id);
        } else {
            slot.hired = None;
            slot.retired.insert(q.id);
        }
        self.advisor_changed(tag);
        Ok(())
    }

    fn advisor_changed(&mut self, tag: &str) {
        self.change_log.country(
            D::MODIFIERS
                | D::MONARCH_PWR
                | D::TREASURY
                | D::CELESTIAL
                | D::MILITARY
                | D::TRADE
                | D::REBELS
                | D::PROVINCE_ECO
                | D::SCRIPT,
            tag,
        );
    }

    pub(crate) fn expire_advisors(&mut self, date: GameDate) {
        let mut today = self
            .advisors
            .catalog
            .as_ref()
            .and_then(|c| c.expirations.get(&date))
            .cloned()
            .unwrap_or_default();
        for (tag, slots) in &self.advisors.accounts.countries {
            for (i, slot) in slots.iter().enumerate() {
                if let Some(id) = slot.hired
                    && let Some(n) = SCRIPTED_FIRST.checked_sub(id)
                    && slot
                        .scripted
                        .get(n as usize)
                        .is_some_and(|h| h.until <= date)
                {
                    today.push((tag.clone(), i, id));
                }
            }
        }
        for (tag, i, id) in today {
            if self
                .advisors
                .accounts
                .countries
                .get(&tag)
                .is_some_and(|slots| slots[i].hired == Some(id))
            {
                let slot = &mut self.advisors.accounts.countries.get_mut(&tag).unwrap()[i];
                slot.hired = None;
                slot.retired.insert(id);
                self.advisor_changed(&tag);
            }
        }
    }

    fn staff<'a>(&'a self, tag: &'a str) -> impl Iterator<Item = (usize, Person<'a>)> + 'a {
        let c = self.advisors.catalog.as_deref();
        self.advisors
            .accounts
            .countries
            .get(tag)
            .filter(|_| self.is_playable_country(tag))
            .into_iter()
            .flatten()
            .enumerate()
            .filter_map(move |(i, s)| Some((i, s.person(c?, tag, i, s.hired?)?)))
    }

    pub(super) fn advisor_salary(&self, tag: &str) -> Money {
        if !self.advisors.accounts.countries.contains_key(tag) {
            return Money::ZERO;
        }
        self.staff(tag)
            .map(|(_, p)| {
                self.advisors
                    .catalog
                    .as_ref()
                    .unwrap()
                    .price(
                        &p,
                        self.government_eval_date(),
                        self.advisor_factor(tag, &p),
                    )
                    .0
            })
            .sum()
    }

    pub(super) fn advisor_skills(&self, tag: &str, date: GameDate) -> [u32; 3] {
        let mut skills = [0; 3];
        for (i, p) in self.staff(tag) {
            if p.historical.is_none_or(|h| date < h.until) {
                skills[i] = p.skill;
            }
        }
        skills
    }

    pub(super) fn collect_advisor_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        out: &mut ModifierAccumulator,
    ) {
        for (_, p) in self.staff(tag) {
            let def = &self.advisors.catalog.as_ref().unwrap().rules.types[p.kind];
            if let Some(&value) = def.modifiers.get(&key) {
                out.push(ModifierEntry {
                    scope: ModifierScope::Country,
                    source: ModifierSource::Advisor { id: p.kind.into() },
                    value,
                });
            }
        }
    }

    pub(crate) fn capture_advisors(&self) -> Option<AdvisorAccounts> {
        self.shadow_target
            .is_none()
            .then(|| (*self.advisors.accounts).clone())
    }

    pub(super) fn restore_advisors(
        &mut self,
        opening: &World,
        saved: Option<AdvisorAccounts>,
        date: GameDate,
    ) -> Result<(), SaveError> {
        self.advisors.catalog.clone_from(&opening.advisors.catalog);
        let accounts = saved.unwrap_or_default();
        for (tag, slots) in &accounts.countries {
            let c = self
                .advisors
                .catalog
                .as_deref()
                .ok_or(SaveError::InvalidScript)?;
            if self.country(tag).is_none() || tag == crate::REBEL_TAG {
                return Err(SaveError::InvalidScript);
            }
            for (i, s) in slots.iter().enumerate() {
                if s.scripted.iter().any(|h| {
                    !c.rules
                        .types
                        .get(&h.kind)
                        .is_some_and(|d| index(d.power) == i)
                        || !(1..=c.rules.max_skill).contains(&h.skill)
                        || h.from > date
                        || h.until <= h.from
                        || self.province(h.location).is_none()
                }) {
                    return Err(SaveError::InvalidScript);
                }
                for id in s.retired.iter().copied().chain(s.hired) {
                    if id == u32::MAX {
                        return Err(SaveError::InvalidScript);
                    }
                    let p = s.person(c, tag, i, id).ok_or(SaveError::InvalidScript)?;
                    if s.hired == Some(id)
                        && (s.retired.contains(&id)
                            || p.historical.is_some_and(|h| date >= h.until))
                    {
                        return Err(SaveError::InvalidScript);
                    }
                }
            }
        }
        self.advisors.accounts = accounts.into();
        Ok(())
    }
}

impl World {
    pub(super) fn migrate_advisors(&mut self, m: &crate::identity::Move) {
        m.account(&mut self.advisors.accounts.countries);
    }
}
