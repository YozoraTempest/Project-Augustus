// SPDX-License-Identifier: GPL-3.0-only

use super::*;

pub type TagMigration = fn(&mut World, &str, &str, GameDate) -> Result;
pub type SwapIdeas = fn(&mut World, &str, GameDate) -> Result;
/// Identity and national ideas are installed by the host. Missing handlers fail the transaction.
#[derive(Debug, Clone, Copy)]
pub struct FormationHooks {
    pub change_tag_atomic: Option<TagMigration>,
    pub swap_free_idea_group: Option<SwapIdeas>,
}
impl Default for FormationHooks {
    fn default() -> Self {
        Self {
            change_tag_atomic: Some(|w, a, b, d| {
                w.change_tag_atomic(a, b, d)
                    .map(|_| ())
                    .map_err(|_| ScriptError::Unavailable)
            }),
            swap_free_idea_group: Some(|w, t, date| {
                w.swap_free_idea_group_at(t, date);
                Ok(())
            }),
        }
    }
}
impl World {
    pub fn with_formation_hooks(mut self, hooks: FormationHooks) -> Self {
        self.formation_hooks = hooks;
        self
    }
}
pub(super) fn formation_action(body: &[EffectStmt]) -> bool {
    let mut keys = Vec::new();
    for e in body {
        e.collect_effect_keys(&mut keys);
    }
    keys.iter().any(|k| {
        matches!(
            *k,
            "change_tag"
                | "inherit"
                | "swap_free_idea_group"
                | "swap_non_generic_missions"
                | "set_government_rank"
        )
    })
}

impl ScopeContext {
    pub(super) fn follow_country(&mut self, old: &str, new: &str) {
        for t in [&mut self.current, &mut self.from, &mut self.root]
            .into_iter()
            .chain(self.prev.iter_mut())
            .chain(self.event_targets.values_mut())
        {
            if t.country() == Some(old) {
                *t = ScopeTarget::Country(new.into());
            }
        }
    }
}

impl Runner<'_> {
    pub(super) fn formation_effect(&mut self, c: &mut ScopeContext, e: &EffectStmt) -> Result {
        use EffectStmt::*;
        let t = c
            .current
            .country()
            .ok_or(ScriptError::InvalidScope)?
            .to_owned();
        let w = &mut *self.world;
        match e {
            ChangeTag(new) => {
                let migrate = w
                    .formation_hooks
                    .change_tag_atomic
                    .ok_or(ScriptError::Unavailable)?;
                migrate(w, &t, new, self.date)?;
                if w.owned_land_provinces(new).next().is_none()
                    || w.owned_land_provinces(&t).next().is_some()
                {
                    return Err(ScriptError::Unavailable);
                }
                c.follow_country(&t, new);
                self.migrations.push((t.clone(), new.clone()));
                for target in w.script_state.global_event_targets.values_mut() {
                    if target.country() == Some(&t) {
                        *target = ScopeTarget::Country(new.clone());
                    }
                }
            }
            Inherit(r) => {
                let Some(ScopeTarget::Country(other)) = c.resolve(w, r) else {
                    return Err(ScriptError::InvalidScope);
                };
                w.absorb_country_provinces(
                    &t,
                    &other,
                    crate::AbsorptionCause::Inheritance,
                    self.date,
                )
                .map_err(|_| ScriptError::Unavailable)?;
            }
            SetGovernmentRank(rank) => {
                w.set_government_rank(&t, *rank)
                    .map_err(|_| ScriptError::Unavailable)?;
            }
            CompleteMission(id) => {
                if !w.mission_catalog.missions.contains_key(id) {
                    return Err(ScriptError::Unavailable);
                }
                w.missions
                    .completed
                    .entry(t.clone())
                    .or_default()
                    .insert(id.clone());
                w.change_log.country(D::MISSIONS | D::SCRIPT, &t);
            }
            SwapNonGenericMissions => w.swap_non_generic_missions(&t),
            SwapFreeIdeaGroup => {
                w.formation_hooks
                    .swap_free_idea_group
                    .ok_or(ScriptError::Unavailable)?(w, &t, self.date)?
            }
            ReverseOpinion {
                who,
                value_milli,
                yearly_decay_milli,
            } => {
                let Some(ScopeTarget::Country(other)) = c.resolve(w, who) else {
                    return Err(ScriptError::InvalidScope);
                };
                w.script_change(
                    &ScopeContext::country(&other),
                    &AddOpinion {
                        who: ScopeRef::CountryTag(t),
                        value_milli: *value_milli,
                        yearly_decay_milli: *yearly_decay_milli,
                    },
                    self.date,
                    None,
                )?;
            }
            _ => return Err(ScriptError::Unavailable),
        }
        self.clear_script_caches();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Country, Development, Province, ProvinceKind};
    use EffectStmt as E;
    use TriggerExpr as T;
    mod common {
        use crate as augustus_core;
        include!("../../tests/common/mod.rs");
    }
    fn date() -> GameDate {
        GameDate::new(1500, 1, 1).unwrap()
    }
    fn world() -> World {
        let countries = ["ENG", "SCO", "GBR"].map(|tag| {
            let mut c = Country::new(tag);
            c.capital = match tag {
                "ENG" => Some(1),
                "SCO" => Some(2),
                _ => None,
            };
            c
        });
        let provinces = [(1, "ENG"), (2, "SCO")].map(|(id, tag)| {
            let mut p = Province::new(ProvinceKind::Land);
            p.owner = Some(tag.into());
            p.controller = p.owner.clone();
            p.cores.insert(tag.into());
            p.development = Development {
                tax: Some(1),
                production: Some(1),
                manpower: Some(1),
            };
            (id, p)
        });
        World::new(
            countries,
            provinces.into(),
            1..=2,
            [],
            common::military_rules(),
            [],
        )
        .unwrap()
        .with_age_rules(common::age_rules(), date())
        .with_script_colonial_regions(&[(1, "valley".into()), (2, "valley".into())].into())
    }
    fn run(w: &mut World, body: &[E]) -> Result {
        w.country_effects("ENG", body, date(), None, None, |_| {})
    }
    #[test]
    fn formation_geography_filters_by_owner() {
        let mut w = world();
        let scope = |all| T::GeoScope {
            kind: GeoKind::ColonialRegion,
            name: "valley".into(),
            all,
            body: Box::new(T::HasProvinceFlag("chosen".into())),
        };
        run(
            &mut w,
            &[E::GeoEffect {
                kind: GeoKind::ColonialRegion,
                name: "valley".into(),
                limit: T::Scope(ScopeRef::Owner, Box::new(T::Tag("ENG".into()))),
                body: vec![E::SetProvinceFlag("chosen".into())],
            }],
        )
        .unwrap();
        let eval = Evaluator::new(&w, date(), None);
        assert!(eval.eval_bool(&ScopeContext::country("ENG"), &scope(false)));
        assert!(!eval.eval_bool(&ScopeContext::country("ENG"), &scope(true)));
    }
    #[test]
    fn formation_rejects_partial_commit() {
        let mut w = world().with_formation_hooks(FormationHooks {
            change_tag_atomic: None,
            swap_free_idea_group: None,
        });
        let body = [
            E::SetCountryFlag("early".into()),
            E::Inherit(ScopeRef::CountryTag("SCO".into())),
            E::ChangeTag("GBR".into()),
        ];
        assert_eq!(run(&mut w, &body), Err(ScriptError::Unavailable));
        assert_eq!(w.province(2).unwrap().owner.as_deref(), Some("SCO"));
        assert!(!w.script_state.has_country_flag("ENG", "early"));
    }
    #[test]
    fn formation_while_is_bounded() {
        let mut w = world();
        let body = [E::While {
            limit: T::Always(true),
            body: vec![E::AddPrestige(1)],
        }];
        assert_eq!(run(&mut w, &body), Err(ScriptError::StepLimit));
        assert_eq!(w.country("ENG").unwrap().prestige_milli, 0);
    }
    #[test]
    fn formation_follows_entity_but_not_literal() {
        let mut w = world();
        run(
            &mut w,
            &[
                E::SaveEventTargetAs("actor".into()),
                E::Inherit(ScopeRef::CountryTag("SCO".into())),
                E::Scope(ScopeRef::Root, vec![E::ChangeTag("GBR".into())]),
                E::Scope(
                    ScopeRef::EventTarget("actor".into()),
                    vec![E::SetCountryFlag("actor".into())],
                ),
                E::Scope(
                    ScopeRef::CountryTag("ENG".into()),
                    vec![E::SetCountryFlag("literal".into())],
                ),
                E::SetCountryFlag("current".into()),
            ],
        )
        .unwrap();
        let eval = Evaluator::new(&w, date(), None);
        let c = ScopeContext::country("GBR");
        assert!(eval.eval_bool(&c, &T::WasTag("ENG".into())));
        assert!(!eval.eval_bool(&c, &T::Tag("ENG".into())));
        assert!(w.script_state.has_country_flag("GBR", "actor"));
        assert!(w.script_state.has_country_flag("GBR", "current"));
        assert!(w.script_state.has_country_flag("ENG", "literal"));
    }
}
