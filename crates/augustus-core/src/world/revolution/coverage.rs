// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;

use crate::revolution_types::{CountryInstance, Progress};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Administration {
    State,
    Territory,
    Unknown,
}

/// 只传合格有主陆地。州籍按业主，未知州籍仍计入已确认的全国发展。
#[derive(Clone, Debug)]
pub struct LandFact {
    pub owner: CountryInstance,
    pub administration: Administration,
    pub development: u64,
    pub progress: Progress,
}

#[derive(Clone, Debug)]
pub struct LandChange {
    pub before: Option<LandFact>,
    pub after: Option<LandFact>,
}

/// 省键为 u32，单省发展为 u64，总发展与进度乘积均可放入 u128。
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Coverage {
    pub completed: u128,
    pub eligible: u128,
}

impl Coverage {
    pub fn reaches(self, minimum: Progress) -> bool {
        self.eligible != 0
            && self.completed * Progress::COMPLETE.points().0 as u128
                >= self.eligible * minimum.points().0 as u128
    }

    fn adjust(&mut self, fact: &LandFact, add: bool) {
        let development = u128::from(fact.development);
        let adjust = |value: &mut u128| {
            if add {
                *value += development;
            } else {
                *value -= development;
            }
        };
        adjust(&mut self.eligible);
        if fact.progress == Progress::COMPLETE {
            adjust(&mut self.completed);
        }
    }
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CountryCoverage {
    pub states: Coverage,
    pub nationwide: Coverage,
}

#[derive(Default, Clone, Debug)]
pub struct CoverageIndex(BTreeMap<CountryInstance, CountryCoverage>);

impl CoverageIndex {
    pub fn country(&self, owner: &CountryInstance) -> CountryCoverage {
        self.0.get(owner).copied().unwrap_or_default()
    }

    /// 最终变更集每省一行，初始化时 before 为空。无需保留第二份省州表。
    pub fn apply(&mut self, changes: &BTreeMap<u32, LandChange>) {
        for change in changes.values() {
            for (fact, add) in [(&change.before, false), (&change.after, true)] {
                let Some(fact) = fact else { continue };
                let country = self.0.entry(fact.owner.clone()).or_default();
                country.nationwide.adjust(fact, add);
                if fact.administration == Administration::State {
                    country.states.adjust(fact, add);
                }
                if country.nationwide.eligible == 0 {
                    self.0.remove(&fact.owner);
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/world/revolution/coverage/f04_spread.rs"]
mod f04_spread;
