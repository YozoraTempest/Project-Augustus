// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    GameDate,
    revolution_types::{CountryInstance, RevolutionBlock, RevolutionPhase},
};

/// 省事件进入选项前保存的引用。脚本层重验接收者和省实例后再确认。
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct CenterSite {
    pub province: u32,
    pub generation: u64,
    pub recipient: CountryInstance,
}

/// instance_id 沿用脚本待决事件的实例号，同一省重排期也须使用新编号。
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct PendingCenter {
    pub instance_id: u64,
    pub site: CenterSite,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Center {
    pub province: u32,
    pub spawned_on: GameDate,
    pub last_spread: Option<GameDate>,
    pub paused: bool,
}

/// 由生效事件与场景规则提供，后备窗口从首次选项实际提交日开始。
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug)]
pub struct CenterTiming {
    pub successor_days: u32,
    pub target_successor_days: u32,
    pub idle_days: u32,
    pub after_dismantle_days: u32,
    pub without_dismantle_days: u32,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct CenterChain {
    timing: CenterTiming,
    pending: Option<PendingCenter>,
    current: Option<Center>,
    first: Option<(u32, GameDate)>,
    last_reference: Option<u32>,
    successor_spawned: bool,
    ended: bool,
}

impl CenterChain {
    pub fn new(timing: CenterTiming) -> Self {
        Self {
            timing,
            pending: None,
            current: None,
            first: None,
            last_reference: None,
            successor_spawned: false,
            ended: false,
        }
    }

    pub fn phase(&self) -> RevolutionPhase {
        if self.ended {
            RevolutionPhase::Ended
        } else if self.current.is_some() {
            RevolutionPhase::Active
        } else if self.first.is_some() {
            RevolutionPhase::Extinguished
        } else {
            RevolutionPhase::Dormant
        }
    }

    pub fn first_revolution_date(&self) -> Option<GameDate> {
        self.first.map(|(_, date)| date)
    }

    pub fn first_province(&self) -> Option<u32> {
        self.first.map(|(id, _)| id)
    }

    pub fn last_reference(&self) -> Option<u32> {
        self.last_reference
    }

    pub fn current(&self) -> Option<Center> {
        self.current
    }

    pub fn pending(&self) -> Option<&PendingCenter> {
        self.pending.as_ref()
    }

    /// 其余省、业主、时代等脚本条件已求值。后备事件不重套首事件的时代条件。
    pub fn immediate(
        &mut self,
        instance_id: u64,
        site: CenterSite,
        date: GameDate,
        has_revolution: bool,
        owner_is_target: bool,
    ) -> Result<(), RevolutionBlock> {
        if self.ended {
            return Err(RevolutionBlock::Ended);
        }
        if self.pending.is_some() || self.current.is_some() || self.successor_spawned {
            return Err(RevolutionBlock::Unavailable);
        }
        if let Some((first, since)) = self.first {
            let limit = if owner_is_target {
                self.timing.target_successor_days
            } else {
                self.timing.successor_days
            };
            if first == site.province
                || !has_revolution
                || since
                    .checked_add_days(limit)
                    .is_some_and(|until| date >= until)
                || date < since
            {
                return Err(RevolutionBlock::Unavailable);
            }
        }
        self.last_reference = Some(site.province);
        self.pending = Some(PendingCenter { instance_id, site });
        Ok(())
    }

    fn take_pending(&mut self, instance_id: u64) -> Result<CenterSite, RevolutionBlock> {
        self.pending
            .take_if(|event| event.instance_id == instance_id)
            .map(|event| event.site)
            .ok_or(RevolutionBlock::StaleQuote)
    }

    /// 脚本拒绝、取消或判定过期时释放该次预备，保留历史引用和生成资格。
    pub fn cancel(&mut self, instance_id: u64) -> Result<(), RevolutionBlock> {
        self.take_pending(instance_id)?;
        Ok(())
    }

    /// 失效的当前事件释放一次性资格，迟到的旧选项不能消耗新事件。
    pub fn confirm(
        &mut self,
        instance_id: u64,
        live: Option<&CenterSite>,
        date: GameDate,
    ) -> Result<Center, RevolutionBlock> {
        let expected = self.take_pending(instance_id)?;
        if live != Some(&expected) {
            return Err(RevolutionBlock::StaleCountry);
        }
        let province = expected.province;
        self.successor_spawned = self.first.is_some();
        self.first.get_or_insert((province, date));
        let center = Center {
            province,
            spawned_on: date,
            last_spread: None,
            paused: false,
        };
        self.current = Some(center);
        Ok(center)
    }

    /// 由当日实际传播结果更新。暂停保留中心，连续二十年无传播仅熄灭该源。
    pub fn update(&mut self, date: GameDate, paused: bool, spread: bool) {
        if let Some(center) = self.current.as_mut() {
            center.paused = paused;
            if !paused && spread && date > center.spawned_on {
                center.last_spread = Some(date);
            }
            let last = center.last_spread.unwrap_or(center.spawned_on);
            if last
                .checked_add_days(self.timing.idle_days)
                .is_some_and(|until| date >= until)
            {
                self.current = None;
            }
        }
    }

    /// 灭绝或瓦解选项按事前业主选出要拆除的省，不波及无关中心。
    pub fn extinguish(&mut self, province: u32) -> Option<Center> {
        self.current.filter(|c| c.province == province)?;
        self.current.take()
    }

    /// 双年脉冲的接收国和能力条件由脚本层判断，空位本身不触发终局。
    pub fn end_if_due(
        &mut self,
        date: GameDate,
        has_target: bool,
        dismantled: Option<GameDate>,
    ) -> bool {
        let Some(first) = self.first_revolution_date() else {
            return false;
        };
        let deadline = match dismantled {
            Some(last) => last.checked_add_days(self.timing.after_dismantle_days),
            None => first.checked_add_days(self.timing.without_dismantle_days),
        };
        if !has_target && deadline.is_some_and(|until| date >= until) && !self.ended {
            self.ended = true;
            self.pending = None;
            self.current = None;
            return true;
        }
        false
    }
}

impl CenterChain {
    pub(in crate::world) fn migrate(&mut self, m: &crate::identity::Move) {
        if let Some(p) = &mut self.pending {
            m.instance(&mut p.site.recipient)
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/world/revolution/center/f03_center.rs"]
mod f03_center;
