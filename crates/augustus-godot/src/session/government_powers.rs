// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::text_role::Role;
use crate::tooltip::{english, eu4_text, points_milli};
use augustus_core::query::GovernmentPowerView;

fn documents(view: &ContentView) -> Vec<PathBuf> {
    thread_local! {
        static FILES: RefCell<Option<(i64, Vec<PathBuf>)>> = const { RefCell::new(None) };
    }
    FILES.with_borrow_mut(|cache| {
        if let Some((id, files)) = cache
            && *id == view.id
        {
            return files.clone();
        }
        match view
            .stack
            .list_files("interface/government_mechanics", "gui", false)
        {
            Ok(files) => {
                *cache = Some((view.id, files.clone()));
                files
            }
            Err(error) => {
                godot_warn!("Government UI: {error}");
                Vec::new()
            }
        }
    })
}

fn tooltip_text(opening: &OpeningWorld, name: &str, power: &GovernmentPowerView) -> String {
    let mut lines = vec![Role::Highlight.paint(name)];
    if let Some(value) = power.value_milli {
        lines.push(format!(
            "{} / {}",
            points_milli(value),
            points_milli(power.max_milli)
        ));
    } else {
        lines.extend(english(opening, "AUG_GOV_LIMITED_EFFECTS").map(str::to_owned));
    }
    if let Some(month) = &power.monthly {
        let gain = |amount| {
            Role::compare(amount, 0, false, Role::Highlight)
                .paint(format_args!("{:+}", Money::new(amount, 6).normalize()))
        };
        if month.held_frozen {
            lines.extend(eu4_text(
                opening,
                "GOVERNMENT_POWER_FROZEN",
                &[("NAME", name), ("GAIN", &gain(month.raw_monthly_micro))],
            ));
        } else {
            lines.extend(eu4_text(
                opening,
                "MONTHLY_CHANGE",
                &[("VAL|=+0", &gain(month.monthly_micro))],
            ));
        }
    }
    lines.join("\n")
}

/// 从当前席位查询可见的自定义资源条；未回包返回空字典，缺少受支持的余额时保留空值。
pub(super) fn overview(session: &AugustusSession) -> VarDictionary {
    let Some(opening) = session.world.as_ref() else {
        return VarDictionary::new();
    };
    let reply = query_cache::read(session, QueryRequest::GovernmentMechanics);
    let Some(QueryResponse::GovernmentMechanics(data)) = reply.as_deref() else {
        return VarDictionary::new();
    };
    let mut powers = Vec::new();
    for mechanic in &data.mechanics {
        for power in &mechanic.powers {
            let Some(gui) = power.gui.as_deref().filter(|gui| !gui.is_empty()) else {
                continue;
            };
            if power.eligible != Some(true) {
                continue;
            }
            let name = english(opening, &power.name_key)
                .or_else(|| english(opening, &mechanic.name_key))
                .unwrap_or_default();
            let mut detail = english(opening, &power.desc_key)
                .unwrap_or_default()
                .to_owned();
            if detail.contains("[Root.Monarch.GetTitle]") {
                let title = opening
                    .ruler_title(&data.country)
                    .or_else(|| english(opening, "FE_RULER"))
                    .unwrap_or_default();
                detail = detail.replace("[Root.Monarch.GetTitle]", title);
            }
            powers.push(json!({
                "id": power.id,
                "mechanic_id": mechanic.id,
                "gui": gui,
                "min_milli": power.min_milli,
                "max_milli": power.max_milli,
                "value_milli": power.value_milli,
                "tooltip": tooltip_text(opening, name, power),
                "detail": detail,
            }));
        }
    }
    let files = session
        .content_view
        .as_ref()
        .filter(|_| !powers.is_empty())
        .map(documents);
    json_dict(&json!({"tag": data.country, "powers": powers, "documents": files}))
}
