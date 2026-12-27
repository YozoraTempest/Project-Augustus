// SPDX-License-Identifier: GPL-3.0-only

//! 将同一次授权查询的列强页和可选本国明细投影到原版与 UiSpec 共用的行。

use augustus_core::query::great_powers::{Field, GreatPowerRow, GreatPowersPage, OwnGreatPower};
use godot::prelude::*;

struct Cell {
    text: String,
    sort: String,
    state: &'static str,
}

impl Cell {
    fn unavailable(state: &'static str) -> Self {
        Self {
            text: if state == "none" { "—" } else { "?" }.into(),
            sort: String::new(),
            state,
        }
    }

    fn number(value: u128, unit: &str) -> Self {
        // Variant 整数只有 64 位。等宽十进制键保留 u128 的完整顺序。
        Self {
            text: format!("{value}{unit}"),
            sort: format!("{value:039}"),
            state: "known",
        }
    }

    fn dictionary(&self) -> VarDictionary {
        vdict! {
            "text" => self.text.as_str(), "sort" => self.sort.as_str(), "state" => self.state,
        }
    }
}

struct Row {
    columns: [(&'static str, Cell); 5],
    grace_state: &'static str,
    grace_expires: String,
}

fn project(row: &GreatPowerRow, own: Option<&OwnGreatPower>, name: String) -> Row {
    let details = own.filter(|own| own.row.country == row.country);
    let row = details.map_or(row, |own| &own.row);
    let rank = match row.rank {
        Field::Known(Some(value)) => Cell::number(value as u128, ""),
        Field::Known(None) => Cell::unavailable("none"),
        Field::Unknown => Cell::unavailable("unknown"),
        Field::Hidden => Cell::unavailable("hidden"),
    };
    let rating = match row.score {
        Field::Known(value) => Cell::number(value, ""),
        Field::Unknown => Cell::unavailable("unknown"),
        Field::Hidden => Cell::unavailable("hidden"),
    };
    // 公开页没有发展度和思潮惩罚。不可用本国明细填补外主行或同标签的另一世代。
    let (development, tech) = match details.map(|own| &own.breakdown) {
        Some(Field::Known(value)) if value.country == row.country => (
            Cell::number(value.own_development.into(), ""),
            Cell::number(value.institution_penalty_permille.into(), "‰"),
        ),
        Some(Field::Hidden) => (Cell::unavailable("hidden"), Cell::unavailable("hidden")),
        _ => (Cell::unavailable("unknown"), Cell::unavailable("unknown")),
    };
    let name = Cell {
        sort: name.to_lowercase(),
        text: name,
        state: "known",
    };
    let (grace_state, grace_expires) = match row.grace_expires {
        Field::Known(Some(date)) => ("active", date.to_string()),
        Field::Known(None) => ("none", String::new()),
        Field::Unknown => ("unknown", String::new()),
        Field::Hidden => ("hidden", String::new()),
    };
    Row {
        columns: [
            ("rank", rank),
            ("name", name),
            ("rating", rating),
            ("development", development),
            ("tech", tech),
        ],
        grace_state,
        grace_expires,
    }
}

/// 名称解析只请求本页已公开的国家。state 同时是不可用说明，隐藏与未知均不提供排序值。
pub fn page_dictionary(
    page: &GreatPowersPage,
    own: Option<&OwnGreatPower>,
    name_of: impl Fn(&str) -> String,
) -> VarDictionary {
    let formula = own.and_then(|own| match &own.breakdown {
        Field::Known(s) if s.country == own.row.country => Some(format!(
            "({} + {} × {}‰) ÷ (1 + {}‰) ≈ {}",
            s.own_development,
            s.subject_development,
            s.subject_contribution_permille,
            s.institution_penalty_permille,
            s.rounded_score()
        )),
        _ => None,
    });
    let rows: Array<VarDictionary> = page
        .rows
        .iter()
        .map(|row| {
            let country = &row.country;
            let view = project(row, own, name_of(&country.tag));
            let mut data = vdict! {
                "id" => format!("{}:{}", country.tag, country.generation).as_str(),
                "tag" => country.tag.as_str(),
                "grace_state" => view.grace_state,
                "grace_expires" => view.grace_expires.as_str(),
            };
            if own.is_some_and(|d| d.row.country == *country)
                && let Some(text) = &formula
            {
                data.set("score_formula", text.as_str());
            }
            for (key, cell) in view.columns {
                data.set(key, &cell.dictionary());
            }
            data
        })
        .collect();
    vdict! { "visible_count" => page.visible_count as i64, "rows" => &rows, "score_formula"=>formula.as_deref().unwrap_or_default() }
}

#[cfg(test)]
#[path = "../tests/unit/great_powers/f13_rows.rs"]
mod f13_rows;
