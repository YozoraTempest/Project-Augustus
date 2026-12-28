// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::text_role::Role;
use augustus_core::script::{
    CompareOp, DecisionDef, EffectStmt, Evaluator, Metric, PendingEvent, ProvinceUnit,
    ScopeContext, ScopeRef, ScopeTarget, TriBool, TriggerExpr,
};
use augustus_core::{ModifierValue, Money, ShipKind, SubjectKind, UnitKind};
use augustus_eu4::interface::LocalisationCatalog;
use godot::builtin::vdict;

mod localisation;

pub(super) fn policy_command(
    country: String,
    get: impl Fn(&str) -> Option<DispatchArg>,
) -> Result<Command, BridgeCommandError> {
    use BridgeCommandError::InvalidArgument;
    let Some(DispatchArg::Text(policy_id)) = get("policy_id") else {
        return Err(InvalidArgument("policy_id"));
    };
    let Some(DispatchArg::Bool(active)) = get("active") else {
        return Err(InvalidArgument("active"));
    };
    let Some(DispatchArg::Text(expected)) = get("expected") else {
        return Err(InvalidArgument("expected"));
    };
    let expected: augustus_core::PolicyExpectation =
        serde_json::from_str(&expected).map_err(|_| InvalidArgument("expected"))?;
    if expected.policy_id != policy_id || expected.active != active {
        return Err(InvalidArgument("expected"));
    }
    Ok(Command::SetPolicy {
        country,
        policy_id,
        active,
        expected,
    })
}

pub(super) fn widget_command(
    country: String,
    widget_name: String,
    get: impl Fn(&str) -> Option<DispatchArg>,
) -> Result<Command, BridgeCommandError> {
    use BridgeCommandError::InvalidArgument;
    let scope_country = match get("scope_country") {
        Some(DispatchArg::Text(tag)) if !tag.trim().is_empty() => Some(tag),
        None => None,
        _ => return Err(InvalidArgument("scope_country")),
    };
    let scope_province = match get("scope_province") {
        Some(DispatchArg::Integer(id)) => {
            Some(u32::try_from(id).map_err(|_| InvalidArgument("scope_province"))?)
        }
        None => None,
        _ => return Err(InvalidArgument("scope_province")),
    };
    Ok(Command::TriggerCustomGui {
        country,
        widget_name,
        scope_country,
        scope_province,
    })
}

pub(super) struct Scripts<'a> {
    opening: &'a OpeningWorld,
    localisation: Option<&'a LocalisationCatalog>,
    actor: &'a str,
    date: GameDate,
    room: Option<&'a network::RoomHandle>,
}

impl AugustusSession {
    pub(super) fn scripts(&self) -> Option<Scripts<'_>> {
        let opening = self.world.as_ref()?;
        Some(Scripts {
            opening,
            localisation: self
                .content_view
                .as_ref()
                .and_then(|v| v.ui_text.get())
                .map(Arc::as_ref),
            actor: self.player_country.as_deref().unwrap_or_default(),
            date: self.world_date(opening),
            room: self.room.as_ref(),
        })
    }
}

impl Scripts<'_> {
    fn eval(&self) -> Evaluator<'_> {
        Evaluator::new(
            self.opening.state(),
            self.date,
            Some(std::slice::from_ref(&self.actor)),
        )
    }

    pub(super) fn text(&self, key: &str) -> Option<&str> {
        if let Some(text) = self.localisation.and_then(|catalog| catalog.raw(key)) {
            return Some(text);
        }
        // 普通词条不随国家改名，未挂载界面词库时也读取原文。
        let tag = key.strip_suffix("_ADJ").unwrap_or(key);
        if tag.len() == 3
            && self
                .opening
                .state()
                .country(tag)
                .is_some_and(|c| c.override_name.is_some())
        {
            return self.opening.names().loaded_text(key);
        }
        crate::tooltip::english(self.opening, key)
    }

    fn local(&self, key: &str) -> String {
        self.text(key).unwrap_or(key).to_owned()
    }

    pub(super) fn condition(&self, c: &ScopeContext, expr: &TriggerExpr) -> String {
        self.condition_line(c, expr, true, false)
    }

    pub(super) fn diplomatic_requirements(&self, target: &str, action: &str) -> String {
        let mut scope = ScopeContext::country(self.actor);
        scope.from = ScopeTarget::Country(target.to_owned());
        let failures = self.opening.state().diplomatic_action_script_failures(
            self.actor,
            target,
            action,
            self.date,
            Some(&[self.actor]),
        );
        failures
            .into_iter()
            .filter_map(|failure| {
                let Some(key) = failure
                    .localisation_key
                    .filter(|key| self.text(key).is_some())
                else {
                    let text = self.condition(&scope, failure.condition);
                    return (!text.is_empty()).then_some(text);
                };
                let actor = self.opening.display_name(self.actor);
                let recipient = self.opening.display_name(target);
                Some(
                    self.script_text(&scope, key)
                        .replace("$ACTOR$", &actor)
                        .replace("$RECIPIENT$", &recipient)
                        .replace("$WHO$", &recipient),
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn condition_line(
        &self,
        c: &ScopeContext,
        expr: &TriggerExpr,
        show_status: bool,
        grouped: bool,
    ) -> String {
        use TriggerExpr::*;
        let eval = self.eval();
        let label = match expr {
            HiddenTrigger(_) => return String::new(),
            Unsupported => self.local("AUG_UNSUPPORTED_CONDITION"),
            Always(true) => self.local("ALWAYS_TRUE"),
            Always(false) => self.local("ALWAYS_FALSE"),
            And(parts) | Or(parts) => {
                let is_or = matches!(expr, Or(_));
                // 脚本编译器将 if/else 写成两个互补的条件，界面只展开当前生效的一支。
                if !is_or
                    && let [TriggerIf { limit, body }, Or(alternatives)] = parts.as_slice()
                    && let [guard, otherwise] = alternatives.as_slice()
                    && guard == limit.as_ref()
                {
                    match eval.eval_tri(c, limit) {
                        TriBool::True => return self.condition_line(c, body, show_status, grouped),
                        TriBool::False => {
                            return self.condition_line(c, otherwise, show_status, grouped);
                        }
                        TriBool::Unknown => {}
                    }
                }
                if parts.is_empty() {
                    self.local(if is_or { "ALWAYS_FALSE" } else { "ALWAYS_TRUE" })
                } else {
                    let lines = parts
                        .iter()
                        .map(|part| self.condition_line(c, part, show_status, is_or))
                        .filter(|text| !text.is_empty())
                        .collect::<Vec<_>>()
                        .join("\n");
                    if lines.is_empty() || (!grouped && !is_or) {
                        return lines;
                    }
                    format!(
                        "{}:\n{}",
                        self.condition_group_heading(is_or),
                        indent(&lines)
                    )
                }
            }
            GeoScope {
                name, all, body, ..
            } if matches!(body.as_ref(), CountryOrSubjectHolds(ScopeRef::Root)) => self
                .local(if *all { "AUG_HOLD_ALL" } else { "AUG_HOLD_ANY" })
                .replace("$AREA$", &self.local(name)),
            Not(inner) => {
                if let Some(text) = self.localized_condition(c, inner, true) {
                    text
                } else {
                    let text = self.condition_line(c, inner, false, true);
                    if text.is_empty() {
                        return text;
                    }
                    self.local("AUG_NOT").replace("$TEST$", &text)
                }
            }
            Scope(scope, body) => match c.resolve(eval.world, scope) {
                Some(target) => {
                    let title = self.scope_name(&target);
                    let Some(nested) = c.enter(target) else {
                        return title;
                    };
                    let text = self.condition_line(&nested, body, show_status, false);
                    if text.is_empty() {
                        return text;
                    }
                    format!("{title}:\n{}", indent(&text))
                }
                None => self
                    .unresolved_scope_name(scope)
                    .unwrap_or_else(|| self.local("AUG_UNSUPPORTED_CONDITION")),
            },
            TriggerIf { limit, body } => {
                let body = self.condition_line(c, body, show_status, false);
                let limits = self.condition_line(c, limit, show_status, false);
                if body.is_empty() || limits.is_empty() {
                    return body;
                }
                format!(
                    "{}\n{}\n{}:\n{}",
                    self.local("IF_CONDITIONS_MET"),
                    indent(&limits),
                    self.condition_group_heading(false),
                    indent(&body),
                )
            }
            CountOwned {
                value,
                include_subjects,
                body,
            } => {
                let Some(tag) = c.current.country() else {
                    return self.local("AUG_UNSUPPORTED_CONDITION");
                };
                let world = eval.world;
                let current = world
                    .country_tags()
                    .filter(|&country| {
                        country.as_str() == tag
                            || (*include_subjects
                                && world
                                    .diplomacy()
                                    .subject(country)
                                    .is_some_and(|s| s.overlord == tag))
                    })
                    .flat_map(|country| world.owned_land_provinces(country))
                    .filter_map(|id| c.enter(ScopeTarget::Province(id)))
                    .filter(|scope| eval.eval_tri(scope, body) == TriBool::True)
                    .count();
                let key = if *include_subjects {
                    "NUM_OF_OWNED_PROVINCES_WITH_INCLUDING_NON_SOVEREIGN_SUBJECTS"
                } else {
                    "NUM_OF_OWNED_PROVINCES_WITH"
                };
                let title = self
                    .condition_text(
                        key,
                        &[
                            ("$NUMBER|Y$", &Role::Highlight.paint(value)),
                            ("$CURRENT|Y$", &Role::Highlight.paint(current)),
                        ],
                    )
                    .unwrap_or_else(|| self.local("AUG_UNSUPPORTED_CONDITION"));
                let criteria = self.condition_line(c, body, false, false);
                format!("{title}:\n{}", indent(&criteria))
            }
            ScriptDescription(key, _) => self.script_text(c, key),
            FullIdeaGroup(group) => self
                .condition_text("DIP_FULL_IDEA", &[("$NAME$", &self.local(group))])
                .unwrap_or_else(|| self.local(group)),
            HasIdeaGroup(group) => self.local(group),
            Compare(metric, op, value) => {
                let sign = match op {
                    CompareOp::Eq => "=",
                    CompareOp::Ne => "≠",
                    CompareOp::Ge => "≥",
                    CompareOp::Le => "≤",
                    CompareOp::Gt => ">",
                    CompareOp::Lt => "<",
                };
                let amount = match metric {
                    Metric::Treasury
                    | Metric::YearsOfIncome
                    | Metric::MonthlyIncome
                    | Metric::WarExhaustion
                    | Metric::LocalAutonomy
                    | Metric::Unrest
                    | Metric::Opinion(_) => milli(*value),
                    Metric::ArmySizePercentage
                    | Metric::NavySizePercentage
                    | Metric::ManpowerPercentage
                    | Metric::OverextensionPercentage
                    | Metric::ReligiousUnity => format!("{}%", *value as f64 / 10.),
                    _ => value.to_string(),
                };
                let key = match metric {
                    Metric::AdmTech => Some("adm_tech"),
                    Metric::DipTech => Some("dip_tech"),
                    Metric::MilTech => Some("mil_tech"),
                    _ => None,
                };
                let name = key
                    .and_then(|key| self.text(key))
                    .map_or_else(|| self.label(metric), str::to_owned);
                format!("{name} {sign} {amount}")
            }
            SubjectOf(..)
            | ProvinceUnitOwner(..)
            | ProvinceUnitCount(..)
            | HasGovernmentAttribute(_)
            | Government(_)
            | HasReform(_)
            | ReligionGroup(_)
            | OwnsOrSubject(_)
            | ProvinceId(_)
            | StrongestTradePower(_)
            | AllianceWith(_)
            | SeniorUnionWith(_)
            | SubjectType(augustus_core::SubjectKind::PersonalUnion)
            | MarriageWith(_) => self
                .localized_condition(c, expr, false)
                .unwrap_or_else(|| self.local("AUG_UNSUPPORTED_CONDITION")),
            _ => self.label(expr),
        };
        if !show_status {
            return label;
        }
        let status = match eval.eval_tri(c, expr) {
            TriBool::True => Role::Positive.paint("✓"),
            TriBool::False => Role::Negative.paint("X"),
            TriBool::Unknown => Role::Highlight.paint("?"),
        };
        format!("{status} {label}")
    }

    fn condition_text(&self, key: &str, args: &[(&str, &str)]) -> Option<String> {
        let mut text = self.text(key)?.trim_end().to_owned();
        for (token, value) in args {
            text = text.replace(token, value);
        }
        Some(text)
    }

    fn condition_group_heading(&self, any: bool) -> &str {
        let (key, short) = if any {
            ("OR_TRIGGER_STARTS", "OR")
        } else {
            ("AND_TRIGGER_STARTS", "AND")
        };
        self.text(key)
            .or_else(|| self.text(short))
            .unwrap_or_default()
            .trim()
    }

    fn localized_condition(
        &self,
        c: &ScopeContext,
        expr: &TriggerExpr,
        negated: bool,
    ) -> Option<String> {
        use TriggerExpr::*;
        let name = |scope| {
            c.resolve(self.eval().world, scope)
                .map(|target| self.scope_name(&target))
                .or_else(|| self.unresolved_scope_name(scope))
        };
        let select = |yes, no| if negated { no } else { yes };
        match expr {
            SubjectOf(scope, kind) => {
                let country = name(scope)?;
                match kind {
                    None | Some(SubjectKind::Vassal) => {
                        let key = if kind.is_none() {
                            select("IS_SUBJECT_OF", "IS_NOT_SUBJECT_OF")
                        } else {
                            select("IS_VASSAL_OF", "IS_NOT_VASSAL_OF")
                        };
                        Some(format!(
                            "{} {}",
                            self.text(key)?.trim_end(),
                            Role::Highlight.paint(country)
                        ))
                    }
                    Some(SubjectKind::PersonalUnion) if !negated => {
                        self.condition_text("PERSONAL_UNION_WITH", &[("$OTHER$", &country)])
                    }
                    _ => None,
                }
            }
            ProvinceUnitOwner(unit, scope) => {
                let (kind, _) = province_unit_loc(*unit);
                let none = if negated { "NO_" } else { "" };
                self.condition_text(
                    &format!("HAVE_{none}{kind}_IN"),
                    &[
                        ("$COUNTRY$", &name(scope)?),
                        ("$PROVINCE$", &self.scope_name(&c.current)),
                    ],
                )
            }
            ProvinceUnitCount(unit, op, amount) if !negated => {
                let (_, kind) = province_unit_loc(*unit);
                let province = self.scope_name(&c.current);
                let line = |cmp, amount: i64| {
                    self.condition_text(
                        &format!("HAVE_{cmp}_THAN_{kind}_IN"),
                        &[("$UNITS$", &amount.to_string()), ("$PROVINCE$", &province)],
                    )
                };
                match op {
                    CompareOp::Ge => line("MORE", *amount),
                    CompareOp::Gt => line("MORE", amount.checked_add(1)?),
                    CompareOp::Lt => line("LESS", *amount),
                    CompareOp::Le => line("LESS", amount.checked_add(1)?),
                    CompareOp::Eq | CompareOp::Ne => {
                        let next = amount.checked_add(1)?;
                        let any = *op == CompareOp::Ne;
                        let (low, high) = if any {
                            (line("LESS", *amount)?, line("MORE", next)?)
                        } else {
                            (line("MORE", *amount)?, line("LESS", next)?)
                        };
                        Some(format!(
                            "{}:\n{}",
                            self.condition_group_heading(any),
                            indent(&format!("{low}\n{high}")),
                        ))
                    }
                }
            }
            HasGovernmentAttribute(attribute) => {
                let mechanic = self
                    .text(&format!("mechanic_{attribute}_yes"))
                    .or_else(|| self.text(&format!("mechanic_{attribute}")))?;
                let key = select(
                    "HAS_GOVERNMENT_ATTRIBUTE_SHORT_DESC",
                    "HAS_NOT_GOVERNMENT_ATTRIBUTE",
                );
                let government = self.local("GOVERNMENT");
                // The mechanic's own localization may contain colors around its arguments.
                self.condition_text(
                    key,
                    &[
                        ("$REFORM|Y$", &Role::Highlight.paint(government)),
                        ("$ATTRIBUTE|Y$", &Role::Highlight.paint(mechanic)),
                    ],
                )
            }
            Government(id) => {
                if id == "republic" {
                    return self.condition_text(select("IS_REPUBLIC", "NOT_IS_REPUBLIC"), &[]);
                }
                let government = self
                    .text(&id.to_ascii_uppercase())
                    .or_else(|| self.text(id))?;
                self.condition_text(
                    select("HAS_GOVERNMENT", "HAS_NOT_GOVERNMENT"),
                    &[
                        ("$TAG$", &self.scope_name(&c.current)),
                        ("$GOV|Y$", &Role::Highlight.paint(government)),
                    ],
                )
            }
            HasReform(id) => self.condition_text(
                select("HAS_REFORM", "HAS_NOT_REFORM"),
                &[("$REFORM|Y$", &Role::Highlight.paint(self.text(id)?))],
            ),
            ReligionGroup(id) => self.condition_text(
                select("IS_IN_RELIGION_GROUP", "IS_NOT_IN_RELIGION_GROUP"),
                &[("$RELIGION_GROUP$", self.text(id)?)],
            ),
            OwnsOrSubject(scope) => Some(format!(
                "{}: {}",
                name(scope)?,
                self.condition_text(
                    select(
                        "OWNS_OR_NON_SOVEREIGN_SUBJECT_OF",
                        "DO_NOT_OWN_OR_NON_SOVEREIGN_SUBJECT_OF"
                    ),
                    &[("$COUNTRY$", &self.scope_name(&c.current))],
                )?
            )),
            StrongestTradePower(scope) => {
                let node = self
                    .eval()
                    .world
                    .trade_graph()
                    .province_node(c.current.province()?)?;
                self.condition_text(
                    select("IS_STRONGEST_TRADE_POWER", "IS_NOT_STRONGEST_TRADE_POWER"),
                    &[
                        ("$WHO|Y$", &Role::Highlight.paint(name(scope)?)),
                        ("$WHERE|Y$", &Role::Highlight.paint(self.text(node)?)),
                    ],
                )
            }
            SubjectType(augustus_core::SubjectKind::PersonalUnion) => self.condition_text(
                select("TAG_IS_LESSER_IN_UNION", "TAG_IS_NOT_LESSER_IN_UNION"),
                &[("$WHO$", &self.scope_name(&c.current))],
            ),
            AllianceWith(scope) | SeniorUnionWith(scope) | MarriageWith(scope) => {
                let key = if matches!(expr, SeniorUnionWith(_)) {
                    select("HAVE_SENIOR_UNION_WITH", "HAVE_NOT_SENIOR_UNION_WITH")
                } else if matches!(expr, AllianceWith(_)) {
                    select("HAVE_ALLIANCE_WITH", "HAVE_N0T_ALLIANCE_WITH")
                } else {
                    select("HAVE_ROYAL_MARRIAGE_WITH", "HAVE_N0T_ROYAL_MARRIAGE_WITH")
                };
                Some(format!(
                    "{} {}",
                    self.text(key)?.trim_end(),
                    Role::Highlight.paint(name(scope)?)
                ))
            }
            ProvinceId(id) => Some(format!(
                "{} {}",
                self.text(select("PROVINCE_IS", "PROVINCE_IS_NOT"))?
                    .trim_end(),
                Role::Highlight.paint(self.scope_name(&ScopeTarget::Province(*id))),
            )),
            _ => None,
        }
    }

    fn unresolved_scope_name(&self, scope: &ScopeRef) -> Option<String> {
        match scope {
            ScopeRef::CountryTag(tag) => self.text(tag).map(str::to_owned),
            ScopeRef::ProvinceId(id) => self.text(&format!("PROV{id}")).map(str::to_owned),
            _ => None,
        }
    }

    fn scope_name(&self, scope: &ScopeTarget) -> String {
        match scope {
            ScopeTarget::Country(tag) => self.country_name(tag),
            ScopeTarget::Province(id) => self.local(&format!("PROV{id}")),
        }
    }

    fn country_name(&self, tag: &str) -> String {
        crate::tooltip::english(self.opening, tag)
            .map_or_else(|| self.opening.display_name(tag), str::to_owned)
    }

    fn label(&self, item: &impl serde::Serialize) -> String {
        fn render(s: &Scripts, value: &Value) -> String {
            match value {
                Value::Null => String::new(),
                Value::Object(fields) => fields
                    .iter()
                    .filter(|(_, v)| !v.is_null())
                    .map(|(key, v)| format!("{} {}", key.replace('_', " "), render(s, v)))
                    .collect::<Vec<_>>()
                    .join(", "),
                Value::Array(values) => values
                    .iter()
                    .filter(|v| !v.is_null())
                    .map(|v| render(s, v))
                    .collect::<Vec<_>>()
                    .join(", "),
                Value::String(key) => s.local(key).replace('_', " "),
                _ => value.to_string(),
            }
        }
        render(self, &json!(item))
    }

    fn modifier_summary(&self, id: &str) -> String {
        let mut lines = vec![self.local(id)];
        if let Some(def) = self.opening.state().script_catalog().modifiers.get(id) {
            for (key, value) in &def.values {
                let inverse = key.lower_is_better();
                let amount = match value {
                    ModifierValue::Flat(value) => {
                        Role::compare(*value, Money::ZERO, inverse, Role::Highlight)
                            .paint(format_args!("{value:+.3}"))
                    }
                    ModifierValue::Permille(v) => Role::compare(*v, 0, inverse, Role::Highlight)
                        .paint(format_args!("{:+}%", Money::new(*v, 1))),
                };
                lines.push(format!("  {} {amount}", self.label(key)));
            }
        }
        lines.join("\n")
    }

    pub(super) fn effects(&self, items: &[EffectStmt]) -> String {
        self.scoped_effects(&ScopeContext::country(self.actor), items)
    }

    fn scoped_effects(&self, scope_context: &ScopeContext, items: &[EffectStmt]) -> String {
        use EffectStmt::*;
        let lines = items
            .iter()
            .filter_map(|e| {
                Some(match e {
                    Unsupported
                    | UnsupportedNamed(_)
                    | UnsupportedGovernment(_)
                    | InvalidGovernmentEffect(_)
                    | InvalidFaithEffect(_) => self.local("AUG_UNSUPPORTED_EFFECT"),
                    ChurchAspect(action) => self.label(action),
                    AddFaithResource { kind, delta_micro } => format!(
                        "{} {:+}",
                        self.local(kind.as_str()),
                        Money::new(*delta_micro, 6)
                    ),
                    SetCountryFlag(_) | ClrCountryFlag(_) | SetGlobalFlag(_) | ClrGlobalFlag(_)
                    | SetProvinceFlag(_) | ClrProvinceFlag(_) => return None,
                    ScriptDescription(key) => self.script_text(scope_context, key),
                    PreviewEffects(body) => self.scoped_effects(scope_context, body),
                    GeoEffect { name, body, .. }
                        if matches!(body.as_slice(), [AddPermanentClaim(ScopeRef::Root)]) =>
                    {
                        self.local("AUG_MISSION_AREA_CLAIM")
                            .replace("$AREA$", &self.local(name))
                    }
                    AddModifier { hidden: true, .. } => return None,
                    AddModifier { id, duration, .. } => format!(
                        "{}: {}",
                        duration.map_or_else(
                            || self.local("PERMANENT").trim().to_owned(),
                            |d| self
                                .local("AUG_DURATION_DAYS")
                                .replace("$DAYS$", &d.to_string())
                        ),
                        self.modifier_summary(id)
                    ),
                    ScheduleEvent { id, .. } => format!(
                        "{}: {}",
                        self.local("AUG_SCRIPT_EVENT"),
                        self.eval()
                            .world
                            .script_catalog()
                            .events
                            .get(id)
                            .map_or_else(|| id.clone(), |ev| self.local(&ev.title_key))
                    ),
                    AddTreasury(v) => {
                        format!(
                            "{}: {}",
                            self.local("AUG_SCRIPT_TREASURY"),
                            change_milli(*v, false)
                        )
                    }
                    AddYearsOfIncome(v) => {
                        format!(
                            "{}: {}",
                            self.local("AUG_YEARS_INCOME"),
                            change_milli((*v).into(), false)
                        )
                    }
                    AddWarExhaustion(v) => {
                        format!(
                            "{}: {}",
                            self.local("war_exhaustion"),
                            change_milli((*v).into(), true)
                        )
                    }
                    AddGovernmentReform(id) | UnlockGovernmentReform(id) => {
                        let key = if matches!(e, AddGovernmentReform(_)) {
                            "ENACT_REFORM_EFFECT"
                        } else {
                            "REFORM_AVAILABLE"
                        };
                        self.text(id)
                            .and_then(|reform| {
                                self.condition_text(
                                    key,
                                    &[("$REFORM|Y$", &Role::Highlight.paint(reform))],
                                )
                            })
                            .unwrap_or_else(|| self.local("AUG_UNSUPPORTED_EFFECT"))
                    }
                    AddLocalAutonomy(v) => {
                        format!(
                            "{}: {}",
                            self.local("local_autonomy"),
                            change_milli((*v).into(), true)
                        )
                    }
                    If { .. } => self.local("AUG_CONDITIONAL_EFFECTS"),
                    Random { .. } | RandomList(_) => self.local("AUG_RANDOM_EFFECTS"),
                    EveryOwnedProvince { body, .. } => {
                        format!(
                            "{}: {}",
                            self.local("AUG_OWNED_PROVINCES"),
                            self.scoped_effects(scope_context, body)
                        )
                    }
                    RandomOwnedProvince { body, .. } => {
                        format!(
                            "{}: {}",
                            self.local("AUG_RANDOM_OWNED_PROVINCE"),
                            self.scoped_effects(scope_context, body)
                        )
                    }
                    Scope(scope, body) => scope_context
                        .resolve(self.eval().world, scope)
                        .and_then(|target| scope_context.enter(target.clone()).map(|c| (target, c)))
                        .map_or_else(
                            || self.label(scope),
                            |(target, c)| {
                                format!(
                                    "{}:\n{}",
                                    self.scope_name(&target),
                                    indent(&self.scoped_effects(&c, body))
                                )
                            },
                        ),
                    _ => self.label(e),
                })
            })
            .collect::<Vec<_>>();
        lines.join("\n")
    }

    fn visible(&self, tag: &str, d: &DecisionDef) -> Option<bool> {
        let (visible, enabled) = self.eval().decision_status(tag, d);
        visible.then_some(enabled)
    }

    pub(super) fn decisions(&self, tag: &str) -> VarDictionary {
        let world = self.opening.state();
        let catalog = world.script_catalog();
        let mut decisions = Array::<VarDictionary>::new();
        let mut modifiers = Array::<VarDictionary>::new();
        let mut visible: Vec<_> = catalog
            .decisions
            .values()
            .filter_map(|d| Some((d, self.visible(tag, d)?)))
            .collect();
        visible.sort_by_key(|(d, _)| (!d.major, &d.id));
        let c = ScopeContext::country(tag);
        for (d, enabled) in visible {
            // 原版默认配色按 major 选取，不随可执行状态改变。
            let [r, g, b] = catalog
                .decision_colors
                .get(&d.id)
                .copied()
                .unwrap_or(if d.major {
                    [146, 174, 114]
                } else {
                    [60, 117, 165]
                });
            decisions.push(&vdict! {
                "id" => d.id.as_str(),
                "title" => self.script_text(&c, &d.title_key).as_str(),
                "desc" => self.script_text(&c, &d.desc_key).as_str(),
                "major" => d.major,
                "banner_color" => Color::from_rgba8(r, g, b, 255),
                "can_enact" => enabled,
                "trigger_summary" => self.condition(&c, &d.allow).as_str(),
                "effect_summary" => self.scoped_effects(&c, &d.effect).as_str(),
            });
        }
        for m in world
            .script_state()
            .country_modifiers
            .get(tag)
            .into_iter()
            .flatten()
            .filter(|m| !m.hidden && m.expires_on.is_none_or(|end| end > self.date))
        {
            modifiers.push(&vdict! {
                "id" => m.id.as_str(),
                "title" => self.local(&m.id).as_str(),
                "summary" => self.modifier_summary(&m.id).as_str(),
                "expires_on" => m.expires_on.map(|d| d.to_string()).unwrap_or_default().as_str(),
            });
        }
        vdict! {
            "decisions" => &decisions,
            "modifiers" => &modifiers,
            "policy" => &self.policies(tag),
        }
    }

    fn policies(&self, tag: &str) -> VarDictionary {
        use augustus_core::{POLICY_KINDS, PolicyBlock, query::build_policies};
        if tag != self.actor || tag.is_empty() {
            return VarDictionary::new();
        }
        let world = self.opening.state();
        let model = build_policies(world, tag, self.date, Some(&[self.actor]), false, None);
        let rules = &world.script_catalog().policy_rules;
        let scope = ScopeContext::country(tag);
        let mut kinds = VarDictionary::new();
        for power in POLICY_KINDS {
            let id = power.id();
            let cap = model.capacity.as_ref().map(|all| all.kind(power));
            let mut entries = Array::<VarDictionary>::new();
            for item in model.policies.iter().filter(|p| p.power == Some(power)) {
                let Some(def) = rules.definitions.get(&item.id) else {
                    continue;
                };
                let title = self.local(&def.id);
                let action = if item.active {
                    &item.disable
                } else {
                    &item.enable
                };
                let mut modifiers = Array::<VarDictionary>::new();
                let mut effects = Vec::new();
                for entry in &item.modifiers {
                    let (Some(key), Some(value)) = (entry.target, entry.value) else {
                        continue;
                    };
                    let name = tooltip::modifier_key(key)
                        .and_then(|key| self.text(key))
                        .map_or_else(|| self.label(&entry.key), str::to_owned);
                    let value = tooltip::modifier_value_text(key, value);
                    let text = format!("{name}: {value}");
                    modifiers.push(&vdict! {
                        "id" => entry.key.as_str(), "text" => text.as_str(), "value" => value.as_str(),
                    });
                    effects.push(text);
                }
                let effects = effects.join("\n");
                let mut tip = vec![Role::Highlight.paint(&title), effects.clone()];
                if !item.active {
                    tip.push(self.condition(&scope, &def.allow));
                }
                match action.block {
                    Some(PolicyBlock::Locked) => {
                        if let (Some(cap), Some(date)) = (&model.capacity, item.earliest_revoke_on)
                        {
                            tip.push(
                                self.local("NOT_CANCEL_POLICY_UNTIL")
                                    .replace("$YEARS$", &cap.minimum_years.to_string())
                                    .replace("$DATE$", &date.to_string()),
                            );
                        }
                    }
                    Some(PolicyBlock::NoSlot | PolicyBlock::TotalLimit) => {
                        if let Some(cap) = &model.capacity {
                            let (limit, category) = if action.block == Some(PolicyBlock::TotalLimit)
                            {
                                (cap.total_limit, String::new())
                            } else {
                                (cap.kind(power).limit, self.local(&id.to_uppercase()))
                            };
                            tip.push(
                                self.local("MAX_POLICIES_ALREADY")
                                    .replace("$MAX$", &limit.to_string())
                                    .replace("$CATEGORY$", &category),
                            );
                        }
                    }
                    Some(PolicyBlock::IdeasIncomplete) | None => {}
                    Some(reason) => tip.push(reason.to_string()),
                }
                let expected = action
                    .expected
                    .as_ref()
                    .and_then(|expected| serde_json::to_string(expected).ok())
                    .unwrap_or_default();
                let confirm_key = if item.active {
                    "CONFIRMCANCELPOLICY"
                } else {
                    "CONFIRMADDPOLICY"
                };
                let cost = action
                    .expected
                    .as_ref()
                    .map_or(0, |quote| quote.monthly_after);
                let years = model.capacity.as_ref().map_or(0, |cap| cap.minimum_years);
                let confirm_body = self
                    .local(&format!("{confirm_key}_TEXT"))
                    .replace("$NAME$", &title)
                    .replace("$COST|Y$", &Role::Highlight.paint(cost))
                    .replace("$TYPE$", &self.local(&id.to_uppercase()))
                    .replace("$YEARS|Y$", &Role::Highlight.paint(years))
                    .replace("$EFFECTS$", &effects);
                let mut icons = Vec::new();
                policy_idea_icons(&def.allow, &mut icons);
                let icons: Vec<_> = icons
                    .iter()
                    .map(|icon| GString::from(icon.as_str()))
                    .collect();
                entries.push(&vdict! {
                    "id" => item.id.as_str(), "title" => title.as_str(), "active" => item.active,
                    "can_submit" => action.can_submit, "expected" => expected.as_str(),
                    "effects" => effects.as_str(), "tooltip" => tip.join("\n").as_str(),
                    "confirm_title" => self.local(confirm_key).as_str(), "confirm_body" => confirm_body.as_str(),
                    "modifiers" => &modifiers,
                    "idea_icons" => &PackedStringArray::from(icons.as_slice()),
                });
            }
            let slot_count = cap.map_or_else(
                || "—".to_owned(),
                |cap| {
                    let remaining = cap.free.saturating_sub(cap.used);
                    let role = Role::compare(remaining, 0, false, Role::Highlight);
                    let key = if matches!(role, Role::Positive) {
                        "GREEN_TEXT"
                    } else {
                        "YELLOW_TEXT"
                    };
                    let placeholder = format!("$NAME|{}$", role.code());
                    let used = self
                        .text(key)
                        .unwrap_or(&placeholder)
                        .replace(&placeholder, &role.paint(cap.used));
                    format!("{used} / {}", cap.limit)
                },
            );
            kinds.set(id, &vdict! {
                "limit" => &cap.map_or_else(Variant::nil, |cap| i64::from(cap.limit).to_variant()),
                "free" => cap.map_or(0, |cap| i64::from(cap.free)),
                "used" => cap.map_or(0, |cap| i64::from(cap.used)),
                "monthly" => &cap.map_or_else(Variant::nil, |cap| (cap.monthly_due as i64).to_variant()),
                "slot_count" => slot_count.as_str(),
                "entries" => &entries,
            });
        }
        vdict! {
            "kinds" => &kinds,
            "no_options" => self.local("NO_POLICY_AVAILABLE").as_str(),
            "add_policy" => self.local("ADD_POLICY").as_str(),
        }
    }

    fn pending(&self) -> impl Iterator<Item = &PendingEvent> {
        self.opening
            .state()
            .script_state()
            .pending_events
            .iter()
            .filter(|p| p.target_country == self.actor)
            .map(std::ops::Deref::deref)
    }

    pub(super) fn events(
        &self,
        masks: Option<&std::collections::BTreeMap<u64, u32>>,
    ) -> Array<VarDictionary> {
        let mut out = Array::new();
        let eval = self.eval();
        for p in self.pending() {
            let Some(d) = eval.world.script_catalog().events.get(&p.event_id) else {
                continue;
            };
            let context = p.context();
            let legal = masks.is_none().then(|| eval.legal_options(p));
            let mut options = Array::<VarDictionary>::new();
            for (i, o) in d.options.iter().enumerate() {
                let tip = format!(
                    "{}\n{}",
                    self.condition(&context, &o.trigger),
                    self.scoped_effects(&context, &o.effect)
                );
                options.push(&vdict! {
                    "index" => i as i64,
                    "label" => self.script_text(&context, &o.label_key).as_str(),
                    "enabled" => legal.as_ref().map_or_else(||masks.and_then(|m|m.get(&p.instance_id)).is_some_and(|bits|i<32 && bits&(1<<i)!=0),|v|v.binary_search(&i).is_ok()),
                    "tooltip" => tip.as_str(),
                });
            }
            out.push(&vdict! {
                "instance_id" => p.instance_id as i64,
                "event_id" => p.event_id.as_str(),
                "title" => self.script_text(&context, &d.title_key).as_str(),
                "desc" => self.script_text(&context, &d.desc_key).as_str(),
                "picture" => d.picture_key.as_deref().unwrap_or_default(),
                "province" => p.target_province.unwrap_or_default() as i64,
                "triggered_on" => p.triggered_on.to_string().as_str(),
                "auto_resolve_on" => p.auto_resolve_on.to_string().as_str(),
                "options" => &options,
            });
        }
        out
    }

    pub(super) fn widgets(
        &self,
        names: PackedStringArray,
        country: GString,
        province: i64,
    ) -> VarDictionary {
        let mut out = VarDictionary::new();
        let country = country.to_string();
        let country = (!country.is_empty()).then_some(country.as_str());
        let province = u32::try_from(province).ok().filter(|p| *p > 0);
        self.eval().with_query_cache(|eval| {
            for name in names.as_slice() {
                let Some(d) = eval
                    .world
                    .script_catalog()
                    .custom_guis
                    .get(&name.to_string())
                else {
                    continue;
                };
                let status = eval.custom_gui_status(self.actor, d, country, province);
                let Ok((context, true, enabled)) = status else {
                    out.set(
                        name,
                        &vdict! {
                            "visible" => false, "enabled" => false, "frame" => 1_i64,
                            "text" => "", "tooltip" => "",
                        },
                    );
                    continue;
                };
                let frame = eval.custom_gui_frame(&context, d);
                out.set(
                    name,
                    &vdict! {
                        "visible" => true,
                        "enabled" => enabled,
                        "frame" => i64::from(frame),
                        "text" => self.local(d.label_key.as_deref().unwrap_or_default()).as_str(),
                        "tooltip" => self.local(d.hint_key.as_deref().unwrap_or_default()).as_str(),
                    },
                );
            }
        });
        out
    }

    pub(super) fn tooltip(
        &self,
        kind: &str,
        tag: &str,
        args: &VarDictionary,
    ) -> Option<tooltip::Tooltip> {
        let catalog = self.opening.state().script_catalog();
        let (key, c, condition, effects) = if kind == "decision" {
            let d = catalog
                .decisions
                .get(&args.get("id")?.try_to::<GString>().ok()?.to_string())?;
            self.visible(tag, d)?;
            (
                &d.title_key,
                ScopeContext::country(tag),
                &d.allow,
                &d.effect,
            )
        } else {
            let id = args.get("instance_id")?.try_to::<i64>().ok()?;
            let index = args.get("option_index")?.try_to::<i64>().ok()?;
            let p = self.pending().find(|p| p.instance_id as i64 == id)?;
            let o = catalog
                .events
                .get(&p.event_id)?
                .options
                .get(index as usize)?;
            (&o.label_key, p.context(), &o.trigger, &o.effect)
        };
        Some(tooltip::script(
            &self.script_text(&c, key),
            &self.condition(&c, condition),
            &self.scoped_effects(&c, effects),
        ))
    }
}

fn milli(v: i64) -> String {
    (v as f64 / 1000.).to_string()
}

fn change_milli(value: i64, inverse: bool) -> String {
    Role::compare(value, 0, inverse, Role::Plain).paint(milli(value))
}

fn province_unit_loc(unit: ProvinceUnit) -> (&'static str, &'static str) {
    match unit {
        ProvinceUnit::Land(UnitKind::Infantry) => ("INF", "INFANTRY"),
        ProvinceUnit::Land(UnitKind::Cavalry) => ("CAV", "CAVALRY"),
        ProvinceUnit::Land(UnitKind::Artillery) => ("ART", "ARTILLERY"),
        ProvinceUnit::Ship(ShipKind::Heavy) => ("HEAVY_SHIP", "BIG_SHIP"),
        ProvinceUnit::Ship(ShipKind::Light) => ("LIGHT_SHIP", "LIGHT_SHIP"),
        ProvinceUnit::Ship(ShipKind::Galley) => ("GALLEYS", "GALLEY"),
        ProvinceUnit::Ship(ShipKind::Transport) => ("TRANSPORTS", "TRANSPORT"),
    }
}

fn indent(text: &str) -> String {
    text.lines()
        .map(|line| format!("  {line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn policy_idea_icons(trigger: &TriggerExpr, icons: &mut Vec<String>) {
    match trigger {
        TriggerExpr::And(terms) => {
            for term in terms {
                policy_idea_icons(term, icons);
            }
        }
        TriggerExpr::FullIdeaGroup(group) => icons.push(format!("GFX_idea_{group}")),
        _ => {}
    }
}
