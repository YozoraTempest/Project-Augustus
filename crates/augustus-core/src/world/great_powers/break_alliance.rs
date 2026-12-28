// SPDX-License-Identifier: GPL-3.0-only

//! 强制断盟只生成共用外交事务的输入。外交域负责一并撤约、执行钩子及结算关系。

use super::influence_debt::{ActionError, Mission};
use crate::{GameDate, Truce, World, revolution_types::CountryInstance};

/// 外交域按指定盟约提供实时修订号和接受度。恩惠请求另走同盟、恩惠和冷却校验。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Demand {
    GreatPower {
        alliance_version: u64,
        acceptance: i32,
    },
    Favors,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct BreakQuote {
    pub mission: Mission,
    pub ally: CountryInstance,
    pub alliance_version: u64,
    pub acceptance: i32,
    pub truce: Truce,
    pub refusal_prestige_milli: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BreakOutcome {
    Refused {
        mission: Mission,
        prestige_milli: i32,
    },
    Accepted {
        mission: Mission,
        /// 撤销两国间条约并以同一对国家调用 break_alliance 钩子。
        annul_treaties: [CountryInstance; 2],
        alliance_version: u64,
        truce: Box<Truce>,
        /// 两个原盟国对发起国的意见，以及被要求国对发起国的信任。
        opinion_each: i32,
        target_trust: i32,
        /// 失去盟友的第三国获得对发起国的宣战理由。
        forced_break_cb: [CountryInstance; 2],
    },
}

impl World {
    pub fn quote_break_alliance(
        &self,
        actor: &str,
        target: &str,
        ally: &str,
        date: GameDate,
        demand: Demand,
    ) -> Result<BreakQuote, ActionError> {
        let Demand::GreatPower {
            alliance_version,
            acceptance,
        } = demand
        else {
            return Err(ActionError::IneligibleDemand);
        };
        let mission = self.power_mission(actor, target, date)?;
        if actor == ally || target == ally {
            return Err(ActionError::InvalidCountry);
        }
        if self.diplomacy().subject(target).is_some()
            || self.at_war(actor, target)
            || self.countries[actor].prestige_milli <= 0
        {
            return Err(ActionError::IneligibleDemand);
        }
        if !self.diplomacy().allied(target, ally) {
            return Err(ActionError::NoAlliance);
        }
        let until = date
            .checked_add_months(120)
            .ok_or(ActionError::DateOutOfRange)?;
        Ok(BreakQuote {
            mission,
            ally: self.diplomatic_instance(ally)?,
            alliance_version,
            acceptance,
            truce: Truce::new([actor.into(), target.into()], until),
            refusal_prestige_milli: -10000,
        })
    }

    pub fn break_alliance(
        &self,
        quote: &BreakQuote,
        date: GameDate,
        demand: Demand,
    ) -> Result<BreakOutcome, ActionError> {
        let current = self.quote_break_alliance(
            &quote.mission.actor.tag,
            &quote.mission.target.tag,
            &quote.ally.tag,
            date,
            demand,
        )?;
        if &current != quote {
            return Err(ActionError::StaleQuote);
        }
        let mission = current.mission;
        if current.acceptance <= 0 {
            return Ok(BreakOutcome::Refused {
                mission,
                prestige_milli: current.refusal_prestige_milli,
            });
        }
        Ok(BreakOutcome::Accepted {
            annul_treaties: [mission.target.clone(), current.ally.clone()],
            forced_break_cb: [current.ally, mission.actor.clone()],
            alliance_version: current.alliance_version,
            truce: Box::new(current.truce),
            opinion_each: -50,
            target_trust: -5,
            mission,
        })
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/world/great_powers/break_alliance/f44_break.rs"]
mod f44_break;
