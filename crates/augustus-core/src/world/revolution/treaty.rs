// SPDX-License-Identifier: GPL-3.0-only

//! 革命条款只产生候选效果，普通条款的价格、交割与整笔提交由和约域负责。

use std::collections::BTreeMap;

use super::{
    coverage::LandFact,
    war::{Belligerent, Leaders, Parties, RevolutionGoal, RevolutionWar},
};
use crate::{
    PeaceTerms, WarSide,
    revolution_types::{CountryInstance, Progress},
};

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RevolutionTerm {
    Spread,
    Dismantle,
    Extinguish,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prestige {
    Fixed(u32),
    PerScore(u32),
}

/// 费用和威望以千分点计，倍率以千分比计。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TermPrice {
    pub base_cost_milli: u32,
    pub cost_factor_permille: u32,
    pub base_prestige_milli: Prestige,
    pub prestige_factor_permille: u32,
}

/// 由和约域提供当前战争目标的生效规则。点数按行政、外交、军事排列。
#[derive(Clone, Copy, Debug)]
pub struct TreatyRules {
    pub spread: TermPrice,
    pub dismantle: TermPrice,
    pub extinguish: TermPrice,
    pub badboy_factor_permille: u32,
    pub power_per_development_milli: u32,
    pub spread_power_cap: [u32; 3],
    pub extinguish_power: [u32; 3],
    pub total_cap_milli: i64,
}

impl Default for TreatyRules {
    fn default() -> Self {
        let spread = TermPrice {
            base_cost_milli: 60_000,
            cost_factor_permille: 500,
            base_prestige_milli: Prestige::Fixed(100),
            prestige_factor_permille: 1500,
        };
        Self {
            spread,
            dismantle: TermPrice {
                base_cost_milli: 100_000,
                base_prestige_milli: Prestige::Fixed(25_000),
                ..spread
            },
            extinguish: TermPrice {
                base_cost_milli: 40_000,
                cost_factor_permille: 1000,
                base_prestige_milli: Prestige::PerScore(100),
                ..spread
            },
            badboy_factor_permille: 500,
            power_per_development_milli: 1000,
            spread_power_cap: [999; 3],
            extinguish_power: [100; 3],
            total_cap_milli: 100_000,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreatyBlock {
    WarEnded,
    NotCurrentLeaders,
    WhitePeaceWithTerms,
    TermNotAllowed,
    RequiredForProvinces,
    NotRevolutionTarget,
    NotRevolutionary,
    StillRevolutionary,
    NoEligibleProvinces,
    SubjectConflict,
    CostOutOfRange,
    StaleQuote,
}

#[derive(Clone, Copy, Debug)]
pub struct Proposal<'a> {
    pub proposer: &'a CountryInstance,
    pub opponent: &'a CountryInstance,
    pub terms: PeaceTerms<'a>,
    pub revolution: Option<RevolutionTerm>,
    pub white_peace: bool,
    /// 其他使给付方成为属国或解除其从属关系的条款。
    pub is_make_subject: bool,
    /// 普通条款已核定费用，含割地。
    pub other_cost_milli: i64,
}

/// 在同一笔候选和约中读取。仅传仍在进行的战争，土地取交割后有效的有主陆地。
#[derive(Clone, Copy, Debug)]
pub struct TreatyContext<'a> {
    pub active_war: Option<&'a RevolutionWar>,
    pub leaders: Leaders<'a>,
    pub revolution_target: Option<&'a CountryInstance>,
    pub land: &'a BTreeMap<u32, LandFact>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// 仅调用 Spread::set_progress，不自动接纳，也不执行带保护期的移除宏。
    SetProgress {
        provinces: Vec<u32>,
        value: Progress,
    },
    /// 交给国内改制与人物事件事务，保留执行前的目标身份。
    Dismantle { was_target: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TermQuote {
    pub term: RevolutionTerm,
    pub effect: Effect,
    pub price: TermPrice,
    pub cost_milli: i64,
    pub prestige_milli: i32,
    pub net_spread_development: i128,
    /// 按行政、外交、军事排列，均为资源池裁剪前的有符号变化。
    pub beneficiary_power: [i64; 3],
    pub subject_power: [i64; 3],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreatyQuote {
    pub war: RevolutionWar,
    pub offer: bool,
    pub beneficiary_side: WarSide,
    pub beneficiary: Belligerent,
    pub subject_of_term: Belligerent,
    pub badboy_factor_permille: u32,
    pub revolution: Option<TermQuote>,
    pub total_cost_milli: i64,
}

impl TreatyContext<'_> {
    pub fn quote(
        self,
        proposal: Proposal<'_>,
        rules: &TreatyRules,
    ) -> Result<TreatyQuote, TreatyBlock> {
        let war = self.active_war.ok_or(TreatyBlock::WarEnded)?;
        let terms = proposal.terms;
        let parties = self
            .leaders
            .parties(proposal.proposer, proposal.opponent, terms.offer)
            .ok_or(TreatyBlock::NotCurrentLeaders)?;
        if proposal.white_peace
            && (proposal.revolution.is_some()
                || proposal.other_cost_milli != 0
                || proposal.is_make_subject
                || terms.independence
                || terms.take_mandate
                || !terms.provinces.is_empty()
                || terms.ducats_loans != 0
                || !terms.annul_alliances.is_empty()
                || !terms.return_cores.is_empty())
        {
            return Err(TreatyBlock::WhitePeaceWithTerms);
        }
        let revolution = if let Some(term) = proposal.revolution {
            if !war.cb.terms(parties.beneficiary_side).contains(&term) {
                return Err(TreatyBlock::TermNotAllowed);
            }
            if term == RevolutionTerm::Extinguish
                && (proposal.is_make_subject || terms.independence)
            {
                return Err(TreatyBlock::SubjectConflict);
            }
            Some(self.price_term(parties, term, rules)?)
        } else {
            if !terms.provinces.is_empty() && war.cb.goal() == RevolutionGoal::TakeCapital {
                return Err(TreatyBlock::RequiredForProvinces);
            }
            None
        };
        let total_cost_milli = proposal
            .other_cost_milli
            .checked_add(revolution.as_ref().map_or(0, |q| q.cost_milli))
            .filter(|&cost| proposal.other_cost_milli >= 0 && cost <= rules.total_cap_milli)
            .ok_or(TreatyBlock::CostOutOfRange)?;
        Ok(TreatyQuote {
            war: war.clone(),
            offer: terms.offer,
            beneficiary_side: parties.beneficiary_side,
            beneficiary: parties.beneficiary.clone(),
            subject_of_term: parties.subject_of_term.clone(),
            badboy_factor_permille: rules.badboy_factor_permille,
            revolution,
            total_cost_milli,
        })
    }

    /// 成交时用当前事实重算，身份恢复但版本已变也拒绝。普通条款另由和约域重验。
    pub fn revalidate(
        self,
        proposal: Proposal<'_>,
        rules: &TreatyRules,
        expected: &TreatyQuote,
    ) -> Result<TreatyQuote, TreatyBlock> {
        let current = self.quote(proposal, rules)?;
        if &current != expected {
            return Err(TreatyBlock::StaleQuote);
        }
        Ok(current)
    }

    fn price_term(
        self,
        parties: Parties<'_>,
        term: RevolutionTerm,
        rules: &TreatyRules,
    ) -> Result<TermQuote, TreatyBlock> {
        let payer = parties.subject_of_term;
        match term {
            RevolutionTerm::Spread => {
                if !parties.beneficiary.revolutionary
                    || self.revolution_target != Some(&parties.beneficiary.country)
                {
                    return Err(TreatyBlock::NotRevolutionTarget);
                }
                let (effect, dev) = self.set_progress(&payer.country, Progress::COMPLETE)?;
                let gain = dev.saturating_mul(i128::from(rules.power_per_development_milli)) / 1000;
                let power = rules
                    .spread_power_cap
                    .map(|cap| gain.min(i128::from(cap)) as i64);
                rules
                    .spread
                    .quote(term, effect, dev, power, power.map(|n| -n))
            }
            RevolutionTerm::Dismantle => {
                if !payer.revolutionary {
                    return Err(TreatyBlock::NotRevolutionary);
                }
                let was_target = self.revolution_target == Some(&payer.country);
                rules
                    .dismantle
                    .quote(term, Effect::Dismantle { was_target }, 0, [0; 3], [0; 3])
            }
            RevolutionTerm::Extinguish => {
                if payer.revolutionary {
                    return Err(TreatyBlock::StillRevolutionary);
                }
                let (effect, dev) = self.set_progress(&payer.country, Progress::ZERO)?;
                rules.extinguish.quote(
                    term,
                    effect,
                    -dev,
                    rules.extinguish_power.map(i64::from),
                    [0; 3],
                )
            }
        }
    }

    /// 只改变完成状态不同的省份。熄灭不清除未完成的传播任务。
    fn set_progress(
        self,
        owner: &CountryInstance,
        value: Progress,
    ) -> Result<(Effect, i128), TreatyBlock> {
        let mut provinces = Vec::new();
        let mut development = 0;
        for (&id, fact) in self.land {
            if &fact.owner == owner
                && (fact.progress == Progress::COMPLETE) != (value == Progress::COMPLETE)
            {
                provinces.push(id);
                development += i128::from(fact.development);
            }
        }
        if provinces.is_empty() {
            return Err(TreatyBlock::NoEligibleProvinces);
        }
        Ok((Effect::SetProgress { provinces, value }, development))
    }
}

impl TermPrice {
    fn quote(
        self,
        term: RevolutionTerm,
        effect: Effect,
        net_spread_development: i128,
        beneficiary_power: [i64; 3],
        subject_power: [i64; 3],
    ) -> Result<TermQuote, TreatyBlock> {
        let cost_milli =
            (u64::from(self.base_cost_milli) * u64::from(self.cost_factor_permille) / 1000) as i64;
        let prestige = match self.base_prestige_milli {
            Prestige::Fixed(base) => i128::from(base),
            Prestige::PerScore(rate) => i128::from(rate) * i128::from(cost_milli) / 1000,
        };
        let prestige_milli =
            i32::try_from(prestige * i128::from(self.prestige_factor_permille) / 1000)
                .map_err(|_| TreatyBlock::CostOutOfRange)?;
        Ok(TermQuote {
            term,
            effect,
            price: self,
            cost_milli,
            prestige_milli,
            net_spread_development,
            beneficiary_power,
            subject_power,
        })
    }
}

#[cfg(test)]
mod f30_direction {
    use super::super::{
        coverage::Administration,
        examples::country,
        war::{Declaration, RevolutionCb, WarRules},
    };
    use super::*;
    use RevolutionTerm::{Dismantle, Extinguish, Spread};

    fn nation(tag: &str, revolutionary: bool) -> Belligerent {
        Belligerent {
            country: country(tag),
            revolutionary,
            revision: 1,
        }
    }

    fn open(id: u32, cb: RevolutionCb, sides: Leaders<'_>) -> RevolutionWar {
        let facts = Declaration {
            attacker_is_player: true,
            independent_diplomacy: true,
            adjacent: true,
            ..Default::default()
        };
        RevolutionWar::declare(id, cb, sides, facts, WarRules::default()).unwrap()
    }

    fn province(owner: &Belligerent, development: u64, progress: Progress) -> LandFact {
        LandFact {
            owner: owner.country.clone(),
            administration: Administration::State,
            development,
            progress,
        }
    }

    fn demand<'a>(
        from: &'a Belligerent,
        to: &'a Belligerent,
        term: RevolutionTerm,
    ) -> Proposal<'a> {
        Proposal {
            proposer: &from.country,
            opponent: &to.country,
            terms: PeaceTerms::default(),
            revolution: Some(term),
            white_peace: false,
            is_make_subject: false,
            other_cost_milli: 0,
        }
    }

    #[test]
    fn both_war_goals_price_demands_and_reverse_offers_for_the_actual_recipient() {
        let royal = nation("AAA", false);
        let rebel = nation("BBB", true);
        let land = BTreeMap::from([
            (1, province(&royal, 8, Progress::ZERO)),
            (2, province(&royal, 50, Progress::COMPLETE)),
            (3, province(&rebel, 30, Progress::ZERO)),
        ]);
        let rules = TreatyRules::default();
        for (cb, attacker, defender) in [
            (RevolutionCb::Spread, &rebel, &royal),
            (RevolutionCb::Crush, &royal, &rebel),
        ] {
            let leaders = Leaders { attacker, defender };
            let war = open(1, cb, leaders);
            let ctx = TreatyContext {
                active_war: Some(&war),
                leaders,
                revolution_target: Some(&rebel.country),
                land: &land,
            };
            if cb == RevolutionCb::Spread {
                assert_eq!(
                    ctx.quote(demand(&royal, &rebel, Extinguish), &rules),
                    Err(TreatyBlock::TermNotAllowed)
                );
            }
            for (winner, loser, term, wrong) in [
                (&royal, &rebel, Dismantle, Spread),
                (&rebel, &royal, Spread, Dismantle),
            ] {
                let ask = demand(winner, loser, term);
                let mut offer = demand(loser, winner, term);
                offer.terms.offer = true;
                let quote = ctx.quote(ask, &rules).unwrap();
                let conceded = ctx.quote(offer, &rules).unwrap();
                assert_eq!(
                    (&conceded.beneficiary, &conceded.subject_of_term),
                    (winner, loser)
                );
                assert_eq!(quote.revolution, conceded.revolution);
                assert_eq!(
                    ctx.quote(demand(winner, loser, wrong), &rules),
                    Err(TreatyBlock::TermNotAllowed)
                );
                let detail = quote.revolution.unwrap();
                if term == Spread {
                    assert_eq!((detail.cost_milli, detail.prestige_milli), (30_000, 150));
                    assert_eq!(
                        detail.effect,
                        Effect::SetProgress {
                            provinces: vec![1],
                            value: Progress::COMPLETE
                        }
                    );
                    assert_eq!(detail.net_spread_development, 8);
                    assert_eq!(
                        (detail.beneficiary_power, detail.subject_power),
                        ([8; 3], [-8; 3])
                    );
                } else {
                    assert_eq!((detail.cost_milli, detail.prestige_milli), (50_000, 37_500));
                    assert_eq!(detail.effect, Effect::Dismantle { was_target: true });
                }
                offer.terms.provinces = &[4];
                offer.other_cost_milli = 50_000;
                assert!(ctx.quote(offer, &rules).is_ok());
                offer.revolution = None;
                let plain = ctx.quote(offer, &rules);
                match cb {
                    RevolutionCb::Spread => assert!(plain.is_ok()),
                    RevolutionCb::Crush => {
                        assert_eq!(plain, Err(TreatyBlock::RequiredForProvinces))
                    }
                }
            }
        }
    }

    #[test]
    fn only_the_current_target_can_demand_new_spread_within_the_peace_budget() {
        let royal = nation("AAA", false);
        let rebel = nation("BBB", true);
        let leaders = Leaders {
            attacker: &royal,
            defender: &rebel,
        };
        let war = open(1, RevolutionCb::Crush, leaders);
        let land = BTreeMap::from([(1, province(&royal, 1000, Progress::ZERO))]);
        let target = country("CCC");
        let mut ctx = TreatyContext {
            active_war: Some(&war),
            leaders,
            revolution_target: Some(&target),
            land: &land,
        };
        let mut ask = demand(&rebel, &royal, Spread);
        let mut rules = TreatyRules::default();
        assert_eq!(
            ctx.quote(ask, &rules),
            Err(TreatyBlock::NotRevolutionTarget)
        );
        ctx.revolution_target = Some(&rebel.country);
        let quote = ctx.quote(ask, &rules).unwrap();
        assert_eq!(
            quote.revolution.as_ref().unwrap().beneficiary_power,
            [999; 3]
        );
        let ended = TreatyContext {
            active_war: None,
            ..ctx
        };
        assert_eq!(
            ended.revalidate(ask, &rules, &quote),
            Err(TreatyBlock::WarEnded)
        );
        rules.power_per_development_milli = 500;
        rules.spread_power_cap = [400, 600, 700];
        assert_eq!(
            ctx.quote(ask, &rules)
                .unwrap()
                .revolution
                .unwrap()
                .subject_power,
            [-400, -500, -500]
        );
        let complete = BTreeMap::from([(1, province(&royal, 1000, Progress::COMPLETE))]);
        assert_eq!(
            TreatyContext {
                land: &complete,
                ..ctx
            }
            .quote(ask, &rules),
            Err(TreatyBlock::NoEligibleProvinces)
        );
        let new_leader = nation("DDD", true);
        let changed = Leaders {
            defender: &new_leader,
            ..leaders
        };
        let successor = TreatyContext {
            leaders: changed,
            revolution_target: Some(&new_leader.country),
            ..ctx
        };
        assert_eq!(
            successor.quote(ask, &rules),
            Err(TreatyBlock::NotCurrentLeaders)
        );
        assert!(
            successor
                .quote(demand(&new_leader, &royal, Spread), &rules)
                .is_ok()
        );
        ask.other_cost_milli = 70_001;
        assert_eq!(ctx.quote(ask, &rules), Err(TreatyBlock::CostOutOfRange));
        ask.other_cost_milli = 0;
        ask.white_peace = true;
        assert_eq!(
            ctx.quote(ask, &rules),
            Err(TreatyBlock::WhitePeaceWithTerms)
        );
        ask.revolution = None;
        assert_eq!(ctx.quote(ask, &rules).unwrap().total_cost_milli, 0);
        ask.terms.ducats_loans = 1;
        assert_eq!(
            ctx.quote(ask, &rules),
            Err(TreatyBlock::WhitePeaceWithTerms)
        );
    }

    #[test]
    fn concurrent_crush_wars_can_only_extinguish_after_the_first_dismantlement() {
        let first = nation("AAA", false);
        let second = nation("BBB", false);
        let rebel = nation("CCC", true);
        let a = Leaders {
            attacker: &first,
            defender: &rebel,
        };
        let b = Leaders {
            attacker: &second,
            defender: &rebel,
        };
        let war_a = open(1, RevolutionCb::Crush, a);
        let war_b = open(2, RevolutionCb::Crush, b);
        let land = BTreeMap::from([
            (1, province(&rebel, 6, Progress::COMPLETE)),
            (2, province(&rebel, 8, Progress::ZERO)),
            (3, province(&second, 5, Progress::COMPLETE)),
            (4, province(&rebel, 10, Progress::COMPLETE)),
        ]);
        let rules = TreatyRules::default();
        let ctx = TreatyContext {
            active_war: Some(&war_a),
            leaders: a,
            revolution_target: None,
            land: &land,
        };
        let mut parallel = TreatyContext {
            active_war: Some(&war_b),
            leaders: b,
            ..ctx
        };
        let ask_a = demand(&first, &rebel, Dismantle);
        let ask_b = demand(&second, &rebel, Dismantle);
        let old = parallel.quote(ask_b, &rules).unwrap();
        let mut fallback = demand(&second, &rebel, Extinguish);
        assert_eq!(
            parallel.quote(fallback, &rules),
            Err(TreatyBlock::StillRevolutionary)
        );
        let other = TreatyContext {
            active_war: Some(&war_a),
            ..parallel
        };
        assert_eq!(
            other.revalidate(ask_b, &rules, &old),
            Err(TreatyBlock::StaleQuote)
        );
        let deal = ctx.quote(ask_a, &rules).unwrap();
        let settled = ctx.revalidate(ask_a, &rules, &deal).unwrap();
        assert_eq!(
            settled.revolution.unwrap().effect,
            Effect::Dismantle { was_target: false }
        );

        let restored = Belligerent {
            revolutionary: false,
            revision: 2,
            ..rebel.clone()
        };
        parallel.leaders.defender = &restored;
        assert_eq!(
            parallel.quote(ask_b, &rules),
            Err(TreatyBlock::NotRevolutionary)
        );
        assert_eq!(
            parallel.revalidate(ask_b, &rules, &old),
            Err(TreatyBlock::NotRevolutionary)
        );
        let again = Belligerent {
            revision: 3,
            ..rebel.clone()
        };
        let renewed = TreatyContext {
            leaders: Leaders {
                defender: &again,
                ..b
            },
            ..parallel
        };
        assert_eq!(
            renewed.revalidate(ask_b, &rules, &old),
            Err(TreatyBlock::StaleQuote)
        );

        fallback.terms.provinces = &[2];
        let empty = BTreeMap::new();
        let cleared = TreatyContext {
            land: &empty,
            ..parallel
        };
        assert_eq!(
            cleared.quote(fallback, &rules),
            Err(TreatyBlock::NoEligibleProvinces)
        );
        let fallback_quote = parallel
            .quote(fallback, &rules)
            .unwrap()
            .revolution
            .unwrap();
        assert_eq!(
            fallback_quote.effect,
            Effect::SetProgress {
                provinces: vec![1, 4],
                value: Progress::ZERO
            }
        );
        assert_eq!(
            (
                fallback_quote.cost_milli,
                fallback_quote.net_spread_development
            ),
            (40_000, -16)
        );
        assert_eq!(
            (
                fallback_quote.beneficiary_power,
                fallback_quote.subject_power
            ),
            ([100; 3], [0; 3])
        );
        fallback.is_make_subject = true;
        assert_eq!(
            parallel.quote(fallback, &rules),
            Err(TreatyBlock::SubjectConflict)
        );
        fallback.is_make_subject = false;
        fallback.terms.independence = true;
        assert_eq!(
            parallel.quote(fallback, &rules),
            Err(TreatyBlock::SubjectConflict)
        );
    }
}
