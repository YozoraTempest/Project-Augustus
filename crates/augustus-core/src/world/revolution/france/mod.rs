// SPDX-License-Identifier: GPL-3.0-only

//! 法国革命人物与流亡事务。调用方提供同一国家世代的宫廷和脚本状态。

mod bonaparte;
mod branches;
mod disaster;
mod empire;
pub mod exile;
mod pulses;
pub mod people {
    include!("people.rs");

    // Candidate worlds need a complete copy, including retired people still
    // referenced by pending events. Keep the identity allocator private.
    impl Clone for Court {
        fn clone(&self) -> Self {
            let copy = |p: &Person| Person {
                id: p.id.clone(),
                court: p.court.clone(),
                effects: PersonalEffects {
                    flags: p.effects.flags.clone(),
                    traits: p.effects.traits.clone(),
                    modifiers: p.effects.modifiers.clone(),
                },
            };
            Self {
                country: self.country.clone(),
                last_number: self.last_number,
                active: self
                    .active
                    .iter()
                    .map(|(&role, p)| (role, copy(p)))
                    .collect(),
                exiles: self
                    .exiles
                    .iter()
                    .map(|(&role, slot)| {
                        (
                            role,
                            ExileSlot {
                                person: copy(&slot.person),
                                exiled_on: slot.exiled_on,
                                source_instance: slot.source_instance,
                            },
                        )
                    })
                    .collect(),
                phase: match self.phase {
                    Phase::BeforeExile => Phase::BeforeExile,
                    Phase::InExile => Phase::InExile,
                    Phase::Trial(id) => Phase::Trial(id),
                    Phase::Closed => Phase::Closed,
                },
                ruler_leader: self.ruler_leader.clone(),
                events: self.events.clone(),
                history: self
                    .history
                    .iter()
                    .map(|(id, (p, reason))| (id.clone(), (copy(p), *reason)))
                    .collect(),
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/world/revolution/france/f41_exile.rs"]
mod f41_exile;
