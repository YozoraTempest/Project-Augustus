// SPDX-License-Identifier: GPL-3.0-only
use crate::{DirtyDomains as D, GameDate, MonarchPowerKind, TimedTask};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CultureStatus {
    Primary,
    Accepted,
    SameGroup,
    OtherGroup,
}

impl CultureStatus {
    pub fn tax_permille(self) -> i64 {
        match self {
            Self::Primary | Self::Accepted => 0,
            Self::SameGroup => -150,
            Self::OtherGroup => -330,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CultureConversion {
    pub country: String,
    pub target: String,
    pub paid_dip: u32,
    pub task: TimedTask,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CultureError {
    #[error("Requires an owned land province")]
    Ownership,
    #[error("Province is occupied")]
    Occupied,
    #[error("Requires an owner core")]
    Core,
    #[error("Requires the owner's state religion")]
    Religion,
    #[error("No available target culture")]
    Target,
    #[error("Province already has the target culture")]
    SameCulture,
    #[error("Culture conversion is already underway")]
    Active,
    #[error("No culture conversion to cancel")]
    Inactive,
    #[error("Insufficient diplomatic power")]
    Funds,
    #[error("Completion date is outside the supported calendar")]
    Date,
}

impl CultureError {
    pub fn error_code(self) -> &'static str {
        match self {
            Self::Ownership => "culture_ownership",
            Self::Occupied => "culture_occupied",
            Self::Core => "culture_core",
            Self::Religion => "culture_religion",
            Self::Target => "culture_target",
            Self::SameCulture => "culture_same_culture",
            Self::Active => "culture_active",
            Self::Inactive => "culture_inactive",
            Self::Funds => "culture_funds",
            Self::Date => "culture_date",
        }
    }
}

impl super::World {
    pub fn with_culture_groups(mut self, groups: BTreeMap<String, String>) -> Self {
        self.culture_groups = groups.into();
        self
    }

    pub fn culture_status(&self, id: u32) -> Option<CultureStatus> {
        let province = self.province(id)?;
        let country = self.country(province.owner.as_deref()?)?;
        let local = province.culture.as_ref()?;
        let primary = country.primary_culture.as_ref()?;
        Some(if local == primary {
            CultureStatus::Primary
        } else if country.accepted_cultures.contains(local) {
            CultureStatus::Accepted
        } else if self.culture_groups.get(local)? == self.culture_groups.get(primary)? {
            CultureStatus::SameGroup
        } else {
            CultureStatus::OtherGroup
        })
    }

    pub(super) fn culture_tax(&self, id: u32) -> i64 {
        self.culture_status(id)
            .map_or(0, CultureStatus::tax_permille)
    }

    pub fn quote_culture_conversion(
        &self,
        tag: &str,
        id: u32,
        date: GameDate,
    ) -> Result<CultureConversion, CultureError> {
        use CultureError as E;
        let province = self
            .province(id)
            .filter(|p| self.is_active_land(id) && p.owner.as_deref() == Some(tag))
            .ok_or(E::Ownership)?;
        if province.controller.as_deref() != Some(tag) {
            return Err(E::Occupied);
        }
        if !province.cores.contains(tag) {
            return Err(E::Core);
        }
        let country = &self.countries[tag];
        if country.religion.is_none() || country.religion != province.religion {
            return Err(E::Religion);
        }
        if province.culture_conversion.is_some() {
            return Err(E::Active);
        }
        let target = country
            .primary_culture
            .as_ref()
            .filter(|c| self.culture_groups.contains_key(*c))
            .ok_or(E::Target)?;
        let source = province
            .culture
            .as_ref()
            .filter(|c| self.culture_groups.contains_key(*c))
            .ok_or(E::Target)?;
        if source == target {
            return Err(E::SameCulture);
        }
        let development = province.development.total().unwrap().min(30) as u32;
        let paid_dip = (development * 10).max(1);
        if country.monarch_power.dip < paid_dip {
            return Err(E::Funds);
        }
        let task = TimedTask::append(date, None, (development * 300).max(1)).ok_or(E::Date)?;
        Ok(CultureConversion {
            country: tag.into(),
            target: target.clone(),
            paid_dip,
            task,
        })
    }

    pub(crate) fn start_culture_conversion(
        &mut self,
        tag: &str,
        id: u32,
        date: GameDate,
    ) -> Result<(), CultureError> {
        let project = self.quote_culture_conversion(tag, id, date)?;
        self.countries
            .get_mut(tag)
            .unwrap()
            .monarch_power
            .spend(MonarchPowerKind::Dip, project.paid_dip)
            .map_err(|_| CultureError::Funds)?;
        self.provinces.get_mut(&id).unwrap().culture_conversion = Some(project);
        self.culture_conversions.insert(id);
        self.mark_culture_conversion(id, tag);
        Ok(())
    }

    pub(crate) fn cancel_culture_conversion(
        &mut self,
        tag: &str,
        id: u32,
        date: GameDate,
    ) -> Result<(), CultureError> {
        let project = self
            .province(id)
            .and_then(|p| p.culture_conversion.as_ref())
            .filter(|p| p.country == tag)
            .ok_or(CultureError::Inactive)?;
        let progress = project.task.progress(date);
        let refund = (u64::from(project.paid_dip) * u64::from(progress.remaining_days)
            / u64::from(progress.total_days)) as u32;
        self.countries
            .get_mut(tag)
            .unwrap()
            .monarch_power
            .gain(MonarchPowerKind::Dip, refund);
        self.clear_culture_conversion(id, tag);
        Ok(())
    }

    pub(super) fn clear_culture_conversion(&mut self, id: u32, tag: &str) {
        self.provinces.get_mut(&id).unwrap().culture_conversion = None;
        self.culture_conversions.remove(&id);
        self.mark_culture_conversion(id, tag);
    }

    fn mark_culture_conversion(&mut self, id: u32, tag: &str) {
        self.change_log.province(
            D::PROVINCE_ECO | D::MONARCH_PWR | D::MODIFIERS,
            id,
            Some(tag),
        );
    }

    pub(crate) fn advance_culture_conversions(&mut self, date: GameDate) {
        for id in self.culture_conversions.iter().copied().collect::<Vec<_>>() {
            let province = &self.provinces[&id];
            let project = province.culture_conversion.as_ref().unwrap();
            if province.controller.as_deref() != Some(&project.country) {
                self.provinces
                    .get_mut(&id)
                    .unwrap()
                    .culture_conversion
                    .as_mut()
                    .unwrap()
                    .task
                    .defer_one_day();
            } else if project.task.is_complete(date) {
                let CultureConversion {
                    country, target, ..
                } = project.clone();
                self.provinces.get_mut(&id).unwrap().culture = Some(target);
                self.clear_culture_conversion(id, &country);
            }
        }
    }

    pub(super) fn best_culture_conversion(&self, tag: &str, date: GameDate) -> Option<u32> {
        if self.culture_groups.is_empty()
            || self
                .culture_conversions
                .iter()
                .any(|id| self.provinces[id].owner.as_deref() == Some(tag))
        {
            return None;
        }
        self.owned_land_provinces(tag)
            .filter_map(|id| {
                let penalty = self.culture_tax(id);
                if penalty == 0 {
                    return None;
                }
                let tax = self.provinces[&id].development.tax?;
                if tax == 0 {
                    return None;
                }
                let quote = self.quote_culture_conversion(tag, id, date).ok()?;
                Some((penalty * i64::from(tax), quote.paid_dip, id))
            })
            .min()
            .map(|(_, _, id)| id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, CommandError, SavedGame, Simulation, World};

    fn fixture() -> (World, GameDate) {
        let mut world = crate::debug::tests::world();
        for tag in ["AAA", "BBB"] {
            let country = world.country_mut(tag).unwrap();
            country.primary_culture = Some("primary".into());
            country.accepted_cultures.insert("accepted".into());
            country.religion = Some("faith".into());
            country.monarch_power.dip = 250;
        }
        for (id, culture) in [
            (1, "primary"),
            (2, "accepted"),
            (3, "related"),
            (4, "foreign"),
            (5, "primary"),
        ] {
            let province = world.provinces.get_mut(&id).unwrap();
            province.culture = Some(culture.into());
            province.religion = Some("faith".into());
            province.cores.insert(province.owner.clone().unwrap());
        }
        let groups = [
            ("primary", "a"),
            ("accepted", "b"),
            ("related", "a"),
            ("foreign", "b"),
        ];
        (
            world.with_culture_groups(
                groups
                    .into_iter()
                    .map(|(c, g)| (c.into(), g.into()))
                    .collect(),
            ),
            crate::debug::tests::date(),
        )
    }

    #[test]
    fn taxes_and_paid_contract_follow_culture() {
        let (mut world, date) = fixture();
        assert_eq!(world.culture_status(1), Some(CultureStatus::Primary));
        assert_eq!(world.culture_status(2), Some(CultureStatus::Accepted));
        assert_eq!(world.culture_status(3), Some(CultureStatus::SameGroup));
        assert_eq!(world.culture_status(4), Some(CultureStatus::OtherGroup));
        let tax = |id| world.province_monthly_tax(id).unwrap();
        assert_eq!(tax(1), tax(2));
        assert!(tax(2) > tax(3) && tax(3) > tax(4));
        let start = Command::StartCultureConversion {
            country: "AAA".into(),
            province: 4,
        };
        let order = world.quote_culture_conversion("AAA", 4, date).unwrap();
        world.execute(start.clone(), date).unwrap();
        assert_eq!(
            world.execute(start.clone(), date),
            Err(CommandError::Culture(CultureError::Active))
        );
        assert_eq!(world.country("AAA").unwrap().monarch_power.dip, 160);
        let tomorrow = date.checked_add_days(1).unwrap();
        world.set_province_controller(4, "BBB");
        world.advance_culture_conversions(tomorrow);
        assert_eq!(
            world
                .province(4)
                .unwrap()
                .culture_conversion
                .as_ref()
                .unwrap()
                .task
                .progress(tomorrow)
                .elapsed_days,
            0
        );
        assert_eq!(world.cancel_culture_conversion("AAA", 4, tomorrow), Ok(()));
        assert_eq!(
            world.cancel_culture_conversion("AAA", 4, tomorrow),
            Err(CultureError::Inactive)
        );
        assert_eq!(world.country("AAA").unwrap().monarch_power.dip, 250);
        assert_eq!(
            world.execute(start.clone(), tomorrow),
            Err(CultureError::Occupied.into())
        );
        world.set_province_controller(4, "AAA");
        world.execute(start, tomorrow).unwrap();
        world.transfer_debug_province(4, "BBB", false, tomorrow);
        assert!(world.province(4).unwrap().culture_conversion.is_none());
        assert_eq!(
            world.country("AAA").unwrap().monarch_power.dip,
            250 - order.paid_dip
        );
    }

    #[test]
    fn eligibility_and_partial_refund() {
        let (mut world, date) = fixture();
        assert_eq!(
            world.quote_culture_conversion("BBB", 4, date),
            Err(CultureError::Ownership)
        );
        assert_eq!(
            world.quote_culture_conversion("AAA", 1, date),
            Err(CultureError::SameCulture)
        );
        world.provinces.get_mut(&4).unwrap().cores.clear();
        assert_eq!(
            world.quote_culture_conversion("AAA", 4, date),
            Err(CultureError::Core)
        );
        world
            .provinces
            .get_mut(&4)
            .unwrap()
            .cores
            .insert("AAA".into());
        world.provinces.get_mut(&4).unwrap().religion = Some("other".into());
        assert_eq!(
            world.quote_culture_conversion("AAA", 4, date),
            Err(CultureError::Religion)
        );
        world.provinces.get_mut(&4).unwrap().religion = Some("faith".into());
        world.provinces.get_mut(&4).unwrap().culture = Some("unknown".into());
        assert_eq!(
            world.quote_culture_conversion("AAA", 4, date),
            Err(CultureError::Target)
        );
        world.provinces.get_mut(&4).unwrap().culture = Some("foreign".into());
        world.country_mut("AAA").unwrap().monarch_power.dip = 89;
        assert_eq!(
            world.quote_culture_conversion("AAA", 4, date),
            Err(CultureError::Funds)
        );
        world.country_mut("AAA").unwrap().monarch_power.dip = 250;
        world.start_culture_conversion("AAA", 4, date).unwrap();
        world
            .cancel_culture_conversion("AAA", 4, date.checked_add_days(1350).unwrap())
            .unwrap();
        assert_eq!(world.country("AAA").unwrap().monarch_power.dip, 205);
    }

    #[test]
    fn v4_conversion_continues_after_debug_core_removal() {
        use crate::debug::{DebugContext, execute_debug, parse_console_line};
        use crate::{SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope};

        let (mut world, date) = fixture();
        let content = world.clone();
        let mut sim = Simulation::new(date);
        let mut player = Some("AAA".to_owned());
        let mut debug_tainted = false;
        world
            .execute(
                Command::StartCultureConversion {
                    country: "AAA".into(),
                    province: 4,
                },
                date,
            )
            .unwrap();
        let order = world
            .province(4)
            .unwrap()
            .culture_conversion
            .clone()
            .unwrap();
        sim.advance_days(&mut world, 30, player.as_deref());
        let mut context =
            DebugContext::when_enabled(true, &mut world, &mut sim, &mut player, &mut debug_tainted)
                .unwrap();
        execute_debug(&mut context, parse_console_line("rm_core 4 AAA").unwrap()).unwrap();
        assert!(debug_tainted);
        assert!(!world.province(4).unwrap().cores.contains("AAA"));
        assert_eq!(
            world.province(4).unwrap().culture_conversion,
            Some(order.clone())
        );

        let envelope = SaveEnvelope {
            schema_version: SAVE_SCHEMA_VERSION,
            module_id: "synthetic".into(),
            content_root: String::new(),
            opening_date: date,
            debug_tainted,
            game: SavedGame::capture(&world, &sim, "AAA"),
        };
        let bytes = SaveCodec::encode_json(&envelope).unwrap();
        let mut restored = SaveCodec::decode_json(&bytes)
            .unwrap()
            .game
            .restore(&content)
            .unwrap();
        let remaining = order.task.progress(sim.clock().date()).remaining_days;
        sim.advance_days(&mut world, remaining, player.as_deref());
        restored
            .simulation
            .advance_days(&mut restored.world, remaining, player.as_deref());

        let province = world.province(4).unwrap();
        assert!(!province.cores.contains("AAA"));
        assert_eq!(province.culture.as_deref(), Some("primary"));
        assert!(province.culture_conversion.is_none());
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

    #[test]
    fn ordinary_ai_starts_and_restores_conversion() {
        let (mut world, date) = fixture();
        let content = world.clone();
        let mut sim = Simulation::new(date);
        sim.advance_days(&mut world, 40, Some("AAA"));
        let project = world
            .province(3)
            .unwrap()
            .culture_conversion
            .as_ref()
            .unwrap();
        assert_eq!(project.country, "BBB");
        let before = world.province_monthly_tax(3).unwrap();
        let mut restored = SavedGame::capture(&world, &sim, "AAA")
            .restore(&content)
            .unwrap();
        let completes = project.task.completes_on;
        world.advance_culture_conversions(completes);
        restored.world.advance_culture_conversions(completes);
        assert_eq!(world.province(3), restored.world.province(3));
        assert!(world.province_monthly_tax(3).unwrap() > before);
        assert_eq!(world.culture_status(3), Some(CultureStatus::Primary));
    }
}
