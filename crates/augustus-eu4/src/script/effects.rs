// SPDX-License-Identifier: GPL-3.0-only

use super::compiler::{Compiler, Field, UnknownContext, scope};
use super::triggers::{country_scope, strict_power_object, strict_scalar_milli};
use augustus_core::{
    FaithResourceKind, MonarchPowerKind, Money, PowerChange, WarSide,
    script::{EffectStmt as E, RelatedCountryKind, RulerDefinition, ScopeKind, WeightSpec},
};

pub(super) fn monarch_skill_bounds(
    defines: &crate::Defines,
    diagnostics: &mut Vec<super::ScriptDiagnostic>,
) -> Option<[u32; 2]> {
    let mut read = |key: &str| {
        defines
            .u32("NCountry", key)
            .inspect_err(|error| {
                diagnostics.push(super::ScriptDiagnostic::File {
                    path: defines.source_path("NCountry", key).into(),
                    message: error.to_string(),
                });
            })
            .ok()
            .flatten()
    };
    let low = read("MONARCH_MIN_SKILL")?;
    let high = read("MONARCH_MAX_SKILL")?;
    (low <= high).then_some([low, high])
}

#[cfg(test)]
#[path = "../../tests/unit/script/court_effects.rs"]
mod court_tests;

fn scalar_arg(f: &Field) -> Option<&str> {
    if !f.fields.is_empty() {
        return None;
    }
    f.value.as_deref().filter(|value| !value.is_empty())
}

fn court_attribute(f: &Field) -> Option<augustus_core::script::CourtAttributeSource> {
    use augustus_core::script::CourtAttributeSource;
    let raw = scalar_arg(f)?;
    if let Some(target) = country_scope(raw) {
        return Some(CourtAttributeSource::Country(target));
    }
    (!raw.contains(':') && scope(raw).is_none())
        .then(|| CourtAttributeSource::Literal(raw.to_owned()))
}

fn optional_attribute(
    f: &Field,
    key: &str,
) -> Option<Option<augustus_core::script::CourtAttributeSource>> {
    f.get(key)
        .map_or(Some(None), |field| court_attribute(field).map(Some))
}

fn progress_delta(f: &Field) -> Option<i64> {
    if !f.fields.is_empty() {
        return None;
    }
    let value = f.value.as_deref()?.trim().parse::<Money>().ok()?;
    let scaled = value.checked_mul(Money::from(1000))?;
    if scaled != scaled.trunc() {
        return None;
    }
    i64::try_from(scaled).ok()
}

fn unlock_arg(f: &Field) -> Option<String> {
    if f.value.is_some() || f.fields.len() != 1 {
        return None;
    }
    let child = &f.fields[0];
    (child.key == "government_reform")
        .then(|| scalar_arg(child))
        .flatten()
        .map(str::to_owned)
}

/// 严格解析资源增量：标量、百万分之一、不丢精度且不溢出。
fn effect_micro(f: &Field) -> Option<i64> {
    if f.op != jomini::text::Operator::Equal || !f.fields.is_empty() {
        return None;
    }
    let raw = f.value.as_deref()?.trim();
    if raw.is_empty()
        || raw
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '$' | '{' | '}' | '"'))
    {
        return None;
    }
    let value = raw.parse::<Money>().ok()?;
    let scaled = value.checked_mul(Money::from(1_000_000))?;
    if scaled != scaled.trunc() {
        return None;
    }
    i64::try_from(scaled).ok()
}

fn aspect_operation(key: &str) -> Option<fn(String) -> augustus_core::AspectChange> {
    use augustus_core::AspectChange::*;
    match key {
        "add_church_aspect" => Some(Add),
        "remove_church_aspect" => Some(Remove),
        "unlock_church_aspect" => Some(Unlock),
        _ => None,
    }
}

fn faith_kind(key: &str) -> Option<FaithResourceKind> {
    Some(match key {
        "add_piety" => FaithResourceKind::Piety,
        "add_karma" => FaithResourceKind::Karma,
        "add_harmony" => FaithResourceKind::Harmony,
        "add_fervor" => FaithResourceKind::Fervor,
        "add_church_power" => FaithResourceKind::ChurchPower,
        _ => return None,
    })
}

/// `change_religion` 的严格目标解析：注册字面 ID 或现有作用域引用。
fn religion_effect(f: &Field) -> Option<E> {
    if f.op != jomini::text::Operator::Equal || !f.fields.is_empty() {
        return None;
    }
    let raw = f.value.as_deref()?;
    if raw.is_empty()
        || raw.trim() != raw
        || raw
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '$' | '{' | '}' | '"'))
        || matches!(raw, "yes" | "no" | "true" | "false")
    {
        return None;
    }
    if raw.starts_with("event_target:") || raw.starts_with("global_event_target:") {
        return scope(raw).map(E::ChangeReligionScoped);
    }
    // variable:/new_variable: 等特殊 token 本期未接，拒绝而不是落库成原始字符串。
    if raw.contains(':') {
        return None;
    }
    if let Some(target) = scope(raw) {
        return Some(E::ChangeReligionScoped(target));
    }
    Some(E::ChangeReligion(raw.to_owned()))
}

/// 与政府改制配套、但尚未实现的已知动作；在事件执行路径中与政府写入同现即拒绝。
fn government_companion_key(key: &str) -> bool {
    matches!(
        key,
        "lose_reforms" | "adopt_reform_progress" | "add_government_power" | "set_government_power"
    ) || key.starts_with("add_government_power")
        || key.ends_with("_government_power")
}

impl Compiler<'_> {
    fn diplomatic_court_effects(&self) -> bool {
        self.path.starts_with("common/new_diplomatic_actions")
            || self.path.starts_with("common/peace_treaties")
    }

    fn define_ruler(&mut self, f: &Field, saved: Option<&Field>) -> Option<E> {
        use super::action_declarations::{boolean, fields};
        if !fields(
            self,
            f,
            &[
                "name",
                "dynasty",
                "culture",
                "religion",
                "change_adm",
                "change_dip",
                "change_mil",
                "min_age",
                "male",
            ],
        ) || f.fields.iter().any(|arg| scalar_arg(arg).is_none())
        {
            return None;
        }
        let advisor_name_from = match saved {
            Some(s)
                if fields(self, s, &["key", "type", "scope"])
                    && s.text("type") == Some("advisor")
                    && scalar_arg(s.get("key")?)? == f.text("name")? =>
            {
                Some(country_scope(s.text("scope")?)?)
            }
            None if f.get("name").is_none() => None,
            _ => return None,
        };
        let change = |key| f.text(key).map_or(Some(0), |v| v.parse().ok());
        let min_age = f.text("min_age").map(str::parse::<i16>).transpose().ok()?;
        if min_age.is_some_and(|age| age < 0) {
            return None;
        }
        Some(E::DefineRuler(RulerDefinition {
            advisor_name_from,
            dynasty_from: f
                .text("dynasty")
                .map_or(Some(None), |id| country_scope(id).map(Some))?,
            culture_from: country_scope(f.text("culture")?)?,
            religion_from: f
                .text("religion")
                .map_or(Some(None), |id| country_scope(id).map(Some))?,
            skill_changes: [
                change("change_adm")?,
                change("change_dip")?,
                change("change_mil")?,
            ],
            min_age,
            male: f.get("male").map_or(Some(None), |v| boolean(v).map(Some))?,
        }))
    }

    pub fn effects(&mut self, f: &Field, skip: &[&str]) -> Vec<E> {
        self.effects_fields(&f.fields, skip)
    }

    pub(crate) fn effects_fields(&mut self, fields: &[Field], skip: &[&str]) -> Vec<E> {
        let mut result = vec![];
        let mut fields = fields
            .iter()
            .filter(|x| !skip.contains(&x.key.as_str()))
            .peekable();
        while let Some(x) = fields.next() {
            let effects = self.nested(x, |c| {
                if x.op != jomini::text::Operator::Equal {
                    c.invalid(x);
                    return vec![E::UnsupportedNamed(x.key.clone())];
                }
                // A scripted effect may expand to an if, with its continuation in the caller.
                if matches!(x.key.as_str(), "else" | "else_if")
                    && let Some(E::If {
                        branches,
                        otherwise,
                    }) = result.last_mut()
                    && otherwise.is_empty()
                {
                    if x.key == "else_if" {
                        branches.push((c.limit(x), c.effects(x, &["limit"])));
                    } else {
                        *otherwise = c.effects(x, &[]);
                    }
                    return vec![];
                }
                if x.key == "if" {
                    let mut branches = vec![(c.limit(x), c.effects(x, &["limit", "else"]))];
                    while let Some(other) = fields.next_if(|y| y.key == "else_if") {
                        branches.push((c.limit(other), c.effects(other, &["limit", "else"])));
                    }
                    let otherwise = fields
                        .next_if(|y| y.key == "else")
                        .or_else(|| x.get("else"))
                        .map_or_else(Vec::new, |y| c.effects(y, &[]));
                    return vec![E::If {
                        branches,
                        otherwise,
                    }];
                }
                if let Some(def) = c.effect_definition(&x.key)
                    // Mission preview buttons have no simulation state. Expanding the
                    // complete UI macro here exhausts the parent effect's node budget.
                    && x.key != "update_mission_previews"
                    && !(x.key == "add_stability_or_adm_power" && x.number::<i32>(1).is_some())
                {
                    // Preserve the expanded branches for diagnostics and runtime selection.
                    return c
                        .expand(x, def, |c, b| c.effects(b, &[]))
                        .unwrap_or_else(|| {
                            if aspect_operation(&x.key).is_some() {
                                vec![E::InvalidFaithEffect(x.key.clone())]
                            } else {
                                vec![E::Unsupported]
                            }
                        });
                }
                // 紧邻的保存和取用合成一条指令，临时名字和人物不会越过本次效果链。
                if c.diplomatic_court_effects() {
                    if x.key == "set_saved_name"
                        && let Some(next) = fields.next_if(|y| y.key == "define_ruler")
                    {
                        return vec![c.define_ruler(next, Some(x)).unwrap_or_else(|| {
                            c.invalid(next);
                            E::UnsupportedNamed(next.key.clone())
                        })];
                    }
                    if let [child] = x.fields.as_slice()
                        && !x.non_object
                        && child.key == "exile_heir_as"
                        && let Some(key) = super::action_declarations::scalar(child)
                        && let Some(source) = country_scope(&x.key)
                        && fields
                            .next_if(|y| {
                                y.key == "set_heir"
                                    && super::action_declarations::scalar(y) == Some(key)
                            })
                            .is_some()
                    {
                        return vec![E::TransferHeir(source)];
                    }
                }
                match x.key.as_str() {
                    // 政府机制按实际效果判定交互是否可用，纯提示不参与装配。
                    "tooltip" | "custom_tooltip"
                        if (x.key == "tooltip" || x.non_object)
                            && c.path.starts_with("common/government_mechanics") =>
                    {
                        vec![]
                    }
                    "tooltip" if !x.non_object => vec![E::PreviewEffects(c.effects(x, &[]))],
                    "tooltip" | "log" => vec![],
                    "custom_tooltip" => match scalar_arg(x) {
                        Some(key) => vec![E::ScriptDescription(key.into())],
                        None => c.effects(x, &["tooltip"]),
                    },
                    "hidden_effect" | "effect" => c.effects(x, &["tooltip"]),
                    "grant_independence" if matches!(x.value.as_deref(), Some("no" | "false")) => {
                        Vec::new()
                    }
                    _ => vec![c.effect(x).unwrap_or_else(|| {
                        c.invalid(x);
                        E::UnsupportedNamed(x.key.clone())
                    })],
                }
            });
            result.extend(effects.unwrap_or_else(|| vec![E::Unsupported]));
        }
        result
    }
    fn limit(&mut self, f: &Field) -> augustus_core::script::TriggerExpr {
        if f.get("limit").is_none() {
            self.invalid(f);
            return augustus_core::script::TriggerExpr::Unsupported;
        }
        self.condition(f, "limit")
    }
    fn effect(&mut self, f: &Field) -> Option<E> {
        let k = f.key.as_str();
        let v = f.value.as_deref();
        let flag = || match v? {
            "yes" | "true" => Some(true),
            "no" | "false" => Some(false),
            _ => None,
        };
        if let Some(operation) = aspect_operation(k) {
            let action = v
                .or_else(|| f.text("church_aspect"))
                .map(|id| operation(id.to_owned()));
            return Some(match action {
                Some(augustus_core::AspectChange::Unlock(_)) if !self.macros.synthetic => {
                    self.invalid(f);
                    E::InvalidFaithEffect(k.into())
                }
                Some(action) => E::ChurchAspect(action),
                None => {
                    self.invalid(f);
                    E::InvalidFaithEffect(k.into())
                }
            });
        }
        let days = |key| f.get(key).map_or(Some(0), |x| x.number(1));
        Some(match k {
            "trigger_switch" => {
                let key = f.text("on_trigger")?;
                let mut branches = Vec::new();
                for arm in &f.fields {
                    if matches!(arm.key.as_str(), "on_trigger" | "fallback") {
                        continue;
                    }
                    let mut test = f.get("on_trigger")?.clone();
                    test.key = key.into();
                    test.value = Some(arm.key.clone());
                    branches.push((self.trigger(&test)?, self.effects(arm, &[])));
                }
                E::If {
                    branches,
                    otherwise: f
                        .get("fallback")
                        .map_or_else(Vec::new, |x| self.effects(x, &[])),
                }
            }
            "while" => E::While {
                limit: self.limit(f),
                body: self.effects(f, &["limit"]),
            },
            "every_core_province"
            | "every_known_country"
            | "random_known_country"
            | "random_neighbor_country"
            | "random_neighbor_province"
            | "random_subject_country" => {
                use augustus_core::script::Selection::*;
                E::Iterate {
                    selection: match k {
                        "every_core_province" => EveryCore,
                        "every_known_country" => EveryKnown,
                        "random_known_country" => RandomKnown,
                        "random_neighbor_country" => RandomNeighborCountry,
                        "random_neighbor_province" => RandomNeighborProvince,
                        _ => RandomSubject,
                    },
                    limit: self.condition(f, "limit"),
                    body: self.effects(f, &["limit"]),
                }
            }
            "change_tag"
                if matches!(scope(v?)?, augustus_core::script::ScopeRef::CountryTag(_)) =>
            {
                E::ChangeTag(v?.into())
            }
            "inherit" => E::Inherit(scope(v?)?),
            "set_government_rank" => {
                E::SetGovernmentRank(f.number::<u8>(1).filter(|r| (1..=3).contains(r))?)
            }
            "swap_non_generic_missions" if flag()? => E::SwapNonGenericMissions,
            "swap_free_idea_group" if flag()? => E::SwapFreeIdeaGroup,
            "complete_mission" => E::CompleteMission(v?.into()),
            "change_province_name" => E::ChangeProvinceName(v?.into()),
            "goto" | "update_mission_previews" | "hide_ambient_object" | "show_ambient_object" => {
                E::Presentation(k.into())
            }
            "change_adm" => E::ChangeSkill(augustus_core::MonarchPowerKind::Adm, f.number(1)?),
            "change_dip" => E::ChangeSkill(augustus_core::MonarchPowerKind::Dip, f.number(1)?),
            "change_mil" => E::ChangeSkill(augustus_core::MonarchPowerKind::Mil, f.number(1)?),
            "set_ruler_culture" => {
                E::SetCourtCulture(augustus_core::court::Role::Ruler, court_attribute(f)?)
            }
            "set_heir_culture" => {
                E::SetCourtCulture(augustus_core::court::Role::Heir, court_attribute(f)?)
            }
            "set_consort_culture" => {
                E::SetCourtCulture(augustus_core::court::Role::Consort, court_attribute(f)?)
            }
            "set_ruler_religion" => {
                E::SetCourtReligion(augustus_core::court::Role::Ruler, court_attribute(f)?)
            }
            "set_heir_religion" => {
                E::SetCourtReligion(augustus_core::court::Role::Heir, court_attribute(f)?)
            }
            "set_consort_religion" => {
                E::SetCourtReligion(augustus_core::court::Role::Consort, court_attribute(f)?)
            }
            "add_casus_belli" | "declare_war_with_cb" => {
                use augustus_core::CasusBelli::*;
                let cb = match f.text("type").or_else(|| f.text("casus_belli"))? {
                    "cb_insult" => Insult,
                    "cb_restore_personal_union" => RestoreUnion,
                    "cb_independence_war" if k == "declare_war_with_cb" => ColonialIndependence,
                    "cb_trade_war" if k == "declare_war_with_cb" => TradeWar,
                    "cb_claim_throne" if k == "declare_war_with_cb" => ClaimThrone,
                    _ => return None,
                };
                if k == "add_casus_belli" {
                    E::AddCasusBelli {
                        target: scope(f.text("target")?)?,
                        cb,
                        months: f.get("months")?.number(1)?,
                    }
                } else {
                    E::DeclareWarWithCb(scope(f.text("who")?)?, cb)
                }
            }
            "add_accepted_culture_or_dip_power" => {
                E::AddAcceptedCultureOrDipPower(f.text("culture")?.into(), f.yes("dip_reward"))
            }
            "dismantle_empire_of_china" if flag()? => {
                E::SetGlobalFlag("empire_of_china_dismantled".into())
            }
            "add_devastation" => E::AddDevastation(v?.parse().ok()?),
            "change_price" => E::ChangePrice {
                good: f.text("trade_goods")?.into(),
                key: f.text("key")?.into(),
                delta: f.text("value")?.parse().ok()?,
                days: f.get("duration")?.number::<i32>(1).filter(|d| *d >= -1)?,
            },
            "add_unrest" => E::AddUnrest(f.number(1000)?),
            "define_advisor" => E::DefineAdvisor {
                culture: optional_attribute(f, "culture")?,
                religion: optional_attribute(f, "religion")?,
                kind: f.text("type")?.into(),
                skill: f.get("skill").map_or(Some(1), |s| s.number(1))?,
                name: f.text("name").map(str::to_owned),
                location: match f.text("location") {
                    None | Some("capital" | "capital_scope") => None,
                    Some(id) => Some(id.parse().ok()?),
                },
                discounted: f.yes("discount"),
            },
            "remove_advisor" => E::RemoveAdvisor(v?.into()),
            "add_inflation" => E::AddInflation(v?.parse().ok()?),
            "add_republican_tradition" => E::AddRepublicanTradition(f.number(1000)?),
            "add_devotion" => E::AddDevotion(f.number(1000)?),
            "add_horde_unity" => E::AddHordeUnity(f.number(1000)?),
            "free_vassal" => E::FreeVassal(scope(v?)?),
            "release" => E::Release(scope(v?)?),
            "dismantle_hre" if flag()? => E::DismantleHre,
            "remove_accepted_culture" => E::RemoveAcceptedCulture(v?.into()),
            "change_technology_group" => E::ChangeTechnologyGroup(v?.into()),
            "change_unit_type" => E::ChangeUnitType(v?.into()),
            "change_trade_goods" => E::ChangeTradeGoods(v?.into()),
            "rename_capital" => E::RenameCapital(v?.into()),
            "vassalize" => E::CreateVassal(scope(v?)?),
            "add_estate_loyalty" => E::AddEstateLoyalty {
                estate: f.text("estate")?.into(),
                value_milli: f.get("loyalty")?.number(1000)?,
            },
            "add_estate_influence_modifier" => E::AddEstateInfluenceModifier {
                estate: f.text("estate")?.into(),
                desc_key: f.text("desc")?.into(),
                value_milli: f.get("influence")?.number(1000)?,
                duration_days: days("duration")?,
            },
            "add_estate_loyalty_modifier" => E::AddEstateLoyaltyModifier {
                estate: f.text("estate")?.into(),
                desc_key: f.text("desc")?.into(),
                value_milli: f.get("loyalty")?.number(1000)?,
                duration_days: days("duration")?,
            },
            "change_estate_land_share" => E::ChangeEstateLandShare {
                estate: f.text("estate")?.into(),
                share_milli: f.get("share")?.number(1000)?,
            },
            "set_estate_privilege" => E::SetEstatePrivilege(v?.into()),
            "remove_estate_privilege" => E::RemoveEstatePrivilege(v?.into()),
            "add_years_of_estate_land_income" => E::AddYearsOfEstateLandIncome(f.number(1000)?),
            "auto_complete_estate_agenda" if v == Some("yes") => E::AutoCompleteEstateAgenda,
            "add_imperial_influence" => E::AddImperialInfluence(f.number(1000)?),
            "add_papal_influence" => E::AddPapalInfluence(f.number(1000)?),
            "add_reform_desire" => E::AddReformDesire(f.number(100000)?),
            "add_reform_desire_scale" => E::AddReformDesireScale(f.number(1000)?),
            "add_curia_treasury" => E::AddCuriaTreasury(f.number(1)?),
            "add_power_projection" => E::AddPowerProjection(
                f.named("type").next()?.value.clone()?,
                f.named("amount").next()?.number(1000)?,
            ),
            "add_mercantilism" => E::AddMercantilism(f.number(1000)?),
            "set_capital" => E::SetCapital(scope(v?)?),
            "center_of_trade" => E::SetTradeCenter(v?.parse().ok()?),
            "add_center_of_trade_level" => E::AddTradeCenterLevel(v?.parse().ok()?),
            "set_in_empire" => E::SetInEmpire(flag()?),
            "elector" => E::Elector(flag()?),
            "set_hre_religion_treaty" => E::SetHreReligionTreaty(flag()?),
            "imperial_ban_allowed" => E::ImperialBanAllowed(flag()?),
            "internal_hre_cb" => E::InternalHreCb(flag()?),
            "hre_inheritable" => E::HreInheritable(flag()?),
            "enable_imperial_realm_war" => E::EnableImperialRealmWar(flag()?),
            "add_reform_center" => E::AddReformCenter(v?.into()),
            "every_elector" => E::EveryElector {
                limit: self.condition(f, "limit"),
                body: self.effects(f, &["limit"]),
            },
            "add_absolutism" => E::AddAbsolutism(f.number(1000)?),
            "add_splendor" => E::AddSplendor(f.number(1)?),
            "add_disaster_progress" => E::AddDisasterProgress {
                id: f.text("disaster")?.into(),
                value_milli: f.get("value")?.number(1000)?,
            },
            "end_disaster" => E::EndDisaster(v?.into()),
            "enable_religion" => E::EnableReligion(v?.into()),
            "create_colony" => E::CreateColony(v?.parse().ok()?),
            "add_colonysize" => E::AddColonysize(f.number(1)?),
            "add_nationalism" => E::AddNationalism(f.number(1)?),
            "spawn_rebels" => E::SpawnRebels {
                kind: f.text("type").unwrap_or_default().into(),
                size: f.text("size").unwrap_or("1").parse().ok()?,
                friend: f.text("friend").and_then(super::compiler::scope),
                leader: f.text("leader").map(str::to_owned),
                religion: f.text("religion").map(str::to_owned),
                culture: f.text("culture").map(str::to_owned),
                win: f.yes("win"),
                separatists_target: f
                    .text("separatists_target")
                    .and_then(super::compiler::scope),
            },
            "every_country" => E::EveryCountry {
                limit: self.condition(f, "limit"),
                body: self.effects(f, &["limit"]),
            },
            "random_country" => E::RandomCountry {
                limit: self.condition(f, "limit"),
                body: self.effects(f, &["limit"]),
            },
            "every_neighbor_country" => E::EveryNeighborCountry {
                limit: self.condition(f, "limit"),
                body: self.effects(f, &["limit"]),
            },
            "every_neighbor_province" => E::EveryNeighborProvince {
                limit: self.condition(f, "limit"),
                body: self.effects(f, &["limit"]),
            },
            "every_subject_country" => E::EverySubjectCountry {
                limit: self.condition(f, "limit"),
                body: self.effects(f, &["limit"]),
            },
            "every_ally" | "every_war_enemy_country" if !f.non_object => E::RelatedCountries {
                kind: match k {
                    "every_ally" => RelatedCountryKind::Allies,
                    "every_war_enemy_country" => RelatedCountryKind::WarEnemies,
                    _ => RelatedCountryKind::RandomSubject,
                },
                limit: self.condition(f, "limit"),
                body: self.effects(f, &["limit"]),
            },
            "save_event_target_as" => E::SaveEventTargetAs(v?.into()),
            "save_global_event_target_as" => E::SaveGlobalEventTargetAs(v?.into()),
            "clear_global_event_target" => E::ClearGlobalEventTarget(v?.into()),
            "every_province" => E::EveryProvince {
                limit: self.condition(f, "limit"),
                body: self.effects(f, &["limit"]),
            },
            "add_stability_or_adm_power" => {
                E::AddStabilityOrAdmPower(if v == Some("yes") { 1 } else { f.number(1)? })
            }
            "every_owned_province" => E::EveryOwnedProvince {
                limit: self.condition(f, "limit"),
                body: self.effects(f, &["limit"]),
            },
            "random_owned_province" => E::RandomOwnedProvince {
                limit: self.condition(f, "limit"),
                body: self.effects(f, &["limit"]),
            },
            "random" => E::Random {
                chance_milli: f.get("chance")?.number(10)?,
                body: self.effects(f, &["chance"]),
            },
            "random_list" => E::RandomList(
                f.fields
                    .iter()
                    .filter_map(|x| {
                        let Some(base_milli) = x
                            .key
                            .parse::<Money>()
                            .ok()
                            .and_then(|n| n.checked_mul(1000.into()))
                            .and_then(|n| u64::try_from(n.round()).ok())
                        else {
                            self.invalid(x);
                            return None;
                        };
                        Some((
                            WeightSpec {
                                base_milli,
                                modifiers: self.factors(x),
                            },
                            self.effects(x, &["modifier"]),
                        ))
                    })
                    .collect(),
            ),
            "add_liberty_desire" => E::AddLibertyDesire(f.number(1)?),
            "add_tariff_value" => E::AddTariffValue(f.number(1000)?),
            "create_general" => E::CreateGeneral(f.get("tradition")?.number(1)?),
            "change_country_color" if !f.non_object && f.fields.len() == 1 => {
                let source = &f.fields[0];
                if source.op != jomini::text::Operator::Equal || !source.fields.is_empty() {
                    return None;
                }
                match source.key.as_str() {
                    "country" => E::CopyCountryColor(country_scope(scalar_arg(source)?)?),
                    "color" => {
                        let [r, g, b] = source.items.as_slice() else {
                            return None;
                        };
                        E::ChangeCountryColor([r.parse().ok()?, g.parse().ok()?, b.parse().ok()?])
                    }
                    _ => return None,
                }
            }
            "restore_country_color" if scalar_arg(f) == Some("yes") => E::RestoreCountryColor,
            "override_country_name" => {
                let key = scalar_arg(f)?;
                if matches!(key, "yes" | "no" | "true" | "false")
                    || !key
                        .chars()
                        .all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.'))
                {
                    return None;
                }
                E::OverrideCountryName(key.into())
            }
            "restore_country_name" if scalar_arg(f) == Some("yes") => E::RestoreCountryName,
            "unlock_diplomatic_action"
                if f.value.is_none()
                    && f.fields.iter().all(|child| {
                        matches!(child.key.as_str(), "type" | "custom_tooltip")
                            && scalar_arg(child).is_some()
                    })
                    && f.fields.iter().filter(|child| child.key == "type").count() == 1 =>
            {
                E::UnlockDiplomaticAction(f.text("type")?.into())
            }
            "add_ruler_personality"
            | "remove_ruler_personality"
            | "add_heir_personality"
            | "remove_heir_personality"
            | "add_consort_personality"
            | "remove_consort_personality" => {
                use augustus_core::court::Role;
                E::ChangePersonality(
                    if k.contains("_heir_") {
                        Role::Heir
                    } else if k.contains("_consort_") {
                        Role::Consort
                    } else {
                        Role::Ruler
                    },
                    v?.into(),
                    k.starts_with("add_"),
                )
            }
            "set_ruler_flag" | "clr_ruler_flag" => E::RulerFlag(v?.into(), k == "set_ruler_flag"),
            "add_ruler_modifier" => E::RulerModifier(
                f.text("name")?.into(),
                f.get("duration").map_or(Some(-1), |n| n.number(1))?,
            ),
            "define_ruler" if self.diplomatic_court_effects() => self.define_ruler(f, None)?,
            "define_ruler" | "define_heir" | "define_consort" if f.value.is_none() => {
                use augustus_core::court::{Definition, Role};
                E::DefinePerson(
                    if k == "define_consort" {
                        Role::Consort
                    } else if k == "define_heir" {
                        Role::Heir
                    } else {
                        Role::Ruler
                    },
                    Box::new(Definition {
                        culture: optional_attribute(f, "culture")?,
                        religion: optional_attribute(f, "religion")?,
                        name: f.text("name").map(str::to_owned),
                        dynasty: f.text("dynasty").map(str::to_owned),
                        age: f.get("age").and_then(|n| n.number(1)),
                        female: f.text("female").map(|v| v == "yes"),
                        claim: f.get("claim").and_then(|n| n.number(1)),
                        skills: ["adm", "dip", "mil"].map(|k| {
                            f.get(k)
                                .or_else(|| f.get(&k.to_uppercase()))
                                .and_then(|n| n.number(1))
                        }),
                    }),
                )
            }
            "set_country_flag" => E::SetCountryFlag(v?.into()),
            "clr_country_flag" => E::ClrCountryFlag(v?.into()),
            "spawn_center_of_revolution" if matches!(v, Some("root" | "ROOT")) => E::Scope(
                augustus_core::script::ScopeRef::Root,
                vec![E::SpawnCenterOfRevolution],
            ),
            "spawn_center_of_revolution" if v == Some("yes") => E::SpawnCenterOfRevolution,
            "remove_center_of_revolution" if v == Some("yes") => E::RemoveCenterOfRevolution,
            "set_revolution_in_province" if matches!(v, Some("yes" | "no")) => {
                E::SetRevolutionInProvince(v == Some("yes"))
            }
            "set_revolution_target" if matches!(v, Some("ROOT" | "root")) => E::Scope(
                augustus_core::script::ScopeRef::Root,
                vec![E::SetRevolutionTarget(true)],
            ),
            "set_revolution_target" if matches!(v, Some("yes" | "no" | "---")) => {
                E::SetRevolutionTarget(v == Some("yes"))
            }
            "add_revolutionary_zeal" => E::AddRevolutionaryZeal(f.number(1000)?),
            "kill_ruler" if v == Some("yes") => E::KillRuler,
            "kill_heir" if v == Some("yes") || (!f.non_object && f.fields.is_empty()) => {
                E::KillHeir
            }
            "kill_heir"
                if self.diplomatic_court_effects()
                    && super::action_declarations::fields(self, f, &["allow_new_heir"])
                    && f.get("allow_new_heir").is_none_or(|arg| {
                        super::action_declarations::boolean(arg) == Some(false)
                    }) =>
            {
                E::KillHeir
            }
            "set_global_flag" => E::SetGlobalFlag(v?.into()),
            "clr_global_flag" => E::ClrGlobalFlag(v?.into()),
            "set_province_flag" => E::SetProvinceFlag(v?.into()),
            "clr_province_flag" => E::ClrProvinceFlag(v?.into()),
            "add_church_power"
            | "add_piety"
            | "add_karma"
            | "add_harmony"
            | "add_fervor"
            | "add_patriarch_authority" => match effect_micro(f) {
                Some(delta) if k == "add_patriarch_authority" => E::AddPatriarchAuthority(delta),
                Some(delta_micro) => E::AddFaithResource {
                    kind: faith_kind(k)?,
                    delta_micro,
                },
                None => {
                    self.invalid(f);
                    E::InvalidFaithEffect(k.to_owned())
                }
            },
            "change_religion" => match religion_effect(f) {
                Some(effect) => effect,
                None => {
                    self.invalid(f);
                    E::InvalidFaithEffect(k.to_owned())
                }
            },
            "change_primary_culture" => E::ChangePrimaryCulture(v?.into()),
            "add_accepted_culture" => E::AddAcceptedCulture(v?.into()),
            "change_culture" => E::ChangeCulture(v?.into()),
            "add_building" => E::AddBuilding(v?.into()),
            "remove_building" => E::RemoveBuilding(v?.into()),
            "add_subjects_development_ducats" | "add_subjects_development_manpower" => {
                let [factor] = f.fields.as_slice() else {
                    return None;
                };
                if f.non_object
                    || !f.items.is_empty()
                    || factor.key != "multiplier"
                    || factor.op != jomini::text::Operator::Equal
                {
                    return None;
                }
                let multiplier = factor.number::<i64>(1000).filter(|rate| *rate >= 0)?;
                if k == "add_subjects_development_ducats" {
                    E::AddSubjectsDevelopmentDucats(multiplier)
                } else {
                    E::AddSubjectsDevelopmentManpower(multiplier)
                }
            }
            "add_treasury" => E::AddTreasury(f.number(1000)?),
            "add_years_of_income" => E::AddYearsOfIncome(f.number(1000)?),
            "add_war_exhaustion" => E::AddWarExhaustion(f.number(1000)?),
            "add_isolationism" => match scalar_arg(f)
                .filter(|_| f.op == jomini::text::Operator::Equal)
                .and_then(|v| v.parse::<i32>().ok())
            {
                Some(delta) => E::AddIsolationism(delta),
                None => {
                    self.invalid(f);
                    E::InvalidFaithEffect(k.to_owned())
                }
            },
            "add_doom" => match effect_micro(f) {
                Some(delta) => E::AddDoom(delta),
                None => {
                    self.invalid(f);
                    E::InvalidFaithEffect(k.to_owned())
                }
            },
            "add_corruption" => E::AddCorruption(effect_micro(f)?),
            "create_alliance" | "break_alliance" => E::Alliance(scope(v?)?, k == "create_alliance"),
            "join_trade_league" => E::JoinTradeLeague(country_scope(scalar_arg(f)?)?),
            "add_historical_friend" | "remove_historical_friend" => {
                E::HistoricalFriend(country_scope(scalar_arg(f)?)?, k == "add_historical_friend")
            }
            "join_all_defensive_wars_of" | "join_all_offensive_wars_of" => E::JoinWarsOf {
                who: country_scope(scalar_arg(f)?)?,
                side: if k == "join_all_defensive_wars_of" {
                    WarSide::Defender
                } else {
                    WarSide::Attacker
                },
            },
            "white_peace" => E::WhitePeace(country_scope(scalar_arg(f)?)?),
            "create_subject" => E::CreateSubject {
                type_id: f.text("subject_type")?.into(),
                target: scope(f.text("subject").or_else(|| f.text("who"))?)?,
                keep_liberty_desire: f.yes("keep_liberty_desire"),
            },
            "change_subject_type" => E::ChangeSubjectType {
                type_id: f.text("subject_type")?.into(),
                keep_liberty_desire: f.yes("keep_liberty_desire"),
            },
            "create_vassal" => E::CreateVassal(scope(v?)?),
            "create_union" => E::CreateUnion(scope(v?)?),
            "grant_independence" if matches!(v, Some("yes" | "true")) => E::GrantIndependence,
            "grant_independence" if !f.non_object && f.fields.len() == 1 => {
                if super::action_declarations::boolean(f.get("keep_liberty_desire")?)? {
                    E::GrantIndependenceKeepingLiberty
                } else {
                    E::GrantIndependence
                }
            }
            "add_truce_with" => E::AddTruce(scope(v?)?),
            "add_sailors" => E::AddSailors(f.number(1)?),
            "add_yearly_sailors" => E::AddYearlySailors(f.number(1000)?),
            "add_adm_tech" | "add_dip_tech" | "add_mil_tech" => {
                use augustus_core::MonarchPowerKind::*;
                E::AddTechnology(
                    match k {
                        "add_adm_tech" => Adm,
                        "add_dip_tech" => Dip,
                        _ => Mil,
                    },
                    v?.parse().ok()?,
                )
            }
            "add_manpower" => E::AddManpower(f.number(1000)?),
            "add_yearly_manpower" => E::AddYearlyManpower(f.number(1000)?),
            "add_government_reform" => match scalar_arg(f) {
                Some(id) => E::AddGovernmentReform(id.to_owned()),
                None => {
                    self.invalid(f);
                    E::InvalidGovernmentEffect(k.to_owned())
                }
            },
            "remove_government_reform" => match scalar_arg(f) {
                Some(id) => E::RemoveGovernmentReform(id.to_owned()),
                None => {
                    self.invalid(f);
                    E::InvalidGovernmentEffect(k.to_owned())
                }
            },
            "change_government" => match scalar_arg(f) {
                Some(kind) => E::ChangeGovernment(kind.to_owned()),
                None => {
                    self.invalid(f);
                    E::InvalidGovernmentEffect(k.to_owned())
                }
            },
            "change_government_reform_progress" => match progress_delta(f) {
                Some(delta) => E::ChangeGovernmentReformProgress(delta),
                None => {
                    self.invalid(f);
                    E::InvalidGovernmentEffect(k.to_owned())
                }
            },
            "unlock_government_reform" => match unlock_arg(f) {
                Some(id) => E::UnlockGovernmentReform(id),
                None => {
                    self.invalid(f);
                    E::InvalidGovernmentEffect(k.to_owned())
                }
            },
            "add_local_autonomy" => E::AddLocalAutonomy(f.number(1000)?),
            "add_local_autonomy_no_authority_effect" => {
                match strict_scalar_milli(f).and_then(|value| i32::try_from(value).ok()) {
                    Some(value) if f.op == jomini::text::Operator::Equal => {
                        E::AddLocalAutonomyNoAuthorityEffect(value)
                    }
                    _ => {
                        self.invalid(f);
                        E::InvalidGovernmentEffect(k.to_owned())
                    }
                }
            }
            "add_government_power" | "set_government_power" => {
                let add = k == "add_government_power";
                match strict_power_object(f, true, add) {
                    Some((mechanic_id, power_id, Some(value), scaled))
                        if f.op == jomini::text::Operator::Equal =>
                    {
                        E::GovernmentPowerChange {
                            mechanic_id,
                            power_id,
                            change: match (add, scaled) {
                                (true, true) => PowerChange::AddMilli(value),
                                (true, false) => PowerChange::AddUnscaledMilli(value),
                                (false, _) => PowerChange::SetMilli(value),
                            },
                        }
                    }
                    _ => {
                        self.invalid(f);
                        E::InvalidGovernmentEffect(k.to_owned())
                    }
                }
            }
            "freeze_government_power" | "unfreeze_government_power" => {
                match strict_power_object(f, false, false) {
                    Some((mechanic_id, power_id, None, _))
                        if f.op == jomini::text::Operator::Equal =>
                    {
                        E::GovernmentPowerChange {
                            mechanic_id,
                            power_id,
                            change: if k == "freeze_government_power" {
                                PowerChange::Freeze
                            } else {
                                PowerChange::Unfreeze
                            },
                        }
                    }
                    _ => {
                        self.invalid(f);
                        E::InvalidGovernmentEffect(k.to_owned())
                    }
                }
            }
            "add_adm_power" => E::AddAdmPower(f.number(1)?),
            "add_dip_power" => E::AddDipPower(f.number(1)?),
            "add_mil_power" => E::AddMilPower(f.number(1)?),
            "adm_power_cost" | "dip_power_cost" | "mil_power_cost" => E::MonarchPowerCost(
                match k {
                    "adm_power_cost" => MonarchPowerKind::Adm,
                    "dip_power_cost" => MonarchPowerKind::Dip,
                    _ => MonarchPowerKind::Mil,
                },
                scalar_arg(f)?.parse().ok()?,
            ),
            "add_stability" => E::AddStability(f.number(1)?),
            "add_prestige" => E::AddPrestige(f.number(1000)?),
            "add_army_tradition" => E::AddArmyTradition(Money::new(effect_micro(f)?, 6)),
            "add_navy_tradition" => E::AddNavyTradition(Money::new(effect_micro(f)?, 6)),
            "add_army_professionalism" => {
                E::AddArmyProfessionalism(Money::new(effect_micro(f)?, 6))
            }
            "add_legitimacy" => E::AddLegitimacy(f.number(1000)?),
            "set_variable" | "change_variable" | "subtract_variable" | "multiply_variable"
            | "divide_variable" => {
                use augustus_core::script::VariableOp::*;
                let (name, value, op) = f.variable()?;
                if op != jomini::text::Operator::Equal {
                    return None;
                }
                if k == "subtract_variable" {
                    if let augustus_core::script::VariableOperand::Literal(_) = &value {
                        strict_scalar_milli(f.get("value")?)?;
                    }
                    return Some(E::SubtractVariable(name, value));
                }
                E::Variable(
                    name,
                    match k {
                        "set_variable" => Set,
                        "change_variable" => Change,
                        "subtract_variable" => Subtract,
                        "multiply_variable" => Multiply,
                        _ => Divide,
                    },
                    value,
                )
            }
            "add_institution_embracement" => E::AddInstitutionEmbracement {
                which: f.text("which")?.into(),
                value_milli: f.get("value")?.number(1000)?,
            },
            "add_base_tax" => E::AddBaseTax(f.number(1)?),
            "add_base_production" => E::AddBaseProduction(f.number(1)?),
            "add_base_manpower" => E::AddBaseManpower(f.number(1)?),
            "add_claim" => E::AddClaim(scope(v?)?),
            "add_permanent_claim" => E::AddPermanentClaim(scope(v?)?),
            "remove_claim" => E::RemoveClaim(scope(scalar_arg(f)?)?),
            "add_core" => E::AddCore(scope(v?)?),
            "remove_core" => E::RemoveCore(scope(v?)?),
            "cede_province" => E::CedeProvince(scope(v?)?),
            "force_create_marriage" => E::ForceCreateMarriage(scope(scalar_arg(f)?)?),
            "add_favors" if super::action_declarations::fields(self, f, &["who", "amount"]) => {
                E::AddFavors {
                    who: country_scope(f.text("who")?)?,
                    amount_milli: strict_scalar_milli(f.get("amount")?)?.try_into().ok()?,
                }
            }
            "add_trust"
                if super::action_declarations::fields(self, f, &["who", "value", "mutual"]) =>
            {
                E::AddTrust {
                    who: country_scope(f.text("who")?)?,
                    value_milli: strict_scalar_milli(f.get("value")?)?.try_into().ok()?,
                    mutual: f
                        .get("mutual")
                        .map_or(Some(false), super::action_declarations::boolean)?,
                }
            }
            "add_opinion" if f.get("modifier").is_none() => E::AddOpinion {
                who: scope(f.text("who")?)?,
                value_milli: f.get("value").or_else(|| f.get("amount"))?.number(1000)?,
                yearly_decay_milli: f.get("yearly_decay").map_or(Some(0), |x| x.number(1000))?,
            },
            "add_opinion" | "reverse_add_opinion" => {
                let (who, id, duration) = f.opinion_object()?;
                let months = match duration {
                    None => None,
                    Some(field) if field.op == jomini::text::Operator::Equal => {
                        let count = scalar_arg(field)?.parse::<u32>().ok()?;
                        Some(match field.key.as_str() {
                            "months" => count,
                            "years" => count.checked_mul(12)?,
                            _ => return None,
                        })
                    }
                    _ => return None,
                };
                E::AddNamedOpinion {
                    who,
                    id: id.into(),
                    months,
                    reverse: k == "reverse_add_opinion",
                }
            }
            "add_country_modifier"
            | "add_province_modifier"
            | "add_permanent_province_modifier" => E::AddModifier {
                id: f.text("name").or(v)?.into(),
                duration: match f.get("duration") {
                    None => None,
                    Some(x)
                        if x.value.as_deref() == Some("-1")
                            || k == "add_permanent_province_modifier" =>
                    {
                        None
                    }
                    Some(x) => Some(x.number(1)?),
                },
                hidden: f.yes("hidden"),
            },
            "remove_country_modifier" | "remove_province_modifier" => E::RemoveModifier(v?.into()),
            "country_event" | "province_event" => E::ScheduleEvent {
                kind: if k == "country_event" {
                    ScopeKind::Country
                } else {
                    ScopeKind::Province
                },
                id: f.text("id").or(v)?.into(),
                days: days("days")?,
                random: days("random")?,
            },
            _ if v.is_none() && self.macros.geography.contains_key(k) => E::GeoEffect {
                kind: self.macros.geography[k],
                name: k.into(),
                limit: self.condition(f, "limit"),
                body: self.effects(f, &["limit", "type"]),
            },
            _ if v.is_none() && scope(k).is_some() => E::Scope(scope(k)?, self.effects(f, &[])),
            k if augustus_core::script::is_known_unsupported_faith_effect(k) => {
                self.unknown_in(f, UnknownContext::Effect);
                E::UnsupportedNamed(k.to_owned())
            }
            _ => {
                self.unknown_in(f, UnknownContext::Effect);
                if government_companion_key(k) {
                    E::UnsupportedGovernment(k.to_owned())
                } else {
                    E::UnsupportedNamed(k.to_owned())
                }
            }
        })
    }
}
