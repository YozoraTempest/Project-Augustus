// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::script::{
    CompareOp, DecisionDef, EffectStmt, Evaluator, Metric, PendingEvent, ScopeContext, ScopeRef,
    TriggerExpr,
};
use augustus_core::{ModifierValue, Money};
use augustus_eu4::interface::LocalisationCatalog;
use godot::builtin::vdict;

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

    // Before the first UI document is mounted the opening already has raw strings.
    pub(super) fn text(&self, key: &str) -> Option<&str> {
        self.localisation
            .and_then(|catalog| catalog.raw(key))
            .or_else(|| crate::tooltip::english(self.opening, key))
    }

    fn local(&self, key: &str) -> String {
        self.text(key).unwrap_or(key).to_owned()
    }

    pub(super) fn condition(&self, c: &ScopeContext, expr: &TriggerExpr) -> String {
        use TriggerExpr::*;
        let status = if self.eval().eval_bool(c, expr) {
            "§G✓§!"
        } else {
            "§RX§!"
        };
        let label = match expr {
            Unsupported => self.local("AUG_UNSUPPORTED_CONDITION"),
            Always(true) => self.local("ALWAYS_TRUE"),
            And(parts) if parts.is_empty() => self.local("ALWAYS_TRUE"),
            GeoScope {
                name, all, body, ..
            } if matches!(body.as_ref(), CountryOrSubjectHolds(ScopeRef::Root)) => self
                .local(if *all { "AUG_HOLD_ALL" } else { "AUG_HOLD_ANY" })
                .replace("$AREA$", &self.local(name)),
            Always(false) => self.local("ALWAYS_FALSE"),
            And(parts) | Or(parts) if !parts.is_empty() => {
                let sep = if matches!(expr, And(_)) {
                    self.local("AND")
                } else {
                    self.local("OR")
                };
                parts
                    .iter()
                    .map(|p| self.condition(c, p))
                    .collect::<Vec<_>>()
                    .join(&sep)
            }
            Not(inner) => self
                .local("AUG_NOT")
                .replace("$TEST$", &self.condition(c, inner)),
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
                format!("{} {sign} {amount}", self.label(metric))
            }
            _ => self.label(expr),
        };
        format!("{status} {label}")
    }

    fn label(&self, item: &impl serde::Serialize) -> String {
        fn render(s: &Scripts, value: &Value) -> String {
            match value {
                Value::Object(fields) => fields
                    .iter()
                    .map(|(key, v)| format!("{} {}", key.replace('_', " "), render(s, v)))
                    .collect::<Vec<_>>()
                    .join(", "),
                Value::Array(values) => values
                    .iter()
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
                let amount = match value {
                    ModifierValue::Flat(value) => format!("{value:+.3}"),
                    ModifierValue::Permille(v) => format!("{:+}%", Money::new(*v, 1)),
                };
                lines.push(format!("  {} {amount}", self.label(key)));
            }
        }
        lines.join("\n")
    }

    pub(super) fn effects(&self, items: &[EffectStmt]) -> String {
        use EffectStmt::*;
        let lines = items
            .iter()
            .filter_map(|e| {
                Some(match e {
                    Unsupported => self.local("AUG_UNSUPPORTED_EFFECT"),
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
                        format!("{}: {}", self.local("AUG_SCRIPT_TREASURY"), milli(*v))
                    }
                    AddYearsOfIncome(v) => {
                        format!("{}: {}", self.local("AUG_YEARS_INCOME"), milli((*v).into()))
                    }
                    AddWarExhaustion(v) => {
                        format!("{}: {}", self.local("war_exhaustion"), milli((*v).into()))
                    }
                    AddLocalAutonomy(v) => {
                        format!("{}: {}", self.local("local_autonomy"), milli((*v).into()))
                    }
                    If { .. } => self.local("AUG_CONDITIONAL_EFFECTS"),
                    Random { .. } | RandomList(_) => self.local("AUG_RANDOM_EFFECTS"),
                    EveryOwnedProvince { body, .. } => {
                        format!(
                            "{}: {}",
                            self.local("AUG_OWNED_PROVINCES"),
                            self.effects(body)
                        )
                    }
                    RandomOwnedProvince { body, .. } => {
                        format!(
                            "{}: {}",
                            self.local("AUG_RANDOM_OWNED_PROVINCE"),
                            self.effects(body)
                        )
                    }
                    Scope(scope, body) => format!("{}: {}", self.label(scope), self.effects(body)),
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
        let mut decisions = Array::<VarDictionary>::new();
        let mut modifiers = Array::<VarDictionary>::new();
        let mut visible: Vec<_> = world
            .script_catalog()
            .decisions
            .values()
            .filter_map(|d| Some((d, self.visible(tag, d)?)))
            .collect();
        visible.sort_by_key(|(d, _)| (!d.major, &d.id));
        let c = ScopeContext::country(tag);
        for (d, enabled) in visible {
            decisions.push(&vdict! {
                "id" => d.id.as_str(),
                "title" => self.local(&d.title_key).as_str(),
                "desc" => self.local(&d.desc_key).as_str(),
                "major" => d.major,
                "can_enact" => enabled,
                "trigger_summary" => self.condition(&c, &d.allow).as_str(),
                "effect_summary" => self.effects(&d.effect).as_str(),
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
        vdict! { "decisions" => &decisions, "modifiers" => &modifiers }
    }

    fn pending(&self) -> impl Iterator<Item = &PendingEvent> {
        self.opening
            .state()
            .script_state()
            .pending_events
            .iter()
            .filter(|p| p.target_country == self.actor)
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
            let legal = masks.is_none().then(|| eval.legal_options(p));
            let mut options = Array::<VarDictionary>::new();
            for (i, o) in d.options.iter().enumerate() {
                let tip = format!(
                    "{}\n{}",
                    self.condition(&p.context(), &o.trigger),
                    self.effects(&o.effect)
                );
                options.push(&vdict! {
                    "index" => i as i64,
                    "label" => self.local(&o.label_key).as_str(),
                    "enabled" => legal.as_ref().map_or_else(||masks.and_then(|m|m.get(&p.instance_id)).is_some_and(|bits|i<32 && bits&(1<<i)!=0),|v|v.binary_search(&i).is_ok()),
                    "tooltip" => tip.as_str(),
                });
            }
            out.push(&vdict! {
                "instance_id" => p.instance_id as i64,
                "event_id" => p.event_id.as_str(),
                "title" => self.local(&d.title_key).as_str(),
                "desc" => self.local(&d.desc_key).as_str(),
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
        let eval = self.eval();
        for name in names.as_slice() {
            let Some(d) = eval
                .world
                .script_catalog()
                .custom_guis
                .get(&name.to_string())
            else {
                continue;
            };
            let (visible, enabled, frame) = eval
                .custom_gui_status(self.actor, d, country, province)
                .map(|(c, v, e)| (v, e, eval.custom_gui_frame(&c, d)))
                .unwrap_or((false, false, 1));
            out.set(
                name,
                &vdict! {
                    "visible" => visible,
                    "enabled" => enabled,
                    "frame" => i64::from(frame),
                    "text" => self.local(d.label_key.as_deref().unwrap_or_default()).as_str(),
                    "tooltip" => self.local(d.hint_key.as_deref().unwrap_or_default()).as_str(),
                },
            );
        }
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
            &self.local(key),
            &self.condition(&c, condition),
            &self.effects(effects),
        ))
    }
}

fn milli(v: i64) -> String {
    (v as f64 / 1000.).to_string()
}
