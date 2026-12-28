// SPDX-License-Identifier: GPL-3.0-only

use super::{
    HistoryGate, ProvinceHistory, history_autonomy_delta, history_day_to_game_date, text_value,
};
use crate::{Defines, Error, content::ContentFile, encoding::Utf8OrWindows1252, script};
use augustus_core::{
    GameDate, MAX_AUTONOMY_MILLI, Province, ProvinceKind, World, script::ProvinceGeography,
};
use jomini::{
    common::Date,
    text::{ObjectReader, ValueReader},
};
use std::collections::{BTreeMap, BTreeSet};

type Object<'data, 'tokens> = ObjectReader<'data, 'tokens, Utf8OrWindows1252>;
type Value<'data, 'tokens> = ValueReader<'data, 'tokens, Utf8OrWindows1252>;

#[derive(Debug, PartialEq, Eq)]
pub(in crate::world) enum Effect {
    Select(Selection, Vec<Effect>),
    If(Condition, Vec<Effect>),
    Claim(String, bool),
    Discover(String),
    Autonomy(i32),
    Truce(String),
    Opinion {
        who: String,
        id: String,
        months: Option<u32>,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub(in crate::world) enum Selection {
    Root,
    Province(u32),
    Geography(String, Condition),
    Every { owned: bool, limit: Condition },
}

#[derive(Debug, PartialEq, Eq)]
pub(in crate::world) enum Condition {
    All(Vec<Self>),
    Any(Vec<Self>),
    Not(Box<Self>),
    Dlc(String),
    Province(u32),
    Geography(String, String),
    OwnedBy(String),
    Unknown,
}

pub(in crate::world) type Records = BTreeMap<String, Vec<(Option<Date>, Effect)>>;

fn object<'data, 'tokens>(
    file: &ContentFile,
    value: &Value<'data, 'tokens>,
) -> Result<Object<'data, 'tokens>, Error> {
    value
        .read_object()
        .map_err(|e| Error::invalid(&file.path, e.to_string()))
}

fn condition(file: &ContentFile, node: &Object<'_, '_>, any: bool) -> Result<Condition, Error> {
    let mut children = Vec::new();
    for (key, op, value) in node.fields() {
        let key = key.read_str();
        if script::equal(file, op, &key).is_err() {
            children.push(Condition::Unknown);
            continue;
        }
        let child = match key.as_ref() {
            "AND" | "and" => condition(file, &object(file, &value)?, false)?,
            "OR" | "or" => condition(file, &object(file, &value)?, true)?,
            "NOT" | "not" => {
                Condition::Not(Box::new(condition(file, &object(file, &value)?, false)?))
            }
            "has_dlc" => Condition::Dlc(text_value(file, &value, &key)?),
            "province_id" => text_value(file, &value, &key)?
                .parse()
                .map_or(Condition::Unknown, Condition::Province),
            "area" | "region" | "superregion" | "continent" => {
                Condition::Geography(key.to_string(), text_value(file, &value, &key)?)
            }
            "owned_by" => Condition::OwnedBy(text_value(file, &value, &key)?),
            _ => Condition::Unknown,
        };
        children.push(child);
    }
    Ok(if any {
        Condition::Any(children)
    } else {
        Condition::All(children)
    })
}

fn limit(file: &ContentFile, node: &Object<'_, '_>) -> Result<Condition, Error> {
    for (key, op, value) in node.fields() {
        if key.read_str() == "limit" {
            script::equal(file, op, "limit")?;
            return condition(file, &object(file, &value)?, false);
        }
    }
    Ok(Condition::All(Vec::new()))
}

/// 从国家历史块读取作用域效果，保留块内顺序。
pub(super) fn read(
    file: &ContentFile,
    block: &Object<'_, '_>,
    province_scope: bool,
) -> Result<Vec<Effect>, Error> {
    let mut effects = Vec::new();
    for (key, op, value) in block.fields() {
        let key = key.read_str();
        let effect = match key.as_ref() {
            "limit" => continue,
            "add_claim" | "remove_claim" if province_scope => {
                Effect::Claim(text_value(file, &value, &key)?, key == "add_claim")
            }
            "discover_province" if !province_scope => {
                Effect::Discover(text_value(file, &value, &key)?)
            }
            "add_truce_with" if !province_scope => Effect::Truce(text_value(file, &value, &key)?),
            "add_local_autonomy" if province_scope => {
                Effect::Autonomy(history_autonomy_delta(file, &value)?)
            }
            "add_opinion" if !province_scope => {
                let (mut who, mut id, mut months) = (None, None, None);
                for (field, op, value) in object(file, &value)?.fields() {
                    let field = field.read_str();
                    match field.as_ref() {
                        "who" => who = Some(text_value(file, &value, &field)?),
                        "modifier" => id = Some(text_value(file, &value, &field)?),
                        "months" => {
                            let raw = text_value(file, &value, &field)?;
                            months = Some(raw.parse().map_err(|_| {
                                Error::invalid(&file.path, "add_opinion months must be nonnegative")
                            })?);
                        }
                        _ => continue,
                    }
                    script::equal(file, op, &field)?;
                }
                let (Some(who), Some(id)) = (who, id) else {
                    continue;
                };
                Effect::Opinion { who, id, months }
            }
            "if" => {
                let body = object(file, &value)?;
                let effects = read(file, &body, province_scope)?;
                if effects.is_empty() {
                    continue;
                }
                Effect::If(limit(file, &body)?, effects)
            }
            _ => {
                let scope = match key.as_ref() {
                    "ROOT" | "root" if province_scope => Selection::Root,
                    "every_province" | "every_owned_province" => {
                        let body = object(file, &value)?;
                        let children = read(file, &body, true)?;
                        if !children.is_empty() {
                            script::equal(file, op, &key)?;
                            let selection = Selection::Every {
                                owned: key == "every_owned_province",
                                limit: limit(file, &body)?,
                            };
                            effects.push(Effect::Select(selection, children));
                        }
                        continue;
                    }
                    _ if let Ok(id) = key.parse() => Selection::Province(id),
                    _ => {
                        if key.contains('.') {
                            continue;
                        }
                        let Ok(body) = value.read_object() else {
                            continue;
                        };
                        let children = read(file, &body, true)?;
                        if !children.is_empty() {
                            script::equal(file, op, &key)?;
                            effects.push(Effect::Select(
                                Selection::Geography(key.to_string(), limit(file, &body)?),
                                children,
                            ));
                        }
                        continue;
                    }
                };
                let enters_province = !matches!(scope, Selection::Root);
                let effects = read(file, &object(file, &value)?, enters_province)?;
                if effects.is_empty() {
                    continue;
                }
                Effect::Select(scope, effects)
            }
        };
        script::equal(file, op, &key)?;
        effects.push(effect);
    }
    Ok(effects)
}

#[derive(Debug, Default)]
pub(in crate::world) struct ProvinceWrites {
    pub(super) owners: Vec<(Option<Date>, Option<String>)>,
    pub(super) initial_autonomy: u32,
    pub(super) autonomy: Vec<(Option<Date>, AutonomyWrite)>,
    pub(super) claims: BTreeMap<String, Option<Date>>,
}

#[derive(Debug)]
pub(super) enum AutonomyWrite {
    Set(u32),
    Add(i32),
}

impl AutonomyWrite {
    pub(super) fn apply(&self, current: u32) -> u32 {
        match self {
            Self::Set(value) => *value,
            Self::Add(delta) => current
                .saturating_add_signed(*delta)
                .min(MAX_AUTONOMY_MILLI),
        }
    }
}

#[derive(Default)]
pub(in crate::world) struct Relations {
    pub(in crate::world) truces: Vec<(String, String, GameDate)>,
    opinions: Vec<HistoricalOpinion>,
}

struct HistoricalOpinion {
    observer: String,
    target: String,
    id: String,
    applied: GameDate,
    months: Option<u32>,
}

impl Relations {
    /// 在好感定义装入世界后按历史生效日装配开局好感。
    pub(in crate::world) fn install_opinions(self, world: &mut World, opening: GameDate) {
        for opinion in self.opinions {
            world.add_named_opinion(
                &opinion.observer,
                &opinion.target,
                &opinion.id,
                opinion.applied,
                opening,
                opinion.months,
            );
        }
    }
}

struct Replay<'a> {
    provinces: &'a mut BTreeMap<u32, Province>,
    history: &'a mut ProvinceHistory,
    geography: &'a BTreeMap<u32, ProvinceGeography>,
    dlcs: &'a BTreeSet<String>,
    relations: Relations,
    changed_autonomy: BTreeSet<u32>,
    opening: GameDate,
    truce_months: u32,
}

#[derive(Clone, Copy)]
struct Scope<'a> {
    root: &'a str,
    province: Option<u32>,
    previous_province: Option<u32>,
    date: Option<Date>,
    applied: GameDate,
}

impl Scope<'_> {
    fn enter(self, province: Option<u32>) -> Self {
        Self {
            province,
            previous_province: self.province,
            ..self
        }
    }
}

fn location<'a>(geo: &'a ProvinceGeography, kind: &str) -> Option<&'a str> {
    match kind {
        "area" => &geo.area,
        "region" => &geo.region,
        "superregion" => &geo.superregion,
        "continent" => &geo.continent,
        _ => return None,
    }
    .as_deref()
}

impl Replay<'_> {
    fn owner(&self, scope: Scope<'_>) -> Option<&str> {
        let id = scope.province?;
        let date = scope.date.unwrap_or_else(|| {
            Date::from_ymd(
                scope.applied.year(),
                scope.applied.month(),
                scope.applied.day(),
            )
        });
        self.history
            .writes
            .get(&id)?
            .owners
            .iter()
            .rev()
            .find(|(change, _)| change.is_none_or(|change| change <= date))?
            .1
            .as_deref()
    }

    fn matches(&self, condition: &Condition, scope: Scope<'_>) -> HistoryGate {
        match condition {
            Condition::All(children) => children.iter().fold(HistoryGate::True, |gate, child| {
                gate.and(self.matches(child, scope))
            }),
            Condition::Any(children) => children.iter().fold(HistoryGate::False, |gate, child| {
                gate.or(self.matches(child, scope))
            }),
            Condition::Not(child) => self.matches(child, scope).negate(),
            Condition::Dlc(id) => HistoryGate::from_bool(self.dlcs.contains(id)),
            Condition::Province(id) => HistoryGate::from_bool(scope.province == Some(*id)),
            Condition::Geography(kind, name) => HistoryGate::from_bool(
                scope
                    .province
                    .and_then(|id| self.geography.get(&id))
                    .and_then(|geo| location(geo, kind))
                    == Some(name.as_str()),
            ),
            Condition::OwnedBy(tag) => HistoryGate::from_bool(
                self.owner(scope)
                    == Some(if tag.eq_ignore_ascii_case("ROOT") {
                        scope.root
                    } else {
                        tag
                    }),
            ),
            Condition::Unknown => HistoryGate::Unknown,
        }
    }

    fn run(&mut self, effect: &Effect, scope: Scope<'_>) {
        match effect {
            Effect::If(gate, effects) => {
                if self.matches(gate, scope) == HistoryGate::True {
                    for effect in effects {
                        self.run(effect, scope);
                    }
                }
            }
            Effect::Select(selection, effects) => {
                let mut ids = Vec::new();
                match selection {
                    Selection::Root => ids.push(None),
                    Selection::Province(id) if self.geography.contains_key(id) => {
                        ids.push(Some(*id))
                    }
                    Selection::Province(_) => {}
                    Selection::Geography(name, gate) => {
                        ids.extend(self.geography.iter().filter_map(|(&id, geo)| {
                            let matches =
                                [&geo.area, &geo.region, &geo.superregion, &geo.continent]
                                    .into_iter()
                                    .any(|key| key.as_deref() == Some(name.as_str()));
                            (matches
                                && self.matches(gate, scope.enter(Some(id))) == HistoryGate::True)
                                .then_some(Some(id))
                        }))
                    }
                    Selection::Every { owned, limit } => {
                        ids.extend(self.geography.keys().filter_map(|&id| {
                            let scope = scope.enter(Some(id));
                            (!*owned || self.owner(scope) == Some(scope.root))
                                .then_some(())
                                .filter(|_| self.matches(limit, scope) == HistoryGate::True)
                                .map(|()| Some(id))
                        }))
                    }
                }
                for id in ids {
                    for effect in effects {
                        self.run(effect, scope.enter(id));
                    }
                }
            }
            Effect::Claim(tag, add) => {
                let Some(id) = scope.province else { return };
                if self.provinces[&id].kind != ProvinceKind::Land {
                    return;
                }
                let tag = if tag.eq_ignore_ascii_case("ROOT") {
                    scope.root
                } else {
                    tag
                };
                if self
                    .history
                    .writes
                    .get(&id)
                    .and_then(|writes| writes.claims.get(tag))
                    .is_some_and(|date| *date > scope.date)
                {
                    return;
                }
                let claims = self.history.claims.entry(id).or_default();
                if *add {
                    claims.insert(tag.into());
                } else {
                    claims.remove(tag);
                }
            }
            Effect::Discover(value) => {
                let id = if value.eq_ignore_ascii_case("PREV") {
                    scope.previous_province
                } else {
                    value.parse().ok()
                };
                if let Some(id) = id.filter(|id| self.geography.contains_key(id)) {
                    self.history
                        .discoveries
                        .entry(scope.root.into())
                        .or_default()
                        .push(id);
                }
            }
            Effect::Autonomy(delta) => {
                let Some(id) = scope.province else { return };
                let province = &self.provinces[&id];
                if province.kind == ProvinceKind::Land {
                    let writes = self
                        .history
                        .writes
                        .entry(id)
                        .or_insert_with(|| ProvinceWrites {
                            initial_autonomy: province.local_autonomy_milli,
                            ..Default::default()
                        });
                    writes
                        .autonomy
                        .push((scope.date, AutonomyWrite::Add(*delta)));
                    self.changed_autonomy.insert(id);
                }
            }
            Effect::Truce(other) => {
                if let Some(until) = scope.applied.checked_add_months(self.truce_months)
                    && until > self.opening
                {
                    self.relations
                        .truces
                        .push((scope.root.into(), other.clone(), until));
                }
            }
            Effect::Opinion { who, id, months } => {
                self.relations.opinions.push(HistoricalOpinion {
                    observer: scope.root.into(),
                    target: who.clone(),
                    id: id.clone(),
                    applied: scope.applied,
                    months: *months,
                })
            }
        }
    }
}

/// 回放国家对其他国家及地图省份的开局效果，后续由世界合并停战和好感。
#[allow(clippy::too_many_arguments)]
pub(in crate::world) fn apply(
    records: Records,
    geography: &BTreeMap<u32, ProvinceGeography>,
    provinces: &mut BTreeMap<u32, Province>,
    history: &mut ProvinceHistory,
    dlcs: &BTreeSet<String>,
    defines: &Defines,
    start: GameDate,
    opening: GameDate,
) -> Result<Relations, Error> {
    if records.is_empty() {
        return Ok(Relations::default());
    }
    let truce_months = defines
        .u32("NDiplomacy", "TRUCE_YEARS")?
        .unwrap_or(5)
        .saturating_mul(12);
    let mut replay = Replay {
        provinces,
        history,
        geography,
        dlcs,
        relations: Relations::default(),
        changed_autonomy: BTreeSet::new(),
        opening,
        truce_months,
    };
    let mut events: Vec<_> = records
        .iter()
        .flat_map(|(tag, effects)| {
            effects
                .iter()
                .map(move |(date, effect)| (*date, tag.as_str(), effect))
        })
        .collect();
    events.sort_by_key(|(date, _, _)| *date);
    for (date, root, effect) in events {
        let applied = date
            .map(history_day_to_game_date)
            .transpose()?
            .unwrap_or(start);
        replay.run(
            effect,
            Scope {
                root,
                province: None,
                previous_province: None,
                date,
                applied,
            },
        );
    }
    for id in replay.changed_autonomy {
        let writes = replay
            .history
            .writes
            .get_mut(&id)
            .expect("province autonomy writes");
        // 稳定排序使同日省份声明先于国家作用域效果。
        writes.autonomy.sort_by_key(|(date, _)| *date);
        let autonomy = writes
            .autonomy
            .iter()
            .fold(writes.initial_autonomy, |current, (_, write)| {
                write.apply(current)
            });
        replay
            .provinces
            .get_mut(&id)
            .expect("mapped province")
            .local_autonomy_milli = autonomy;
    }
    Ok(replay.relations)
}
