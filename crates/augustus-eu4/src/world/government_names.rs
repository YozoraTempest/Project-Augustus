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
) -> Result<BTreeMap<String, Names>, Error> {
    let mut fixed = BTreeMap::new();
    for path in optional_files(content, "common/government_reforms")? {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (id, _, value) in tape.eu4_reader().fields() {
            let Ok(fields) = value.read_object() else {
                continue;
            };
            for (name, _, value) in fields.fields() {
                if name.read_str() == "fixed_rank"
                    && let Ok(value) = value.read_string()
                    && let Ok(rank) = value.parse::<u8>()
                    && rank > 0
                {
                    fixed.insert(id.read_str().into_owned(), rank);
                }
            }
        }
    }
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
        let Some(government) = p.government.as_deref() else {
            continue;
        };
        // EU4 history leaves the middle rank implicit; an active reform may fix another rank.
        let rank = p
            .government_reforms
            .iter()
            .find_map(|reform| fixed.get(reform))
            .copied()
            .or(p.government_rank)
            .unwrap_or(2);
        let mut reforms = p.government_reforms.clone();
        reforms.push(format!("{government}_mechanic"));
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
