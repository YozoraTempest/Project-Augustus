// SPDX-License-Identifier: GPL-3.0-only

use crate::encoding::Eu4Tape;
use std::collections::BTreeMap;

use augustus_core::{BuildingDefinition, GameDate};
use jomini::{
    TextTape,
    common::{Date, PdsDate},
};

use crate::{Error, content::ContentFile, script};

use super::OpeningWorld;

/// 省份历史的一条日期记录及其本地化描述。
pub struct ProvinceChronicleEntry {
    pub date: GameDate,
    pub description: String,
}

#[derive(Debug, Clone)]
pub(super) struct Record {
    date: GameDate,
    key: &'static str,
    args: Vec<(&'static str, String)>,
}

impl OpeningWorld {
    /// 返回指定省份在开局日及以前的历史，按日期和脚本书写顺序排列。
    /// 没有带日期的记录时返回空数组；脚本中的初始状态不生成事件。
    pub fn province_chronicle(&self, id: u32) -> Vec<ProvinceChronicleEntry> {
        self.province_chronicles
            .get(&id)
            .into_iter()
            .flatten()
            .map(|record| {
                let mut description = self.display_name(record.key);
                for (slot, value) in &record.args {
                    let value = self.display_name(value);
                    if !slot.is_empty() && description.contains(slot) {
                        description = description.replace(slot, &value);
                    } else {
                        // 数值栏位使用原版标签，没有带替换项的句子。
                        description.push_str(": ");
                        description.push_str(&value);
                    }
                }
                ProvinceChronicleEntry {
                    date: record.date,
                    description,
                }
            })
            .collect()
    }
}

pub(super) fn read(
    file: &ContentFile,
    tape: &TextTape<'_>,
    at: Date,
    buildings: &BTreeMap<String, BuildingDefinition>,
) -> Result<Vec<Record>, Error> {
    let mut rows = Vec::new();
    let mut state = BTreeMap::<String, String>::new();
    let mut cores = BTreeMap::<String, bool>::new();
    for (date, block) in std::iter::once((None, tape.eu4_reader())).chain(
        script::dated_blocks(file, tape)?
            .into_iter()
            .take_while(|(date, _)| *date <= at)
            .map(|(date, block)| (GameDate::new(date.year(), date.month(), date.day()), block)),
    ) {
        let prior_owner = state.get("owner").cloned().unwrap_or_default();
        let owner = block
            .fields()
            .filter_map(|(key, _, value)| {
                (key.read_str() == "owner")
                    .then(|| value.read_string().ok())
                    .flatten()
            })
            .last()
            .unwrap_or_else(|| prior_owner.clone());
        let mut controller = state
            .get("controller")
            .cloned()
            .unwrap_or_else(|| prior_owner.clone());
        for (key, _, value) in block.fields() {
            let Ok(value) = value.read_string() else {
                continue;
            };
            let field = key.read_str();
            let field = field.as_ref();
            let old = state.get(field).map(String::as_str).unwrap_or_default();
            let (label, args) = match field {
                "owner" => ("HISTORY_OWNER_CHANGE", vec![("$NEW$", value.clone())]),
                "controller" => {
                    let previous = std::mem::replace(&mut controller, value.clone());
                    if value == owner
                        && owner == prior_owner
                        && !previous.is_empty()
                        && previous != "---"
                        && previous != owner
                    {
                        (
                            "HISTORY_LIBERATED_BY",
                            vec![("$OLD_ADJ$", format!("{previous}_ADJ"))],
                        )
                    } else if value != owner {
                        ("HISTORY_OCCUPIED_BY", vec![("$COUNTRY$", value.clone())])
                    } else {
                        state.insert(field.into(), value);
                        continue;
                    }
                }
                "add_core" | "remove_core" => {
                    let added = field == "add_core";
                    if cores.insert(value.clone(), added).unwrap_or(false) == added {
                        continue;
                    }
                    let label = if added {
                        "HISTORY_CORE_ADD"
                    } else {
                        "HISTORY_CORE_REMOVE"
                    };
                    if let Some(date) = date {
                        rows.push(Record {
                            date,
                            key: label,
                            args: vec![("$COUNTRY$", value)],
                        });
                    }
                    continue;
                }
                "religion" => (
                    "HISTORY_RELIGION_CHANGE",
                    vec![("$RELIGION$", value.clone())],
                ),
                "culture" => ("HISTORY_CULTURE_CHANGE", vec![("$CULTURE$", value.clone())]),
                "capital" => ("HISTORY_CITY_RENAMED", vec![("$NEW$", value.clone())]),
                "trade_goods" => ("HISTORY_TRADE_GOODS_CHANGE", vec![("$NEW$", value.clone())]),
                "hre" if value == "yes" => ("HISTORY_JOINED_EMPIRE", vec![]),
                "hre" if value == "no" && old == "yes" => ("HISTORY_LEFT_EMPIRE", vec![]),
                "is_city" if value == "yes" => ("HISTORY_BECAME_CITY", vec![]),
                "base_tax" => ("BASE_TAX", vec![("", value.clone())]),
                "base_production" => ("BASE_PRODUCTION", vec![("", value.clone())]),
                "base_manpower" => ("BASE_MANPOWER", vec![("", value.clone())]),
                "add_base_tax" | "add_base_production" | "add_base_manpower" => {
                    let label = match field {
                        "add_base_tax" => "BASE_TAX",
                        "add_base_production" => "BASE_PRODUCTION",
                        _ => "BASE_MANPOWER",
                    };
                    if let (Some(date), Ok(amount)) = (date, value.parse::<i32>()) {
                        rows.push(Record {
                            date,
                            key: label,
                            args: vec![("", format!("{amount:+}"))],
                        });
                    }
                    continue;
                }
                "unrest" => ("LOCAL_UNREST", vec![("", value.clone())]),
                _ if buildings.contains_key(field) && matches!(value.as_str(), "yes" | "no") => (
                    if value == "yes" {
                        "HISTORY_BUILDING_CONSTRUCTED"
                    } else {
                        "HISTORY_BUILDING_DEMOLISHED"
                    },
                    vec![("$BUILDING$", format!("building_{field}"))],
                ),
                _ => {
                    // 保留离开帝国和城镇变化的初始状态。
                    if matches!(field, "hre" | "is_city") {
                        state.insert(field.into(), value);
                    }
                    continue;
                }
            };
            if let Some(date) = date.filter(|_| value != old && value != "---" && !value.is_empty())
            {
                rows.push(Record {
                    date,
                    key: label,
                    args,
                });
            }
            state.insert(field.into(), value);
        }
    }
    Ok(rows)
}
