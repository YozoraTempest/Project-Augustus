// SPDX-License-Identifier: GPL-3.0-only

use super::World;
use crate::{
    ActiveCelestialDecree, CelestialBlock as Block, CelestialClause as Clause,
    CelestialDeclaration, CelestialDecreeQuote, CelestialModifier, CelestialScope, CelestialSeat,
    DirtyDomains as D, GameDate, ModifierAccumulator, ModifierEntry, ModifierKey, ModifierScope,
    ModifierSource, ModifierValue, MonarchPowerKind, Money, StrengthenGovernmentQuote,
    script::{Evaluator, ScopeContext, TriBool, TriggerExpr},
};

impl CelestialModifier {
    /// 诏令只能采用已有消费端且可随在行令撤销的国家修正。
    pub fn supported_in_decree(&self) -> bool {
        use ModifierKey::*;
        matches!(
            self,
            Self::MonthlyMandate(_)
                | Self::Mapped(
                    TechnologyCost
                        | GlobalInstitutionSpread
                        | AllEstateLoyaltyEquilibrium
                        | DevelopmentCost
                        | CoreCreationCost,
                    ModifierValue::Permille(_)
                )
                | Self::Mapped(ReducedLibertyDesire | GlobalUnrest, ModifierValue::Flat(_))
        )
    }
}

// 报价与读档没有控制席上下文，只接入可由国家自身状态完整判定的条件。
fn decree_condition(expr: &TriggerExpr) -> bool {
    match expr {
        TriggerExpr::HasCountryFlag(_) | TriggerExpr::Always(_) => true,
        TriggerExpr::And(terms) | TriggerExpr::Or(terms) => terms.iter().all(decree_condition),
        TriggerExpr::Not(term) => decree_condition(term),
        _ => false,
    }
}

impl CelestialDeclaration {
    pub(crate) fn decree_potential(&self, eval: &Evaluator<'_>, ctx: &ScopeContext) -> TriBool {
        TriBool::all(self.clauses.iter().filter_map(|clause| match clause {
            Clause::Potential(expr) => Some(eval.eval_tri(ctx, expr)),
            _ => None,
        }))
    }
}

pub(super) fn decree_domains() -> D {
    D::CELESTIAL
        | D::MODIFIERS
        | D::ESTATES
        | D::INSTITUTIONS
        | D::SCRIPT
        | D::PROVINCE_ECO
        | D::REBELS
        | D::DIPLOMACY
}

impl World {
    /// 仅开放已核准的声明。条件或钩子被覆盖时，不能把未执行的脚本当成成功。
    fn supported_decree(&self, id: &str) -> Option<&CelestialDeclaration> {
        if !matches!(
            id,
            "fund_new_centers_of_education_decree"
                | "proclaim_dynastic_name_decree"
                | "expand_bureaucracy_decree"
                | "six_ordinances_decree"
        ) {
            return None;
        }
        let rules = &self.script_catalog.celestial_rules;
        let def = rules.decrees.iter().find(|d| d.id == id)?;
        let mut has_effect = false;
        if !rules.enabled || !def.gaps.is_empty() {
            return None;
        }
        for clause in &def.clauses {
            match clause {
                Clause::Potential(expr) | Clause::Trigger(expr) if decree_condition(expr) => (),
                Clause::Effect(body) | Clause::RemovedEffect(body) if body.is_empty() => (),
                Clause::Modifier {
                    scope: CelestialScope::Country,
                    value,
                } if value.supported_in_decree() => has_effect = true,
                Clause::Ai(_) => (),
                _ => return None,
            }
        }
        has_effect.then_some(def)
    }

    pub fn active_celestial_decree(&self) -> Option<&ActiveCelestialDecree> {
        match &self.celestial.seat {
            CelestialSeat::Held { decree, .. } => decree.as_deref(),
            _ => None,
        }
    }

    pub(super) fn valid_saved_decree(
        &self,
        decree: &ActiveCelestialDecree,
        date: GameDate,
    ) -> bool {
        decree.issued_on <= date
            && date < decree.expires_on
            && self
                .supported_decree(&decree.decree_id)
                .and_then(|def| decree.issued_on.checked_add_days(def.duration_days?))
                == Some(decree.expires_on)
    }

    fn action_meritocracy(&self, tag: &str) -> Result<Money, Block> {
        if self
            .shadow_target
            .as_ref()
            .is_some_and(|target| target.observer())
            || !self.uses_meritocracy(tag)
        {
            return Err(Block::NoMeritocracy);
        }
        self.meritocracy(tag).ok_or(Block::NoMeritocracy)
    }

    pub fn quote_celestial_decree(
        &self,
        tag: &str,
        decree_id: &str,
        date: GameDate,
    ) -> Result<CelestialDecreeQuote, Block> {
        if self.celestial_emperor() != Some(tag) {
            return Err(Block::NotEmperor);
        }
        if self.active_celestial_decree().is_some() {
            return Err(Block::ActiveDecree);
        }
        let meritocracy = self.action_meritocracy(tag)?;
        let def = self
            .supported_decree(decree_id)
            .ok_or(Block::UnsupportedDecree)?;
        let eval = Evaluator::new(self, date, None);
        let ctx = ScopeContext::country(tag);
        if def.decree_potential(&eval, &ctx) != TriBool::True
            || def.clauses.iter().any(|c| matches!(c, Clause::Trigger(expr) if eval.eval_tri(&ctx, expr) != TriBool::True))
        {
            return Err(Block::UnsupportedDecree);
        }
        let cost = def.cost.ok_or(Block::UnsupportedDecree)?;
        let expires_on = def
            .duration_days
            .and_then(|days| date.checked_add_days(days))
            .ok_or(Block::UnsupportedDecree)?;
        if meritocracy < cost {
            return Err(Block::InsufficientMeritocracy);
        }
        Ok(CelestialDecreeQuote {
            reign: self.celestial.reign,
            country: tag.into(),
            decree_id: decree_id.into(),
            date,
            meritocracy,
            cost,
            expires_on,
        })
    }

    pub(crate) fn enact_celestial_decree(
        &mut self,
        tag: &str,
        expected: CelestialDecreeQuote,
        date: GameDate,
    ) -> Result<(), Block> {
        let quote = self.quote_celestial_decree(tag, &expected.decree_id, date)?;
        if expected != quote {
            return Err(Block::StaleQuote);
        }
        self.change_meritocracy(tag, -quote.cost)
            .ok_or(Block::NoMeritocracy)?;
        let CelestialSeat::Held { decree, .. } = &mut self.celestial.seat else {
            unreachable!("quoted emperor")
        };
        *decree = Some(Box::new(ActiveCelestialDecree {
            decree_id: quote.decree_id,
            issued_on: date,
            expires_on: quote.expires_on,
        }));
        self.change_log.country(decree_domains(), tag);
        Ok(())
    }

    pub(crate) fn expire_celestial_decree(&mut self, date: GameDate) {
        if let CelestialSeat::Held { holder, decree, .. } = &mut self.celestial.seat
            && decree.as_ref().is_some_and(|d| date >= d.expires_on)
        {
            *decree = None;
            self.change_log.country(decree_domains(), holder);
        }
    }

    pub(super) fn collect_decree_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        out: &mut ModifierAccumulator,
    ) {
        let CelestialSeat::Held {
            holder,
            decree: Some(active),
            ..
        } = &self.celestial.seat
        else {
            return;
        };
        if holder != tag {
            return;
        }
        // 颁令与读档时已校验支持性，日结在所有月度结算前撤销到期令。
        let Some(def) = self
            .script_catalog
            .celestial_rules
            .decrees
            .iter()
            .find(|d| d.id == active.decree_id)
        else {
            return;
        };
        for clause in &def.clauses {
            let Clause::Modifier { value, .. } = clause else {
                continue;
            };
            let value = match value {
                CelestialModifier::Mapped(target, value) if *target == key => *value,
                CelestialModifier::MonthlyMandate(amount) if key == ModifierKey::MonthlyMandate => {
                    ModifierValue::Flat(*amount)
                }
                _ => continue,
            };
            out.push(ModifierEntry {
                scope: ModifierScope::Country,
                source: ModifierSource::CelestialDecree {
                    decree_id: active.decree_id.clone(),
                },
                value,
            });
        }
    }

    pub fn quote_strengthen_government(
        &self,
        tag: &str,
        date: GameDate,
    ) -> Result<StrengthenGovernmentQuote, Block> {
        let params = &self.script_catalog.celestial_rules.parameters;
        // The v19 quote carries the balance and gain. The server derives the
        // resource from the effective government on both quote and commit.
        let (meritocracy, gain) = if let Some(zeal) = self.zeal_strengthening_quote(tag) {
            zeal
        } else {
            let current = self.action_meritocracy(tag)?;
            (
                current,
                params
                    .strengthen_government_meritocracy
                    .filter(|v| *v > Money::ZERO)
                    .ok_or(Block::MissingParameters)?
                    .min(Money::from(100) - current),
            )
        };
        let cost = params
            .strengthen_government_cost
            .ok_or(Block::MissingParameters)?;
        if gain <= Money::ZERO {
            return Err(Block::FullMeritocracy);
        }
        let military_power = self
            .country(tag)
            .ok_or(Block::NoMeritocracy)?
            .monarch_power
            .mil;
        if military_power < cost {
            return Err(Block::InsufficientMilitaryPower);
        }
        Ok(StrengthenGovernmentQuote {
            reign: self.celestial.reign,
            country: tag.into(),
            date,
            meritocracy,
            military_power,
            cost,
            gain,
        })
    }

    pub(crate) fn strengthen_government(
        &mut self,
        tag: &str,
        expected: StrengthenGovernmentQuote,
        date: GameDate,
    ) -> Result<(), Block> {
        let quote = self.quote_strengthen_government(tag, date)?;
        if quote != expected {
            return Err(Block::StaleQuote);
        }
        let mut power = self
            .country(tag)
            .expect("quoted country")
            .monarch_power
            .clone();
        power
            .spend(MonarchPowerKind::Mil, quote.cost)
            .map_err(|_| Block::InsufficientMilitaryPower)?;
        if self.uses_revolutionary_zeal(tag) {
            self.strengthen_zeal(tag).ok_or(Block::StaleQuote)?;
        } else {
            self.change_meritocracy(tag, quote.gain)
                .ok_or(Block::NoMeritocracy)?;
        }
        self.country_mut(tag).expect("quoted country").monarch_power = power;
        self.change_log.country(D::CELESTIAL | D::MONARCH_PWR, tag);
        Ok(())
    }
}
