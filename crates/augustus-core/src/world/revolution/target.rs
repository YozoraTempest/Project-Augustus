// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;

use crate::{
    GameDate,
    revolution_types::{
        CountryInstance, MilliPoints, RevolutionBlock, RevolutionRules, TargetChangeCause,
    },
};

/// 当前仍存在的国家实例。失去列强身份只影响争夺资格。
#[derive(Clone, Copy, Debug)]
pub struct TargetFacts {
    pub revolutionary: bool,
    pub great_power: bool,
    pub zeal: MilliPoints,
}

pub type Countries = BTreeMap<CountryInstance, TargetFacts>;

/// 供提交方按顺序撤旧来源、执行新目标钩子和刷新双方修正。空位没有隐式继任者。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetChange {
    pub old: Option<CountryInstance>,
    pub new: Option<CountryInstance>,
    pub cause: TargetChangeCause,
    pub date: GameDate,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default)]
pub struct RevolutionTarget {
    holder: Option<CountryInstance>,
    last_change: Option<GameDate>,
    last_claim: Option<GameDate>,
    weak_since: Option<GameDate>,
    last_dismantled: Option<GameDate>,
}

impl RevolutionTarget {
    pub fn holder(&self) -> Option<&CountryInstance> {
        self.holder.as_ref()
    }

    pub fn last_change(&self) -> Option<GameDate> {
        self.last_change
    }

    pub fn weak_since(&self) -> Option<GameDate> {
        self.weak_since
    }

    pub fn last_dismantled(&self) -> Option<GameDate> {
        self.last_dismantled
    }

    fn commit(
        &mut self,
        new: Option<CountryInstance>,
        cause: TargetChangeCause,
        date: GameDate,
    ) -> TargetChange {
        let old = std::mem::replace(&mut self.holder, new.clone());
        self.last_change = Some(date);
        self.weak_since = None;
        match cause {
            TargetChangeCause::Claim => self.last_claim = Some(date),
            TargetChangeCause::Dismantled => self.last_dismantled = Some(date),
            _ => {}
        }
        TargetChange {
            old,
            new,
            cause,
            date,
        }
    }

    /// 在土地、身份和热忱变化后调用。原创规则以低于最低争夺热忱为弱势。
    pub fn reconcile(
        &mut self,
        date: GameDate,
        countries: &Countries,
        rules: &RevolutionRules,
    ) -> Option<TargetChange> {
        self.reconcile_with_claim_min(date, countries, Some(rules.claim_min_zeal))
    }

    pub(super) fn reconcile_with_claim_min(
        &mut self,
        date: GameDate,
        countries: &Countries,
        claim_min_zeal: Option<MilliPoints>,
    ) -> Option<TargetChange> {
        let current = self.holder()?;
        let cause = match countries.get(current) {
            None => TargetChangeCause::Annexation,
            Some(facts) if !facts.revolutionary => TargetChangeCause::LostRevolutionaryGovernment,
            Some(facts) => {
                if claim_min_zeal.is_some_and(|minimum| facts.zeal < minimum) {
                    self.weak_since.get_or_insert(date);
                } else {
                    self.weak_since = None;
                }
                return None;
            }
        };
        Some(self.commit(None, cause, date))
    }

    /// 已失格旧主须先经 reconcile 发出清退边沿，不能借无效报价直接替换。
    fn verify_old(
        &self,
        expected: Option<&CountryInstance>,
        countries: &Countries,
    ) -> Result<(), RevolutionBlock> {
        if expected != self.holder()
            || expected.is_some_and(|old| countries.get(old).is_none_or(|c| !c.revolutionary))
        {
            return Err(RevolutionBlock::StaleTarget);
        }
        Ok(())
    }

    /// 非争夺入口。失格清退由 reconcile 负责，不允许脚本伪造争夺或清退原因。
    pub fn change(
        &mut self,
        expected: Option<&CountryInstance>,
        new: Option<&CountryInstance>,
        cause: TargetChangeCause,
        date: GameDate,
        countries: &Countries,
    ) -> Result<TargetChange, RevolutionBlock> {
        self.verify_old(expected, countries)?;
        if expected == new {
            return Err(RevolutionBlock::AlreadyTarget);
        }
        match cause {
            TargetChangeCause::Script => {}
            TargetChangeCause::Embrace | TargetChangeCause::Disaster
                if new.is_some() && expected.is_none() => {}
            TargetChangeCause::Defeat | TargetChangeCause::Dismantled if new.is_none() => {}
            _ => return Err(RevolutionBlock::Unavailable),
        }
        if let Some(id) = new {
            let candidate = countries.get(id).ok_or(RevolutionBlock::StaleCountry)?;
            if !candidate.revolutionary {
                return Err(RevolutionBlock::NotRevolutionary);
            }
        }
        Ok(self.commit(new.cloned(), cause, date))
    }

    /// 同批候选共享期望旧主，先核验旧主，再按热忱降序、国家实例升序选唯一胜者。
    /// 原创规则要求严格领先，冷却从最近一次成功争夺起算。
    pub fn claim(
        &mut self,
        expected: &CountryInstance,
        challengers: &[CountryInstance],
        date: GameDate,
        countries: &Countries,
        rules: &RevolutionRules,
    ) -> Result<TargetChange, RevolutionBlock> {
        self.verify_old(Some(expected), countries)?;
        if self.last_claim.is_some_and(|last| {
            last >= date
                || last
                    .checked_add_months(rules.claim_cooldown_months)
                    .is_none_or(|until| date < until)
        }) {
            return Err(RevolutionBlock::ClaimCooldown);
        }
        let incumbent = countries
            .get(expected)
            .ok_or(RevolutionBlock::StaleTarget)?;
        let mut candidates: Vec<_> = challengers.iter().collect();
        candidates.sort();
        let mut rejection = RevolutionBlock::Unavailable;
        let mut best = None;
        for id in candidates {
            let Some(facts) = countries.get(id) else {
                rejection = RevolutionBlock::StaleCountry;
                continue;
            };
            if id == expected {
                rejection = RevolutionBlock::AlreadyTarget;
            } else if !facts.revolutionary {
                rejection = RevolutionBlock::NotRevolutionary;
            } else if !facts.great_power {
                rejection = RevolutionBlock::NotGreatPower;
            } else if facts.zeal < rules.claim_min_zeal {
                rejection = RevolutionBlock::InsufficientZeal;
            } else if facts.zeal <= incumbent.zeal {
                rejection = RevolutionBlock::TargetNotWeaker;
            } else if best.is_none_or(|(_, zeal)| facts.zeal > zeal) {
                best = Some((id, facts.zeal));
            }
        }
        let (winner, _) = best.ok_or(rejection)?;
        Ok(self.commit(Some(winner.clone()), TargetChangeCause::Claim, date))
    }
}

impl RevolutionTarget {
    pub(in crate::world) fn migrate(&mut self, m: &crate::identity::Move) {
        if let Some(i) = &mut self.holder {
            m.instance(i)
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/world/revolution/target/f06_target.rs"]
mod f06_target;
