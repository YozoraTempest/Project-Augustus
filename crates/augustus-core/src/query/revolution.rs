// SPDX-License-Identifier: GPL-3.0-only

//! 革命展示只接收经过席位裁剪的行。不可见省不生成占位行。

use super::great_powers::{Field, VisiblePage};
use crate::{
    GameDate,
    revolution_types::{
        CountryInstance, EffectiveAuthority, MilliPoints, Progress, RevolutionBlock,
        RevolutionExpectation, RevolutionPhase,
    },
};

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ProvinceRevolution {
    pub province: u32,
    pub center: Field<bool>,
    pub source: Field<Option<u32>>,
    pub progress: Field<Progress>,
    pub remaining_days: Field<Option<u32>>,
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct RevolutionSource {
    pub rule_key: String,
    pub scope: String,
    pub unit: String,
    pub delta: Field<MilliPoints>,
    pub expires_on: Field<Option<GameDate>>,
    pub blocked_by: Field<Option<RevolutionBlock>>,
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct RevolutionOverview {
    pub sources: Vec<RevolutionSource>,
    pub phase: Field<RevolutionPhase>,
    pub target: Field<Option<CountryInstance>>,
    pub revolutionary: Field<bool>,
    pub domestic_spread: Field<bool>,
    pub authority: Field<EffectiveAuthority>,
    pub zeal: Field<MilliPoints>,
    pub maximum_zeal: Field<MilliPoints>,
    /// 仅使用已获授权的整体比例，不能从省页合计推断。
    pub coverage: Field<Progress>,
    pub provinces: VisiblePage<ProvinceRevolution>,
}

impl VisiblePage<ProvinceRevolution> {
    pub fn from_visible(rows: Vec<ProvinceRevolution>, offset: usize, limit: usize) -> Self {
        Self::sorted(rows, offset, limit, |a, b| a.province.cmp(&b.province))
    }
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct RevolutionQuote {
    pub executable: bool,
    pub blocked_by: Field<Option<RevolutionBlock>>,
    pub military_power_cost: Field<u32>,
    pub military_power_balance: Field<u32>,
    pub reform_changes: Field<Vec<String>>,
    pub alliance_changes: Field<Vec<CountryInstance>>,
    pub consequences: Vec<String>,
    pub cooldown_until: Field<Option<GameDate>>,
    pub expected: Option<RevolutionExpectation>,
}

use super::{QueryError, QueryRequest, QueryResponse, View};
use crate::{
    Money, RecruitmentQuote, UnitKind, World,
    revolution::guard::{RegimentClass, drill::ArmyDrill, quota::Quota},
};
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct GuardDetails {
    pub quota: Quota,
    pub kinds: Vec<UnitKind>,
    pub orders: Vec<(u32, u32, UnitKind)>,
    pub offers: Vec<RecruitmentQuote>,
    pub training: Option<ArmyDrill>,
    pub can_toggle: bool,
    pub units: Vec<(RegimentClass, i32)>,
    pub professionalism: Money,
}

impl QueryRequest {
    pub fn is_revolution(&self) -> bool {
        matches!(
            self,
            Self::GuardDetails { .. }
                | Self::ProvinceRevolution { .. }
                | Self::RevolutionOverview
                | Self::RevolutionQuote { .. }
                | Self::GreatPowerActions { .. }
        )
    }
}
impl World {
    pub fn revolution_expectation(
        &self,
        tag: &str,
        date: GameDate,
        claim: bool,
    ) -> RevolutionExpectation {
        let h = &self.revolution.history;
        RevolutionExpectation {
            actor: self.revolution_instance(tag),
            date,
            seat_generation: self.revolution_instance(tag).generation,
            scenario_version: crate::lockstep::RULES_VERSION.into(),
            action_sequence: h.action_sequences.get(tag).copied().unwrap_or_default(),
            quote_token: if claim { 2 } else { 1 },
        }
    }
    pub(crate) fn apply_revolution_action(
        &mut self,
        tag: &str,
        date: GameDate,
        expected: RevolutionExpectation,
        claim: bool,
    ) -> Result<(), RevolutionBlock> {
        expected.validate(&self.revolution_expectation(tag, date, claim))?;
        if claim {
            let holder = self
                .revolution_target()
                .cloned()
                .ok_or(RevolutionBlock::StaleTarget)?;
            self.claim_revolution_target(&holder, &[expected.actor], date)?;
        } else {
            self.embrace_revolution(tag, date)?;
        }
        *self
            .revolution
            .history
            .action_sequences
            .entry(tag.to_owned())
            .or_default() += 1;
        self.change_log.mark(crate::DirtyDomains::REVOLUTION);
        Ok(())
    }
}
impl View<'_> {
    fn revolution_actor(&self) -> Result<&str, QueryError> {
        let tag = self.actor()?;
        if self.viewer.observer() || self.humans.is_some_and(|h| !h.contains(&tag)) {
            return Err(QueryError::NoCountry);
        }
        Ok(tag)
    }
    pub(super) fn revolution_view(&self, req: &QueryRequest) -> Result<QueryResponse, QueryError> {
        let w = self.world;
        let h = &w.revolution.history;
        let tag = self.revolution_actor()?;
        let visible = |id| {
            self.explored(id)
                && (self.visibility.get(id as usize) == Some(&2)
                    || w.province_owner(id).is_some_and(|c| c.tag() == tag))
        };
        Ok(match req {
            QueryRequest::ProvinceRevolution { province }
                if visible(*province) && w.revolution_enabled() =>
            {
                let id = *province;
                let source = h
                    .spread
                    .slots()
                    .find(|s| s.destination == id)
                    .map(|s| s.source);
                QueryResponse::ProvinceRevolution(ProvinceRevolution {
                    province: id,
                    center: Field::Known(h.center.current().is_some_and(|c| c.province == id)),
                    source: if source.is_none_or(visible) {
                        Field::Known(source)
                    } else {
                        Field::Hidden
                    },
                    progress: Field::Known(w.revolution_progress(id)),
                    remaining_days: Field::Unknown,
                })
            }
            QueryRequest::RevolutionOverview => {
                let (mode, value) = w.effective_authority(tag);
                let enabled = w.revolution_enabled();
                let revolutionary = enabled && w.is_revolutionary(tag) == Some(true);
                let totals = w.revolution_coverage(tag);
                let share = totals.states;
                let disclosed = w.owned_land_provinces(tag).all(visible);
                let domestic_spread = if !enabled || h.center.phase() == RevolutionPhase::Ended {
                    Field::Known(false)
                } else if !disclosed {
                    Field::Unknown
                } else {
                    // 传播初期可能还没有一个完成的直属州；属地和本国革命中心也能触发显示。
                    Field::Known(
                        revolutionary
                            || w.revolution_target().is_some_and(|t| t.tag == tag)
                            || totals.nationwide.completed != 0
                            || w.owned_land_provinces(tag).any(|id| {
                                h.center.current().is_some_and(|c| c.province == id)
                                    || w.revolution_progress(id) != Progress::ZERO
                            }),
                    )
                };
                let coverage = if share.eligible != 0 && disclosed {
                    Field::Known(
                        Progress::try_from(MilliPoints(
                            (share.completed * 100000 / share.eligible) as i32,
                        ))
                        .unwrap(),
                    )
                } else {
                    Field::Unknown
                };
                QueryResponse::RevolutionOverview(Box::new(RevolutionOverview {
                    sources: vec![],
                    phase: Field::Known(h.center.phase()),
                    revolutionary: Field::Known(revolutionary),
                    domestic_spread,
                    target: if w.revolution_target().is_none_or(|t| self.known(&t.tag)) {
                        Field::Known(w.revolution_target().cloned())
                    } else {
                        Field::Hidden
                    },
                    authority: Field::Known(mode),
                    zeal: Field::Known(value),
                    maximum_zeal: Field::Known(
                        w.max_revolutionary_zeal(tag).unwrap_or(MilliPoints(100000)),
                    ),
                    coverage,
                    provinces: VisiblePage::<ProvinceRevolution>::from_visible(vec![], 0, 0),
                }))
            }
            QueryRequest::RevolutionQuote { claim } => {
                let exp = w.revolution_expectation(tag, self.date, *claim);
                let v = exp.action_sequence;
                let q = if *claim {
                    w.quote_claim_revolution_target(exp, v)
                } else {
                    w.quote_embrace_revolution(exp, v)
                };
                let (_, _, q) = q.project(|id| self.known(&id.tag));
                QueryResponse::RevolutionQuote(Box::new(q))
            }
            QueryRequest::GuardDetails {
                province,
                army,
                kind,
            } => {
                if province.is_some_and(|id| {
                    !visible(id) || w.province_owner(id).is_none_or(|c| c.tag() != tag)
                }) {
                    return Err(QueryError::UnavailableTarget);
                }
                let kinds = w.guard_kinds(tag).to_vec();
                let mut offers = vec![];
                let mut orders = vec![];
                if army.is_none() {
                    for id in w
                        .owned_land_provinces(tag)
                        .filter(|id| province.is_none_or(|p| p == *id) && visible(*id))
                    {
                        orders.extend(
                            w.recruitment_queue(id)
                                .iter()
                                .filter(|o| {
                                    o.country == tag && o.class == RegimentClass::RevolutionaryGuard
                                })
                                .map(|o| (id, o.id(), o.kind)),
                        );
                        if province.is_some() || kind.is_some() {
                            for &unit in
                                kinds.iter().filter(|unit| kind.is_none_or(|k| k == **unit))
                            {
                                if let Ok(q) = w.quote_guard_recruitment(tag, id, unit, self.date) {
                                    offers.push(q)
                                }
                            }
                        }
                    }
                }
                let mut details = GuardDetails {
                    quota: w.guard_quota(tag),
                    kinds,
                    orders,
                    offers,
                    training: None,
                    can_toggle: false,
                    units: vec![],
                    professionalism: w.army_professionalism(tag),
                };
                if let Some(id) = army {
                    let a = w
                        .army_rows()
                        .get(id)
                        .filter(|a| a.country == tag)
                        .ok_or(QueryError::UnavailableTarget)?;
                    let current = w.army_drill(*id);
                    details.training = Some(current);
                    details.can_toggle = w
                        .quote_army_drill(tag, *id, !current.drilling(), self.date)
                        .is_some();
                    details.units = a
                        .regiments
                        .iter()
                        .map(|r| (r.class, r.drill_milli()))
                        .collect();
                }
                QueryResponse::GuardDetails(Box::new(details))
            }
            QueryRequest::GreatPowerActions { target } if self.known(target) => {
                QueryResponse::GreatPowerActions(w.great_power_actions(
                    tag,
                    target,
                    self.date,
                    |other| self.known(other),
                ))
            }
            _ => return Err(QueryError::UnavailableTarget),
        })
    }
}
#[cfg(test)]
#[path = "../../tests/unit/query/revolution/f08_rows.rs"]
mod f08_rows;
