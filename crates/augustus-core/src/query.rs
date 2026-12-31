// SPDX-License-Identifier: GPL-3.0-only

//! Seat-scoped reads from the authority. The caller supplies the seat, fog and
//! date from the same revision. None of these is chosen by the requesting peer.

pub mod administration;
mod commerce;
pub use administration::{AdministrationView, CompanyProvinceView, CompanyRegionPage};
pub use commerce::*;
mod ages;
mod celestial;
mod diplomacy;
mod disasters;
mod estates;
mod faith;
mod government;
pub mod great_powers;
mod hre;
mod naval;
mod papacy;
mod parliament;
mod policies;
pub mod revolution;
pub mod rivalry;
pub use ages::*;
pub use celestial::*;
pub use diplomacy::*;
pub use disasters::*;
pub use estates::*;
pub use faith::*;
pub(crate) use faith::{build_faith_resources, build_faith_resources_summary};
pub use government::*;
pub(crate) use government::{build_government_mechanics, build_government_mechanics_summary};
pub use hre::*;
mod ledger;
pub use naval::*;
pub use papacy::*;
pub use parliament::*;
pub(crate) use policies::build_policies_summary;
pub use policies::*;
mod trade;
pub use ledger::*;
pub use trade::*;

use crate::{
    DiplomaticAction, DiplomaticQuote, GameDate, Money, PeaceError, PeaceNegotiationSheet,
    PeaceQuote, PeaceTerms, TreatyError, World, sync::SeatSyncTarget,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LedgerPolicy {
    #[default]
    Standard,
    Limited,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum QueryRequest {
    MercenaryOffers {
        province: u32,
    },
    Rivalry {
        target: Option<String>,
    },
    GreatPowersPage {
        offset: usize,
        limit: usize,
    },
    OwnGreatPower,
    GreatPowerActions {
        target: String,
    },
    GuardDetails {
        province: Option<u32>,
        army: Option<u32>,
        kind: Option<crate::UnitKind>,
    },
    ProvinceRevolution {
        province: u32,
    },
    RevolutionOverview,
    RevolutionQuote {
        claim: bool,
    },
    Commerce(CommerceQuery),
    Administration {
        province: Option<u32>,
        area: Option<String>,
    },
    CoreQuote {
        provinces: Vec<u32>,
    },
    CompanyProvince {
        province: u32,
    },
    CompanyRegionPage {
        region: Option<String>,
        offset: u32,
    },
    LedgerPage {
        page: LedgerPageKind,
    },
    MandateDeclaration {
        target: String,
        reign: Option<u64>,
        call_allies: Vec<String>,
    },
    Succession {
        target: String,
    },
    TributaryInbox,
    RivalPicker {
        current: String,
    },
    SubjectUpgrades,
    ScriptedActions {
        target: String,
    },
    DiplomacyTarget {
        target: String,
    },
    MacroDiplomacy {
        action: DiplomaticAction,
    },
    PeaceSheet {
        war_id: u32,
        target: String,
        offer: bool,
    },
    PeaceQuote {
        war_id: u32,
        target: String,
        terms: OwnedPeaceTerms,
    },
    TradeOverview,
    AgesOverview,
    DisastersOverview,
    EstatesOverview,
    FaithResources,
    GovernmentOverview,
    GovernmentSummary,
    GovernmentMechanics,
    HreOverview,
    PapacyOverview,
    Policies,
    FleetTradeMissionQuote {
        fleet_id: u32,
    },
    Parliament,
    Advisors,
    Celestial,
    ParliamentSeatQuote {
        province: u32,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnedPeaceTerms {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rivalry: Option<crate::rivalry::Treaty>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revolution: Option<crate::revolution::treaty::RevolutionTerm>,
    #[serde(default)]
    pub covert: Vec<crate::CovertTerm>,
    #[serde(default)]
    pub independence: bool,
    #[serde(default)]
    pub take_mandate: bool,
    #[serde(default)]
    pub form_union: bool,
    pub offer: bool,
    pub provinces: Vec<u32>,
    pub ducats_loans: u32,
    pub annul_alliances: Vec<String>,
    pub return_cores: Vec<(u32, String)>,
    #[serde(default)]
    pub special_terms: Vec<String>,
}

impl OwnedPeaceTerms {
    pub fn as_terms(&self) -> PeaceTerms<'_> {
        PeaceTerms {
            rivalry: self.rivalry.as_ref(),
            offer: self.offer,
            independence: self.independence,
            revolution: self.revolution,
            covert: &self.covert,
            take_mandate: self.take_mandate,
            form_union: self.form_union,
            provinces: &self.provinces,
            ducats_loans: self.ducats_loans,
            annul_alliances: &self.annul_alliances,
            return_cores: &self.return_cores,
            special_terms: &self.special_terms,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum QueryResponse {
    MercenaryOffers(Vec<crate::mercenaries::Quote>),
    Rivalry(Box<rivalry::RivalryView>),
    GreatPowersPage(great_powers::GreatPowersPage),
    OwnGreatPower(Box<great_powers::OwnGreatPower>),
    GreatPowerActions(Vec<crate::Command>),
    GuardDetails(Box<revolution::GuardDetails>),
    ProvinceRevolution(revolution::ProvinceRevolution),
    RevolutionOverview(Box<revolution::RevolutionOverview>),
    RevolutionQuote(Box<revolution::RevolutionQuote>),
    Commerce(Box<CommerceView>),
    Administration(Box<AdministrationView>),
    CoreQuote(crate::politics::CoreQuote),
    CompanyProvince(Box<CompanyProvinceView>),
    CompanyRegionPage(CompanyRegionPage),
    LedgerPage(LedgerPage),
    MandateDeclaration(MandateDeclaration),
    Succession(Box<SuccessionView>),
    TributaryInbox(Vec<TributaryNotice>),
    RivalPicker(RivalPicker),
    SubjectUpgrades(BTreeMap<String, Vec<SubjectUpgradeQuote>>),
    ScriptedActions(Vec<crate::ScriptedActionQuote>),
    DiplomacyTarget(DiplomacyTarget),
    MacroDiplomacy(Vec<ActionQuote>),
    PeaceSheet(Box<Negotiation>),
    PeaceQuote(Box<TreatyQuote>),
    TradeOverview(Vec<TradeOverviewNode>),
    AgesOverview(AgesOverview),
    DisastersOverview(DisastersOverview),
    EstatesOverview(EstatesOverview),
    FaithResources(Box<FaithResourcesView>),
    GovernmentOverview(Box<GovernmentOverview>),
    GovernmentSummary(Box<GovernmentSummary>),
    GovernmentMechanics(Box<GovernmentMechanicsView>),
    HreOverview(HreOverview),
    PapacyOverview(PapacyOverview),
    Policies(Box<PoliciesView>),
    FleetTradeMissionQuote(Vec<ProtectTradeNodeQuote>),
    Error(QueryError),
    Parliament(Box<ParliamentView>),
    Advisors(Vec<crate::AdvisorQuote>),
    Celestial(Box<CelestialView>),
    ParliamentSeatQuote(Box<ParliamentSeatQuoteView>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum QueryError {
    NoCountry,
    UnavailableTarget,
    Treaty(TreatyError),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MandateDeclaration {
    pub attacker: String,
    pub target: String,
    pub reign: u64,
    pub call_allies: Vec<String>,
    pub cost: crate::DeclarationCost,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Negotiation {
    pub war_id: u32,
    pub target: String,
    pub view: PeaceNegotiationSheet,
    pub control: BTreeMap<u32, ProvinceControl>,
    pub max_ducats_loans: u32,
    pub max_ducats: Money,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProvinceControl {
    pub owner: Option<String>,
    pub controller: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreatyQuote {
    pub war_id: u32,
    pub target: String,
    pub quote: PeaceQuote,
    pub can_send: bool,
    pub send_error: Option<TreatyError>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionQuote {
    pub target: String,
    pub action: DiplomaticAction,
    pub quote: DiplomaticQuote<String>,
    pub positive: i32,
    pub negative: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TributaryNotice {
    pub offer: crate::TributaryOffer,
    pub decline_trust: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TributaryExit {
    pub subject_leaves: bool,
    pub stability: i8,
    pub trust: i32,
    pub opinion_milli: i32,
    pub truce_until: Option<GameDate>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuccessionView {
    pub outcome: Option<crate::SuccessionOutcome>,
    pub challenger: Option<String>,
    pub challenge: Option<ChallengeView>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChallengeView {
    pub junior: String,
    pub defender: String,
    pub expires: GameDate,
    pub allowed: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiplomacyTarget {
    pub tributary_exit: Option<TributaryExit>,
    /// Private to the countries involved, refreshed from the authority.
    pub tributary_offer: Option<crate::TributaryOffer>,
    pub tributary_trust_delta: Option<i32>,
    pub actions: Vec<ActionQuote>,
    pub has_coalition: bool,
    pub join_coalition_error: Option<String>,
    pub can_leave_coalition: bool,
    pub claim_targets: BTreeMap<u32, u64>,
}

impl DiplomaticAction {
    fn sharing(self) -> bool {
        matches!(
            self,
            Self::OfferKnowledgeSharing | Self::CancelKnowledgeSharing
        )
    }
    pub const ALL: [Self; 24] = [
        Self::BreakMarriage,
        Self::ClaimThrone,
        Self::AcceptSuccession,
        Self::DeclineSuccession,
        Self::OfferAlliance,
        Self::BreakAlliance,
        Self::SendImproveRelations,
        Self::RecallDiplomat,
        Self::RequestMilitaryAccess,
        Self::CancelMilitaryAccess,
        Self::DemandVassalization,
        Self::ReleaseSubject,
        Self::SendInsult,
        Self::SendScornfulInsult,
        Self::OfferTributary,
        Self::AskForTributary,
        Self::BreakTributary,
        Self::RoyalMarriage,
        Self::Guarantee,
        Self::RevokeGuarantee,
        Self::OfferMilitaryAccess,
        Self::RevokeMilitaryAccess,
        Self::OfferKnowledgeSharing,
        Self::CancelKnowledgeSharing,
    ];
}

struct View<'a> {
    world: &'a World,
    viewer: &'a SeatSyncTarget,
    visibility: &'a [u8],
    date: GameDate,
    humans: Option<&'a [&'a str]>,
}

impl World {
    pub fn execute_query(
        &self,
        viewer: &SeatSyncTarget,
        visibility: &[u8],
        policy: LedgerPolicy,
        date: GameDate,
        request: &QueryRequest,
    ) -> QueryResponse {
        let player = viewer.own().filter(|_| !viewer.observer());
        self.execute_query_with_humans(
            viewer,
            visibility,
            policy,
            date,
            Some(player.as_slice()),
            request,
        )
    }

    /// 联机判定沿用服务端提交命令时的玩家列表，观察焦点不改变脚本中的玩家身份。
    pub fn execute_query_with_humans(
        &self,
        viewer: &SeatSyncTarget,
        visibility: &[u8],
        policy: LedgerPolicy,
        date: GameDate,
        humans: Option<&[&str]>,
        request: &QueryRequest,
    ) -> QueryResponse {
        View {
            world: self,
            viewer,
            visibility,
            date,
            humans,
        }
        .execute(policy, request)
        .unwrap_or_else(QueryResponse::Error)
    }
}

impl View<'_> {
    fn explored(&self, id: u32) -> bool {
        self.viewer.observer() || self.visibility.get(id as usize).is_some_and(|&v| v > 0)
    }

    fn known(&self, tag: &str) -> bool {
        self.viewer.own() == Some(tag)
            || self.viewer.observer()
            || self
                .world
                .owned_land_provinces(tag)
                .any(|id| self.explored(id))
    }

    fn actor(&self) -> Result<&str, QueryError> {
        self.viewer
            .own()
            .filter(|tag| self.world.is_playable_country(tag))
            .ok_or(QueryError::NoCountry)
    }

    fn execute(
        &self,
        policy: LedgerPolicy,
        request: &QueryRequest,
    ) -> Result<QueryResponse, QueryError> {
        let world = self.world;
        Ok(match request {
            QueryRequest::MercenaryOffers { province } => {
                let tag = self.actor()?;
                if self.viewer.observer() || self.humans.is_some_and(|h| !h.contains(&tag)) {
                    return Err(QueryError::NoCountry);
                }
                if self.visibility.get(*province as usize) != Some(&2)
                    || world.province(*province).and_then(|p| p.owner.as_deref()) != Some(tag)
                {
                    return Err(QueryError::UnavailableTarget);
                }
                QueryResponse::MercenaryOffers(
                    world
                        .script_catalog
                        .mercenaries
                        .templates
                        .keys()
                        .filter_map(|k| world.quote_mercenary(tag, k, *province, self.date).ok())
                        .collect(),
                )
            }
            QueryRequest::Rivalry { target } => self.rivalry_view(target.as_deref())?,
            QueryRequest::GreatPowersPage { offset, limit } => {
                self.great_power_page(policy, *offset, *limit)?
            }
            QueryRequest::GreatPowerActions { .. }
            | QueryRequest::GuardDetails { .. }
            | QueryRequest::ProvinceRevolution { .. }
            | QueryRequest::RevolutionOverview
            | QueryRequest::RevolutionQuote { .. } => self.revolution_view(request)?,
            QueryRequest::OwnGreatPower => self.own_great_power()?,
            QueryRequest::Commerce(q) => QueryResponse::Commerce(Box::new(self.commerce(q)?)),
            QueryRequest::Administration { province, area } => QueryResponse::Administration(
                Box::new(self.administration(*province, area.as_deref())?),
            ),
            QueryRequest::CompanyProvince { province } => {
                QueryResponse::CompanyProvince(Box::new(self.company_province(*province)?))
            }
            QueryRequest::CompanyRegionPage { region, offset } => QueryResponse::CompanyRegionPage(
                self.company_regions(region.as_deref(), *offset, policy)?,
            ),
            QueryRequest::CoreQuote { provinces } => {
                let tag = self.controller()?;
                if provinces.iter().any(|&id| !self.manages(tag, id)) {
                    return Err(QueryError::UnavailableTarget);
                }
                QueryResponse::CoreQuote(
                    world
                        .quote_core_all(tag, provinces, self.date)
                        .map_err(|_| QueryError::UnavailableTarget)?,
                )
            }
            QueryRequest::LedgerPage { page } => {
                QueryResponse::LedgerPage(self.ledger(*page, policy))
            }
            QueryRequest::AgesOverview => {
                QueryResponse::AgesOverview(self.ages_overview(self.actor()?))
            }
            QueryRequest::DisastersOverview => {
                QueryResponse::DisastersOverview(self.disasters_overview(self.actor()?))
            }
            QueryRequest::EstatesOverview => {
                QueryResponse::EstatesOverview(self.estates_overview(self.actor()?))
            }
            QueryRequest::FaithResources => {
                QueryResponse::FaithResources(Box::new(self.faith_resources(self.actor()?)))
            }
            QueryRequest::GovernmentOverview => {
                QueryResponse::GovernmentOverview(Box::new(self.government_overview(self.actor()?)))
            }
            QueryRequest::GovernmentSummary => {
                QueryResponse::GovernmentSummary(Box::new(self.government_summary(self.actor()?)))
            }
            QueryRequest::GovernmentMechanics => QueryResponse::GovernmentMechanics(Box::new(
                self.government_mechanics(self.actor()?),
            )),
            QueryRequest::HreOverview => {
                QueryResponse::HreOverview(self.hre_overview(self.actor()?))
            }
            QueryRequest::PapacyOverview => {
                QueryResponse::PapacyOverview(self.papacy_overview(self.actor()?))
            }
            QueryRequest::Policies => {
                QueryResponse::Policies(Box::new(self.policies(self.actor()?)))
            }
            QueryRequest::Advisors => {
                if !matches!(self.viewer, SeatSyncTarget::Country(_)) {
                    return Err(QueryError::NoCountry);
                }
                QueryResponse::Advisors(
                    world
                        .advisor_quotes(self.actor()?, self.date)
                        .ok_or(QueryError::NoCountry)?,
                )
            }
            QueryRequest::Celestial => QueryResponse::Celestial(Box::new(self.celestial()?)),
            QueryRequest::Parliament => QueryResponse::Parliament(Box::new(self.parliament()?)),
            QueryRequest::ParliamentSeatQuote { province } => {
                QueryResponse::ParliamentSeatQuote(Box::new(self.parliament_seat_quote(*province)?))
            }
            QueryRequest::FleetTradeMissionQuote { fleet_id } => {
                QueryResponse::FleetTradeMissionQuote(self.fleet_trade_mission_quote(*fleet_id)?)
            }
            QueryRequest::TradeOverview => {
                QueryResponse::TradeOverview(self.trade_overview(policy))
            }
            QueryRequest::MandateDeclaration {
                target,
                reign,
                call_allies,
            } => {
                let actor = self.actor()?;
                if !self.controls_celestial_diplomacy(actor)
                    || actor == target
                    || !self.known(target)
                    || !world.is_playable_country(target)
                    || call_allies.iter().any(|ally| !self.known(ally))
                {
                    return Err(QueryError::UnavailableTarget);
                }
                let reign = reign.unwrap_or(world.celestial().reign);
                let plan = world
                    .quote_declaration_with_humans(
                        actor,
                        target,
                        Some(crate::CasusBelli::TakeMandate { reign }),
                        call_allies,
                        self.date,
                        self.humans,
                    )
                    .map_err(|_| QueryError::UnavailableTarget)?;
                // 只回显已选邀约，不暴露参战方、拒绝者或两方兵力。
                QueryResponse::MandateDeclaration(MandateDeclaration {
                    attacker: actor.to_owned(),
                    target: target.clone(),
                    reign,
                    call_allies: call_allies.clone(),
                    cost: plan.cost,
                })
            }
            QueryRequest::RivalPicker { current } => {
                QueryResponse::RivalPicker(self.rival_picker(current, policy)?)
            }
            QueryRequest::SubjectUpgrades => {
                QueryResponse::SubjectUpgrades(self.subject_upgrades()?)
            }
            QueryRequest::ScriptedActions { target } => {
                let actor = self.actor()?;
                if actor == target || !self.known(target) || !world.is_playable_country(target) {
                    return Err(QueryError::UnavailableTarget);
                }
                QueryResponse::ScriptedActions(
                    world
                        .script_catalog()
                        .scripted_diplomatic_actions
                        .keys()
                        .map(|id| {
                            world.quote_scripted_action(actor, target, id, self.date, self.humans)
                        })
                        .filter(|quote| quote.visible)
                        .collect(),
                )
            }
            QueryRequest::Succession { target } => {
                use crate::SuccessionOutcome::*;
                let actor = self.actor()?;
                if !self.controls_dynasty(actor)
                    || !self.known(target)
                    || !world.is_playable_country(target)
                {
                    return Err(QueryError::UnavailableTarget);
                }
                let input = world.succession_actor(target, self.humans.unwrap_or(&[actor]));
                let plan = world.succession_plan(&input, self.date);
                let outcome = match &plan.outcome {
                    ForeignDynasty(t) | Union(t) | Inherited(t) if !self.known(t) => None,
                    Continue | Break
                        if world
                            .diplomacy()
                            .subject(target)
                            .is_some_and(|s| !self.known(&s.overlord)) =>
                    {
                        None
                    }
                    _ => Some(plan.outcome),
                };
                let challenge = world
                    .succession_challenge(actor, self.date)
                    .filter(|p| self.known(&p.defender) && self.known(&p.junior))
                    .map(|p| ChallengeView {
                        junior: p.junior.clone(),
                        defender: p.defender.clone(),
                        expires: p.expires,
                        allowed: world
                            .quote_diplomatic_action_with_seats(
                                actor,
                                &p.junior,
                                DiplomaticAction::AcceptSuccession,
                                self.date,
                                self.humans,
                            )
                            .allowed,
                    });
                QueryResponse::Succession(Box::new(SuccessionView {
                    challenger: plan
                        .challenger
                        .filter(|t| outcome.is_some() && self.known(t)),
                    outcome,
                    challenge,
                }))
            }
            QueryRequest::TributaryInbox => {
                let actor = self.actor()?;
                if !self.controls_celestial_diplomacy(actor) {
                    return Err(QueryError::NoCountry);
                }
                QueryResponse::TributaryInbox(
                    world
                        .diplomacy()
                        .tributary_offers()
                        .iter()
                        .filter(|o| {
                            o.target == actor
                                && self.known(&o.actor)
                                && world.live_tributary_offer(o, self.date, self.humans)
                        })
                        .filter_map(|o| {
                            Some(TributaryNotice {
                                decline_trust: world.tributary_decline_trust(o).ok()?,
                                offer: o.clone(),
                            })
                        })
                        .collect(),
                )
            }
            QueryRequest::DiplomacyTarget { target } => {
                use crate::espionage::{CovertKind, CovertSelection};

                let actor = self.actor()?;
                if target == actor || !self.known(target) || !world.is_playable_country(target) {
                    return Err(QueryError::UnavailableTarget);
                }
                let coalition = world.diplomacy().coalition_members(target);
                let may_quote = self.controller() == Ok(actor)
                    && world.shadow_target.is_none()
                    && self.known(world.spy_host(target));
                let mut claim_targets: BTreeMap<_, _> = world
                    .owned_land_provinces(target)
                    .filter(|&id| may_quote && world.claimable(actor, target, id, self.visibility))
                    .filter_map(|id| {
                        Some((
                            id,
                            world.province(id)?.development.total().unwrap_or_default(),
                        ))
                    })
                    .collect();
                // 同一受益国对同一目标的单省价格和外交条件相同，只试算一次。
                if let Some((&province, _)) = claim_targets.first_key_value()
                    && world
                        .quote_visible_covert(
                            actor,
                            target,
                            CovertKind::FabricateClaim,
                            CovertSelection::Province {
                                province,
                                beneficiary: actor.into(),
                            },
                            self.date,
                            self.visibility,
                        )
                        .is_err()
                {
                    claim_targets.clear();
                }
                let control = self.controls_celestial_diplomacy(actor);
                QueryResponse::DiplomacyTarget(DiplomacyTarget {
                    tributary_exit: if control {
                        world.tributary_exit(actor, target, self.date)
                    } else {
                        None
                    },
                    tributary_offer: world
                        .diplomacy()
                        .tributary_offers()
                        .iter()
                        .find(|o| {
                            control
                                && o.between(actor, target)
                                && world.live_tributary_offer(o, self.date, self.humans)
                        })
                        .cloned(),
                    tributary_trust_delta: control
                        .then(|| world.diplomacy().tributary_trust_delta(actor, target)),
                    actions: DiplomaticAction::ALL
                        .into_iter()
                        .filter(|a| control || !a.is_tributary())
                        .filter(|a| !a.sharing() || self.can_view_sharing(actor))
                        .filter(|a| !a.is_dynastic() || self.controls_dynasty(actor))
                        .map(|action| self.action(actor, target, action))
                        .collect(),
                    has_coalition: coalition.is_some_and(|m| !m.is_empty()),
                    join_coalition_error: world
                        .quote_join_coalition(actor, target, self.date)
                        .err()
                        .map(|e| e.error_code().into()),
                    can_leave_coalition: coalition.is_some_and(|m| m.contains(actor)),
                    claim_targets,
                })
            }
            QueryRequest::MacroDiplomacy { action } => {
                let actor = self.actor()?;
                if action.sharing() && !self.can_view_sharing(actor)
                    || action.is_tributary() && !self.controls_celestial_diplomacy(actor)
                    || action.is_dynastic() && !self.controls_dynasty(actor)
                {
                    return Err(QueryError::UnavailableTarget);
                }
                QueryResponse::MacroDiplomacy(
                    world
                        .country_tags()
                        .filter(|&tag| {
                            tag != actor && world.is_playable_country(tag) && self.known(tag)
                        })
                        .map(|tag| self.action(actor, tag, *action))
                        .filter(|r| {
                            r.quote.allowed
                                || r.quote.error_code.as_deref() == Some("diplomacy_no_diplomat")
                        })
                        .collect(),
                )
            }
            QueryRequest::PeaceSheet {
                war_id,
                target,
                offer,
            } => {
                let actor = self.actor()?;
                let war_id = self.resolve_war(*war_id, actor, target)?;
                let mut view = world
                    .peace_sheet_for_seats(war_id, actor, target, *offer, self.date, self.humans)
                    .map_err(QueryError::Treaty)?;
                view.sheet.white_peace.reason.clear();
                let control = view
                    .sheet
                    .provinces
                    .iter()
                    .filter_map(|cost| {
                        let p = world.province(cost.province)?;
                        Some((
                            cost.province,
                            ProvinceControl {
                                owner: p.owner.clone(),
                                controller: p.controller.clone(),
                            },
                        ))
                    })
                    .collect();
                let max_ducats_loans = view.max_ducats_loans;
                QueryResponse::PeaceSheet(Box::new(Negotiation {
                    war_id,
                    target: target.clone(),
                    control,
                    max_ducats_loans,
                    max_ducats: view.loan_ducats * Money::from(max_ducats_loans),
                    view,
                }))
            }
            QueryRequest::PeaceQuote {
                war_id,
                target,
                terms,
            } => {
                let actor = self.actor()?;
                if let Some(t) = &terms.rivalry {
                    self.controller()?;
                    if !self.known(&t.winner.tag)
                        || !self.known(&t.loser.tag)
                        || matches!(&t.term,crate::rivalry::Term::End(x) if !self.known(&x.tag))
                    {
                        return Err(QueryError::UnavailableTarget);
                    }
                }
                if terms.revolution.is_some() || !terms.covert.is_empty() {
                    self.controller()?;
                }
                if (terms.take_mandate && !self.controls_celestial_diplomacy(actor))
                    || (*war_id == 0 && (terms.take_mandate || !terms.special_terms.is_empty()))
                {
                    return Err(QueryError::UnavailableTarget);
                }
                let war_id = self.resolve_war(*war_id, actor, target)?;
                let mut quote = world
                    .quote_treaty_for_seats(
                        war_id,
                        actor,
                        target,
                        terms.as_terms(),
                        self.date,
                        self.humans,
                    )
                    .map_err(QueryError::Treaty)?;
                quote.reason.clear();
                let send_error = world
                    .check_peace_dispatch_in_war(war_id, actor, target, self.date)
                    .err();
                QueryResponse::PeaceQuote(Box::new(TreatyQuote {
                    war_id,
                    target: target.clone(),
                    can_send: quote.accepted && send_error.is_none(),
                    quote,
                    send_error,
                }))
            }
        })
    }

    // A war participant can negotiate even when the payer's land is unexplored.
    fn resolve_war(&self, id: u32, actor: &str, target: &str) -> Result<u32, QueryError> {
        if id != 0 {
            return Ok(id);
        }
        self.world
            .war_between(actor, target)
            .map(|war| war.id())
            .ok_or(QueryError::Treaty(PeaceError::NotAtWar.into()))
    }

    fn controls_dynasty(&self, actor: &str) -> bool {
        !self.viewer.observer()
            && self.world.shadow_target.is_none()
            && self.humans.is_none_or(|h| h.contains(&actor))
    }
    fn can_view_sharing(&self, actor: &str) -> bool {
        self.controller() == Ok(actor)
            && self.world.shadow_target.is_none()
            && self.world.institution_rules().knowledge_sharing.is_some()
            && self
                .world
                .script_catalog()
                .enabled_dlcs
                .contains("Rule Britannia")
    }
    fn controls_celestial_diplomacy(&self, actor: &str) -> bool {
        self.world.script_catalog().celestial_rules.enabled
            && matches!(self.viewer, SeatSyncTarget::Country(_))
            && self.world.shadow_target.is_none()
            && self.humans.is_none_or(|h| h.contains(&actor))
    }

    fn action(&self, actor: &str, target: &str, action: DiplomaticAction) -> ActionQuote {
        let DiplomaticQuote {
            allowed,
            accepted,
            score,
            reasons,
            error_code,
        } = self.world.quote_diplomatic_action_with_seats(
            actor,
            target,
            action,
            self.date,
            self.humans,
        );
        // The AI score contains total development, including unexplored provinces.
        if action == DiplomaticAction::OfferTributary
            && !self
                .world
                .owned_land_provinces(target)
                .all(|id| self.explored(id))
        {
            return ActionQuote {
                target: target.into(),
                action,
                positive: 0,
                negative: 0,
                quote: DiplomaticQuote {
                    allowed,
                    accepted,
                    score: 0,
                    reasons: vec![],
                    error_code: error_code.map(str::to_owned),
                },
            };
        }
        let positive: i32 = reasons.iter().map(|r| r.score.max(0)).sum();
        let negative: i32 = reasons.iter().map(|r| r.score.min(0)).sum();
        let rest = score - positive - negative;
        ActionQuote {
            target: target.into(),
            action,
            positive: positive + rest.max(0),
            negative: negative + rest.min(0),
            quote: DiplomaticQuote {
                allowed,
                accepted,
                score,
                reasons,
                error_code: error_code.map(str::to_owned),
            },
        }
    }
}
