// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet};

use augustus_engine::rng::RandomStream;

use super::center::Center;
use crate::{
    GameDate,
    revolution_types::{Progress, RevolutionError, RevolutionRules},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub source: u32,
    pub destination: u32,
    pub started: GameDate,
}

/// 目的省唯一占槽，进度独立保留，换主或失去来源时可以重选。
#[derive(Clone, Debug)]
pub struct Spread {
    slots: BTreeMap<u32, Slot>,
    progress: BTreeMap<u32, Progress>,
    last_tick: Option<GameDate>,
    stream: RandomStream,
}

impl Spread {
    pub fn new(stream: RandomStream) -> Self {
        Self {
            slots: BTreeMap::new(),
            progress: BTreeMap::new(),
            last_tick: None,
            stream,
        }
    }

    pub fn slots(&self) -> impl Iterator<Item = &Slot> {
        self.slots.values()
    }

    pub fn progress(&self, province: u32) -> Progress {
        self.progress
            .get(&province)
            .copied()
            .unwrap_or(Progress::ZERO)
    }

    /// 事件、条约与每日传播共用。只有首次到达终点时产生完成边沿。
    pub fn set_progress(&mut self, province: u32, value: Progress) -> bool {
        if value == Progress::ZERO {
            self.slots.remove(&province);
            self.progress.remove(&province);
            return false;
        }
        let previous = self.progress.insert(province, value);
        if value == Progress::COMPLETE {
            self.slots.remove(&province);
            return previous != Some(Progress::COMPLETE);
        }
        false
    }

    /// 日初先撤失效源和经换主重验不再合格的目的。暂停源保留原槽但不推进。
    /// 返回同日完成的来源和目的，调用方统一结算后再求补槽权重。
    pub fn advance(
        &mut self,
        date: GameDate,
        centers: &[Center],
        revoked: &BTreeSet<u32>,
        rules: &RevolutionRules,
    ) -> Result<Vec<Slot>, RevolutionError> {
        if self.last_tick.is_some_and(|last| date <= last) {
            return Ok(Vec::new());
        }
        Progress::ZERO.advance(rules.daily_spread)?;
        self.last_tick = Some(date);
        let mut active = Vec::new();
        self.slots.retain(|id, slot| {
            let Some(center) = centers.iter().find(|c| c.province == slot.source) else {
                return false;
            };
            if revoked.contains(id) || center.spawned_on > slot.started {
                return false;
            }
            if !center.paused && slot.started < date {
                active.push(*slot);
            }
            true
        });
        active.sort_by_key(|s| (s.source, s.destination));
        let mut completed = Vec::new();
        for slot in active {
            let id = slot.destination;
            let progress = self.progress(id).advance(rules.daily_spread)?;
            if progress != Progress::ZERO && self.set_progress(id, progress) {
                completed.push(slot);
            }
        }
        Ok(completed)
    }

    /// 原创规则按全局并发限制，按源、目的省序抽签。仅有空槽时求值。
    pub fn refill(
        &mut self,
        date: GameDate,
        centers: &[Center],
        rules: &RevolutionRules,
        mut weights: impl FnMut(u32) -> BTreeMap<u32, u64>,
    ) -> Vec<Slot> {
        let mut opened = Vec::new();
        let limit = rules.spread_slots as usize;
        let sources: BTreeSet<_> = centers
            .iter()
            .filter(|c| !c.paused && c.spawned_on < date)
            .map(|c| c.province)
            .collect();
        for source in sources {
            if self.slots.len() >= limit {
                break;
            }
            let mut pool = weights(source);
            pool.retain(|id, w| {
                *w > 0 && !self.slots.contains_key(id) && self.progress(*id) != Progress::COMPLETE
            });
            let mut total: u128 = pool.values().copied().map(u128::from).sum();
            while total > 0 && self.slots.len() < limit {
                let mut draw = below(&mut self.stream, total);
                let (&destination, &weight) = pool
                    .iter()
                    .find(|(_, w)| {
                        let weight = u128::from(**w);
                        if draw < weight {
                            return true;
                        }
                        draw -= weight;
                        false
                    })
                    .expect("draw below positive weight sum");
                total -= u128::from(weight);
                pool.remove(&destination);
                let slot = Slot {
                    source,
                    destination,
                    started: date,
                };
                self.slots.insert(destination, slot);
                opened.push(slot);
            }
        }
        opened
    }
}

/// RandomStream::next_bounded 只接受 u64 且直接取模。剔除不满整组的前缀以消除偏差。
fn below(stream: &mut RandomStream, bound: u128) -> u128 {
    let threshold = bound.wrapping_neg() % bound;
    loop {
        let sample = (u128::from(stream.next_u64()) << 64) | u128::from(stream.next_u64());
        if sample >= threshold {
            return sample % bound;
        }
    }
}

#[cfg(test)]
mod f04_spread {
    use super::super::examples::rules;
    use super::*;
    use crate::revolution_types::MilliPoints;

    #[test]
    fn sources_share_destinations_and_completed_slots_refill_without_extra_tick() {
        let rules = rules();
        let mut spread = Spread::new(RandomStream::seeded(7));
        let day = |n| GameDate::new(1750, 1, n).unwrap();
        let center = |province| Center {
            province,
            spawned_on: day(1),
            last_spread: None,
            paused: false,
        };
        let sources = [center(2), center(1)];
        let weights = |source| {
            if source == 1 {
                BTreeMap::from([(3, u64::MAX), (4, u64::MAX), (5, 0)])
            } else {
                BTreeMap::from([(3, 1), (5, 0)])
            }
        };
        assert!(spread.refill(day(1), &sources, &rules, weights).is_empty());
        let opened = spread.refill(day(2), &sources, &rules, weights);
        assert_eq!(opened.len(), 2);
        assert!(
            opened
                .iter()
                .all(|s| s.source == 1 && matches!(s.destination, 3 | 4))
        );
        spread
            .advance(day(2), &sources, &BTreeSet::new(), &rules)
            .unwrap();
        assert_eq!(spread.progress(3), Progress::ZERO);
        for id in [3, 4] {
            spread.set_progress(id, Progress::try_from(MilliPoints(99000)).unwrap());
        }
        let done = spread
            .advance(day(3), &sources, &BTreeSet::new(), &rules)
            .unwrap();
        assert_eq!(
            done.iter().map(|s| s.destination).collect::<Vec<_>>(),
            [3, 4]
        );
        assert!(!spread.set_progress(3, Progress::COMPLETE));
        let new = spread.refill(day(3), &sources, &rules, |_| {
            BTreeMap::from([(3, 1), (5, 0), (6, 1)])
        });
        assert_eq!(new.len(), 1);
        assert_eq!(new[0].destination, 6);
        spread
            .advance(day(3), &sources, &BTreeSet::new(), &rules)
            .unwrap();
        assert_eq!(spread.progress(6), Progress::ZERO);
        spread
            .advance(day(4), &sources, &BTreeSet::new(), &rules)
            .unwrap();
        spread
            .advance(day(5), &sources, &BTreeSet::from([6]), &rules)
            .unwrap();
        assert_eq!(spread.slots().count(), 0);
        assert_eq!(spread.progress(6).points(), MilliPoints::ONE);
        assert!(
            spread
                .refill(day(5), &sources, &rules, |_| BTreeMap::from([(6, 0)]))
                .is_empty()
        );
    }
}
