// SPDX-License-Identifier: GPL-3.0-only

use super::World;
use crate::{
    CommandError, DirtyDomains as D, GameDate, ModifierAccumulator, ModifierEntry, ModifierKey,
    ModifierScope, ModifierSource, ModifierValue, MonarchPowerKind, Money, RandomStream, SaveError,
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
    pub culture: String,
    pub religion: String,
    pub age_at_start: Option<u32>,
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
    origins: BTreeMap<String, Vec<Origin>>,
    pub(super) countries: Names,
    pub(super) cultures: Names,
    ages: std::ops::RangeInclusive<u32>,
    cutoff: u32,
    duration: u32,
    female_chance: u32,
    promotion_months: Option<Money>,
}

type Names = BTreeMap<String, [Vec<String>; 3]>;

#[derive(Clone, Debug, Serialize)]
struct Origin {
    location: u32,
    culture: String,
    religion: String,
    primary: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Slot {
    // Scripted candidates use descending IDs, keeping historical and generated IDs stable.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    scripted: Vec<HistoricalAdvisor>,
    hired: Option<u32>,
    #[serde(default)]
    promotions: u32,
    // 清退留下的空缺在下月补齐，解雇在任顾问不占用这批名额。
    vacancies: Option<(GameDate, u32)>,
    // 编号由开局内容决定。离职人员不能再次出现在候选中。
    retired: BTreeSet<u32>,
}

impl Slot {
    fn vacancies_in(&self, date: GameDate) -> u32 {
        self.vacancies
            .filter(|(day, _)| (day.year(), day.month()) == (date.year(), date.month()))
            .map_or(0, |(_, count)| count)
    }

    fn dismiss(&mut self, id: u32) {
        self.hired = None;
        self.promotions = 0;
        self.retired.insert(id);
    }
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
    /// 内容未声明任何可用名池时留空。
    pub name: Option<String>,
    pub age: u32,
    pub location: u32,
    pub culture: String,
    pub religion: String,
    pub modifiers: BTreeMap<ModifierKey, ModifierValue>,
    pub skill: u32,
    pub monthly: Money,
    pub hiring: Money,
    pub employed: bool,
    pub can_hire: bool,
    pub retirement_enabled: bool,
    pub can_retire: bool,
    pub promotion_cost: Option<Money>,
    pub promoted_monthly: Option<Money>,
    pub accepted_culture: bool,
    pub can_promote: bool,
}

fn index(power: MonarchPowerKind) -> usize {
    match power {
        MonarchPowerKind::Adm => 0,
        MonarchPowerKind::Dip => 1,
        MonarchPowerKind::Mil => 2,
    }
}

struct AdvisorRow<'a> {
    catalog: &'a Catalog,
    person: Person<'a>,
    power: MonarchPowerKind,
    age: u32,
    employed: bool,
    occupied: bool,
    revision: u64,
    capacity: u32,
}

struct Person<'a> {
    id: u32,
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
            id,
            kind: &h.kind,
            skill: h.skill,
            historical: Some(h),
        })
    }
}
fn years_since(from: GameDate, date: GameDate) -> u32 {
    from.days_until(date).max(0) as u32 / 365
}

impl Catalog {
    pub(super) fn modifier_keys(&self) -> impl Iterator<Item = ModifierKey> + '_ {
        // 历史与脚本顾问也可使用不参与随机生成的类型。
        self.rules
            .types
            .values()
            .flat_map(|def| def.modifiers.keys().copied())
    }

    fn seed(&self, tag: &str, i: usize) -> u64 {
        let day = self.rules.opening;
        let date = (day.year() as u64) << 16 | (day.month() as u64) << 8 | day.day() as u64;
        tag.bytes().fold(date * 3 + i as u64, |n, b| {
            n.wrapping_mul(256) + u64::from(b)
        })
    }

    fn origin_rng(&self, tag: &str, i: usize, id: u32) -> RandomStream {
        RandomStream::seeded(self.seed(tag, i) ^ u64::from(id).rotate_left(17))
    }

    fn history(&self, tag: &str, i: usize) -> &[HistoricalAdvisor] {
        self.history.get(tag).map_or(&[], |rows| &rows[i])
    }

    // 低 15 位记录世代，覆盖 GameDate 的全部年份；每个位置独立换代。
    fn candidate(&self, tag: &str, i: usize, position: u32, date: GameDate) -> Option<(u32, u32)> {
        let history = self.history(tag, i);
        if let Some(h) = history.get(position as usize) {
            return Some((
                position,
                h.age_at_start
                    .unwrap_or(self.cutoff)
                    .saturating_add(years_since(h.from, date)),
            ));
        }
        let offset = history.len() as u32;
        let ordinal = position - offset;
        let mut rng = RandomStream::seeded(self.seed(tag, i) ^ (u64::from(ordinal) << 32));
        let span = self.ages.end() - self.ages.start() + 1;
        let elapsed = years_since(self.rules.opening, date) + rng.next_bounded(span.into()) as u32;
        // 项目补位规则：在最高初始年龄之后保留最低任期，再由新一代接替。
        let period = span + self.duration;
        let id = ordinal
            .checked_mul(1 << 15)?
            .checked_add(elapsed / period)?
            .checked_add(offset)?;
        Some((id, self.ages.start() + elapsed % period))
    }

    fn position(&self, tag: &str, i: usize, id: u32) -> u32 {
        let offset = self.history(tag, i).len() as u32;
        if id < offset {
            id
        } else {
            offset + ((id - offset) >> 15)
        }
    }

    fn person(&self, tag: &str, i: usize, id: u32) -> Option<Person<'_>> {
        let records = self.history(tag, i);
        if let Some(h) = records.get(id as usize) {
            return Some(Person {
                id,
                kind: &h.kind,
                skill: h.skill,
                historical: Some(h),
            });
        }
        let serial = id - records.len() as u32;
        let types = &self.generated[i];
        if types.is_empty() {
            return None;
        }
        let mut rng = RandomStream::seeded(self.seed(tag, i) ^ (u64::from(serial & 0x7fff) << 48));
        let start = rng.next_bounded(types.len() as u64) as usize;
        let ordinal = (serial >> 15) as usize;
        let junior = rng.next_bounded(types.len().min(2) as u64) as usize;
        let skill = if ordinal == junior {
            1
        } else {
            RandomStream::seeded(self.seed(tag, i) ^ (u64::from(serial) << 32))
                .next_bounded(self.rules.max_skill.min(3).into()) as u32
                + 1
        };
        Some(Person {
            id,
            kind: &types[(start + ordinal) % types.len()],
            skill,
            historical: None,
        })
    }

    fn name(
        &self,
        tag: &str,
        culture: &str,
        primary: bool,
        rng: &mut RandomStream,
    ) -> Option<String> {
        let local = self.cultures.get(culture);
        let country = self.countries.get(tag);
        let mut pick = |index: usize| {
            let sources = if primary && index == 2 {
                [country, local]
            } else {
                [local, country]
            };
            sources.into_iter().flatten().find_map(|pool| {
                let list = &pool[index];
                (!list.is_empty())
                    .then(|| list[rng.next_bounded(list.len() as u64) as usize].as_str())
            })
        };
        let first = pick(0);
        let last = pick(2);
        let female = pick(1);
        let first = if rng.next_bounded(100) < u64::from(self.female_chance) {
            female.or(first)
        } else {
            first
        };
        match (first, last) {
            (Some(a), Some(b)) => Some(format!("{a} {b}")),
            _ => first.or(last).map(str::to_owned),
        }
    }

    fn monthly(&self, p: &Person<'_>, date: GameDate, factor: Money) -> Money {
        let r = &self.rules;
        let years = (date.year() - r.start_year).max(0);
        let discount = if p.historical.is_some_and(|h| h.discounted) {
            r.discount
        } else {
            Money::ONE
        };
        (Money::from(p.skill)
            * Money::from(p.skill)
            * r.base
            * (Money::ONE + r.yearly * Money::from(years))
            * factor
            * discount)
            .max(Money::ZERO)
            .round_dp(6)
    }

    fn hiring(&self, monthly: Money, age: u32) -> Money {
        let elapsed = age.saturating_sub(self.cutoff).min(30);
        (monthly * (Money::from(16) - Money::new(i64::from(elapsed), 1) * Money::from(2)))
            .round_dp(6)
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
            origins: BTreeMap::new(),
            countries: Names::new(),
            cultures: Names::new(),
            ages: 30..=30,
            cutoff: 30,
            duration: 30,
            female_chance: 0,
            promotion_months: None,
        };
        for (tag, owner) in self.country_entries() {
            for location in self.owned_land_provinces(tag) {
                let province = self.province(location).unwrap();
                catalog
                    .origins
                    .entry(owner.tag().into())
                    .or_default()
                    .push(Origin {
                        location,
                        primary: province.culture.is_none()
                            || province.culture == owner.primary_culture,
                        culture: province
                            .culture
                            .as_ref()
                            .or(owner.primary_culture.as_ref())
                            .cloned()
                            .unwrap_or_default(),
                        religion: province
                            .religion
                            .as_ref()
                            .or(owner.religion.as_ref())
                            .cloned()
                            .unwrap_or_default(),
                    });
            }
        }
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
        self.modifier_keys.sources.take();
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
    /// 在 with_advisors 后装入年龄、任期与女性概率，返回装配后的世界。
    /// 两张名表均按男名、女名、姓氏排列，文化缺项由国别补齐。
    pub fn with_advisor_generation(
        mut self,
        ages: std::ops::RangeInclusive<u16>,
        cutoff: u32,
        duration: u16,
        female_chance: u32,
        countries: Names,
        cultures: Names,
    ) -> Self {
        if let Some(catalog) = self.advisors.catalog.as_mut() {
            let c = std::sync::Arc::make_mut(catalog);
            c.ages = u32::from(*ages.start())..=u32::from(*ages.end().max(ages.start()));
            c.cutoff = cutoff;
            c.duration = duration.into();
            c.female_chance = female_chance;
            c.countries = countries;
            c.cultures = cultures;
        }
        self
    }

    /// 将脚本中的薪俸月数装入顾问目录，返回更新后的世界。缺项或负值时关闭晋升。
    pub fn with_advisor_promotion(mut self, months: Option<Money>) -> Self {
        if let Some(catalog) = self.advisors.catalog.as_mut() {
            std::sync::Arc::make_mut(catalog).promotion_months =
                months.filter(|m| *m >= Money::ZERO);
        }
        self
    }

    fn advisor_origin<'a>(
        &'a self,
        tag: &str,
        p: &Person<'a>,
        rng: &mut RandomStream,
    ) -> (u32, &'a str, &'a str, bool) {
        if let Some(h) = p.historical {
            return (h.location, &h.culture, &h.religion, false);
        }
        if let Some(origins) = self.advisors.catalog.as_ref().unwrap().origins.get(tag) {
            let origin = &origins[rng.next_bounded(origins.len() as u64) as usize];
            return (
                origin.location,
                &origin.culture,
                &origin.religion,
                origin.primary,
            );
        }
        let location = self.owned_land_provinces(tag).next().unwrap();
        let province = &self.provinces[&location];
        (
            location,
            province.culture.as_deref().unwrap_or_default(),
            province.religion.as_deref().unwrap_or_default(),
            province.culture == self.countries[tag].primary_culture,
        )
    }

    fn advisor_factor(&self, tag: &str, culture: &str, religion: &str) -> Money {
        let mut rate = self.country_factor(tag, ModifierKey::AdvisorCost);
        let country = &self.countries[tag];
        if let Some(ruler) = &country.monarch {
            if !religion.is_empty() && ruler.religion.as_deref() == Some(religion) {
                rate += self.country_factor(tag, ModifierKey::SameReligionAdvisorCost) - 1000;
            }
            if !culture.is_empty() && ruler.culture.as_deref() == Some(culture) {
                rate += self.country_factor(tag, ModifierKey::SameCultureAdvisorCost) - 1000;
            }
        }
        Money::new(rate.max(100), 3)
    }

    /// 顾问姓名可能来自本地名字池，不能用姓名是否为空区分历史人物与生成候选。
    pub fn is_generated_advisor(&self, quote: &AdvisorQuote) -> bool {
        quote.id < (1 << 31)
            && self.advisors.catalog.as_deref().is_some_and(|catalog| {
                catalog
                    .person(&quote.country, index(quote.power), quote.id)
                    .is_some_and(|person| person.historical.is_none())
            })
    }

    /// Ordered upper bound for positive employed-advisor requirements.
    /// A slot may be expired or invalid, so callers must still run the trigger.
    pub(crate) fn hired_advisor_tags(&self) -> impl Iterator<Item = &str> {
        self.advisors
            .accounts
            .countries
            .iter()
            .filter(|(_, slots)| slots.iter().any(|slot| slot.hired.is_some()))
            .map(|(tag, _)| tag.as_str())
    }

    /// Script triggers only need the roster. Prices, generated names and modifier
    /// maps are built exclusively for a quote, after the same slot selection.
    pub(crate) fn has_advisor(
        &self,
        tag: &str,
        date: GameDate,
        kind: &str,
        employed: bool,
        skill: u32,
    ) -> Option<bool> {
        let mut found = false;
        self.visit_advisors(tag, date, |row| {
            found |=
                (!employed || row.employed) && row.person.kind == kind && row.person.skill >= skill;
        })?;
        Some(found)
    }

    fn visit_advisors(
        &self,
        tag: &str,
        date: GameDate,
        mut visit: impl FnMut(AdvisorRow<'_>),
    ) -> Option<()> {
        if self.shadow_target.is_some() || !self.is_playable_country(tag) {
            return None;
        }
        let Some(c) = self.advisors.catalog.as_deref() else {
            return Some(());
        };
        let capacity = u32::try_from(
            self.country_flat(tag, ModifierKey::AdvisorPool)
                .max(Money::ZERO)
                .trunc(),
        )
        .ok()?;
        let empty = Default::default();
        let slots = self.advisors.accounts.countries.get(tag).unwrap_or(&empty);
        for (i, power) in TECHNOLOGY_BRANCHES.into_iter().enumerate() {
            let slot = &slots[i];
            let occupied = slot.hired.is_some();
            let revision = slot.retired.len() as u64 * (u64::from(c.rules.max_skill) + 1)
                + u64::from(occupied)
                + u64::from(slot.promotions);
            let mut remaining = capacity
                .saturating_sub(u32::from(occupied))
                .saturating_sub(slot.vacancies_in(date));
            let hired_position = slot.hired.map(|id| {
                if id >= 1 << 31 {
                    id
                } else {
                    c.position(tag, i, id)
                }
            });
            for position in hired_position
                .into_iter()
                .chain(
                    (0..slot.scripted.len())
                        .rev()
                        .map(|n| SCRIPTED_FIRST - n as u32)
                        .filter(|id| Some(*id) != hired_position),
                )
                .chain((0..(1 << 31)).filter(|id| Some(*id) != hired_position))
            {
                let (id, age) = if position >= 1 << 31 {
                    let h = slot.scripted.get((SCRIPTED_FIRST - position) as usize)?;
                    (
                        position,
                        h.age_at_start.unwrap_or(c.cutoff) + years_since(h.from, date),
                    )
                } else {
                    c.candidate(tag, i, position, date)?
                };
                let employed = slot.hired == Some(id);

                if !employed && remaining == 0 {
                    break;
                }
                if slot.retired.contains(&id) {
                    continue;
                }
                let Some(mut p) = slot.person(c, tag, i, id) else {
                    break;
                };
                if p.historical.is_some_and(|h| date >= h.until) {
                    continue;
                }
                if employed {
                    p.skill += slot.promotions;
                }
                visit(AdvisorRow {
                    catalog: c,
                    person: p,
                    power,
                    age,
                    employed,
                    occupied,
                    revision,
                    capacity,
                });
                if !employed {
                    remaining -= 1;
                }
            }
        }
        Some(())
    }

    pub(crate) fn advisor_quotes(&self, tag: &str, date: GameDate) -> Option<Vec<AdvisorQuote>> {
        let mut out = Vec::new();
        let country = self.country(tag)?;
        let cash = country.finances.treasury();
        let dlcs = &self.script_catalog.enabled_dlcs;
        let retirement = dlcs.contains("The Cossacks");
        self.visit_advisors(tag, date, |row| {
            let AdvisorRow {
                catalog: c,
                person: p,
                power,
                age,
                employed,
                occupied,
                revision,
                capacity,
            } = row;
            let id = p.id;
            let i = index(power);
            let promotion = c
                .promotion_months
                .filter(|_| dlcs.contains("Cradle of Civilization"));
            let mut rng = c.origin_rng(tag, i, id);
            let (location, culture, religion, primary) = self.advisor_origin(tag, &p, &mut rng);
            let factor = self.advisor_factor(tag, culture, religion);
            let monthly = c.monthly(&p, date, factor);
            let hiring = c.hiring(monthly, age);
            let name = if let Some(h) = p.historical {
                Some(h.name.clone())
            } else {
                c.name(tag, culture, primary, &mut rng)
            };
            let accepted_culture = country.primary_culture.as_deref() == Some(culture)
                || country.accepted_cultures.contains(culture);
            let promotion_cost = promotion
                .filter(|_| employed)
                .map(|months| (monthly * months).round_dp(6));
            let promoted_monthly =
                (promotion_cost.is_some() && p.skill < c.rules.max_skill).then(|| {
                    c.monthly(
                        &Person {
                            skill: p.skill + 1,
                            ..p
                        },
                        date,
                        factor,
                    )
                });
            out.push(AdvisorQuote {
                country: tag.to_owned(),
                date,
                power,
                id,
                revision,
                capacity,
                kind: p.kind.to_owned(),
                name,
                age,
                location,
                culture: culture.into(),
                religion: religion.into(),
                modifiers: c.rules.types[p.kind].modifiers.clone(),
                skill: p.skill,
                monthly,
                hiring,
                employed,
                can_hire: !occupied && cash >= hiring,
                retirement_enabled: !employed && retirement,
                can_retire: !employed && retirement && cash >= hiring,
                promotion_cost,
                promoted_monthly,
                accepted_culture,
                can_promote: accepted_culture
                    && promoted_monthly.is_some()
                    && promotion_cost.is_some_and(|cost| cash >= cost),
            });
        })?;
        Some(out)
    }

    pub(crate) fn change_advisor(
        &mut self,
        tag: &str,
        date: GameDate,
        q: AdvisorQuote,
        hire: bool,
    ) -> Result<(), CommandError> {
        if q.employed == hire || (hire && !q.can_hire) {
            return Err(CommandError::Unavailable);
        }
        let cost = if hire { q.hiring } else { Money::ZERO };
        let slot = self.commit_advisor_quote(tag, date, &q, cost)?;
        if hire {
            slot.hired = Some(q.id);
        } else {
            slot.dismiss(q.id);
        }
        Ok(())
    }

    pub(crate) fn remove_advisor_candidate(
        &mut self,
        tag: &str,
        date: GameDate,
        q: AdvisorQuote,
    ) -> Result<(), CommandError> {
        if !q.can_retire {
            return Err(CommandError::Unavailable);
        }
        let slot = self.commit_advisor_quote(tag, date, &q, q.hiring)?;
        slot.retired.insert(q.id);
        slot.vacancies = Some((date, slot.vacancies_in(date) + 1));
        Ok(())
    }

    pub(crate) fn promote_advisor(
        &mut self,
        tag: &str,
        date: GameDate,
        q: AdvisorQuote,
    ) -> Result<(), CommandError> {
        let cost = q
            .promotion_cost
            .filter(|_| q.can_promote)
            .ok_or(CommandError::Unavailable)?;
        self.commit_advisor_quote(tag, date, &q, cost)?.promotions += 1;
        Ok(())
    }

    fn commit_advisor_quote(
        &mut self,
        tag: &str,
        date: GameDate,
        q: &AdvisorQuote,
        cost: Money,
    ) -> Result<&mut Slot, CommandError> {
        if !self
            .advisor_quotes(tag, date)
            .is_some_and(|quotes| quotes.contains(q))
        {
            return Err(CommandError::Unavailable);
        }
        self.country_mut(tag).unwrap().finances.spend(cost);
        self.advisor_changed(tag);
        let slots = self
            .advisors
            .accounts
            .countries
            .entry(tag.into())
            .or_default();
        Ok(&mut slots[index(q.power)])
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
        let Some(c) = self.advisors.catalog.as_deref() else {
            return;
        };
        if (date.month(), date.day()) == (c.rules.opening.month(), c.rules.opening.day()) {
            for (tag, slots) in &self.advisors.accounts.countries {
                for (i, s) in slots.iter().enumerate() {
                    if let Some(id) = s.hired
                        && id < (1 << 31)
                        && c.candidate(tag, i, c.position(tag, i, id), date)
                            .is_some_and(|(next, _)| next != id)
                    {
                        today.push((tag.clone(), i, id));
                    }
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
                slot.dismiss(id);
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
            .filter_map(move |(i, s)| {
                let mut p = s.person(c?, tag, i, s.hired?)?;
                p.skill += s.promotions;
                Some((i, p))
            })
    }

    pub(super) fn advisor_salary(&self, tag: &str) -> Money {
        if !self.advisors.accounts.countries.contains_key(tag) {
            return Money::ZERO;
        }
        self.staff(tag)
            .map(|(i, p)| {
                let c = self.advisors.catalog.as_ref().unwrap();
                let mut rng = c.origin_rng(tag, i, p.id);
                let (_, culture, religion, _) = self.advisor_origin(tag, &p, &mut rng);
                c.monthly(
                    &p,
                    self.government_eval_date(),
                    self.advisor_factor(tag, culture, religion),
                )
            })
            .sum()
    }

    pub(super) fn employed_advisor_levels<'a>(
        &'a self,
        tag: &'a str,
        date: GameDate,
    ) -> impl Iterator<Item = (&'a str, u32)> + 'a {
        self.staff(tag)
            .filter(move |(_, p)| p.historical.is_none_or(|h| date < h.until))
            .map(|(_, p)| (p.kind, p.skill))
    }
    pub(super) fn foreign_advisor_growth<'a>(
        &'a self,
        tag: &'a str,
        date: GameDate,
    ) -> impl Iterator<Item = (&'a str, Option<i64>)> + 'a {
        self.staff(tag).filter_map(move |(slot, p)| {
            let amount = self.script_catalog.modernization_advisors.get(p.kind)?;
            if p.historical.is_some_and(|h| date >= h.until) {
                return None;
            }
            let primary =
                self.script_culture_group(self.country(tag)?.primary_culture.as_deref()?)?;
            let mut rng = self.advisors.catalog.as_ref()?.origin_rng(tag, slot, p.id);
            let (_, culture, _, _) = self.advisor_origin(tag, &p, &mut rng);
            (self.script_culture_group(culture)? != primary)
                .then(|| (p.kind, amount.checked_mul(p.skill.into())))
        })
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
        accounts: AdvisorAccounts,
        date: GameDate,
    ) -> Result<(), SaveError> {
        self.advisors.catalog.clone_from(&opening.advisors.catalog);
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
                if s.promotions > 0
                    && (s.hired.is_none()
                        || c.promotion_months.is_none()
                        || !self
                            .script_catalog
                            .enabled_dlcs
                            .contains("Cradle of Civilization"))
                {
                    return Err(SaveError::InvalidScript);
                }
                if s.vacancies.is_some_and(|(day, count)| {
                    day < c.rules.opening
                        || day > date
                        || count == 0
                        || count as usize > s.retired.len()
                        || !self.script_catalog.enabled_dlcs.contains("The Cossacks")
                }) {
                    return Err(SaveError::InvalidScript);
                }
                for id in s.retired.iter().copied().chain(s.hired) {
                    if id == u32::MAX {
                        return Err(SaveError::InvalidScript);
                    }
                    let p = s.person(c, tag, i, id).ok_or(SaveError::InvalidScript)?;
                    let (current, _) = if id >= (1 << 31) {
                        (id, 0)
                    } else {
                        c.candidate(tag, i, c.position(tag, i, id), date)
                            .ok_or(SaveError::InvalidScript)?
                    };
                    if current < id {
                        return Err(SaveError::InvalidScript);
                    }
                    if s.hired == Some(id)
                        && (s.retired.contains(&id)
                            || current != id
                            || s.promotions > c.rules.max_skill - p.skill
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
