// SPDX-License-Identifier: GPL-3.0-only

use super::{
    Action, ContentStack, Dependency, Domain, Field, Operator, Report, Role, events::Reader,
};
use std::collections::BTreeSet;

#[derive(Debug, Default)]
pub struct France {
    /// Event definitions and named pulses live once in the common event and
    /// on-action catalogs. Only the disaster owns the monthly draw.
    pub disaster: Option<FrenchDisaster>,
    /// French monthly entries also present in the general disaster, in French script order.
    pub shared_monthly: Vec<String>,
}

#[derive(Debug)]
pub struct FrenchDisaster {
    pub ended_by_country_breaking_to_rebels: bool,
    pub potential: Vec<Dependency>,
    pub can_start: Vec<Dependency>,
    pub can_stop: Vec<Dependency>,
    pub progress: Vec<Dependency>,
    pub can_end: Vec<Dependency>,
    pub modifier: Vec<Dependency>,
    pub on_start: Option<String>,
    pub on_end: Option<String>,
    pub monthly: Vec<Action>,
}

fn monthly(read: &mut Reader<'_>, root: &Field) -> Vec<Action> {
    let mut actions = vec![];
    for block in root.named("on_monthly") {
        if read.block(block) {
            actions.extend(read.actions(block));
        }
    }
    actions
}

fn ids(actions: &[Action]) -> Vec<&str> {
    let mut ids = Vec::new();
    for action in actions {
        match action {
            Action::Events(list) => ids.extend(list.iter().map(String::as_str)),
            Action::RandomEvents(list) => ids.extend(list.iter().filter_map(|e| e.id.as_deref())),
            Action::Effect(_) => {}
        }
    }
    ids
}

pub(super) fn compile(stack: &ContentStack, report: &mut Report) -> France {
    let mut blocks = report.blocks(
        stack,
        Domain::Disaster,
        &["french_revolution", "revolution"],
    );
    let Some(root) = blocks.remove("french_revolution") else {
        report.missing.push("french_revolution".into());
        return France::default();
    };
    let mut read = report.reader(Domain::Disaster, &root.key);
    for key in ["on_start", "on_end"] {
        if let Some(f) = root.get(key)
            && (f.op != Operator::Equal || f.value.is_none())
        {
            read.invalid(f);
        }
    }
    let disaster = FrenchDisaster {
        ended_by_country_breaking_to_rebels: read
            .flag(&root, "ended_by_country_breaking_to_rebels")
            .unwrap_or(false),
        potential: read.section(&root, "potential", Role::Trigger),
        can_start: read.section(&root, "can_start", Role::Trigger),
        can_stop: read.section(&root, "can_stop", Role::Trigger),
        progress: read.section(&root, "progress", Role::Weight),
        can_end: read.section(&root, "can_end", Role::Trigger),
        modifier: read.section(&root, "modifier", Role::Argument),
        on_start: root.text("on_start").map(str::to_owned),
        on_end: root.text("on_end").map(str::to_owned),
        monthly: monthly(&mut read, &root),
    };
    // Compare effective tables. Mods can add or remove shared events and can
    // rename the files containing either declaration.
    let shared_monthly = if let Some(generic) = blocks.get("revolution") {
        let other = monthly(&mut report.reader(Domain::Disaster, &generic.key), generic);
        let generic_ids: BTreeSet<_> = ids(&other).into_iter().collect();
        ids(&disaster.monthly)
            .into_iter()
            .filter(|id| generic_ids.contains(id))
            .map(str::to_owned)
            .collect()
    } else {
        report.missing.push("revolution (disaster)".into());
        vec![]
    };
    France {
        disaster: Some(disaster),
        shared_monthly,
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/script/revolution/france/f41_catalog.rs"]
mod f41_catalog;
