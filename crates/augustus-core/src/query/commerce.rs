// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::espionage::{CovertKind as K, CovertSelection as S, NetworkKey};
use serde_json::{Value, json};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CommerceQuery {
    RevolutionPeace {
        target: String,
        war_id: u32,
        #[serde(default)]
        offer: bool,
        #[serde(default)]
        selected: Option<crate::revolution::treaty::RevolutionTerm>,
        #[serde(default)]
        provinces: Vec<u32>,
        #[serde(default)]
        ducats_loans: u32,
    },
    CovertPeace {
        target: String,
        #[serde(default)]
        war_id: u32,
        #[serde(default)]
        offer: bool,
        #[serde(default)]
        selected: Vec<crate::CovertTerm>,
        #[serde(default)]
        provinces: Vec<u32>,
        #[serde(default)]
        ducats_loans: u32,
    },
    #[serde(rename = "company_investments")]
    InvestmentPage {
        area: Option<String>,
        province_id: Option<u32>,
        offset: Option<u32>,
    },
    #[serde(rename = "trading_policies")]
    NodePolicies {
        node: String,
    },
    TradePropagation {
        node: Option<String>,
    },
    #[serde(rename = "traditions")]
    TraditionView,
    EspionageOverview {
        target: String,
    },
    CovertTargets {
        target: String,
        action: K,
        offset: Option<u32>,
    },
    CovertQuote {
        target: String,
        action: K,
        selection: S,
    },
    CovertEffects {
        target: Option<String>,
    },
    TechnologyQuote,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommerceView {
    pub country: String,
    pub date: GameDate,
    pub summary: Value,
    pub actions: Vec<Value>,
}
fn action<T: Serialize, E: std::fmt::Display>(
    kind: &str,
    id: impl Serialize,
    result: Result<T, E>,
) -> Value {
    match result {
        Ok(expected) => json!({"kind":kind,"id":id,"available":true,"expected":expected}),
        Err(e) => json!({"kind":kind,"id":id,"available":false,"reason":e.to_string()}),
    }
}
impl View<'_> {
    fn node_visible(&self, node: &str) -> bool {
        self.world.trade_graph().nodes().get(node).is_some_and(|n| {
            n.members
                .iter()
                .any(|&id| self.explored(id) && self.world.is_active_land(id))
        })
    }
    fn technology_quotes(&self, actor: &str) -> Value {
        let mut rows = json!({});
        for branch in crate::TECHNOLOGY_BRANCHES {
            let study = self
                .world
                .study_technology(actor, branch)
                .filter(|(tag, _)| self.known(tag));
            rows[branch.id()] = match self.world.quote_technology(actor, branch, self.date) {
                Ok(quote) => json!({"quote":quote,"study":study}),
                Err(error) => json!({"error":error.error_code(),"study":study}),
            };
        }
        rows
    }

    pub(super) fn commerce(&self, q: &CommerceQuery) -> Result<CommerceView, QueryError> {
        use CommerceQuery::*;
        let w = self.world;
        let actor = self.controller()?;
        let err = QueryError::UnavailableTarget;
        if w.shadow_target.is_some() {
            return Err(err);
        }
        let mut actions = Vec::new();
        let date = self.date;
        let summary = match q {
            RevolutionPeace {
                target,
                war_id,
                offer,
                selected,
                provinces,
                ducats_loans,
            } => {
                let id = self.resolve_war(*war_id, actor, target)?;
                let war = w
                    .war(id)
                    .filter(|war| war.binds(actor, target))
                    .ok_or(err.clone())?;
                let crate::CasusBelli::Revolution(cb) = war.casus_belli() else {
                    return Err(err);
                };
                if provinces.iter().any(|p| !self.explored(*p)) {
                    return Err(err);
                }
                let side = war
                    .side_of(if *offer { target } else { actor })
                    .ok_or(err.clone())?;
                let mut quote = json!({"ok":false,"can_send":false});
                let dispatch = w.check_peace_dispatch_in_war(id, actor, target, date).err();
                for choice in cb.terms(side).iter().copied().map(Some).chain([None]) {
                    let terms = OwnedPeaceTerms {
                        revolution: choice,
                        offer: *offer,
                        provinces: provinces.clone(),
                        ducats_loans: *ducats_loans,
                        ..Default::default()
                    };
                    let active = choice == *selected;
                    let mut row = json!({"kind":"conclude_revolution_peace","term":{"id":choice},"id":choice,"active":active,"available":false});
                    match w.quote_treaty_for_seats(
                        id,
                        actor,
                        target,
                        terms.as_terms(),
                        date,
                        self.humans,
                    ) {
                        Ok(q) => {
                            let can_send = q.accepted && dispatch.is_none();
                            row["available"] = json!(can_send);
                            row["selectable"] = json!(true);
                            row["cost_milli"] = json!(q.revolution.map(|r| r.1));
                            row["reason"] = json!(q.reason);
                            row["expected"] = json!(crate::Command::ConcludeRevolutionPeace {
                                proposer: actor.into(),
                                target: target.clone(),
                                war_id: id,
                                date,
                                cost_milli: q.cost_milli,
                                terms: Box::new(terms)
                            });
                            if active {
                                quote = json!({"ok":true,"score_milli":q.score_milli,"cost_milli":q.cost_milli,"prestige_milli":q.prestige_milli,"ducats":q.ducats,"until":q.truce_until,"accepted":q.accepted,"reason":q.reason,"can_send":can_send,"send_error":dispatch.as_ref().map(ToString::to_string).unwrap_or_default()});
                                if choice.is_some() {
                                    let mut submit = row.clone();
                                    submit["id"] = json!("submit");
                                    actions.push(submit);
                                }
                            }
                        }
                        Err(error) => {
                            row["reason"] = json!(error.to_string());
                            if active {
                                quote["reason"] = row["reason"].clone();
                            }
                        }
                    }
                    if choice.is_some() {
                        actions.push(row)
                    }
                }
                json!({"target":target,"gold":true,"land":true,"quote":quote})
            }
            CovertPeace {
                target,
                war_id,
                offer,
                selected,
                provinces,
                ducats_loans,
            } => {
                let id = self.resolve_war(*war_id, actor, target)?;
                let war = w
                    .war(id)
                    .filter(|war| war.binds(actor, target))
                    .ok_or(err.clone())?;
                let crate::CasusBelli::Covert(goal) = war.casus_belli() else {
                    return Err(err);
                };
                let mut options = w
                    .covert_peace_options(id, actor, target, *offer)
                    .map_err(QueryError::Treaty)?;
                options.retain(|term| match term {
                    crate::CovertTerm::RevokeCore { province } => self.explored(*province),
                    crate::CovertTerm::ReleaseVassal { subject } => self.known(subject),
                    _ => true,
                });
                if selected.iter().any(|term| !options.contains(term)) {
                    return Err(err);
                }
                let terms = OwnedPeaceTerms {
                    offer: *offer,
                    covert: selected.clone(),
                    provinces: provinces.clone(),
                    ducats_loans: *ducats_loans,
                    ..Default::default()
                };
                let dispatch = w.check_peace_dispatch_in_war(id, actor, target, date).err();
                let mut quote = json!({"ok":false,"can_send":false});
                for choice in &options {
                    let mut candidate = terms.clone();
                    let active = selected.contains(choice);
                    if !active {
                        candidate.covert.push(choice.clone());
                    }
                    let mut row = json!({"kind":"conclude_covert_peace","id":choice.id(),"term":choice,"active":active,"available":false});
                    match w.covert_peace_order(id, actor, target, candidate, date) {
                        Ok((q, expected)) => {
                            row["cost_milli"] =
                                json!(q.covert.iter().find(|(t, _)| t == choice).map(|r| r.1));
                            row["available"] = json!(q.accepted && dispatch.is_none());
                            row["selectable"] = json!(true);
                            row["reason"] = json!(
                                dispatch
                                    .as_ref()
                                    .map_or(q.reason.clone(), ToString::to_string)
                            );
                            row["expected"] = json!(expected);
                        }
                        Err(e) => row["reason"] = json!(e.to_string()),
                    }
                    actions.push(row);
                }
                match w.covert_peace_order(id, actor, target, terms, date) {
                    Ok((q, expected)) => {
                        let can_send = q.accepted && dispatch.is_none();
                        quote = json!({"ok":true,"score_milli":q.score_milli,"cost_milli":q.cost_milli,"prestige_milli":q.prestige_milli,"ducats":q.ducats,"until":q.truce_until,"accepted":q.accepted,"reason":q.reason,"can_send":can_send,
                            "send_error":dispatch.as_ref().map(ToString::to_string).unwrap_or_default()});
                        if !selected.is_empty() {
                            actions.push(json!({"kind":"conclude_covert_peace","id":"submit","available":can_send,"reason":dispatch.as_ref().map_or(q.reason,ToString::to_string),"expected":expected}));
                        }
                    }
                    Err(e) => {
                        quote["reason"] = json!(e.to_string());
                    }
                }
                let attacking = war.side_of(if *offer { target } else { actor })
                    == Some(crate::WarSide::Attacker);
                let rules = w
                    .diplomacy_rules()
                    .covert
                    .goals
                    .get(goal.reason())
                    .ok_or(err)?;
                let (available, factor) = if attacking {
                    (&rules.options, rules.cost_permille)
                } else {
                    (&rules.defender_options, rules.defender_cost_permille)
                };
                let allows = |key: &str| {
                    available.contains(key) && (!attacking || !rules.disabled.contains(key))
                };
                json!({"war_id":id,"target":target,"cb":goal.reason(),"goal":rules.name,"quote":quote,
                    "loan_cost_milli":crate::peace::scale_cost(i64::from(w.diplomacy_rules().peace.ducats_loan_cost_milli), i64::from(factor)),
                    "land":allows("po_demand_provinces")&&(!attacking||rules.required_for_land.iter().all(|id|selected.iter().any(|t|t.id()==id))),
                    "gold":allows("po_gold")})
            }
            TraditionView => {
                let t = w.traditions(actor).ok_or(err)?;
                json!({"army_micro":t.army.balance_micro,"navy_micro":t.navy.balance_micro,"army_month":t.army.last_month,"navy_month":t.navy.last_month})
            }
            TechnologyQuote => self.technology_quotes(actor),
            InvestmentPage {
                area,
                province_id,
                offset,
            } => {
                let rules = w.trade_company_rules();
                let areas: BTreeMap<_, _> = w
                    .owned_land_provinces(actor)
                    .filter(|&id| self.explored(id) && w.is_in_trade_company(id))
                    .filter_map(|id| Some((w.area_of(id)?, id)))
                    .collect();
                let requested = if let Some(id) = province_id {
                    if !self.manages(actor, *id) || area.is_some() {
                        return Err(err);
                    }
                    Some(w.area_of(*id).ok_or(err.clone())?)
                } else {
                    area.as_deref()
                };
                let list: Vec<_> = areas
                    .keys()
                    .skip(offset.unwrap_or_default() as usize)
                    .take(32)
                    .copied()
                    .collect();
                let current = requested.or_else(|| list.first().copied());
                if let Some(a) = current {
                    let &id = areas.get(a).ok_or(err.clone())?;
                    for (key, rule) in &rules.investments {
                        let quote = w.quote_company_investment(actor, a, key);
                        if quote
                            .as_ref()
                            .is_ok_and(|q| !self.explored(q.first_province))
                        {
                            continue;
                        }
                        let mut row = action("buy_trade_company_investment", key, quote);
                        row["built"] =
                            json!(w.has_trade_company_investment_in_area(actor, id, key));
                        row["rule"] = json!(rule);
                        actions.push(row);
                    }
                }
                json!({"areas":list,"area":current,"total":areas.len()})
            }
            NodePolicies { node } => {
                if !self.node_visible(node) {
                    return Err(err);
                }
                let ids = &w.trade_graph().nodes()[node].members;
                let area_province = ids
                    .iter()
                    .copied()
                    .find(|&id| self.manages(actor, id) && w.trade_company_region(id).is_some());
                for (id, definition) in &w.trading_policy_rules().policies {
                    let quote = w.trading_policy_quote(actor, node, id, date);
                    let mut row = action("set_trading_policy", id, quote);
                    row["button_gfx"] = json!(definition.button_gfx);
                    row["active"] = json!(w.trading_policy(actor, node) == Some(id));
                    actions.push(row);
                }
                json!({"node":node,"company_province":area_province,"merchant":w.country(actor).unwrap().merchants.contains_key(node),"slot":w.trading_policy_slot(actor,node)})
            }
            TradePropagation { node } => {
                if node.as_ref().is_some_and(|n| !self.node_visible(n)) {
                    return Err(err);
                }
                let mut tasks = json!({});
                for n in w
                    .country(actor)
                    .unwrap()
                    .merchants
                    .keys()
                    .filter(|n| node.as_ref().is_none_or(|x| x == *n) && self.node_visible(n))
                {
                    if let Some(task) = w.trade_propagation(actor, n) {
                        tasks[n] = json!({"religion":task.religion,"target":task.target.as_ref().filter(|t|self.explored(t.province))});
                    }
                }
                actions.push(action(
                    "claim_defender_of_faith",
                    "defender_of_faith",
                    w.clone().claim_defender_of_faith(actor, date).map(|_| date),
                ));
                json!({"tasks":tasks,"defender":w.is_defender_of_faith(actor).ok()})
            }
            CovertEffects { target } => {
                if target.as_ref().is_some_and(|t| !self.known(t)) {
                    return Err(err);
                }
                let effects:Vec<_>=w.espionage.operations.values().filter(|op|op.actor==actor&&self.known(&op.target)&&target.as_ref().is_none_or(|t|t==&op.target))
                .map(|op|json!({"id":op.id,"target":op.target,"action":op.kind,"until":op.expires_on})).collect();
                json!({"effects":effects})
            }
            EspionageOverview { target }
            | CovertTargets { target, .. }
            | CovertQuote { target, .. } => {
                if actor == target || !self.known(target) || !w.is_playable_country(target) {
                    return Err(err);
                }
                let host = w.spy_host(target);
                if !self.known(host) {
                    return Err(err);
                }
                let key = NetworkKey::new(actor, host);
                let network = w.spy_network(&key);
                let rates = w.spy_rate_breakdown(&key);
                let pool = w.diplomacy().diplomat_pool(actor);
                let missions: Vec<_> = pool
                    .spy_tasks()
                    .values()
                    .filter(|a| a.target == host || a.target == *target)
                    .collect();
                let mut kinds = vec![
                    K::StartNetwork,
                    K::RecallNetwork,
                    K::StartCounterespionage,
                    K::RecallCounterespionage,
                    K::FabricateClaim,
                    K::ClaimState,
                    K::JustifyTradeConflict,
                    K::SupportRebels,
                    K::StealMaps,
                    K::SlanderMerchants,
                    K::SabotageRecruitment,
                    K::SowDiscontent,
                    K::SabotageReputation,
                    K::CorruptOfficials,
                    K::AgitateForLiberty,
                    K::InfiltrateAdministration,
                    K::Cancel,
                ];
                kinds.extend(
                    w.espionage
                        .scripts
                        .keys()
                        .filter(|id| w.covert_script_visible(id, &key, target, date))
                        .cloned()
                        .map(K::Scripted),
                );
                let mut total = 0;
                for kind in kinds {
                    if matches!(q,CovertTargets{action,..}|CovertQuote{action,..} if *action!=kind)
                    {
                        continue;
                    }
                    let mut selections = self.covert_selections(actor, target, &kind);
                    if let CovertQuote { selection, .. } = q {
                        selections.retain(|s| s == selection);
                    }
                    let offset = if let CovertTargets { offset, .. } = q {
                        offset.unwrap_or_default() as usize
                    } else {
                        0
                    };
                    total += selections.len();
                    let overview = matches!(q, EspionageOverview { .. });
                    if selections.is_empty() && overview {
                        actions.push(json!({"kind":"covert_order","id":kind,"available":false,"reason":"No available target"}));
                    }
                    let count = selections.len();
                    let mut failed = None;
                    for s in
                        selections
                            .into_iter()
                            .skip(offset)
                            .take(if overview { count } else { 32 })
                    {
                        let command = match kind {
                            K::StartNetwork => "start_spy_network",
                            K::RecallNetwork => "recall_spy_network",
                            K::StartCounterespionage => "start_counterespionage",
                            K::RecallCounterespionage => "recall_counterespionage",
                            K::Cancel => "cancel_covert_operation",
                            _ => "covert_order",
                        };
                        let quote = w
                            .quote_visible_covert(
                                actor,
                                target,
                                kind.clone(),
                                s.clone(),
                                date,
                                self.visibility,
                            )
                            .map(|o| o.confirmation());
                        if overview && quote.is_err() && failed.is_some() {
                            continue;
                        }
                        let available = quote.is_ok();
                        let mut row = action(command, &kind, quote);
                        row["selection"] = json!(s);
                        row["count"] = json!(count);
                        if overview && !available {
                            failed = Some(row);
                            continue;
                        }
                        actions.push(row);
                        if overview {
                            failed = None;
                            break;
                        }
                    }
                    actions.extend(failed);
                }
                if !matches!(q, EspionageOverview { .. }) && actions.is_empty() {
                    return Err(err);
                }
                json!({"target":target,"host":host,"balance_milli":network.balance_milli,"blocked_until":network.blocked_until,
                "growth_micro":rates.growth_micro,"monthly_discovery_ppm":rates.monthly_discovery_ppm,"missions":missions,
                "siege_permille":w.spy_siege_bonus(actor,host),"ae_discount_permille":(100000000-w.spy_ae_factor(actor,host))/100000,
                "technology":self.technology_quotes(actor),"revision":w.covert_revision(actor),"total":total})
            }
        };
        Ok(CommerceView {
            country: actor.into(),
            date,
            summary,
            actions,
        })
    }

    fn covert_selections(&self, actor: &str, target: &str, kind: &K) -> BTreeSet<S> {
        let w = self.world;
        let mut out = BTreeSet::new();
        match kind {
            K::FabricateClaim | K::ClaimState => {
                for b in w.country_tags().filter(|b| {
                    b.as_str() == actor
                        || (self.known(b)
                            && w.diplomacy()
                                .subject(b)
                                .is_some_and(|s| s.overlord == actor))
                }) {
                    for id in w
                        .owned_land_provinces(target)
                        .filter(|&p| self.explored(p) && w.claimable(b, target, p, self.visibility))
                    {
                        if *kind == K::FabricateClaim {
                            out.insert(S::Province {
                                province: id,
                                beneficiary: b.clone(),
                            });
                        } else if let Some(a) = w.area_of(id) {
                            out.insert(S::Area {
                                area: a.into(),
                                beneficiary: b.clone(),
                            });
                        }
                    }
                }
            }
            K::JustifyTradeConflict => out.extend(
                w.country(actor)
                    .unwrap()
                    .merchants
                    .keys()
                    .filter(|n| self.node_visible(n))
                    .cloned()
                    .map(S::Node),
            ),
            K::StealMaps => out.extend(
                w.spy_map_regions(actor)
                    .into_iter()
                    .map(|n| S::Region(n.into())),
            ),
            K::SupportRebels => out.extend(
                w.rebels
                    .factions
                    .iter()
                    .filter(|(_, f)| {
                        f.owner_country == target && f.provinces.iter().any(|&p| self.explored(p))
                    })
                    .map(|(&id, _)| S::Faction(id)),
            ),
            K::Cancel => out.extend(
                w.espionage
                    .operations
                    .values()
                    .filter(|o| o.actor == actor && o.target == target)
                    .map(|o| S::Operation(o.id)),
            ),
            _ => {
                out.insert(S::None);
            }
        }
        out
    }
}

impl World {
    /// The province named by a content area is not necessarily owned by the investor.
    /// Reuse the authorized view rather than inferring visibility from that anchor.
    pub fn commerce_order_visible(
        &self,
        actor: &str,
        visibility: &[u8],
        date: GameDate,
        command: &crate::Command,
    ) -> bool {
        use crate::Command::*;
        let q = match command {
            AssignFleetPrivateer {
                country,
                fleet_id,
                node_id,
            } => {
                return actor == country
                    && self
                        .fleets()
                        .get(fleet_id)
                        .is_some_and(|f| f.country == actor)
                    && self.trade_graph().nodes().get(node_id).is_some_and(|node| {
                        node.members
                            .iter()
                            .any(|&id| visibility.get(id as usize).is_some_and(|&v| v > 0))
                    });
            }
            ConcludeRevolutionPeace {
                proposer,
                target,
                war_id,
                terms,
                ..
            } => {
                if actor != proposer || terms.revolution.is_none() {
                    return false;
                }
                CommerceQuery::RevolutionPeace {
                    target: target.clone(),
                    war_id: *war_id,
                    selected: terms.revolution,
                    offer: terms.offer,
                    provinces: terms.provinces.clone(),
                    ducats_loans: terms.ducats_loans,
                }
            }
            GreatPowerTakeOnDebt { .. }
            | GreatPowerInfluenceNation { .. }
            | GreatPowerInterveneInWar { .. }
            | GreatPowerBreakAlliance { .. } => {
                let target = match command {
                    GreatPowerTakeOnDebt { expected, .. } => &expected.mission.target.tag,
                    GreatPowerInfluenceNation { expected, .. } => &expected.mission.target.tag,
                    GreatPowerBreakAlliance { expected, .. } => &expected.mission.target.tag,
                    GreatPowerInterveneInWar { expected, .. } => &expected.mission.target.tag,
                    _ => unreachable!(),
                };
                return matches!(self.execute_query(&SeatSyncTarget::Country(actor.into()),visibility,LedgerPolicy::Limited,date,&QueryRequest::GreatPowerActions{target:target.clone()}),QueryResponse::GreatPowerActions(rows) if rows.contains(command));
            }
            ConcludeCovertPeace { proposer, expected } => {
                if actor != proposer || actor != expected.proposer {
                    return false;
                }
                CommerceQuery::CovertPeace {
                    target: expected.target.clone(),
                    war_id: expected.war_id,
                    offer: expected.terms.offer,
                    selected: expected.terms.covert.clone(),
                    provinces: expected.terms.provinces.clone(),
                    ducats_loans: expected.terms.ducats_loans,
                }
            }
            BuyTradeCompanyInvestment { expected, .. } => CommerceQuery::InvestmentPage {
                area: Some(expected.row.area.clone()),
                province_id: None,
                offset: None,
            },
            SetTradingPolicy { expected, .. } => CommerceQuery::NodePolicies {
                node: expected.node.clone(),
            },
            CovertOrder { expected, .. }
            | StartSpyNetwork { expected, .. }
            | RecallSpyNetwork { expected, .. }
            | StartCounterespionage { expected, .. }
            | RecallCounterespionage { expected, .. }
            | CancelCovertOperation { expected, .. } => CommerceQuery::CovertQuote {
                target: expected.target.clone(),
                action: expected.kind.clone(),
                selection: expected.selection.clone(),
            },
            FabricateClaim {
                target, province, ..
            } => CommerceQuery::CovertQuote {
                target: target.clone(),
                action: K::FabricateClaim,
                selection: S::Province {
                    province: *province,
                    beneficiary: actor.into(),
                },
            },
            _ => return true,
        };
        let viewer = SeatSyncTarget::Country(actor.into());
        let view = View {
            world: self,
            viewer: &viewer,
            visibility,
            date,
            humans: None,
        };
        view.commerce(&q).is_ok_and(|v| match command {
            BuyTradeCompanyInvestment { expected, .. } => v.actions.iter().any(|row| {
                row["id"] == expected.row.investment
                    && self.area_of(expected.first_province) == Some(expected.row.area.as_str())
                    && view.explored(expected.first_province)
            }),
            _ => true,
        })
    }
}
