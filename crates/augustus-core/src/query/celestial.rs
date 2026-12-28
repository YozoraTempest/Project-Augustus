// SPDX-License-Identifier: GPL-3.0-only

use super::{QueryError, View};
use crate::script::{Evaluator, ScopeContext, TriBool};
use crate::{
    ActiveCelestialDecree, CelestialBlock, CelestialContribution, CelestialDecreeQuote,
    CelestialMonth, CelestialSeat, CelestialSource, GameDate, ModifierSource, Money,
    StrengthenGovernmentQuote, revolution_types::MilliPoints,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CelestialView {
    pub focus: String,
    pub as_of: GameDate,
    pub read_only: bool,
    pub seat: CelestialSeatView,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub private: Option<CelestialPrivate>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CelestialSeatView {
    Disabled,
    Dismantled,
    Vacant,
    Unknown,
    Held {
        holder: String,
        mandate: Money,
        decree: Option<ActiveCelestialDecree>,
        tributaries: Vec<String>,
    },
}

/// 只有本国可见的实收和预计。修正来源只保留可公开的声明名。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CelestialIncome {
    pub last: Option<CelestialStatement>,
    pub next: Option<CelestialStatement>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CelestialStatement {
    pub credited: Money,
    pub sources: Vec<CelestialContribution>,
}

impl From<&CelestialMonth> for CelestialStatement {
    fn from(month: &CelestialMonth) -> Self {
        let mut sources = month.sources.clone();
        for item in &mut sources {
            if let CelestialSource::Modifier(source) = &mut item.source
                && !matches!(
                    source,
                    ModifierSource::Celestial { .. }
                        | ModifierSource::Advisor { .. }
                        | ModifierSource::CelestialDecree { .. }
                        | ModifierSource::TimedModifier { .. }
                )
            {
                *source = ModifierSource::BaseRule;
            }
        }
        Self {
            credited: month.credited,
            sources,
        }
    }
}

impl CelestialIncome {
    fn new(last: Option<&CelestialMonth>, next: Option<CelestialMonth>) -> Self {
        Self {
            last: last.map(Into::into),
            next: next.as_ref().map(Into::into),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StrengthenShortfall {
    pub military_power: u32,
    pub cost: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CelestialPrivate {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shortfall: Option<StrengthenShortfall>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revolutionary_zeal: Option<MilliPoints>,
    pub meritocracy: Option<Money>,
    pub meritocracy_income: Option<CelestialIncome>,
    pub mandate_income: Option<CelestialIncome>,
    pub reforms: BTreeMap<String, Result<crate::CelestialReformQuote, CelestialBlock>>,
    pub decrees: BTreeMap<String, Result<CelestialDecreeQuote, CelestialBlock>>,
    pub strengthen: Result<StrengthenGovernmentQuote, CelestialBlock>,
}

impl View<'_> {
    pub(super) fn celestial(&self) -> Result<CelestialView, QueryError> {
        let tag = self.actor()?;
        let world = self.world;
        // 影子世界不具备报价权。授权状态一律由房间或本地权威世界投影。
        let control = self.controller().is_ok() && world.shadow_target.is_none();
        let mut mandate_income = None;
        let seat = match &world.celestial().seat {
            CelestialSeat::Disabled => CelestialSeatView::Disabled,
            CelestialSeat::Dismantled => CelestialSeatView::Dismantled,
            CelestialSeat::Vacant => CelestialSeatView::Vacant,
            CelestialSeat::Held { holder, .. } if !self.known(holder) => CelestialSeatView::Unknown,
            CelestialSeat::Held {
                holder,
                mandate,
                decree,
            } => {
                let tributaries = world
                    .direct_tributaries(holder)
                    .filter(|t| self.known(t))
                    .map(str::to_owned)
                    .collect();
                if control
                    && tag == holder
                    && world
                        .owned_land_provinces(holder)
                        .all(|id| self.explored(id))
                    && world
                        .direct_tributaries(holder)
                        .all(|t| world.owned_land_provinces(t).all(|id| self.explored(id)))
                {
                    let next = world.next_mandate_month();
                    // 旧账须能探索当时的本国领土，且朝贡基数也已从当前可见领土获知，
                    // 才能给出历史分解和可反推该基数的实收合计。
                    let last = mandate.last_month.as_ref().filter(|month| {
                        world
                            .last_mandate_land()
                            .iter()
                            .all(|&id| self.explored(id))
                            && month.sources.iter().all(|item| {
                                item.source != CelestialSource::TributaryDevelopment
                                    || next.as_ref().is_some_and(|projection| {
                                        projection.sources.iter().any(|known| {
                                            known.source == item.source && known.units == item.units
                                        })
                                    })
                            })
                    });
                    mandate_income = Some(CelestialIncome::new(last, next));
                }
                CelestialSeatView::Held {
                    holder: holder.clone(),
                    mandate: mandate.balance,
                    decree: decree.as_deref().cloned(),
                    tributaries,
                }
            }
        };
        let meritocracy = control.then(|| world.meritocracy(tag)).flatten();
        let revolutionary_zeal = control.then(|| world.revolutionary_zeal(tag)).flatten();
        let strengthen = control
            .then(|| world.quote_strengthen_government(tag, self.date))
            .filter(|quote| {
                meritocracy.is_some()
                    || revolutionary_zeal.is_some()
                    || world.celestial_emperor() == Some(tag)
                    || !matches!(
                        quote,
                        Err(CelestialBlock::NoMeritocracy | CelestialBlock::MissingParameters)
                    )
            });
        let private = strengthen.map(|strengthen| {
            let meritocracy_income = meritocracy.map(|_| {
                CelestialIncome::new(
                    world
                        .celestial()
                        .meritocracy
                        .get(tag)
                        .and_then(|a| a.last_month.as_ref()),
                    world.next_meritocracy_month(tag),
                )
            });
            let evaluator = Evaluator::new(world, self.date, self.humans);
            let ctx = ScopeContext::country(tag);
            let decrees = world
                .script_catalog()
                .celestial_rules
                .decrees
                .iter()
                .filter(|_| world.celestial_emperor() == Some(tag))
                .filter(|d| {
                    // 未知条件保留禁用行，执行资格仍完全取自世界报价。
                    world
                        .active_celestial_decree()
                        .is_some_and(|a| a.decree_id == d.id)
                        || d.decree_potential(&evaluator, &ctx) != TriBool::False
                })
                .map(|d| {
                    (
                        d.id.clone(),
                        world.quote_celestial_decree(tag, &d.id, self.date),
                    )
                })
                .collect();
            let shortfall = if strengthen == Err(CelestialBlock::InsufficientMilitaryPower) {
                world
                    .script_catalog()
                    .celestial_rules
                    .parameters
                    .strengthen_government_cost
                    .zip(world.country(tag))
                    .map(|(cost, c)| StrengthenShortfall {
                        military_power: c.monarch_power.mil,
                        cost,
                    })
            } else {
                None
            };
            CelestialPrivate {
                shortfall,
                revolutionary_zeal,
                meritocracy,
                meritocracy_income,
                mandate_income,
                reforms: world
                    .script_catalog()
                    .celestial_rules
                    .reforms
                    .iter()
                    .filter(|_| world.celestial_emperor() == Some(tag))
                    .map(|d| {
                        (
                            d.id.clone(),
                            world.quote_celestial_reform(tag, &d.id, self.date),
                        )
                    })
                    .collect(),
                decrees,
                strengthen,
            }
        });
        Ok(CelestialView {
            focus: tag.to_owned(),
            as_of: self.date,
            read_only: !control,
            seat,
            private,
        })
    }
}
