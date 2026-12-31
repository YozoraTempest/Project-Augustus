// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeSet;

use crate::colony::ColonialRegionDef;
use crate::events::{EventKind, EventSink, emit};
use crate::script::{Evaluator, ScopeContext};
use crate::{
    Country, CourtPerson, DirtyDomains as D, DynamicCountryKind, DynamicCountryMeta, GameDate,
    ManpowerPool, Money, SubjectKind, World,
};

fn governor(overlord: &str, tag: &str, date: GameDate) -> CourtPerson {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in overlord
        .bytes()
        .chain(tag.bytes())
        .chain(date.to_string().bytes())
    {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let skill = |shift: u32| ((hash >> shift) % 6 + 1) as u32;
    let birth_year = date.year().saturating_sub(35).max(1);
    CourtPerson {
        name: format!("{tag} Governor"),
        adm: skill(0),
        dip: skill(8),
        mil: skill(16),
        dynasty: Some(overlord.to_owned()),
        birth_date: GameDate::new(birth_year, date.month(), 1),
        female: false,
        culture: None,
        religion: None,
    }
}

impl World {
    pub(super) fn settle_colonial_nations(
        &mut self,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) {
        let candidates = |world: &Self| {
            world
                .colony_rules
                .region_defs
                .values()
                .flat_map(|region| region.provinces.iter().copied())
                .filter_map(|id| {
                    let province = world.province(id)?;
                    let owner = province.owner.as_ref()?;
                    (province.cores.contains(owner) && world.is_city(id)).then(|| owner.clone())
                })
                .collect::<BTreeSet<_>>()
        };
        let mut owners = candidates(self);
        let tags: Vec<_> = self.country_tags().cloned().collect();
        for tag in tags {
            if owners.contains(&tag)
                && self.form_or_transfer_colonial_nations(&tag, date, sink.as_deref_mut())
            {
                // 转让可执行脚本；下一国读取新状态，仍按原国家顺序提交。
                owners = candidates(self);
            }
        }
    }

    /// 在事件驱动钩子与月度兜底扫描中检查某一母国是否满足殖民领建国或自动划转条件。
    pub(crate) fn check_and_form_colonial_nation(
        &mut self,
        overlord: &str,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) {
        self.form_or_transfer_colonial_nations(overlord, date, sink);
    }

    fn form_or_transfer_colonial_nations(
        &mut self,
        overlord: &str,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) -> bool {
        if overlord == crate::REBEL_TAG || !self.colonial_nation_eligible(overlord) {
            return false;
        }
        let rules = self.colony_rules.clone();
        let mut changed = false;
        for (region_id, region) in &rules.region_defs {
            let mut provinces: Vec<u32> = region
                .provinces
                .iter()
                .copied()
                .filter(|&id| self.colonial_city_core(overlord, id))
                .collect();
            provinces.sort_unstable();
            provinces.dedup();
            if provinces.is_empty() {
                continue;
            }
            if let Some(colony) = self.existing_colony_in_region(overlord, region_id) {
                changed |= self
                    .transfer_with_hooks(
                        provinces.iter().copied(),
                        date,
                        sink.as_deref_mut(),
                        |w, s| {
                            w.transfer_provinces_to_colony(overlord, &colony, &provinces, date, s)
                        },
                    )
                    .is_ok();
                continue;
            }
            if provinces.len() <= self.colony_rules.max_crown_colonies {
                continue;
            }
            let Some(tag) = self.next_dynamic_colonial_tag() else {
                continue;
            };
            changed |= self
                .transfer_with_hooks(
                    provinces.iter().copied(),
                    date,
                    sink.as_deref_mut(),
                    |w, s| w.form_colonial_nation(overlord, &tag, region, &provinces, date, s),
                )
                .is_ok();
        }
        changed
    }

    fn colonial_nation_eligible(&self, overlord: &str) -> bool {
        let Some(country) = self.country(overlord) else {
            return false;
        };
        if country.dynamic_meta.is_some() {
            return false;
        }
        if self
            .diplomacy
            .subject(overlord)
            .is_some_and(|tie| tie.kind == SubjectKind::Colony)
        {
            return false;
        }
        if let Some(capital) = country.capital
            && self.colonial_region_of(capital).is_some()
        {
            return false;
        }
        true
    }

    pub(in crate::world) fn colonial_region_of(&self, id: u32) -> Option<&str> {
        if let Some(region) = self.colony_rules.regions.get(&id)
            && self.colony_rules.region_defs.contains_key(region)
        {
            return Some(region.as_str());
        }
        self.colony_rules
            .region_defs
            .values()
            .find(|def| def.provinces.contains(&id))
            .map(|def| def.id.as_str())
    }

    fn colonial_city_core(&self, overlord: &str, id: u32) -> bool {
        self.is_city(id)
            && self.province(id).is_some_and(|province| {
                province.owner.as_deref() == Some(overlord) && province.cores.contains(overlord)
            })
    }

    fn existing_colony_in_region(&self, overlord: &str, region_id: &str) -> Option<String> {
        self.diplomacy.subjects.iter().find_map(|(tag, tie)| {
            if tie.overlord != overlord || tie.kind != SubjectKind::Colony {
                return None;
            }
            let meta = self.country(tag)?.dynamic_meta.as_ref()?;
            (meta.colonial_region == region_id).then(|| tag.clone())
        })
    }

    fn next_dynamic_colonial_tag(&self) -> Option<String> {
        let limit = self.colony_rules.max_colonial_nations.min(100);
        (0..limit)
            .map(|index| format!("C{index:02}"))
            .find(|tag| !self.countries.contains_key(tag))
    }

    fn colonial_nation_color(&self, region_id: &str, region: &ColonialRegionDef) -> [u8; 3] {
        let occupied: BTreeSet<[u8; 3]> = self
            .diplomacy
            .subjects
            .iter()
            .filter_map(|(tag, tie)| {
                if tie.kind != SubjectKind::Colony {
                    return None;
                }
                let meta = self.country(tag)?.dynamic_meta.as_ref()?;
                (meta.colonial_region == region_id).then_some(meta.color_rgb)
            })
            .collect();
        let [r, g, b] = region.color_rgb;
        for step in 0..=255u8 {
            let candidate = if step == 0 {
                region.color_rgb
            } else {
                let shift = step.wrapping_mul(53);
                [
                    r.wrapping_add(shift),
                    g.wrapping_add(shift.wrapping_add(17)),
                    b.wrapping_add(shift.wrapping_add(113)),
                ]
            };
            if !occupied.contains(&candidate) {
                return candidate;
            }
        }
        region.color_rgb
    }

    fn colonial_name_key(
        &self,
        overlord: &str,
        region: &ColonialRegionDef,
        date: GameDate,
    ) -> String {
        let eval = Evaluator::new(self, date, None);
        let scope = ScopeContext::country(overlord);
        region
            .names
            .iter()
            .find(|rule| match &rule.trigger {
                Some(trigger) => eval.eval_bool(&scope, trigger),
                None => true,
            })
            .map(|rule| rule.name_key.clone())
            .unwrap_or_else(|| region.id.clone())
    }

    fn form_colonial_nation(
        &mut self,
        overlord: &str,
        tag: &str,
        region: &ColonialRegionDef,
        provinces: &[u32],
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) {
        let Some(overlord_country) = self.country(overlord).cloned() else {
            return;
        };
        let mut capital = provinces[0];
        let mut best_development = self
            .province(capital)
            .and_then(|province| province.development.total())
            .unwrap_or(0);
        for &id in &provinces[1..] {
            let development = self
                .province(id)
                .and_then(|province| province.development.total())
                .unwrap_or(0);
            if development > best_development {
                best_development = development;
                capital = id;
            }
        }
        let color_rgb = self.colonial_nation_color(&region.id, region);
        let name_key = self.colonial_name_key(overlord, region, date);
        let mut country = Country::new_dynamic(
            tag,
            DynamicCountryMeta {
                kind: DynamicCountryKind::ColonialNation,
                parent_tag: overlord.to_owned(),
                colonial_region: region.id.clone(),
                color_rgb,
                name_key,
                founded_on: date,
            },
        );
        country.capital = Some(capital);
        country
            .primary_culture
            .clone_from(&overlord_country.primary_culture);
        country.religion.clone_from(&overlord_country.religion);
        country.adm_tech = overlord_country.adm_tech;
        country.dip_tech = overlord_country.dip_tech;
        country.mil_tech = overlord_country.mil_tech;
        country.military = overlord_country.military.clone();
        country.monarch = Some(governor(overlord, tag, date));
        country.finances.refund(Money::from(50));
        if !self.insert_dynamic_country(country) {
            return;
        }
        let embraced = self
            .institutions
            .country_embraced
            .get(overlord)
            .cloned()
            .unwrap_or_default();
        if !embraced.is_empty() {
            self.institutions
                .country_embraced
                .insert(tag.to_owned(), embraced);
        }
        if let Some(rules) = ["crown_colony", "colony"].into_iter().find_map(|id| {
            self.diplomacy_rules
                .subject_types
                .get(id)
                .filter(|rules| rules.kind == SubjectKind::Colony)
        }) {
            self.diplomacy
                .add_subject_type_since(overlord, tag, rules, Some(date));
        } else {
            self.diplomacy
                .add_subject_since(overlord, tag, SubjectKind::Colony, Some(date));
        }
        self.transfer_provinces_to_colony(overlord, tag, provinces, date, sink.as_deref_mut());
        self.initialize_colonial_government(tag, date);
        self.invalidate_government_mechanic_scope(tag);
        let mut memory = self.exploration_memory().clone();
        let mut explored = memory.get(overlord).cloned().unwrap_or_default();
        explored.extend(
            region
                .provinces
                .iter()
                .copied()
                .filter(|id| self.active_provinces.contains(id)),
        );
        memory.insert(tag.to_owned(), explored);
        let _ = self.restore_exploration(memory);
        let capacity = self.manpower_capacity(tag);
        if let Some(country) = self.country_mut(tag) {
            country.manpower = Some(ManpowerPool::full(capacity));
        }
        let domains = D::DYNAMIC_COUNTRIES
            | D::COLONIES
            | D::DIPLOMACY
            | D::MAP_CONTROL
            | D::MILITARY
            | D::MODIFIERS
            | D::TRADE;
        self.change_log
            .country(domains | D::MANPOWER | D::PROVINCE_ECO, tag);
        self.change_log.country(domains, overlord);
        for &id in provinces {
            self.change_log.province(domains, id, Some(overlord));
            self.change_log.province(domains, id, Some(tag));
            self.change_log.map_control_provinces.insert(id);
        }
        self.change_log.map_ownership_changed = true;
        emit(sink, date, || EventKind::ColonialNationFormed {
            overlord: overlord.to_owned(),
            colony: tag.to_owned(),
            region: region.id.clone(),
            capital,
            provinces: provinces.len() as u32,
        });
    }

    fn transfer_provinces_to_colony(
        &mut self,
        overlord: &str,
        colony: &str,
        provinces: &[u32],
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) {
        let domains = D::COLONIES
            | D::MAP_CONTROL
            | D::MILITARY
            | D::DIPLOMACY
            | D::PROVINCE_ECO
            | D::MODIFIERS
            | D::TRADE;
        let mut moved = Vec::new();
        for &id in provinces {
            let Some(province) = self.province(id) else {
                continue;
            };
            if province.owner.as_deref() != Some(overlord) {
                continue;
            }
            let controller = province.controller.clone();
            self.complete_province_recruitments(id, date, sink.as_deref_mut());
            if controller.as_deref().is_none_or(|tag| tag == overlord) {
                self.set_province_controller(id, colony);
            }
            let culture_project = self
                .provinces
                .get(&id)
                .and_then(|province| province.culture_conversion.as_ref())
                .is_some_and(|project| project.country == overlord);
            if culture_project {
                self.clear_culture_conversion(id, overlord);
            }
            let conversion = self
                .provinces
                .get(&id)
                .and_then(|province| province.conversion.as_ref())
                .is_some_and(|project| project.country == overlord);
            if conversion {
                self.clear_conversion(id, overlord);
            }
            let province = self.provinces.get_mut(&id).expect("known province");
            province.owner = Some(colony.to_owned());
            if !province.cores.contains(colony) {
                province
                    .set_core_grade(colony, Some(crate::politics::CoreGrade::LegacyUnclassified));
            }
            province.coring = None;
            self.change_log.province(domains, id, Some(overlord));
            self.change_log.province(domains, id, Some(colony));
            self.change_log.map_control_provinces.insert(id);
            self.change_log.map_ownership_changed = true;
            self.cancel_uncontrolled_recruitment(id, colony, date);
            moved.push(id);
        }
        if moved.is_empty() {
            return;
        }
        self.reindex_land_changes(
            crate::world::prosperity::administration::LandChangeReason::ColonialNation,
        );
        self.reconcile_faith_eligibility(overlord, date, sink.as_deref_mut());
        self.reconcile_parliament(overlord, date, None, sink.as_deref_mut());
        self.reconcile_faith_eligibility(colony, date, sink.as_deref_mut());
        self.reconcile_parliament(colony, date, None, sink.as_deref_mut());
        let _ = self.reconcile_policies_with_events(
            overlord,
            date,
            crate::PolicyChangeReason::Ineligible,
            None,
            sink.as_deref_mut(),
        );
        let _ = self.reconcile_policies_with_events(
            colony,
            date,
            crate::PolicyChangeReason::Ineligible,
            None,
            sink,
        );
        let ids: BTreeSet<u32> = moved.iter().copied().collect();
        let army_ids: Vec<u32> = self
            .military
            .armies
            .values()
            .filter(|army| {
                army.country == overlord
                    && ids.contains(&army.province)
                    && army.battle_id().is_none()
                    && army.movement.is_none()
                    && !army.is_retreating()
            })
            .map(|army| army.id())
            .collect();
        let mut numbers = self.available_army_numbers(colony);
        for id in army_ids {
            let general = {
                let military = &mut self.military;
                let army = military.armies.get_mut(&id).expect("known army");
                army.country = colony.to_owned();
                army.country_number = numbers.next().unwrap();
                army.general_id()
            };
            if let Some(general) = general {
                let military = &mut self.military;
                if let Some(leader) = military.generals.get_mut(&general)
                    && leader.country == overlord
                {
                    leader.country = colony.to_owned();
                }
            }
            self.change_log.army(D::MILITARY, id, colony);
        }
        let fleet_ids: Vec<u32> = self
            .naval
            .fleets
            .iter()
            .filter(|&(id, fleet)| {
                fleet.country == overlord
                    && ids.contains(&fleet.province)
                    && !self.fleet_engaged(*id)
            })
            .map(|(&id, _)| id)
            .collect();
        let mut cargo_armies = Vec::new();
        for id in fleet_ids {
            let naval = &mut *self.naval;
            let fleet = naval.fleets.get_mut(&id).expect("known fleet");
            fleet.country = colony.to_owned();
            if fleet.mission.take().is_some() {
                fleet.movement = None;
            }
            if let Some(cargo) = naval.cargo.get_mut(&id) {
                for army in cargo.values_mut() {
                    if army.country == overlord && army.battle_id().is_none() {
                        army.country = colony.to_owned();
                        army.country_number = numbers.next().unwrap();
                        army.landing = None;
                        cargo_armies.push((army.id(), army.general_id()));
                    }
                }
            }
        }
        for (id, general) in cargo_armies {
            if let Some(general) = general {
                let military = &mut self.military;
                if let Some(leader) = military.generals.get_mut(&general)
                    && leader.country == overlord
                {
                    leader.country = colony.to_owned();
                }
            }
            self.change_log.army(D::MILITARY, id, colony);
        }
        self.change_log.country(domains, overlord);
        self.change_log.country(domains, colony);
    }
}
