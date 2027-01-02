// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use crate::{
    SuccessionActorInput, SuccessionOutcome as Outcome, world::resolve_succession_in_transaction,
};

pub(super) struct DynasticSuccession<'a> {
    humans: &'a [&'a str],
    actor: Option<SuccessionActorInput>,
}
impl<'a> DynasticSuccession<'a> {
    pub(super) fn new(humans: &'a [&'a str]) -> Self {
        Self {
            humans,
            actor: None,
        }
    }
}
impl SuccessionHooks for DynasticSuccession<'_> {
    fn before_death(&mut self, w: &World, tag: &str, _: PersonId, _: GameDate) {
        self.actor = Some(w.succession_actor(tag, self.humans));
    }
    fn select_successor(
        &mut self,
        w: &mut World,
        tag: &str,
        _: PersonId,
        date: GameDate,
    ) -> Option<PersonId> {
        let actor = self.actor.as_ref()?;
        let plan = resolve_succession_in_transaction(w, actor, date).ok()?;
        for (junior, result) in plan.juniors {
            match result {
                Outcome::Inherited(_) => {
                    w.bind_person(&junior, Role::Ruler, None);
                }
                Outcome::Break => {
                    let mut profile = w.generate_person(&junior, date, 25);
                    profile.dynasty = Some(junior.clone());
                    w.appoint(
                        &junior,
                        Role::Ruler,
                        profile,
                        Appointment {
                            since: Some(date),
                            ..Default::default()
                        },
                    );
                    w.on_ruler_changed(&junior, date);
                    w.on_ruler_changed_faith(
                        &junior,
                        date,
                        super::super::FaithRulerChange::NaturalDeath,
                    );
                    w.court_hook(crate::script::OnAction::NewMonarch, &junior, date);
                }
                _ => {}
            }
        }
        match plan.outcome {
            Outcome::Union(senior) => w.person_id(&senior, Role::Ruler),
            Outcome::Heir | Outcome::Regency => w.person_id(tag, Role::Ruler),
            Outcome::Inherited(senior) => {
                w.bind_person(tag, Role::Ruler, None);
                w.person_id(&senior, Role::Ruler)
            }
            Outcome::ForeignDynasty(_) | Outcome::LocalNoble | Outcome::Election => {
                let mut profile = w.generate_person(tag, date, 25);
                profile.dynasty = match plan.outcome {
                    Outcome::ForeignDynasty(source) => w
                        .officeholder(&source, Role::Ruler)?
                        .profile
                        .dynasty
                        .clone(),
                    Outcome::LocalNoble => Some(tag.into()),
                    _ => None,
                };
                Some(w.appoint(tag, Role::Ruler, profile, Appointment::default()))
            }
            _ => None,
        }
    }
    fn after_accession(&mut self, w: &mut World, _: &MonarchDeathOutcome, _: GameDate) {
        let tag = &self.actor.as_ref().unwrap().country;
        w.share_union_monarch(tag);
    }
}
