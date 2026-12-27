// SPDX-License-Identifier: GPL-3.0-only

use super::compiler::{Compiler, Field};
use augustus_core::script::{
    EventDef, EventOptionDef, HookAction, MtthSpec, ScopeKind, ScriptCatalog,
};

pub(super) fn on_action(c: &mut Compiler<'_>, f: &Field, out: &mut ScriptCatalog) {
    match f.key.as_str() {
        "on_gain_great_power_status" => out.gain_great_power.extend(c.effects(f, &[])),
        "on_lose_great_power_status" => out.lose_great_power.extend(c.effects(f, &[])),
        _ => {}
    }
    let actions = out.on_actions.entry(f.key.clone()).or_default();
    // Keep adjacent if/else_if/else fields together for the effect compiler.
    let mut start = 0;
    for (i, group) in f.fields.iter().enumerate() {
        if !matches!(group.key.as_str(), "events" | "random_events") {
            continue;
        }
        append_effects(c, f, start..i, actions);
        start = i + 1;
        if group.key == "events" {
            actions.push(HookAction::Events(group.items.clone()));
            continue;
        }
        let mut table = Vec::new();
        for entry in &group.fields {
            if let (Ok(weight), Some(id)) = (entry.key.parse(), entry.value.as_ref()) {
                table.push((weight, id.clone()));
            } else {
                c.invalid(entry);
            }
        }
        if f.key == "on_four_year_pulse" {
            out.four_year_events.extend(table.iter().cloned());
        }
        actions.push(HookAction::RandomEvents(table));
    }
    append_effects(c, f, start..f.fields.len(), actions);
}

fn append_effects(
    c: &mut Compiler<'_>,
    f: &Field,
    range: std::ops::Range<usize>,
    actions: &mut Vec<HookAction>,
) {
    if !range.is_empty() {
        if range.len() == f.fields.len() {
            actions.push(HookAction::Effects(c.effects(f, &[])));
            return;
        }
        let mut block = f.without_children();
        block.fields = f.fields[range].to_vec();
        actions.push(HookAction::Effects(c.effects(&block, &[])));
    }
}

fn mtth(c: &mut Compiler<'_>, f: &Field) -> Option<MtthSpec> {
    let mut total = 0u64;
    for (key, scale) in [("days", 1000), ("months", 30000), ("years", 365000)] {
        if let Some(x) = f.get(key) {
            let Some(sum) = x.number(scale).and_then(|n| total.checked_add(n)) else {
                c.invalid(x);
                return None;
            };
            total = sum;
        }
    }
    if total == 0 {
        c.invalid(f);
        return None;
    }
    Some(MtthSpec {
        base_days_milli: total,
        modifiers: c.factors(f),
    })
}

// Namespaced IDs already include their prefix. Numeric legacy IDs remain global.
pub(super) fn compile(c: &mut Compiler<'_>, f: &Field, out: &mut ScriptCatalog) {
    let kind = match f.key.as_str() {
        "namespace" => {
            if f.value.is_none() {
                c.invalid(f)
            }
            return;
        }
        "country_event" => ScopeKind::Country,
        "province_event" => ScopeKind::Province,
        _ => {
            c.invalid(f);
            return;
        }
    };
    let Some(id) = f.text("id") else {
        c.invalid(f);
        return;
    };
    if id == "mercs.1" {
        out.mercenaries.discontent = super::mercenaries::discontent(c, f);
    }
    let label = |key: &str, suffix: &str| {
        f.named(key)
            .find_map(|x| x.value.as_deref().or_else(|| x.text("text")))
            .map_or_else(|| format!("{id}.{suffix}"), str::to_owned)
    };
    out.events.insert(
        id.into(),
        EventDef {
            id: id.into(),
            kind,
            title_key: label("title", "t"),
            desc_key: label("desc", "d"),
            picture_key: f.text("picture").map(str::to_owned),
            trigger: c.condition(f, "trigger"),
            mtth: f.get("mean_time_to_happen").and_then(|x| mtth(c, x)),
            is_triggered_only: f.yes("is_triggered_only"),
            fire_only_once: f.yes("fire_only_once"),
            hidden: f.yes("hidden") || f.yes("hide_window"),
            immediate: f
                .named("immediate")
                .flat_map(|x| c.effects(x, &[]))
                .collect(),
            options: f
                .named("option")
                .map(|o| EventOptionDef {
                    label_key: o.text("name").unwrap_or_default().into(),
                    trigger: c.condition(o, "trigger"),
                    ai_chance: c.weight(o.get("ai_chance")),
                    effect: c.effects(o, &["name", "trigger", "ai_chance", "highlight"]),
                })
                .collect(),
            after: f.named("after").flat_map(|x| c.effects(x, &[])).collect(),
        },
    );
}

#[test]
fn on_actions_preserve_order_duplicates_empty_results_and_else_chains() {
    use augustus_core::script::EffectStmt as E;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("common/on_actions");
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(
        path.join("hooks.txt"),
        r#"
    on_war_won = {
        if = { limit = { always = yes } set_country_flag = won }
        else = { set_country_flag = lost }
        events = { a.1 a.1 b.1 }
        random_events = { 12 = a.1 12 = 0 0 = b.1 }
        effect = { set_country_flag = done }
    }
    on_war_won = { random_events = { 3 = b.1 } }
    "#,
    )
    .unwrap();
    let (catalog, _) =
        crate::compile_script_catalog(&crate::content::ContentStack::single_base(dir.path()));
    let actions = &catalog.on_actions["on_war_won"];
    assert!(
        matches!(&actions[0],HookAction::Effects(v) if matches!(&v[..],[E::If{otherwise,..}] if otherwise.len()==1))
    );
    assert_eq!(
        actions[1],
        HookAction::Events(vec!["a.1".into(), "a.1".into(), "b.1".into()])
    );
    assert_eq!(
        actions[2],
        HookAction::RandomEvents(vec![
            (12, "a.1".into()),
            (12, "0".into()),
            (0, "b.1".into())
        ])
    );
    assert_eq!(
        actions[3],
        HookAction::Effects(vec![E::SetCountryFlag("done".into())])
    );
    assert_eq!(
        actions[4],
        HookAction::RandomEvents(vec![(3, "b.1".into())])
    );
}

#[test]
#[ignore = "requires EU4_GAME_DIR with 1.37.5 builtin DLC"]
fn real_on_actions_allow_cession_without_optional_government_features() {
    use crate::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let game = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    for preset in [RulesPreset::Base1375Free, RulesPreset::PureFiles] {
        let rules = assemble_rules(&game, &ModCatalog::default(), preset.selection()).unwrap();
        let opening = rules.opening(None, None, None).unwrap();
        use augustus_core::{
            CasusBelli, Country, Development, GameDate, OpeningWarSpec, Province, ProvinceKind,
            World,
        };
        let date = GameDate::new(1500, 1, 1).unwrap();
        let mut a = Country::new("AAA");
        a.capital = Some(1);
        let mut b = Country::new("BBB");
        b.capital = Some(3);
        let land = |tag: &str| {
            let mut p = Province::new(ProvinceKind::Land);
            p.owner = Some(tag.into());
            p.controller = Some("AAA".into());
            p.development = Development {
                tax: Some(2),
                production: Some(1),
                manpower: Some(1),
            };
            p.cores.insert(tag.into());
            p
        };
        let mut w = World::new(
            [a, b],
            [(1, land("AAA")), (2, land("BBB")), (3, land("BBB"))].into(),
            1..=3,
            [],
            opening.state().military_rules().clone(),
            [],
        )
        .unwrap()
        .with_script_catalog(opening.state().script_catalog().clone())
        .with_opening_wars(
            vec![OpeningWarSpec {
                started_on: date,
                casus_belli: CasusBelli::NoCb,
                attackers: vec![("AAA".into(), date)],
                defenders: vec![("BBB".into(), date)],
            }],
            vec![],
        );

        assert!(
            w.script_catalog()
                .on_actions
                .contains_key("on_province_owner_change")
        );
        w.make_peace("AAA", "BBB", &[2], date).unwrap();
        assert_eq!(w.province(2).unwrap().owner.as_deref(), Some("AAA"));
    }
}
