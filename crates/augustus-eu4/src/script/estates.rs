// SPDX-License-Identifier: GPL-3.0-only

use super::{Compiler, Field, Macros, ScriptDiagnostic, declarations};
use crate::{Defines, Error, content::ContentStack};
use augustus_core::{
    ConditionalModifier, ConditionalScale, CrownLandBonusDef, CrownLandInteractionDef,
    CrownLandRules, CultureRules, EstateAgendaDef, EstateDef, EstatePrivilegeDef, EstateRules,
    EstateStaticModifierRule, GameDate, World,
    script::{EffectStmt, TriggerExpr},
};
use std::collections::{BTreeMap, BTreeSet};

// Later declarations replace the value without changing its position.
fn upsert<T>(items: &mut Vec<T>, value: T, key: impl Fn(&T) -> &str) {
    if let Some(old) = items.iter_mut().find(|old| key(old) == key(&value)) {
        *old = value;
    } else {
        items.push(value);
    }
}

pub(crate) fn attach(
    world: World,
    stack: &ContentStack,
    defines: &Defines,
    macros: &Macros,
    opening: GameDate,
    history: &BTreeMap<String, Vec<(GameDate, EffectStmt)>>,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> Result<World, Error> {
    let (mut rules, mut culture) = read_defines(defines)?;
    let mut administration = augustus_core::AdministrationRules {
        expand_cost: defines.money("NGovernment", "EXPAND_ADMIN_COST")?,
        ..Default::default()
    };
    super::governments::administration_buildings(&mut administration, stack, macros, diagnostics);
    declarations(
        stack,
        "common/static_modifiers",
        macros,
        diagnostics,
        |_, f| {
            super::governments::administration_static(&mut administration, f);
            if f.key == "accepted_culture_demoted"
                && let Some(n) = f.text("local_unrest").and_then(|v| v.parse().ok())
            {
                culture.demote_local_unrest = n;
            }
            if f.key == "base_values"
                && let Some(n) = crate::world::static_modifiers::base_field(
                    f,
                    augustus_core::ModifierKey::NumAcceptedCultures,
                )
                .and_then(|v| v.number(1))
            {
                culture.base_max_accepted_cultures = n;
            }
        },
    );
    let mut reforms = BTreeMap::new();
    if world.government_rules().governments.is_empty() {
        declarations(
            stack,
            "common/government_reforms",
            macros,
            diagnostics,
            |_, f| {
                let mut attrs = BTreeSet::new();
                for attr in f.named("custom_attributes").flat_map(|v| &v.fields) {
                    rules.known_government_attributes.insert(attr.key.clone());
                    if attr.value.as_deref() == Some("yes") {
                        attrs.insert(attr.key.clone());
                    }
                }
                if f.yes("nomad") {
                    attrs.insert("is_nomad".into());
                }
                reforms.insert(f.key.clone(), attrs);
            },
        );
    }
    rules
        .known_government_attributes
        .extend(world.government_rules().known_custom_attributes());
    let mut attributes = BTreeMap::new();
    let mut disabled = BTreeMap::new();
    // 只有尚未装配正式政府规则的旧夹具才消费由展示列表转换出的静态属性种子。
    if world.government_rules().governments.is_empty() {
        for (tag, ids) in &world.institution_rules().reforms {
            let attrs: BTreeSet<_> = ids
                .iter()
                .filter_map(|id| reforms.get(id))
                .flatten()
                .cloned()
                .collect();
            let blocked: BTreeSet<_> = attrs
                .iter()
                .filter_map(|k| {
                    k.strip_prefix("disables_")
                        .filter(|id| id.starts_with("estate_"))
                        .map(str::to_owned)
                })
                .collect();
            if !attrs.is_empty() {
                attributes.insert(tag.clone(), attrs);
            }
            if !blocked.is_empty() {
                disabled.insert(tag.clone(), blocked);
            }
        }
    }
    declarations(stack, "common/estates", macros, diagnostics, |c, f| {
        upsert(&mut rules.definitions, definition(c, f), |d| &d.id);
    });
    declarations(
        stack,
        "common/estate_privileges",
        macros,
        diagnostics,
        |c, f| {
            let owner = rules
                .definitions
                .iter()
                .find(|d| d.privileges.contains(&f.key));
            rules
                .privileges
                .insert(f.key.clone(), privilege(c, f, owner));
        },
    );
    declarations(
        stack,
        "common/estate_agendas",
        macros,
        diagnostics,
        |c, f| {
            let owner = rules
                .definitions
                .iter()
                .find(|d| d.agendas.contains(&f.key));
            rules.agendas.insert(
                f.key.clone(),
                agenda(c, f, owner, rules.agenda_default_days),
            );
        },
    );
    declarations(
        stack,
        "common/estate_crown_land",
        macros,
        diagnostics,
        |c, f| {
            let Some(key) = f.text("key") else {
                c.invalid(f);
                return;
            };
            match f.key.as_str() {
                "bonus" => upsert(
                    &mut rules.crown_land.bonuses,
                    CrownLandBonusDef {
                        key: key.into(),
                        range_from_milli: number(f, "range_from", 1000),
                        range_to_milli: number(f, "range_to", 1000),
                        modifiers: f
                            .get("modifier")
                            .map(|b| c.modifiers(b))
                            .unwrap_or_default(),
                    },
                    |d| &d.key,
                ),
                "interaction" => upsert(
                    &mut rules.crown_land.interactions,
                    CrownLandInteractionDef {
                        id: key.into(),
                        cooldown_months: number(f, "cooldown_months", 1),
                        trigger: c.condition(f, "trigger"),
                        effect: c.effect_block(f, "effect"),
                        ai_will_do: c.weight(f.get("ai_will_do")),
                    },
                    |d| &d.id,
                ),
                _ => c.unknown(f),
            }
        },
    );
    Ok(world
        .with_administration_rules(administration)
        .with_culture_rules(culture)
        .with_estate_access(attributes, disabled)
        .with_opening_estates(rules, opening, history, |tag, date, error| {
            diagnostics.push(ScriptDiagnostic::File {
                path: "history/countries".into(),
                message: format!("country {tag} estate history at {date}: {error}"),
            });
        }))
}

fn number<T: TryFrom<i64> + Default>(f: &Field, key: &str, scale: i64) -> T {
    f.get(key).and_then(|v| v.number(scale)).unwrap_or_default()
}
fn items(f: &Field, key: &str) -> Vec<String> {
    f.get(key).map(|v| v.items.clone()).unwrap_or_default()
}

fn definition(c: &mut Compiler<'_>, f: &Field) -> EstateDef {
    let mut color_rgb = [0; 3];
    for (channel, s) in color_rgb.iter_mut().zip(items(f, "color")) {
        *channel = s.parse().unwrap_or_default();
    }
    let mut influence_modifiers = vec![];
    let mut loyalty_modifiers = vec![];
    let mut custom_names = Vec::new();
    for b in &f.fields {
        let (target, key) = match b.key.as_str() {
            "custom_name" => {
                if let Some(key) = b.text("desc") {
                    custom_names.push((key.to_owned(), c.condition(b, "trigger")));
                }
                continue;
            }
            "influence_modifier" => (&mut influence_modifiers, "influence"),
            "loyalty_modifier" => (&mut loyalty_modifiers, "loyalty"),
            _ => continue,
        };
        target.push(EstateStaticModifierRule {
            desc_key: b.text("desc").unwrap_or_default().into(),
            trigger: c.condition(b, "trigger"),
            value_milli: number(b, key, 1000),
        });
    }
    EstateDef {
        id: f.key.clone(),
        custom_names,
        icon_index: number(f, "icon", 1),
        color_rgb,
        trigger: c.condition(f, "trigger"),
        base_influence_milli: number(f, "base_influence", 1000),
        influence_from_dev_permille: f
            .get("influence_from_dev_modifier")
            .and_then(|x| x.number(1000))
            .unwrap_or(1000),
        country_modifier_happy: c.estate_bundle(f, "country_modifier_happy"),
        country_modifier_neutral: c.estate_bundle(f, "country_modifier_neutral"),
        country_modifier_angry: c.estate_bundle(f, "country_modifier_angry"),
        land_ownership_modifier: c.estate_bundle(f, "land_ownership_modifier"),
        influence_modifiers,
        loyalty_modifiers,
        privileges: items(f, "privileges"),
        agendas: items(f, "agendas"),
    }
}

fn privilege(c: &mut Compiler<'_>, f: &Field, owner: Option<&EstateDef>) -> EstatePrivilegeDef {
    let mut conditional_modifiers = vec![];
    for b in &f.fields {
        let scale = match b.key.as_str() {
            "conditional_modifier" => ConditionalScale::None,
            "influence_scaled_conditional_modifier" => ConditionalScale::Influence,
            "loyalty_scaled_conditional_modifier" => ConditionalScale::Loyalty,
            _ => continue,
        };
        conditional_modifiers.push(ConditionalModifier {
            trigger: c.condition(b, "trigger"),
            bundle: c.estate_bundle(b, "modifier"),
            scale,
            is_bad: b.yes("is_bad"),
        });
    }
    let hook = |c: &mut Compiler<'_>, country: &str, province: &str| {
        let mut effects = c.effect_block(f, country);
        let body = c.effect_block(f, province);
        if !body.is_empty() {
            effects.push(EffectStmt::EveryOwnedProvince {
                limit: TriggerExpr::Always(true),
                body,
            });
        }
        effects
    };
    let mechanics: BTreeSet<_> = items(f, "mechanics").into_iter().collect();
    let mut benefits = c.estate_bundle(f, "benefits");
    for (flag, key) in [
        (
            "enables_cossack_regiments",
            augustus_core::ModifierKey::CanRecruitCossacks,
        ),
        (
            "enables_rajput_regiments",
            augustus_core::ModifierKey::CanRecruitRajputs,
        ),
    ] {
        if mechanics.contains(flag) {
            benefits.modifiers.push((
                key,
                augustus_core::ModifierValue::Flat(augustus_core::Money::ONE),
            ));
        }
    }
    EstatePrivilegeDef {
        id: f.key.clone(),
        estate_id: owner.map(|d| d.id.clone()).unwrap_or_default(),
        icon_id: f.text("icon").unwrap_or_default().into(),
        loyalty_milli: number(f, "loyalty", 100000),
        influence_milli: number(f, "influence", 100000),
        land_share_milli: number(f, "land_share", 1000),
        max_absolutism: number(f, "max_absolutism", 1),
        cooldown_years: number(f, "cooldown_years", 1),
        mechanics,
        is_valid: c.condition(f, "is_valid"),
        can_select: c.condition(f, "can_select"),
        can_revoke: c.condition(f, "can_revoke"),
        benefits,
        penalties: c.estate_bundle(f, "penalties"),
        modifier_by_land_ownership: c.estate_bundle(f, "modifier_by_land_ownership"),
        conditional_modifiers,
        province_previews: f
            .get("on_granted")
            .into_iter()
            .flat_map(|block| &block.fields)
            .filter(|entry| entry.key == "tooltip")
            .flat_map(|block| &block.fields)
            .filter(|entry| {
                matches!(
                    entry.key.as_str(),
                    "add_province_modifier" | "add_permanent_province_modifier"
                )
            })
            .filter_map(|entry| entry.text("name").map(str::to_owned))
            .collect(),
        on_granted: hook(c, "on_granted", "on_granted_province"),
        on_revoked: hook(c, "on_revoked", "on_revoked_province"),
        on_invalid: hook(c, "on_invalid", "on_invalid_province"),
        on_cooldown_expires: c.effect_block(f, "on_cooldown_expires"),
        ai_will_do: c.weight(f.get("ai_will_do")),
    }
}

fn agenda(
    c: &mut Compiler<'_>,
    f: &Field,
    owner: Option<&EstateDef>,
    default_days: u32,
) -> EstateAgendaDef {
    let negative = |c: &mut Compiler<'_>, key: &str| {
        f.get(key)
            .map_or(TriggerExpr::Always(false), |b| c.conditions(b, &[], false))
    };
    EstateAgendaDef {
        id: f.key.clone(),
        estate_id: owner.map(|d| d.id.clone()).unwrap_or_default(),
        max_days_active: f
            .get("max_days_active")
            .and_then(|v| v.number(1))
            .unwrap_or(default_days),
        can_select: c.condition(f, "can_select"),
        selection_weight: c.weight(f.get("selection_weight")),
        pre_effect: c.effect_block(f, "pre_effect"),
        immediate_effect: c.effect_block(f, "immediate_effect"),
        task_requirements: c.condition(f, "task_requirements"),
        fail_if: negative(c, "fail_if"),
        invalid_trigger: negative(c, "invalid_trigger"),
        task_completed_effect: c.effect_block(f, "task_completed_effect"),
        failing_effect: c.effect_block(f, "failing_effect"),
        on_invalid: c.effect_block(f, "on_invalid"),
    }
}

fn read_defines(d: &Defines) -> Result<(EstateRules, CultureRules), Error> {
    let int = |k| d.u32("NCountry", k).map(Option::unwrap_or_default);
    let scaled = |key, scale: i32| -> Result<i32, Error> {
        d.money("NCountry", key)?
            .unwrap_or_default()
            .checked_mul(scale.into())
            .and_then(|v| v.round().try_into().ok())
            .ok_or_else(|| {
                Error::invalid(
                    d.source_path("NCountry", key),
                    format!("{key} out of range"),
                )
            })
    };
    let milli = |k| {
        u32::try_from(scaled(k, 1000)?)
            .map_err(|_| Error::invalid(d.source_path("NCountry", k), format!("negative {k}")))
    };
    let rules = EstateRules {
        angry_threshold_milli: milli("ESTATE_ANGRY_THRESHOLD")?,
        happy_threshold_milli: milli("ESTATE_HAPPY_THRESHOLD")?,
        default_loyalty_milli: milli("ESTATE_DEFAULT_LOYALTY")?,
        loyalty_decay_min_milli: milli("ESTATE_LOYALTY_DECAY_BASE_MIN")?,
        loyalty_decay_max_milli: milli("ESTATE_LOYALTY_DECAY_BASE_MAX")?,
        lost_privilege_loyalty_milli: scaled("ESTATE_DROP_LOYALTY_IF_LOST_PRIVILEDGE", 100000)?,
        influence_per_dev_permille: milli("ESTATE_INFLUENCE_PER_DEV")?,
        max_influence_from_dev_milli: milli("ESTATE_MAX_INFLUENCE_FROM_DEV")?,
        max_concurrent_privileges: int("ESTATE_PRIVILEGES_MAX_CONCURRENT")? as usize,
        influence_levels_milli: [
            milli("ESTATE_INFLUENCE_LEVEL_1")?,
            milli("ESTATE_INFLUENCE_LEVEL_2")?,
            milli("ESTATE_INFLUENCE_LEVEL_3")?,
        ],
        agenda_default_days: int("ESTATE_AGENDA_DEFAULT_MAX_ACTIVE_DAYS")?,
        crown_land: CrownLandRules {
            min_distributed_crownland_milli: milli("ESTATE_MIN_DISTRIBUTED_CROWNLAND")?,
            crownland_influence_milli: milli("ESTATE_CROWNLAND_INFLUENCE")?,
            alert_threshold_milli: milli("CROWN_LANDS_ALERT_THRESHOLD")?,
            ..Default::default()
        },
        ..Default::default()
    };
    let duration = "PS_REMOVE_ACCEPTED_CULTURE_UNREST_DURATION";
    let culture = CultureRules {
        promote_cost_dip: int("PS_ADD_ACCEPTED_CULTURE")?,
        demote_cost_dip: int("PS_REMOVE_ACCEPTED_CULTURE")?,
        min_dev_to_promote: int("CULTURE_MIN_DEVELOPMENT_TO_PROMOTE")?,
        demote_unrest_years: int(duration)?.try_into().map_err(|_| {
            Error::invalid(
                d.source_path("NCountry", duration),
                "culture unrest duration exceeds u16",
            )
        })?,
        ..Default::default()
    };
    Ok((rules, culture))
}
