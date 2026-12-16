// SPDX-License-Identifier: GPL-3.0-only

use crate::encoding::Eu4Tape;
use std::collections::{BTreeMap, BTreeSet};
use std::{io::ErrorKind, path::PathBuf};

use augustus_core::{Country, Faith};

use super::{history::CountryHistory, ideas};
use crate::{Error, content::ContentRoot, script};

#[derive(Clone, Debug)]
pub(super) struct Names {
    pub rank: String,
    pub ruler_male: Option<String>,
    pub ruler_female: Option<String>,
}

/// 按开局政府、改革和等级匹配命名声明，返回各国政体和男女君主的本地化键。
pub(super) fn load(
    content: &ContentRoot,
    countries: &BTreeMap<String, Country>,
    history: &CountryHistory,
    cultures: &BTreeMap<String, String>,
    faiths: &BTreeMap<String, Faith>,
    government_rules: &augustus_core::GovernmentRules,
) -> Result<BTreeMap<String, Names>, Error> {
    let fixed: BTreeMap<&str, u8> = government_rules
        .reforms
        .iter()
        .filter_map(|(id, reform)| {
            reform
                .fixed_rank
                .filter(|rank| *rank > 0)
                .map(|rank| (id.as_str(), rank))
        })
        .collect();
    let mut rules = Vec::new();
    for path in optional_files(content, "common/government_names")? {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (_, _, value) in tape.eu4_reader().fields() {
            let Ok(fields) = value.read_object() else {
                continue;
            };
            let (mut ranks, mut male, mut female) =
                (BTreeMap::new(), BTreeMap::new(), BTreeMap::new());
            for (name, _, value) in fields.fields() {
                let keys = match name.read_str().as_ref() {
                    "rank" => &mut ranks,
                    "ruler_male" => &mut male,
                    "ruler_female" => &mut female,
                    _ => continue,
                };
                if let Ok(ranks) = value.read_object() {
                    for (rank, _, title) in ranks.fields() {
                        if let Ok(rank) = rank.read_str().parse::<u8>()
                            && let Ok(title) = title.read_string()
                        {
                            keys.insert(rank, title);
                        }
                    }
                }
            }
            if !ranks.is_empty() {
                rules.push(((ranks, male, female), ideas::trigger_of(&file, &fields)?));
            }
        }
    }
    let empty_flags = BTreeSet::new();
    let mut titles = BTreeMap::new();
    for (tag, nation) in countries {
        let Some(p) = history.presentations.get(tag) else {
            continue;
        };
        let default_rank = if government_rules.ranks.contains_key(&2) {
            2
        } else {
            1
        };
        // 正式政府内容由运行态种子计算有效等级与当前改革；旧夹具回退到展示列表。
        let (government, rank, reforms): (&str, u8, Vec<String>) =
            if let Some(seed) = nation.government.as_ref() {
                let Some(def) = government_rules.government(&seed.kind) else {
                    continue;
                };
                let rank = augustus_core::effective_rank_for(government_rules, seed);
                let mut reforms = Vec::new();
                if let Some(base) = def.basic_reform.as_deref() {
                    reforms.push(base.to_owned());
                }
                for id in seed.selected_reforms() {
                    if !reforms.iter().any(|existing| existing == id) {
                        reforms.push(id.to_owned());
                    }
                }
                (seed.kind.as_str(), rank, reforms)
            } else {
                let Some(government) = p.government.as_deref() else {
                    continue;
                };
                let rank = p
                    .government_reforms
                    .iter()
                    .find_map(|reform| fixed.get(reform.as_str()).copied())
                    .or(p.government_rank)
                    .unwrap_or(default_rank);
                let mut reforms = p.government_reforms.clone();
                reforms.push(format!("{government}_mechanic"));
                (government, rank, reforms)
            };
        let subject = ideas::IdeaSubject {
            tag,
            culture: nation.primary_culture.as_deref(),
            religion: nation.religion.as_deref(),
            religion_group: nation
                .religion
                .as_ref()
                .and_then(|faith| faiths.get(faith))
                .map(|faith| faith.group.as_str()),
            culture_group: nation
                .primary_culture
                .as_ref()
                .and_then(|c| cultures.get(c))
                .map(String::as_str),
            dynasty: p.dynasty.as_deref(),
            government: Some(government),
            reforms: &reforms,
            technology_group: history
                .groups
                .get(tag)
                .and_then(|group| group.technology_group.as_deref()),
            flags: history.flags.get(tag).unwrap_or(&empty_flags),
        };
        if let Some(names) = rules.iter().find_map(|((ranks, male, female), condition)| {
            if ideas::matches_trigger(condition, &subject) != Some(true) {
                return None;
            }
            let rank_name = ranks.get(&rank)?;
            // 原版未定义当前等级的称谓时，使用同一条声明的一级男性称谓。
            let fallback = male.get(&1);
            Some(Names {
                rank: rank_name.clone(),
                ruler_male: male.get(&rank).or(fallback).cloned(),
                ruler_female: female.get(&rank).or(fallback).cloned(),
            })
        }) {
            titles.insert(tag.clone(), names);
        }
    }
    Ok(titles)
}

fn optional_files(content: &ContentRoot, path: &str) -> Result<Vec<PathBuf>, Error> {
    match content.text_files(path) {
        Err(Error::Read { source, .. }) if source.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        files => files,
    }
}
