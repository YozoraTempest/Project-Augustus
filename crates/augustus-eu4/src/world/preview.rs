// SPDX-License-Identifier: GPL-3.0-only

//! 选国卡片从当前内容栈的历史快照读取。完整世界仍负责开局和外交裁决。

use super::{
    ContentRoot, Country, CountryPresentation, CountrySummary, Date, Error, OpeningWorld, PdsDate,
    history, ideas, technologies,
};
use crate::content::ContentFile;
use std::{collections::BTreeMap, sync::Arc};

#[derive(Debug)]
pub(super) struct Inputs {
    pub countries: Vec<ContentFile>,
    index: BTreeMap<String, Option<usize>>,
    pub ideas: ideas::Catalog,
    pub relations: Vec<super::diplomacy::OpeningRelation>,
    pub tech: technologies::TechTables,
}

impl Inputs {
    pub(super) fn read(content: &ContentRoot, defines: &crate::Defines) -> Result<Self, Error> {
        let countries = history::country_files(content)?;
        let mut index = BTreeMap::new();
        for (i, file) in countries.iter().enumerate() {
            // 多份同名国家历史的冲突裁决交给完整开局，预览不任选其中之一。
            index
                .entry(history::history_id(file)?)
                .and_modify(|v| *v = None)
                .or_insert(Some(i));
        }
        Ok(Self {
            countries,
            index,
            ideas: ideas::catalog(content, defines)?,
            relations: super::diplomacy::opening_relations(content)?,
            tech: technologies::load(content)?,
        })
    }
}

#[derive(Debug)]
pub(super) struct Sources {
    pub inputs: Inputs,
    pub provinces: Arc<Vec<ContentFile>>,
    file_by_province: BTreeMap<u32, usize>,
}

impl Sources {
    pub(super) fn new(
        inputs: Inputs,
        provinces: Arc<Vec<ContentFile>>,
        parsed: &[history::ParsedProvince<'_>],
    ) -> Self {
        let file_by_province = parsed
            .iter()
            .enumerate()
            .map(|(i, file)| (file.id, i))
            .collect();
        Self {
            inputs,
            provinces,
            file_by_province,
        }
    }
}

/// 只含选定日期的展示数据；国家理念借用当前内容栈的定义。
pub struct CountryCard<'a> {
    pub country: Country,
    pub presentation: CountryPresentation,
    pub summary: CountrySummary,
    pub technology_group: String,
    pub idea_group: Option<&'a str>,
    pub icons: Vec<&'a str>,
    pub ideas: Vec<&'a str>,
    pub effects: Vec<Vec<super::NationalIdeaEffect>>,
}

impl OpeningWorld {
    /// 回放目标国家、当日领土及决议所需的首都。无领土、历史冲突或未注册的国家返回空。
    pub fn country_card_at(&self, tag: &str, date: &str) -> Result<Option<CountryCard<'_>>, Error> {
        let at = Date::parse(date).map_err(|_| Error::invalid("opening date", date))?;
        let geo = &self.geography;
        let sources = &geo.sources;
        let inputs = &sources.inputs;
        let Some(&Some(index)) = inputs.index.get(tag) else {
            return Ok(None);
        };
        let Ok(id) = geo
            .timeline
            .tags
            .binary_search_by(|key| key.as_str().cmp(tag))
        else {
            return Ok(None);
        };
        let (country, mut history) = history::preview_country(
            &inputs.countries[index],
            at,
            &self.state.script_catalog().enabled_dlcs,
        )?;
        let mut countries = BTreeMap::from([(tag.to_owned(), country)]);
        history::apply_governments(
            &mut countries,
            &mut history,
            self.state.government_rules(),
            &mut Vec::new(),
        );
        let (_, mut country) = countries.pop_first().expect("country preview");
        let Some(group) = history
            .groups
            .get(tag)
            .and_then(|g| g.technology_group.as_ref())
        else {
            return Ok(None);
        };
        let [adm, dip, mil] =
            inputs
                .tech
                .levels_at(group, at.year(), geo.date_bounds.start.year() as u32)?;
        country.adm_tech = Some(adm);
        country.dip_tech = Some(dip);
        country.mil_tech = Some(mil);

        let replay = history.decisions.get(tag).is_some_and(|record| {
            record
                .ops
                .iter()
                .any(|(_, id)| self.state.script_catalog().decisions.contains_key(id))
        });
        let mut provinces = BTreeMap::new();
        let mut parsed = Vec::new();
        let mut owners = vec![false; geo.timeline.tags.len()];
        for &province in geo.map.mapped_province_ids() {
            let owner = geo.timeline.sample(province as usize, at).0;
            owners[owner as usize] = true;
            if owner != id as u32 && !(replay && country.capital == Some(province)) {
                continue;
            }
            let Some(&i) = sources.file_by_province.get(&province) else {
                continue;
            };
            parsed.push(history::parse_province(&sources.provinces[i])?);
            provinces.insert(province, geo.provinces[&province].clone());
        }
        if provinces.is_empty() {
            return Ok(None);
        }
        history::apply_provinces(
            &sources.provinces,
            Some(&parsed),
            at,
            &geo.country_defs.colors,
            &mut provinces,
            self.state.building_definitions(),
        )?;
        let landed = geo
            .timeline
            .tags
            .iter()
            .zip(owners)
            .filter(|(_, seen)| *seen)
            .map(|(tag, _)| tag.clone())
            .collect();
        let (diplomacy, _) = super::diplomacy::apply(
            inputs
                .relations
                .iter()
                .filter(|record| record.concerns_subject(tag)),
            at,
            &landed,
            &self.state.diplomacy_rules().subject_types,
            &self.names.subject_presentations,
            false, // Tributaries are resolved separately and cannot be colonies.
            &mut Vec::new(),
            &mut BTreeMap::new(),
            &geo.localisation.values,
        )?;

        // with_diplomacy binds a junior's ruler to its senior before ideas are chosen.
        // Replay just that additional history file, never the lobby date's court.
        if let Some(relation) = diplomacy.subject(tag)
            && relation.kind == augustus_core::SubjectKind::PersonalUnion
            && let Some(&Some(senior)) = inputs.index.get(&relation.overlord)
        {
            let (senior, _) = history::preview_country(
                &inputs.countries[senior],
                at,
                &self.state.script_catalog().enabled_dlcs,
            )?;
            if let Some(monarch) = senior.monarch {
                if let Some(presentation) = history.presentations.get_mut(tag) {
                    presentation.dynasty.clone_from(&monarch.dynasty);
                }
                country.monarch = Some(monarch);
            }
        }
        let date = super::game_date(at, &inputs.countries[index].path)?;
        let pack = self
            .idea_selector
            .historical(
                &self.state,
                date,
                ideas::facts(&country, &history, &diplomacy),
            )
            .and_then(|id| self.national_ideas.get(id));
        let mut summary = CountrySummary::default();
        if replay {
            if !provinces.values().any(|p| p.owner.as_deref() == Some(tag)) {
                return Ok(None);
            }
            let path = &inputs.countries[index].path;
            let mut preview = self
                .state
                .opening_decision_preview(country, provinces)
                .map_err(|error| Error::invalid(path, error.to_string()))?
                .with_history_country_modifiers(history.initial_modifiers)
                .with_initial_country_flags(history.flags)
                .with_initial_global_flags(history.global_flags);
            history::decisions::install(
                &mut preview,
                &history.decisions,
                super::game_date(at, path)?,
                &mut Vec::new(),
            );
            country = preview.country(tag).expect("preview country").clone();
            for id in preview.owned_land_provinces(tag) {
                summary.add(
                    preview.province(id).expect("owned province"),
                    preview.province_fort_level(id),
                );
            }
        } else {
            for (id, province) in &provinces {
                if province.owner.as_deref() == Some(tag) {
                    summary.add(
                        province,
                        self.state.preview_fort_level(*id, province, &country),
                    );
                }
            }
        }
        let entries = pack.map_or(&[][..], |p| p.ideas.as_slice());
        Ok(Some(CountryCard {
            country,
            summary,
            presentation: history.presentations.remove(tag).unwrap_or_default(),
            technology_group: group.clone(),
            idea_group: pack.map(|p| p.id.as_str()),
            icons: entries.iter().map(|idea| idea.icon.as_str()).collect(),
            ideas: entries.iter().map(|idea| idea.id.as_str()).collect(),
            effects: pack.map(|p| self.idea_effects(p)).unwrap_or_default(),
        }))
    }
}
