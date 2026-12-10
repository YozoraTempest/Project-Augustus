// SPDX-License-Identifier: GPL-3.0-only

//! 按原版权重及当前省份状态预览未指定殖民者时的商品分布。

use std::{
    collections::{BTreeMap, BTreeSet},
    io::ErrorKind,
    path::Path,
};

use augustus_core::{Money, ProvinceKind};
use jomini::{
    Windows1252Encoding,
    text::{ObjectReader, Operator, ValueReader},
};

use super::{OpeningWorld, prices};
use crate::{
    Error,
    content::{ContentFile, ContentRoot},
    map::ProvinceMap,
    script,
};

type Object<'a, 'b> = ObjectReader<'a, 'b, Windows1252Encoding>;
type Value<'a, 'b> = ValueReader<'a, 'b, Windows1252Encoding>;
type Groups = BTreeMap<String, BTreeSet<u32>>;

#[derive(Debug, Default)]
pub(super) struct Catalog {
    pub(super) frames: BTreeMap<String, u32>,
    pub(super) rules: BTreeMap<String, Rule>,
    climate: Groups,
    continents: Groups,
    contacts: BTreeMap<u32, Vec<u32>>,
    religion_groups: BTreeMap<String, String>,
}

impl Catalog {
    pub(super) fn load(content: &ContentRoot, map: &ProvinceMap) -> Result<Self, Error> {
        let mut catalog = prices::goods(content)?;
        if catalog.rules.is_empty() {
            return Ok(catalog);
        }
        let file = content.read("map/default.map")?;
        let tape = script::parse(&file)?;
        for (key, op, value) in tape.windows1252_reader().fields() {
            let groups = match key.read_str().as_ref() {
                "climate" => &mut catalog.climate,
                "continent" => &mut catalog.continents,
                _ => continue,
            };
            script::equal(&file, op, &key.read_str())?;
            let path = Path::new("map").join(script::content_path(&value, &file)?);
            *groups = load_groups(content, &path)?;
        }
        for &(a, b) in map.contacts() {
            catalog.contacts.entry(a).or_default().push(b);
            catalog.contacts.entry(b).or_default().push(a);
        }
        catalog.religion_groups = religion_groups(content)?;
        Ok(catalog)
    }

    pub(super) fn chances(&self, world: &OpeningWorld, id: u32) -> Vec<(&str, f64)> {
        let Some(province) = world.state().province(id) else {
            return Vec::new();
        };
        if province.kind != ProvinceKind::Land || province.owner.is_some() {
            return Vec::new();
        }
        let (terrain, area, region) = world.province_landscape(id);
        let contacts = self
            .contacts
            .get(&id)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let mut coastal = false;
        let mut land_contact = false;
        for neighbor in contacts {
            match world.state().province(*neighbor).map(|p| p.kind) {
                Some(ProvinceKind::Sea) => coastal = true,
                Some(ProvinceKind::Land | ProvinceKind::Wasteland) => land_contact = true,
                _ => (),
            }
        }
        let facts = Facts {
            id,
            terrain,
            area,
            region,
            religion_group: province
                .religion
                .as_ref()
                .and_then(|r| self.religion_groups.get(r))
                .map(String::as_str),
            development: province.development.total(),
            native_size: world
                .colony_history(id)
                .and_then(|h| h.native_size)
                .unwrap_or_default(),
            coastal,
            island: coastal && !land_contact,
            contacts,
            catalog: self,
        };
        // 原版先将参与抽取的权重截为整数，再按总权重换算百分比。
        let mut weights: Vec<_> = self
            .rules
            .iter()
            .filter_map(|(id, rule)| {
                let weight = f64::try_from(rule.weight(&facts).trunc()).ok()?;
                (weight > 0.0).then_some((id.as_str(), weight))
            })
            .collect();
        weights.sort_by(|a, b| b.1.total_cmp(&a.1));
        let total: f64 = weights.iter().map(|(_, w)| *w).sum();
        for (_, weight) in &mut weights {
            *weight = *weight * 100.0 / total;
        }
        weights
    }
}

fn load_groups(content: &ContentRoot, path: &Path) -> Result<Groups, Error> {
    let file = content.read(path)?;
    let tape = script::parse(&file)?;
    let mut groups = Groups::new();
    for (key, _, value) in tape.windows1252_reader().fields() {
        if value.read_array().is_ok() {
            groups.insert(
                key.read_string(),
                script::province_list(&value, &file)?.into_iter().collect(),
            );
        }
    }
    Ok(groups)
}

fn religion_groups(content: &ContentRoot) -> Result<BTreeMap<String, String>, Error> {
    let files = match content.text_files("common/religions") {
        Ok(files) => files,
        Err(Error::Read { source, .. }) if source.kind() == ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error),
    };
    let mut groups = BTreeMap::new();
    for path in files {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (group, _, value) in tape.windows1252_reader().fields() {
            let Ok(body) = value.read_object() else {
                continue;
            };
            for (religion, _, value) in body.fields() {
                if let Ok(body) = value.read_object()
                    && body.fields().any(|(key, _, _)| key.read_str() == "icon")
                {
                    groups.insert(religion.read_string(), group.read_string());
                }
            }
        }
    }
    Ok(groups)
}

struct Facts<'a> {
    id: u32,
    terrain: Option<&'a str>,
    area: Option<&'a str>,
    region: Option<&'a str>,
    religion_group: Option<&'a str>,
    development: Option<u64>,
    native_size: u32,
    coastal: bool,
    island: bool,
    contacts: &'a [u32],
    catalog: &'a Catalog,
}

#[derive(Debug)]
pub(super) struct Rule {
    factor: Money,
    modifiers: Vec<(Money, Vec<Condition>)>,
}

impl Rule {
    pub(super) fn read(file: &ContentFile, value: &Value) -> Result<Self, Error> {
        let object = read_object(file, value)?;
        let mut modifiers = Vec::new();
        for (key, op, value) in object.fields() {
            if key.read_str() == "modifier" {
                script::equal(file, op, "modifier")?;
                let body = read_object(file, &value)?;
                modifiers.push((read_factor(file, &body)?, conditions(&body)));
            }
        }
        Ok(Self {
            factor: read_factor(file, &object)?,
            modifiers,
        })
    }

    fn weight(&self, facts: &Facts) -> Money {
        let mut weight = self.factor;
        for (factor, conditions) in &self.modifiers {
            let matches = combine(conditions, facts, true);
            // 未知条件不提供加成；由未知条件决定是否禁止的商品不参与分配。
            if matches != Some(false) && *factor == Money::ZERO {
                return Money::ZERO;
            }
            if matches == Some(true) {
                weight *= *factor;
            }
        }
        weight
    }
}

fn read_object<'a, 'b>(file: &ContentFile, value: &Value<'a, 'b>) -> Result<Object<'a, 'b>, Error> {
    value
        .read_object()
        .map_err(|e| Error::invalid(&file.path, e.to_string()))
}

fn read_factor(file: &ContentFile, body: &Object) -> Result<Money, Error> {
    let Some((_, op, value)) = body.fields().find(|(key, _, _)| key.read_str() == "factor") else {
        return Err(Error::invalid(
            &file.path,
            "trade-good chance is missing its factor",
        ));
    };
    script::equal(file, op, "factor")?;
    value
        .read_str()
        .ok()
        .and_then(|s| s.parse::<Money>().ok())
        .filter(|n| *n >= Money::ZERO)
        .ok_or_else(|| Error::invalid(&file.path, "invalid trade-good chance factor"))
}

#[derive(Debug)]
enum Condition {
    All(Vec<Condition>),
    Any(Vec<Condition>),
    None(Vec<Condition>),
    Neighbor(Vec<Condition>),
    AbsentScope,
    Field(String, Operator, String),
    Unknown,
}

fn conditions(body: &Object) -> Vec<Condition> {
    body.fields()
        .filter_map(|(key, op, value)| {
            let key = key.read_string();
            let op = op.unwrap_or(Operator::Equal);
            let node = match key.as_str() {
                "factor" => return None,
                // 无主省份的预览不指定殖民者，两个国家作用域都为空。
                "FROM" | "owner" => Condition::AbsentScope,
                "AND" | "OR" | "NOT" | "NOR" | "any_neighbor_province" => {
                    if let Ok(nested) = value.read_object() {
                        let children = conditions(&nested);
                        match key.as_str() {
                            "AND" => Condition::All(children),
                            "OR" => Condition::Any(children),
                            "NOT" | "NOR" => Condition::None(children),
                            _ => Condition::Neighbor(children),
                        }
                    } else {
                        Condition::Unknown
                    }
                }
                _ => match value.read_string() {
                    Ok(value) => Condition::Field(key, op, value),
                    Err(_) => Condition::Unknown,
                },
            };
            Some(node)
        })
        .collect()
}

fn combine(conditions: &[Condition], facts: &Facts, all: bool) -> Option<bool> {
    let mut unknown = false;
    for condition in conditions {
        match condition.matches(facts) {
            Some(value) if value != all => return Some(!all),
            None => unknown = true,
            _ => (),
        }
    }
    (!unknown).then_some(all)
}

impl Condition {
    fn matches(&self, facts: &Facts) -> Option<bool> {
        match self {
            Self::All(children) => combine(children, facts, true),
            Self::Any(children) => combine(children, facts, false),
            Self::None(children) => combine(children, facts, false).map(|b| !b),
            Self::AbsentScope => Some(false),
            Self::Neighbor(children) => {
                // 原版盐的邻省条件只比较省份编号，包括湖泊。
                if let [Self::Field(key, op, value)] = children.as_slice()
                    && key == "province_id"
                {
                    let expected = value.parse().ok()?;
                    return Some(
                        facts
                            .contacts
                            .iter()
                            .any(|id| compare(u64::from(*id), *op, expected, false) == Some(true)),
                    );
                }
                None
            }
            Self::Field(key, op, value) => facts.test(key, *op, value),
            Self::Unknown => None,
        }
    }
}

impl Facts<'_> {
    fn test(&self, key: &str, op: Operator, value: &str) -> Option<bool> {
        match key {
            "province_id" => return compare(u64::from(self.id), op, value.parse().ok()?, false),
            "native_size" => {
                return compare(u64::from(self.native_size), op, value.parse().ok()?, true);
            }
            "development_discounting_tribal" => {
                return compare(self.development?, op, value.parse().ok()?, true);
            }
            _ => (),
        }
        let in_group =
            |groups: &Groups| groups.get(value).is_some_and(|ids| ids.contains(&self.id));
        let expected = Some(value);
        let equal = match key {
            "area" => self.area? == value,
            "region" => self.region? == value,
            "continent" => in_group(&self.catalog.continents),
            "has_terrain" => self.terrain? == value,
            "has_climate" | "has_winter" => in_group(&self.catalog.climate),
            "religion_group" => self.religion_group == expected,
            "has_port" => yes_no(value)? == self.coastal,
            "island" | "is_island" => yes_no(value)? == self.island,
            "is_random_new_world" => !yes_no(value)?,
            "normal_or_historical_nations" => yes_no(value)?,
            "holy_order" => false,
            _ => return None,
        };
        match op {
            Operator::Equal | Operator::Exact => Some(equal),
            Operator::NotEqual => Some(!equal),
            _ => None,
        }
    }
}

fn yes_no(value: &str) -> Option<bool> {
    match value {
        "yes" => Some(true),
        "no" => Some(false),
        _ => None,
    }
}

fn compare(actual: u64, op: Operator, expected: u64, minimum: bool) -> Option<bool> {
    Some(match op {
        Operator::Equal if minimum => actual >= expected,
        Operator::Equal | Operator::Exact => actual == expected,
        Operator::NotEqual => actual != expected,
        Operator::LessThan => actual < expected,
        Operator::LessThanEqual => actual <= expected,
        Operator::GreaterThan => actual > expected,
        Operator::GreaterThanEqual => actual >= expected,
        Operator::Exists => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "需要本机 EU4 目录，设置 AUGUSTUS_EU4_DIR"]
    fn vanilla_colonial_trade_goods_match_the_delta_and_siberia() {
        let root = std::env::var("AUGUSTUS_EU4_DIR").expect("设置 AUGUSTUS_EU4_DIR");
        let world = OpeningWorld::load(root).expect("EU4 开局");
        let delta = world.colonial_trade_good_chances(2803);
        let siberia = world.colonial_trade_good_chances(1039);
        eprintln!("Orinoco Delta: {delta:?}\nVerkhoyansk: {siberia:?}");
        let displayed: Vec<_> = delta
            .iter()
            .map(|(good, chance)| (*good, (chance * 10.0).floor() as u32))
            .collect();
        assert_eq!(
            displayed,
            [
                ("sugar", 300),
                ("tropical_wood", 203),
                ("coffee", 178),
                ("fish", 162),
                ("salt", 81),
                ("gems", 56),
                ("grain", 16)
            ]
        );
        assert!(siberia.iter().any(|(good, _)| *good == "fur"));
        assert!(
            !siberia
                .iter()
                .any(|(good, _)| matches!(*good, "coal" | "fish" | "coffee" | "sugar"))
        );
        assert_eq!(
            world.colony_history(1039).unwrap().latent_trade_goods,
            ["coal"]
        );
        assert_eq!(world.loaded_text("coal"), Some("Coal"));
        for chances in [delta, siberia] {
            assert!((chances.iter().map(|(_, chance)| chance).sum::<f64>() - 100.0).abs() < 1e-9);
        }
    }
}
