// SPDX-License-Identifier: GPL-3.0-only

mod domains;
mod migration;
mod relations;
mod state;
use crate::{DirtyDomains, SaveError, World};
pub(crate) use migration::Move;
pub use state::*;
use std::collections::BTreeMap;

/// 标签按世界索引的规范形式传入。灭国复归或重用动态标签时由分配方递增世代。
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct CountryInstance {
    pub tag: String,
    pub generation: u64,
}

/// Sparse generations. In v21 this is serialized directly as great_powers.generations.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct IdentityHistory {
    generations: BTreeMap<String, u64>,
}

impl World {
    pub fn country_instance(&self, tag: &str) -> CountryInstance {
        CountryInstance {
            tag: tag.into(),
            generation: self.identity.generations.get(tag).copied().unwrap_or(1),
        }
    }

    // Called once per former owner after the entire ownership batch is indexed.
    pub(super) fn retire_landless_country(&mut self, tag: &str) {
        if !self.owned_land.contains_key(tag) {
            if let Some(date) = self.modifier_date.or_else(|| {
                self.military
                    .mercenaries
                    .contracts
                    .values()
                    .find(|c| c.quote.employer.tag == tag)
                    .map(|c| c.quote.task.started_on)
            }) {
                self.terminate_companies(tag, date);
            }
            self.retire_rivalries(tag);
            self.lineage.countries.remove(tag);
            *self.identity.generations.entry(tag.to_owned()).or_insert(1) += 1;
            self.change_log.country(DirtyDomains::IDENTITY, tag);
        }
    }

    pub fn capture_identity(&self) -> IdentityHistory {
        (*self.identity).clone()
    }

    pub fn restore_identity(&mut self, history: IdentityHistory) -> Result<(), SaveError> {
        if history
            .generations
            .iter()
            .any(|(tag, g)| *g < 2 || *g == u64::MAX || self.country(tag).is_none())
        {
            return Err(SaveError::InvalidDomain(
                "game.great_powers.generations".into(),
            ));
        }
        self.identity = history.into();
        Ok(())
    }
}

#[test]
fn identity_survives_extinction_without_great_powers() {
    use crate::{
        Country, Development, GameDate, Province, ProvinceKind,
        world::trade::test_fixtures::military_rules,
    };
    let land = || {
        let mut p = Province::new(ProvinceKind::Land);
        p.owner = Some("AAA".into());
        p.controller = p.owner.clone();
        p.development = Development {
            tax: Some(1),
            production: Some(1),
            manpower: Some(1),
        };
        p
    };
    let mut w = World::new(
        [Country::new("AAA"), Country::new("BBB")],
        [(1, land()), (2, land())].into(),
        1..=2,
        [],
        military_rules(),
        [],
    )
    .unwrap();
    let initial = w.clone();
    w.take_change_log();
    assert!(!w.great_powers_enabled());
    for id in [1, 2] {
        w.provinces.get_mut(&id).unwrap().owner = Some("BBB".into());
        w.reindex_owned_land();
        assert_eq!(w.country_instance("AAA").generation, u64::from(id));
        let change = w.take_change_log();
        assert_eq!(change.domains.contains(DirtyDomains::IDENTITY), id == 2);
        assert!(w.take_change_log().domains.is_empty());
    }
    let date = GameDate::new(1500, 1, 1).unwrap();
    let history = w.capture_great_powers();
    assert_eq!(
        serde_json::to_value(&history).unwrap()["generations"]["AAA"],
        2
    );
    let mut restored = initial;
    let invalid = serde_json::from_str(r#"{"AAA":1}"#).unwrap();
    assert!(restored.restore_identity(invalid).is_err());
    restored.restore_great_powers(date, history).unwrap();
    assert_eq!(restored.capture_identity(), w.capture_identity());
    w.provinces.get_mut(&1).unwrap().owner = Some("AAA".into());
    w.reindex_owned_land();
    w = w.with_great_powers(Default::default(), vec![], date);
    w.refresh_great_powers(date);
    let history = w.capture_great_powers();
    w.restore_great_powers(date, history).unwrap();
    assert_eq!(w.revolution_instance("AAA").generation, 2);
    assert_eq!(
        w.great_powers.standings.score("AAA").unwrap().country,
        w.country_instance("AAA")
    );
    w.provinces.get_mut(&1).unwrap().owner = Some("BBB".into());
    w.reindex_owned_land();
    w.refresh_great_powers(date);
    assert_eq!(w.country_instance("AAA").generation, 3);
}

#[cfg(test)]
mod tests;
