// SPDX-License-Identifier: GPL-3.0-only

use serde::{Deserialize, Serialize};

use crate::events::{EventKind, EventSink, emit};
use crate::{
    ArmyOrganizationError, AutonomyAction, ConstructionError, ConstructionRefund, DeclarationCost,
    DiplomacyError, DiplomaticAction, EconomyError, GameDate, MovementError, PeaceError,
    PoliticsError, RecruitmentError, UnitKind, WarActionError, WarError, World,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Command {
    HireMercenary {
        country: String,
        expected: Box<crate::mercenaries::Quote>,
    },
    Rivalry {
        country: String,
        expected: crate::rivalry::Quote,
    },
    GreatPowerTakeOnDebt {
        country: String,
        expected: Box<crate::great_powers::influence_debt::DebtQuote>,
    },
    GreatPowerInfluenceNation {
        country: String,
        expected: Box<crate::great_powers::influence_debt::InfluenceQuote>,
    },
    GreatPowerBreakAlliance {
        country: String,
        expected: Box<crate::great_powers::break_alliance::BreakQuote>,
    },
    GreatPowerInterveneInWar {
        country: String,
        expected: Box<crate::great_powers::intervene::InterventionQuote>,
    },
    EmbraceRevolution {
        country: String,
        expected: crate::revolution_types::RevolutionExpectation,
    },
    ClaimRevolutionTarget {
        country: String,
        expected: crate::revolution_types::RevolutionExpectation,
    },
    StrengthenRevolutionaryZeal {
        country: String,
        expected: crate::StrengthenGovernmentQuote,
    },
    SetArmyDrill {
        country: String,
        army_id: u32,
        enabled: bool,
        expected: crate::revolution::guard::drill::ArmyDrill,
    },
    BuyTradeCompanyInvestment {
        country: String,
        expected: crate::InvestmentQuote,
    },
    SetTradingPolicy {
        country: String,
        expected: crate::TradingPolicyQuote,
    },
    ClaimDefenderOfFaith {
        country: String,
        expected: GameDate,
    },
    PietyAction {
        country: String,
        legalism: bool,
        expected: GameDate,
        revision: u64,
    },
    StartSpyNetwork {
        country: String,
        expected: crate::espionage::CovertConfirmation,
    },
    RecallSpyNetwork {
        country: String,
        expected: crate::espionage::CovertConfirmation,
    },
    StartCounterespionage {
        country: String,
        expected: crate::espionage::CovertConfirmation,
    },
    RecallCounterespionage {
        country: String,
        expected: crate::espionage::CovertConfirmation,
    },
    CancelCovertOperation {
        country: String,
        expected: crate::espionage::CovertConfirmation,
    },
    CovertOrder {
        country: String,
        expected: crate::espionage::CovertConfirmation,
    },

    CastImperialVote {
        country: String,
        candidate: String,
    },
    EnactImperialReform {
        country: String,
        reform_id: String,
    },
    JoinHre {
        country: String,
    },
    LeaveHre {
        country: String,
    },
    SetProvinceInHre {
        country: String,
        province: u32,
        join: bool,
    },
    AddAllProvincesToHre {
        country: String,
    },
    DismantleHre {
        country: String,
    },
    GrantElectorate {
        country: String,
        target: String,
    },
    RevokeElectorate {
        country: String,
        target: String,
    },
    GrantFreeCity {
        country: String,
        target: String,
    },
    RevokeFreeCity {
        country: String,
        target: String,
    },
    InvestPapalInfluence {
        country: String,
    },
    TriggerPapalAction {
        country: String,
        action_id: String,
    },
    BuyIndulgence {
        country: String,
    },
    PickGoldenBull {
        country: String,
        bull_id: String,
    },
    ExcommunicateRuler {
        country: String,
        target: String,
    },
    LiftExcommunication {
        country: String,
        target: String,
    },
    CallCrusade {
        country: String,
        target: String,
    },

    UnlockAgeAbility {
        country: String,
        ability_id: String,
    },
    StartGoldenAge {
        country: String,
    },
    EmbraceInstitution {
        country: String,
        institution: String,
    },
    CapitalAction {
        country: String,
        province: u32,
        action: crate::CapitalAction,
        quoted_cost: u32,
    },
    DevelopProvince {
        country: String,
        province: u32,
        kind: crate::DevelopmentKind,
    },
    SendColonist {
        country: String,
        province: u32,
    },
    RecallColonist {
        country: String,
        province: u32,
    },
    AbandonColony {
        country: String,
        province: u32,
    },
    CompleteMission {
        country: String,
        mission_id: String,
    },
    EnactDecision {
        country: String,
        decision_id: String,
    },
    ResolveEventOption {
        country: String,
        instance_id: u64,
        option_index: usize,
    },
    TriggerCustomGui {
        country: String,
        widget_name: String,
        scope_country: Option<String>,
        scope_province: Option<u32>,
    },
    SelectLandUnit {
        country: String,
        kind: UnitKind,
        unit: String,
    },
    SelectIdeaGroup {
        country: String,
        group: String,
    },
    AbandonIdeaGroup {
        country: String,
        expected: Box<crate::AbandonQuote>,
    },
    BuyIdea {
        country: String,
        group: String,
        idea: String,
        quoted_cost: u32,
    },
    AdvanceTechnology {
        country: String,
        branch: crate::MonarchPowerKind,
        level: u32,
        quoted_cost: u32,
    },
    HarshTreatment {
        country: String,
        faction_id: u32,
    },
    AcceptRebelDemands {
        country: String,
        faction_id: u32,
    },
    ProvokeRevolt {
        country: String,
        faction_id: u32,
    },
    BoostStability {
        country: String,
    },
    StartCultureConversion {
        country: String,
        province: u32,
    },
    CancelCultureConversion {
        country: String,
        province: u32,
    },
    StartConversion {
        country: String,
        province: u32,
    },
    CancelConversion {
        country: String,
        province: u32,
    },
    SetAutomaticMissionaries {
        country: String,
        count: u32,
    },
    AddTradeCompanyProvince {
        country: String,
        expected: crate::TradeCompanyQuote,
    },
    RemoveTradeCompanyProvince {
        country: String,
        expected: crate::TradeCompanyQuote,
    },
    AddTradeCompanyArea {
        country: String,
        expected: crate::TradeCompanyQuote,
    },
    RemoveTradeCompanyArea {
        country: String,
        expected: crate::TradeCompanyQuote,
    },
    SetAreaStatus {
        country: String,
        expected: crate::script::AreaQuote,
    },
    UpgradeCore {
        country: String,
        expected: crate::politics::CoreQuote,
    },
    CoreAll {
        country: String,
        expected: crate::politics::CoreQuote,
    },
    StartCoring {
        country: String,
        province: u32,
    },
    CancelCoring {
        country: String,
        province: u32,
    },
    ChangeAutonomy {
        country: String,
        province: u32,
        action: AutonomyAction,
    },
    ChangeTradeCenter {
        country: String,
        province: u32,
        upgrade: bool,
    },
    UpgradeGreatProject {
        country: String,
        province: u32,
        project: String,
    },
    StartConstruction {
        country: String,
        province: u32,
        building: String,
    },
    BuildShip {
        country: String,
        province: u32,
        kind: crate::ShipKind,
    },
    DemoteCulture {
        country: String,
        culture: String,
    },
    PromoteCulture {
        country: String,
        culture: String,
    },
    CancelFleetMission {
        country: String,
        fleet_id: u32,
    },
    AssignFleetProtectTrade {
        country: String,
        fleet_id: u32,
        node_id: String,
    },
    SelectEstateAgenda {
        country: String,
        estate_id: String,
        agenda_id: String,
    },
    TriggerCrownLandInteraction {
        country: String,
        interaction_id: String,
    },
    RevokeEstatePrivilege {
        country: String,
        estate_id: String,
        privilege_id: String,
    },
    GrantEstatePrivilege {
        country: String,
        estate_id: String,
        privilege_id: String,
    },
    MoveFleet {
        country: String,
        fleet: u32,
        destination: u32,
    },
    RecruitFleetExplorer {
        country: String,
        fleet: u32,
    },
    EmbarkArmy {
        country: String,
        fleet: u32,
        army: u32,
    },
    LandArmy {
        country: String,
        fleet: u32,
        army: u32,
        destination: u32,
    },
    MergeFleets {
        country: String,
        fleet: u32,
        other: u32,
    },
    SplitFleet {
        country: String,
        fleet: u32,
        ships: Vec<u32>,
    },
    CancelConstruction {
        country: String,
        province: u32,
        building: String,
        order_id: u32,
        expected_refund: ConstructionRefund,
    },
    StartRecruitment {
        country: String,
        #[serde(default)]
        class: crate::revolution::guard::RegimentClass,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected: Option<Box<crate::RecruitmentQuote>>,
        province: u32,
        kind: UnitKind,
    },
    CancelRecruitment {
        country: String,
        #[serde(default)]
        class: crate::revolution::guard::RegimentClass,
        province: u32,
        order_id: u64,
    },
    MoveArmy {
        country: String,
        army_id: u32,
        destination: u32,
    },
    AppendArmyWaypoint {
        country: String,
        army_id: u32,
        destination: u32,
    },
    RecruitAdmiral {
        country: String,
    },
    AssignAdmiral {
        country: String,
        fleet: u32,
        admiral: Option<u32>,
    },
    DismissAdmiral {
        country: String,
        admiral: u32,
    },
    RecruitGeneral {
        country: String,
    },
    RecruitOfficer {
        country: String,
        kind: crate::LeaderKind,
    },
    AppointCourtGeneral {
        country: String,
        heir: bool,
    },
    DismissOfficer {
        country: String,
        id: u32,
    },
    AssignGeneral {
        country: String,
        army_id: u32,
        general: Option<u32>,
    },
    StopArmy {
        country: String,
        army_id: u32,
    },
    RetreatArmy {
        country: String,
        army_id: u32,
    },
    MergeArmies {
        country: String,
        target: u32,
        sources: Vec<u32>,
    },
    SplitArmy {
        country: String,
        army_id: u32,
        count: usize,
    },
    ReorganizeArmy {
        country: String,
        source_id: u32,
        target_id: u32,
        right_indices: Vec<u32>,
    },
    DisbandArmy {
        country: String,
        army_id: u32,
    },
    OfferTributary {
        actor: String,
        target: String,
    },
    AskForTributary {
        actor: String,
        target: String,
    },
    BreakTributary {
        actor: String,
        target: String,
    },
    RespondTributary {
        actor: String,
        offer_id: u64,
        accept: bool,
    },
    DynasticAction {
        actor: String,
        target: String,
        action: DiplomaticAction,
    },
    DiplomaticMission {
        actor: String,
        target: String,
        action: DiplomaticAction,
    },
    SendScriptedAction {
        actor: String,
        target: String,
        id: String,
    },
    RespondDiplomaticOffer {
        actor: String,
        offer_id: u64,
        accept: bool,
    },
    ChangeRival {
        actor: String,
        current: String,
        next: String,
    },
    UpgradeSubject {
        actor: String,
        subject: String,
        id: String,
        revoke: bool,
    },
    OfferAlliance {
        actor: String,
        target: String,
    },
    BreakAlliance {
        actor: String,
        target: String,
    },
    RequestMilitaryAccess {
        actor: String,
        target: String,
    },
    CancelMilitaryAccess {
        actor: String,
        target: String,
    },
    SendImproveRelations {
        actor: String,
        target: String,
    },
    RecallDiplomat {
        actor: String,
        target: String,
    },
    DemandVassalization {
        actor: String,
        target: String,
    },
    ReleaseSubject {
        actor: String,
        target: String,
    },
    StartAnnexation {
        actor: String,
        target: String,
    },
    CancelAnnexation {
        actor: String,
        target: String,
    },
    SendInsult {
        actor: String,
        target: String,
    },
    SendScornfulInsult {
        actor: String,
        target: String,
    },
    DeclareWar {
        attacker: String,
        defender: String,
    },
    DeclareWarWithOptions {
        attacker: String,
        defender: String,
        cb: Option<crate::CasusBelli>,
        call_allies: Vec<String>,
    },
    DeclareWarQuoted {
        attacker: String,
        defender: String,
        cb: crate::CasusBelli,
        call_allies: Vec<String>,
        expected: DeclarationCost,
    },
    FabricateClaim {
        country: String,
        target: String,
        province: u32,
    },
    CallToArms {
        war_id: u32,
        caller: String,
        ally: String,
    },
    SetFortMothballed {
        country: String,
        province: u32,
        mothballed: bool,
    },
    SetMerchant {
        country: String,
        node: String,
        assignment: Option<crate::MerchantAssignment>,
    },
    SetArmyMaintenance {
        country: String,
        ratio_permille: u32,
    },
    TakeLoan {
        country: String,
    },
    RepayLoan {
        country: String,
        loan_id: u32,
    },
    DeclareBankruptcy {
        country: String,
    },
    JoinCoalition {
        country: String,
        target: String,
    },
    LeaveCoalition {
        country: String,
        target: String,
    },
    ConcludeRivalryPeace {
        proposer: String,
        war_id: u32,
        treaty: crate::rivalry::Treaty,
        date: GameDate,
    },
    ConcludeRevolutionPeace {
        proposer: String,
        target: String,
        war_id: u32,
        terms: Box<crate::query::OwnedPeaceTerms>,
        date: GameDate,
        cost_milli: i64,
    },
    ConcludeCovertPeace {
        proposer: String,
        expected: Box<crate::CovertPeaceOrder>,
    },
    DemandUnion {
        war_id: u32,
        proposer: String,
        target: String,
    },
    DemandMandate {
        war_id: u32,
        proposer: String,
        target: String,
    },
    DemandIndependence {
        proposer: String,
        target: String,
    },
    NegotiatePeace {
        war_id: u32,
        proposer: String,
        target: String,
        offer: bool,
        provinces: Vec<u32>,
        ducats_loans: u32,
        annul_alliances: Vec<String>,
        return_cores: Vec<(u32, String)>,
        #[serde(default)]
        special_terms: Vec<String>,
    },
    MakePeaceTreaty {
        proposer: String,
        target: String,
        provinces: Vec<u32>,
        ducats_loans: u32,
        annul_alliances: Vec<String>,
        return_cores: Vec<(u32, String)>,
    },
    MakePeaceWithDucats {
        proposer: String,
        target: String,
        provinces: Vec<u32>,
        ducats_loans: u32,
    },
    MakePeace {
        proposer: String,
        target: String,
        provinces: Vec<u32>,
    },
    RespondPeace {
        actor: String,
        offer_id: u64,
        accept: bool,
    },
    EnactGovernmentReform {
        country: String,
        reform_id: String,
        expected_government: Option<String>,
        /// 所选层此前的可空 ID；None 区分空槽与已占槽。
        expected_current: Option<String>,
        expected_cost_milli: Option<i64>,
    },
    UseGovernmentInteraction {
        country: String,
        mechanic_id: String,
        interaction_id: String,
        expected: InteractionExpectation,
    },
    ChangeChurchAspect {
        country: String,
        action: crate::AspectChange,
        revision: u64,
    },
    SetFervorFocus {
        country: String,
        focus_id: String,
        active: bool,
        expected: FervorExpectation,
    },
    StartParliamentDebate {
        country: String,
        issue_id: String,
        expected: crate::ParliamentIssueQuote,
    },
    ConcedeParliamentSeat {
        country: String,
        province: u32,
        bribe_id: String,
        expected: crate::ParliamentBribeQuote,
    },
    AssignParliamentSeat {
        country: String,
        province: u32,
        expected: crate::SeatExpectation,
    },
    /// 启用或取消本国一项国家政策；`expected` 必须与提交时重新计算的报价快照一致。
    SetPolicy {
        country: String,
        policy_id: String,
        active: bool,
        expected: crate::PolicyExpectation,
    },
    EnactCelestialReform {
        country: String,
        expected: crate::CelestialReformQuote,
    },
    HireAdvisor {
        country: String,
        expected: crate::AdvisorQuote,
    },
    DismissAdvisor {
        country: String,
        expected: crate::AdvisorQuote,
    },
    RemoveAdvisorCandidate {
        country: String,
        expected: crate::AdvisorQuote,
    },
    PromoteAdvisor {
        country: String,
        expected: crate::AdvisorQuote,
    },
    EnactCelestialDecree {
        country: String,
        expected: crate::CelestialDecreeQuote,
    },
    StrengthenGovernment {
        country: String,
        expected: crate::StrengthenGovernmentQuote,
    },
    /// Move the merchant assigned at `source` to the unoccupied `node`.
    ReassignMerchant {
        country: String,
        source: String,
        node: String,
        assignment: crate::MerchantAssignment,
    },
    CancelFleetMovement {
        country: String,
        fleet: u32,
        origin: u32,
    },
    ExpandAdministration {
        country: String,
        expected: crate::ExpandAdministrationQuote,
    },
    UpgradeGovernmentRank {
        country: String,
        expected: crate::GovernmentRankQuote,
    },
    BuildSpecialShip {
        country: String,
        province: u32,
        class: crate::SpecialShip,
    },
    CancelSpecialShip {
        country: String,
        province: u32,
        order_id: u32,
    },
    SetWarTaxes {
        country: String,
        active: bool,
        monthly_mil: i64,
    },
    AssignFleetPrivateer {
        country: String,
        fleet_id: u32,
        node_id: String,
    },
    ChangeInfrastructure {
        country: String,
        expected: crate::InfrastructureQuote,
    },
    CancelLanding {
        country: String,
        fleet: u32,
        army: u32,
        destination: u32,
    },
    AssaultFort {
        country: String,
        province: u32,
    },
    BuildFlagship {
        country: String,
        province: u32,
        kind: crate::ShipKind,
    },
    SetSendOfficers {
        actor: String,
        subject: String,
        enabled: bool,
    },
    SetNativePolicy {
        country: String,
        policy: crate::NativePolicy,
    },
    ScorchEarth {
        country: String,
        army_id: u32,
        province: u32,
    },
    BuildSupplyDepot {
        country: String,
        army_id: u32,
        province: u32,
    },
    RevokeImperialReform {
        country: String,
        reform_id: String,
    },
    SetSlackenRecruitment {
        country: String,
        enabled: bool,
    },
    StateAction {
        country: String,
        expected: crate::StateActionQuote,
    },
}

/// 交互报价锁定的支付快照；无付费动作必须显式声明 `None`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InteractionPaymentExpectation {
    None,
    Power {
        power_id: String,
        cost_milli: i64,
        balance_milli: i64,
        remainder_micro: i16,
    },
}

/// 属国收益只绑定本次交互。即使总发展度相等，换掉贡献国也必须重新报价。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubjectRewardExpectation {
    pub country: String,
    pub mechanic_id: String,
    pub interaction_id: String,
    pub contributors: Vec<String>,
    pub development: i64,
    pub reward: Option<SubjectReward>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubjectReward {
    pub ducats_milli: i64,
    pub manpower: i64,
}

/// 提交 `UseGovernmentInteraction` 时必传的报价快照，不绑定 UI 帧或全局 tick。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct InteractionExpectation {
    /// 当前政体 ID；无政体时使用显式空字符串。
    pub government_kind: String,
    /// 本国已成功提交的机制交互序号。
    pub serial: u64,
    pub payment: InteractionPaymentExpectation,
    /// 归一后的冷却令牌（显式 token 或动作 ID）。
    pub token: String,
    /// 尚未到期的绝对可用日期；已过期或未锁定时为 None。
    pub ready_on: Option<GameDate>,
    pub cooldown_years: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject_reward: Option<Box<SubjectRewardExpectation>>,
}

/// 提交 `SetFervorFocus` 时必传的报价快照；前两项必须与外层命令字段一致。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct FervorExpectation {
    pub focus_id: String,
    pub active: bool,
    pub religion: String,
    pub revision: u64,
    pub balance_micro: i64,
    pub cost_micro: i64,
    pub previously_active: bool,
}

impl Command {
    /// The authority still re-quotes the entire order after this seat check.
    pub fn administration_targets_visible(&self, mut visible: impl FnMut(u32) -> bool) -> bool {
        match self {
            Self::AssaultFort { province, .. } => visible(*province),
            Self::StateAction { expected, .. } => {
                expected.provinces.iter().all(|(id, _)| visible(*id))
            }
            Self::ChangeInfrastructure { expected, .. } => visible(expected.province),
            Self::CoreAll { expected, .. } | Self::UpgradeCore { expected, .. } => {
                expected.targets.iter().all(|p| visible(p.province))
            }
            Self::SetAreaStatus { expected, .. } => {
                expected.provinces.iter().all(|p| visible(p.id))
            }
            Self::AddTradeCompanyProvince { expected, .. }
            | Self::RemoveTradeCompanyProvince { expected, .. }
            | Self::AddTradeCompanyArea { expected, .. }
            | Self::RemoveTradeCompanyArea { expected, .. } => {
                expected
                    .provinces
                    .iter()
                    .chain(expected.excluded.keys())
                    .all(|&id| visible(id))
                    && match expected.target {
                        crate::CompanyTarget::Province(id) => visible(id),
                        crate::CompanyTarget::Area(_) => true,
                    }
            }
            _ => true,
        }
    }

    /// 返回实际发令国；命令目标和受益方不授予控制权。
    pub fn actor_country(&self) -> &str {
        match self {
            Self::SetNativePolicy { country, .. }
            | Self::SendColonist { country, .. }
            | Self::RecallColonist { country, .. }
            | Self::AbandonColony { country, .. }
            | Self::CompleteMission { country, .. }
            | Self::EnactDecision { country, .. }
            | Self::ResolveEventOption { country, .. }
            | Self::TriggerCustomGui { country, .. }
            | Self::SelectLandUnit { country, .. }
            | Self::SelectIdeaGroup { country, .. }
            | Self::AbandonIdeaGroup { country, .. }
            | Self::BuyIdea { country, .. }
            | Self::UnlockAgeAbility { country, .. }
            | Self::StartGoldenAge { country }
            | Self::EmbraceInstitution { country, .. }
            | Self::CapitalAction { country, .. }
            | Self::DevelopProvince { country, .. }
            | Self::AdvanceTechnology { country, .. }
            | Self::HarshTreatment { country, .. }
            | Self::AcceptRebelDemands { country, .. }
            | Self::ProvokeRevolt { country, .. }
            | Self::BoostStability { country }
            | Self::StartCultureConversion { country, .. }
            | Self::CancelCultureConversion { country, .. }
            | Self::StartConversion { country, .. }
            | Self::CancelConversion { country, .. }
            | Self::SetAutomaticMissionaries { country, .. }
            | Self::ExpandAdministration { country, .. }
            | Self::BuyTradeCompanyInvestment { country, .. }
            | Self::SetTradingPolicy { country, .. }
            | Self::ClaimDefenderOfFaith { country, .. }
            | Self::PietyAction { country, .. }
            | Self::StartSpyNetwork { country, .. }
            | Self::RecallSpyNetwork { country, .. }
            | Self::StartCounterespionage { country, .. }
            | Self::RecallCounterespionage { country, .. }
            | Self::CancelCovertOperation { country, .. }
            | Self::CovertOrder { country, .. }
            | Self::AddTradeCompanyProvince { country, .. }
            | Self::RemoveTradeCompanyProvince { country, .. }
            | Self::AddTradeCompanyArea { country, .. }
            | Self::RemoveTradeCompanyArea { country, .. }
            | Self::SetAreaStatus { country, .. }
            | Self::UpgradeCore { country, .. }
            | Self::CoreAll { country, .. }
            | Self::StartCoring { country, .. }
            | Self::CancelCoring { country, .. }
            | Self::ChangeAutonomy { country, .. }
            | Self::ChangeTradeCenter { country, .. }
            | Self::UpgradeGreatProject { country, .. }
            | Self::StartConstruction { country, .. }
            | Self::BuildSpecialShip { country, .. }
            | Self::SetWarTaxes { country, .. }
            | Self::ChangeInfrastructure { country, .. }
            | Self::StateAction { country, .. }
            | Self::CancelSpecialShip { country, .. }
            | Self::BuildShip { country, .. }
            | Self::CastImperialVote { country, .. }
            | Self::EnactImperialReform { country, .. }
            | Self::RevokeImperialReform { country, .. }
            | Self::JoinHre { country, .. }
            | Self::LeaveHre { country, .. }
            | Self::SetProvinceInHre { country, .. }
            | Self::AddAllProvincesToHre { country, .. }
            | Self::DismantleHre { country, .. }
            | Self::GrantElectorate { country, .. }
            | Self::RevokeElectorate { country, .. }
            | Self::GrantFreeCity { country, .. }
            | Self::RevokeFreeCity { country, .. }
            | Self::InvestPapalInfluence { country, .. }
            | Self::TriggerPapalAction { country, .. }
            | Self::BuyIndulgence { country, .. }
            | Self::PickGoldenBull { country, .. }
            | Self::ExcommunicateRuler { country, .. }
            | Self::LiftExcommunication { country, .. }
            | Self::CallCrusade { country, .. }
            | Self::DemoteCulture { country, .. }
            | Self::PromoteCulture { country, .. }
            | Self::CancelFleetMission { country, .. }
            | Self::AssignFleetPrivateer { country, .. }
            | Self::AssignFleetProtectTrade { country, .. }
            | Self::SelectEstateAgenda { country, .. }
            | Self::TriggerCrownLandInteraction { country, .. }
            | Self::RevokeEstatePrivilege { country, .. }
            | Self::GrantEstatePrivilege { country, .. }
            | Self::MoveFleet { country, .. }
            | Self::CancelFleetMovement { country, .. }
            | Self::RecruitFleetExplorer { country, .. }
            | Self::EmbarkArmy { country, .. }
            | Self::CancelLanding { country, .. }
            | Self::AssaultFort { country, .. }
            | Self::BuildFlagship { country, .. }
            | Self::LandArmy { country, .. }
            | Self::MergeFleets { country, .. }
            | Self::SplitFleet { country, .. }
            | Self::CancelConstruction { country, .. }
            | Self::Rivalry { country, .. }
            | Self::GreatPowerTakeOnDebt { country, .. }
            | Self::GreatPowerInfluenceNation { country, .. }
            | Self::GreatPowerBreakAlliance { country, .. }
            | Self::GreatPowerInterveneInWar { country, .. }
            | Self::EmbraceRevolution { country, .. }
            | Self::ClaimRevolutionTarget { country, .. }
            | Self::StrengthenRevolutionaryZeal { country, .. }
            | Self::SetSlackenRecruitment { country, .. }
            | Self::SetArmyDrill { country, .. }
            | Self::StartRecruitment { country, .. }
            | Self::CancelRecruitment { country, .. }
            | Self::MoveArmy { country, .. }
            | Self::AppendArmyWaypoint { country, .. }
            | Self::RecruitAdmiral { country, .. }
            | Self::AssignAdmiral { country, .. }
            | Self::DismissAdmiral { country, .. }
            | Self::RecruitGeneral { country, .. }
            | Self::RecruitOfficer { country, .. }
            | Self::AppointCourtGeneral { country, .. }
            | Self::DismissOfficer { country, .. }
            | Self::AssignGeneral { country, .. }
            | Self::HireMercenary { country, .. }
            | Self::StopArmy { country, .. }
            | Self::RetreatArmy { country, .. }
            | Self::MergeArmies { country, .. }
            | Self::SplitArmy { country, .. }
            | Self::ReorganizeArmy { country, .. }
            | Self::DisbandArmy { country, .. }
            | Self::FabricateClaim { country, .. }
            | Self::SetFortMothballed { country, .. }
            | Self::SetMerchant { country, .. }
            | Self::ReassignMerchant { country, .. }
            | Self::SetArmyMaintenance { country, .. }
            | Self::TakeLoan { country }
            | Self::RepayLoan { country, .. }
            | Self::DeclareBankruptcy { country }
            | Self::JoinCoalition { country, .. }
            | Self::LeaveCoalition { country, .. } => country,
            Self::OfferTributary { actor, .. }
            | Self::AskForTributary { actor, .. }
            | Self::BreakTributary { actor, .. }
            | Self::RespondTributary { actor, .. }
            | Self::ChangeRival { actor, .. }
            | Self::DiplomaticMission { actor, .. }
            | Self::SendScriptedAction { actor, .. }
            | Self::RespondDiplomaticOffer { actor, .. }
            | Self::SetSendOfficers { actor, .. }
            | Self::UpgradeSubject { actor, .. }
            | Self::RespondPeace { actor, .. }
            | Self::DynasticAction { actor, .. }
            | Self::OfferAlliance { actor, .. }
            | Self::BreakAlliance { actor, .. }
            | Self::RequestMilitaryAccess { actor, .. }
            | Self::CancelMilitaryAccess { actor, .. }
            | Self::SendImproveRelations { actor, .. }
            | Self::RecallDiplomat { actor, .. }
            | Self::DemandVassalization { actor, .. }
            | Self::ReleaseSubject { actor, .. }
            | Self::StartAnnexation { actor, .. }
            | Self::CancelAnnexation { actor, .. }
            | Self::SendInsult { actor, .. }
            | Self::SendScornfulInsult { actor, .. } => actor,
            Self::DeclareWar { attacker, .. }
            | Self::DeclareWarWithOptions { attacker, .. }
            | Self::DeclareWarQuoted { attacker, .. } => attacker,
            Self::CallToArms { caller, .. } => caller,
            Self::ConcludeRivalryPeace { proposer, .. }
            | Self::ConcludeRevolutionPeace { proposer, .. }
            | Self::ConcludeCovertPeace { proposer, .. }
            | Self::DemandUnion { proposer, .. }
            | Self::DemandMandate { proposer, .. }
            | Self::DemandIndependence { proposer, .. }
            | Self::NegotiatePeace { proposer, .. }
            | Self::MakePeaceTreaty { proposer, .. }
            | Self::MakePeaceWithDucats { proposer, .. }
            | Self::MakePeace { proposer, .. } => proposer,
            Self::EnactGovernmentReform { country, .. }
            | Self::UpgradeGovernmentRank { country, .. }
            | Self::UseGovernmentInteraction { country, .. }
            | Self::ChangeChurchAspect { country, .. }
            | Self::SetFervorFocus { country, .. }
            | Self::StartParliamentDebate { country, .. }
            | Self::ConcedeParliamentSeat { country, .. }
            | Self::AssignParliamentSeat { country, .. }
            | Self::EnactCelestialReform { country, .. }
            | Self::HireAdvisor { country, .. }
            | Self::DismissAdvisor { country, .. }
            | Self::RemoveAdvisorCandidate { country, .. }
            | Self::PromoteAdvisor { country, .. }
            | Self::EnactCelestialDecree { country, .. }
            | Self::StrengthenGovernment { country, .. }
            | Self::ScorchEarth { country, .. }
            | Self::BuildSupplyDepot { country, .. }
            | Self::SetPolicy { country, .. } => country,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandOutcome {
    Applied,
    IdeaGroupSelected {
        group: String,
    },
    IdeaBought {
        group: String,
        idea: String,
        branch: crate::MonarchPowerKind,
        paid: u32,
    },
    TechnologyAdvanced {
        branch: crate::MonarchPowerKind,
        level: u32,
        paid: u32,
    },
    FleetSplit {
        new_fleet_id: u32,
    },
    ArmySplit {
        new_army_id: u32,
    },
    ArmyReorganized {
        army_id: u32,
        left_army_id: u32,
        changed: bool,
    },
}

impl From<crate::great_powers::influence_debt::ActionError> for CommandError {
    fn from(error: crate::great_powers::influence_debt::ActionError) -> Self {
        Self::GreatPower(error)
    }
}
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CommandError {
    #[error("country identity changed, request a new quote")]
    IdentityChanged,
    #[error("rivalry.unavailable")]
    Rivalry,
    #[error("great_power.{0:?}")]
    GreatPower(crate::great_powers::influence_debt::ActionError),
    #[error(transparent)]
    Revolution(#[from] crate::revolution_types::RevolutionBlock),
    #[error(transparent)]
    Age(#[from] crate::AgeError),
    #[error(transparent)]
    Colony(#[from] crate::ColonyError),
    #[error("rebel faction action unavailable")]
    RebelAction,
    #[error(transparent)]
    Institution(#[from] crate::InstitutionError),
    #[error(transparent)]
    Script(#[from] crate::script::ScriptError),
    #[error(transparent)]
    Technology(#[from] crate::TechnologyError),
    #[error(transparent)]
    Idea(#[from] crate::IdeaError),
    #[error(transparent)]
    UnitSelection(#[from] crate::UnitSelectionError),
    #[error(transparent)]
    Naval(#[from] crate::NavalError),
    #[error(transparent)]
    Hre(#[from] crate::HreError),
    #[error(transparent)]
    Papacy(#[from] crate::PapacyError),
    #[error(transparent)]
    Estate(#[from] crate::EstateError),
    #[error("Command unavailable")]
    Unavailable,
    #[error(transparent)]
    Politics(#[from] PoliticsError),
    #[error(transparent)]
    Conversion(#[from] crate::ConversionError),
    #[error(transparent)]
    Culture(#[from] crate::CultureError),
    #[error(transparent)]
    Trade(#[from] crate::TradeError),
    #[error(transparent)]
    TradeCompany(#[from] crate::CompanyError),
    #[error(transparent)]
    TradingPolicy(#[from] crate::TradingPolicyError),
    #[error(transparent)]
    Espionage(#[from] crate::espionage::SpyError),
    #[error(transparent)]
    Defender(#[from] crate::religion::resources::DefenderOfFaithError),
    #[error(transparent)]
    Diplomacy(#[from] DiplomacyError),
    #[error("{0}")]
    Rival(&'static str),
    #[error(transparent)]
    SubjectUpgrade(#[from] crate::SubjectUpgradeError),
    #[error(transparent)]
    Construction(#[from] ConstructionError),
    #[error(transparent)]
    Recruitment(#[from] RecruitmentError),
    #[error(transparent)]
    Leader(#[from] crate::LeaderError),
    #[error(transparent)]
    Movement(#[from] MovementError),
    #[error(transparent)]
    Organization(#[from] ArmyOrganizationError),
    #[error(transparent)]
    War(#[from] WarError),
    #[error(transparent)]
    Peace(#[from] PeaceError),
    #[error(transparent)]
    Economy(#[from] EconomyError),
    #[error(transparent)]
    Government(#[from] crate::GovernmentError),
    #[error(transparent)]
    Faith(#[from] crate::FaithBlock),
    #[error(transparent)]
    Policy(#[from] crate::PolicyBlock),
    #[error(transparent)]
    Celestial(#[from] crate::CelestialBlock),
    #[error("war taxes unavailable or quote changed")]
    WarTaxes,
    #[error("infrastructure: {0}")]
    Infrastructure(&'static str),
    #[error("state action: {0}")]
    StateAction(&'static str),
}

impl From<crate::peace::TreatyError> for CommandError {
    fn from(error: crate::peace::TreatyError) -> Self {
        match error {
            crate::peace::TreatyError::Peace(error) => Self::Peace(error),
            crate::peace::TreatyError::NoDiplomat => Self::Diplomacy(DiplomacyError::NoDiplomat),
            error => Self::Diplomacy(DiplomacyError::Treaty(error)),
        }
    }
}

impl From<WarActionError> for CommandError {
    fn from(error: WarActionError) -> Self {
        match error {
            WarActionError::Declaration(error) => Self::War(error),
            error => Self::Diplomacy(DiplomacyError::WarAction(error)),
        }
    }
}

impl CommandError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::Colony(e) => e.error_code(),
            Self::RebelAction => "rebels.unavailable",
            Self::WarTaxes => "war_taxes.unavailable",
            Self::Script(error) => error.error_code(),
            Self::Idea(error) => error.error_code(),
            Self::Technology(error) => error.error_code(),
            Self::UnitSelection(error) => error.error_code(),
            Self::Naval(error) => error.error_code(),
            Self::Hre(e) => e.error_code(),
            Self::Papacy(e) => e.error_code(),
            Self::Estate(error) => error.error_code(),
            Self::Unavailable => "command.unavailable",
            Self::Diplomacy(error) => error.error_code(),
            Self::Rival(key) => key,
            Self::SubjectUpgrade(error) => error.error_code(),
            Self::Age(e) => e.error_code(),
            Self::Institution(e) => e.error_code(),
            Self::Politics(error) => error.error_code(),
            Self::Conversion(error) => error.error_code(),
            Self::Culture(error) => error.error_code(),
            Self::Trade(error) => error.error_code(),
            Self::TradingPolicy(_) => "trade.policy",
            Self::Espionage(crate::espionage::SpyError::Stale) => "espionage.stale",
            Self::Espionage(_) => "espionage.unavailable",
            Self::Defender(_) => "faith.defender",
            Self::TradeCompany(_) => "trade.company",
            Self::Infrastructure(code) | Self::StateAction(code) => code,
            Self::Construction(error) => error.error_code(),
            Self::IdentityChanged => "country.identity_changed",
            Self::Rivalry => "rivalry.unavailable",
            Self::GreatPower(_) => "great_power.unavailable",
            Self::Revolution(_) => "revolution.unavailable",
            Self::Recruitment(error) => error.error_code(),
            Self::Leader(error) => error.error_code(),
            Self::Movement(error) => error.error_code(),
            Self::Organization(error) => error.error_code(),
            Self::War(error) => error.error_code(),
            Self::Peace(error) => error.error_code(),
            Self::Economy(error) => error.error_code(),
            Self::Government(error) => error.error_code(),
            Self::Faith(error) => error.error_code(),
            Self::Policy(error) => error.error_code(),
            Self::Celestial(error) => error.error_code(),
        }
    }
}

impl World {
    pub fn execute(
        &mut self,
        command: Command,
        date: GameDate,
    ) -> Result<CommandOutcome, CommandError> {
        self.execute_with_events(command, date, None)
    }

    pub fn execute_with_events(
        &mut self,
        command: Command,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) -> Result<CommandOutcome, CommandError> {
        self.execute_with_seats(command, date, sink, None)
    }
    pub(crate) fn execute_with_seats(
        &mut self,
        command: Command,
        date: GameDate,
        sink: Option<&mut EventSink>,
        humans: Option<&[&str]>,
    ) -> Result<CommandOutcome, CommandError> {
        self.execute_in_batch(command, date, sink, humans, None)
    }

    pub(crate) fn execute_in_batch(
        &mut self,
        command: Command,
        date: GameDate,
        sink: Option<&mut EventSink>,
        humans: Option<&[&str]>,
        ledger: Option<&mut crate::world::TradeLedger>,
    ) -> Result<CommandOutcome, CommandError> {
        self.execute_order(command, date, sink, humans, ledger, &[])
    }

    pub(crate) fn execute_order(
        &mut self,
        command: Command,
        date: GameDate,
        sink: Option<&mut EventSink>,
        humans: Option<&[&str]>,
        ledger: Option<&mut crate::world::TradeLedger>,
        players: &[&str],
    ) -> Result<CommandOutcome, CommandError> {
        let previous = self.change_log().revision;
        let mut ledger = ledger;
        let local = match &command {
            Command::StateAction { expected, .. } => {
                Some(expected.provinces.iter().map(|(id, _)| *id).collect())
            }
            Command::ChangeInfrastructure { expected, .. } => Some(vec![expected.province]),
            Command::DevelopProvince { province, .. }
            | Command::ChangeAutonomy { province, .. } => Some(vec![*province]),
            Command::SetAreaStatus { country, expected } => {
                let hooks = &self.trade_company_rules().hooks;
                if expected.provinces.iter().any(|p| p.leaves_trade_company)
                    && (!hooks.removed.is_empty() || !hooks.dissolved.is_empty())
                {
                    Some(self.owned_land_provinces(country).collect())
                } else {
                    Some(expected.provinces.iter().map(|p| p.id).collect())
                }
            }
            Command::EmbraceInstitution { country, .. } => {
                Some(self.owned_land_provinces(country).collect())
            }
            _ => None,
        };
        let outcome =
            self.apply_command(command, date, sink, humans, ledger.as_deref_mut(), players);
        if outcome.is_ok()
            && let Some(ids) = local
        {
            self.reconcile_company_provinces(&ids, date);
            if let Some(ledger) = ledger {
                ledger.land_committed(self, previous, &ids);
            }
        }
        if outcome.is_ok() {
            self.reconcile_landless_spies(date);
        }
        self.refresh_player_visibility();
        outcome
    }

    fn confirm_covert(
        &mut self,
        country: &str,
        expected: crate::espionage::CovertConfirmation,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) -> Result<(), CommandError> {
        let order = self.quote_covert(
            country,
            &expected.target,
            expected.kind.clone(),
            expected.selection.clone(),
            date,
        )?;
        if order.confirmation() != expected {
            return Err(crate::espionage::SpyError::Stale.into());
        }
        self.execute_covert(country, &order, date, sink)?;
        Ok(())
    }
    fn apply_command(
        &mut self,
        command: Command,
        date: GameDate,
        sink: Option<&mut EventSink>,
        humans: Option<&[&str]>,
        ledger: Option<&mut crate::world::TradeLedger>,
        players: &[&str],
    ) -> Result<CommandOutcome, CommandError> {
        use crate::DirtyDomains as D;
        match command {
            Command::ScorchEarth {
                country,
                army_id,
                province,
            } => {
                self.apply_land_order(&country, army_id, province, date, false)?;
                Ok(CommandOutcome::Applied)
            }
            Command::BuildSupplyDepot {
                country,
                army_id,
                province,
            } => {
                self.apply_land_order(&country, army_id, province, date, true)?;
                Ok(CommandOutcome::Applied)
            }
            Command::EnactCelestialReform { country, expected } => {
                self.enact_celestial_reform(&country, expected, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::HireAdvisor { country, expected } => {
                self.change_advisor(&country, date, expected, true)?;
                Ok(CommandOutcome::Applied)
            }
            Command::DismissAdvisor { country, expected } => {
                self.change_advisor(&country, date, expected, false)?;
                Ok(CommandOutcome::Applied)
            }
            Command::RemoveAdvisorCandidate { country, expected } => {
                self.remove_advisor_candidate(&country, date, expected)?;
                Ok(CommandOutcome::Applied)
            }
            Command::PromoteAdvisor { country, expected } => {
                self.promote_advisor(&country, date, expected)?;
                Ok(CommandOutcome::Applied)
            }
            Command::EnactCelestialDecree { country, expected } => {
                self.enact_celestial_decree(&country, expected, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::Rivalry { country, expected } => {
                let target = expected.target.tag.clone();
                self.apply_rivalry(&country, expected, date)?;
                emit(sink, date, || EventKind::RivalryChanged {
                    actor: country,
                    target,
                });
                Ok(CommandOutcome::Applied)
            }
            Command::GreatPowerTakeOnDebt { country, expected } => {
                if country != expected.mission.actor.tag {
                    return Err(
                        crate::great_powers::influence_debt::ActionError::InvalidCountry.into(),
                    );
                }
                self.pay_power_debt(&expected, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::GreatPowerInfluenceNation { country, expected } => {
                if country != expected.mission.actor.tag {
                    return Err(
                        crate::great_powers::influence_debt::ActionError::InvalidCountry.into(),
                    );
                }
                self.pay_power_influence(&expected, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::GreatPowerBreakAlliance { country, expected } => {
                if country != expected.mission.actor.tag {
                    return Err(
                        crate::great_powers::influence_debt::ActionError::InvalidCountry.into(),
                    );
                }
                self.demand_break(&expected, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::GreatPowerInterveneInWar { country, expected } => {
                if country != expected.mission.actor.tag {
                    return Err(
                        crate::great_powers::influence_debt::ActionError::InvalidCountry.into(),
                    );
                }
                self.intervene_in_war(&expected, date)?;
                Ok(CommandOutcome::Applied)
            }

            Command::SetSlackenRecruitment { country, enabled } => {
                self.set_slacken_recruitment(&country, enabled)?;
                Ok(CommandOutcome::Applied)
            }
            Command::SetArmyDrill {
                country,
                army_id,
                enabled,
                expected,
            } => {
                self.set_army_drill(&country, army_id, enabled, expected, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::EmbraceRevolution { country, expected } => {
                self.apply_revolution_action(&country, date, expected, false)?;
                Ok(CommandOutcome::Applied)
            }
            Command::ClaimRevolutionTarget { country, expected } => {
                self.apply_revolution_action(&country, date, expected, true)?;
                Ok(CommandOutcome::Applied)
            }
            Command::StrengthenRevolutionaryZeal { country, expected } => {
                if !self.uses_revolutionary_zeal(&country) {
                    return Err(crate::revolution_types::RevolutionBlock::Unavailable.into());
                }
                self.strengthen_government(&country, expected, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::StrengthenGovernment { country, expected } => {
                self.strengthen_government(&country, expected, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::SetNativePolicy { country, policy } => {
                self.set_native_policy(&country, policy)?;
                Ok(CommandOutcome::Applied)
            }
            Command::SendColonist { country, province } => {
                self.send_colonist(country, province, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::RecallColonist { country, province } => {
                self.recall_colonist(&country, province, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::AbandonColony { country, province } => {
                self.abandon_colony(&country, province, date)?;
                let _ = self.reconcile_policies_with_events(
                    &country,
                    date,
                    crate::PolicyChangeReason::Ineligible,
                    humans,
                    sink,
                );
                Ok(CommandOutcome::Applied)
            }
            Command::CompleteMission { .. }
            | Command::EnactDecision { .. }
            | Command::ResolveEventOption { .. }
            | Command::TriggerCustomGui { .. }
            | Command::EnactGovernmentReform { .. }
            | Command::UpgradeGovernmentRank { .. }
            | Command::UseGovernmentInteraction { .. }
            | Command::ChangeChurchAspect { .. }
            | Command::SetFervorFocus { .. }
            | Command::StartParliamentDebate { .. }
            | Command::ConcedeParliamentSeat { .. }
            | Command::AssignParliamentSeat { .. }
            | Command::SetPolicy { .. } => Ok(self.script_command(command, date, humans, sink)?),
            Command::SelectLandUnit {
                country,
                kind,
                unit,
            } => {
                self.select_land_unit(&country, kind, &unit)?;
                Ok(CommandOutcome::Applied)
            }
            Command::SelectIdeaGroup { country, group } => {
                self.select_idea_group(&country, group.clone())?;
                self.change_log.country(D::MODIFIERS, &country);
                let _ = self.reconcile_policies_with_events(
                    &country,
                    date,
                    crate::PolicyChangeReason::Ineligible,
                    humans,
                    sink,
                );
                Ok(CommandOutcome::IdeaGroupSelected { group })
            }
            Command::AbandonIdeaGroup { country, expected } => {
                let (quote, after, mut events) =
                    self.plan_abandon_idea_group(&country, &expected.group, date, humans)?;
                if quote != *expected {
                    return Err(crate::IdeaError::AbandonChanged.into());
                }
                *self = after;
                if let Some(sink) = sink {
                    for event in events.drain() {
                        sink.push(event.date, event.kind);
                    }
                }
                self.change_log.country(
                    D::MODIFIERS | D::POLICIES | D::MONARCH_PWR | D::MILITARY,
                    &country,
                );
                Ok(CommandOutcome::Applied)
            }
            Command::BuyIdea {
                country,
                group,
                idea,
                quoted_cost,
            } => {
                let quote = self.buy_idea(&country, &group, &idea, quoted_cost)?;
                self.change_log
                    .country(D::MODIFIERS | D::MONARCH_PWR | D::MILITARY, &country);
                let _ = self.reconcile_policies_with_events(
                    &country,
                    date,
                    crate::PolicyChangeReason::Ineligible,
                    humans,
                    sink,
                );
                Ok(CommandOutcome::IdeaBought {
                    group,
                    idea,
                    branch: quote.branch,
                    paid: quote.cost,
                })
            }
            Command::UnlockAgeAbility {
                country,
                ability_id,
            } => {
                self.unlock_age_ability(&country, &ability_id, date, humans, sink)?;
                Ok(CommandOutcome::Applied)
            }
            Command::StartGoldenAge { country } => {
                self.start_golden_age(&country, date, sink)?;
                Ok(CommandOutcome::Applied)
            }
            Command::EmbraceInstitution {
                country,
                institution,
            } => {
                self.embrace_institution(&country, institution, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::CapitalAction {
                country,
                province,
                action,
                quoted_cost,
            } => {
                self.apply_capital_action(&country, province, action, quoted_cost)?;
                Ok(CommandOutcome::Applied)
            }
            Command::StateAction { country, expected } => {
                self.perform_state_action(&country, expected, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::ChangeInfrastructure { country, expected } => {
                self.change_infrastructure(&country, expected)?;
                Ok(CommandOutcome::Applied)
            }
            Command::DevelopProvince {
                country,
                province,
                kind,
            } => {
                self.develop_province(&country, province, kind, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::AdvanceTechnology {
                country,
                branch,
                level,
                quoted_cost,
            } => {
                self.advance_technology(&country, branch, level, quoted_cost, date)?;
                let mut domains = D::MONARCH_PWR | D::MODIFIERS;
                if branch == crate::MonarchPowerKind::Mil {
                    domains = domains | D::MILITARY;
                }
                self.change_log.country(domains, &country);
                Ok(CommandOutcome::TechnologyAdvanced {
                    branch,
                    level,
                    paid: quoted_cost,
                })
            }
            Command::HarshTreatment {
                country,
                faction_id,
            } => {
                self.harsh_treatment(&country, faction_id, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::AcceptRebelDemands {
                country,
                faction_id,
            } => {
                self.accept_rebel_demands(&country, faction_id, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::ProvokeRevolt {
                country,
                faction_id,
            } => {
                self.provoke_revolt(&country, faction_id, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::BoostStability { country } => {
                self.boost_stability(&country)?;
                self.change_log
                    .country(D::MONARCH_PWR | D::TREASURY | D::MODIFIERS, &country);
                emit(sink, date, || {
                    let to = self.country(&country).unwrap().stability;
                    EventKind::StabilityChanged {
                        country,
                        from: to - 1,
                        to,
                    }
                });
                Ok(CommandOutcome::Applied)
            }
            Command::StartCultureConversion { country, province } => {
                self.start_culture_conversion(&country, province, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::CancelCultureConversion { country, province } => {
                self.cancel_culture_conversion(&country, province, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::StartConversion { country, province } => {
                self.start_conversion(&country, province, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::CancelConversion { country, province } => {
                self.cancel_conversion(&country, province, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::SetWarTaxes {
                country,
                active,
                monthly_mil,
            } => {
                self.set_war_taxes(&country, active, monthly_mil)?;
                Ok(CommandOutcome::Applied)
            }
            Command::SetAutomaticMissionaries { country, count } => {
                self.set_automatic_missionaries(&country, count, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::ExpandAdministration { country, expected } => {
                self.expand_administration(&country, expected, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::BuyTradeCompanyInvestment { country, expected } => {
                self.buy_company_investment(&country, &expected, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::SetTradingPolicy { country, expected } => {
                if self.trading_policy_quote(&country, &expected.node, &expected.policy, date)?
                    != expected
                {
                    return Err(CommandError::Unavailable);
                }
                self.set_trading_policy(
                    &country,
                    &expected.node,
                    &expected.policy,
                    date,
                    humans.is_none_or(|h| h.contains(&country.as_str())),
                )?;
                Ok(CommandOutcome::Applied)
            }
            Command::ClaimDefenderOfFaith { country, expected } => {
                if date != expected {
                    return Err(CommandError::Unavailable);
                }
                self.claim_defender_of_faith(&country, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::PietyAction {
                country,
                legalism,
                expected,
                revision,
            } => {
                if date != expected
                    || self
                        .faith_resources(&country)
                        .is_none_or(|s| s.revision() != revision)
                {
                    return Err(CommandError::Unavailable);
                }
                self.apply_piety_action(&country, legalism, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::StartSpyNetwork { country, expected } => {
                if expected.kind != crate::espionage::CovertKind::StartNetwork {
                    return Err(CommandError::Unavailable);
                }
                self.confirm_covert(&country, expected, date, sink)?;
                Ok(CommandOutcome::Applied)
            }
            Command::RecallSpyNetwork { country, expected } => {
                if expected.kind != crate::espionage::CovertKind::RecallNetwork {
                    return Err(CommandError::Unavailable);
                }
                self.confirm_covert(&country, expected, date, sink)?;
                Ok(CommandOutcome::Applied)
            }
            Command::StartCounterespionage { country, expected } => {
                if expected.kind != crate::espionage::CovertKind::StartCounterespionage {
                    return Err(CommandError::Unavailable);
                }
                self.confirm_covert(&country, expected, date, sink)?;
                Ok(CommandOutcome::Applied)
            }
            Command::RecallCounterespionage { country, expected } => {
                if expected.kind != crate::espionage::CovertKind::RecallCounterespionage {
                    return Err(CommandError::Unavailable);
                }
                self.confirm_covert(&country, expected, date, sink)?;
                Ok(CommandOutcome::Applied)
            }
            Command::CancelCovertOperation { country, expected } => {
                if expected.kind != crate::espionage::CovertKind::Cancel {
                    return Err(CommandError::Unavailable);
                }
                self.confirm_covert(&country, expected, date, sink)?;
                Ok(CommandOutcome::Applied)
            }
            Command::CovertOrder { country, expected } => {
                self.confirm_covert(&country, expected, date, sink)?;
                Ok(CommandOutcome::Applied)
            }
            Command::AddTradeCompanyProvince { country, expected } => {
                self.commit_trade_company(&country, expected, (true, false), date, sink, ledger)?;
                Ok(CommandOutcome::Applied)
            }
            Command::RemoveTradeCompanyProvince { country, expected } => {
                self.commit_trade_company(&country, expected, (false, false), date, sink, ledger)?;
                Ok(CommandOutcome::Applied)
            }
            Command::AddTradeCompanyArea { country, expected } => {
                self.commit_trade_company(&country, expected, (true, true), date, sink, ledger)?;
                Ok(CommandOutcome::Applied)
            }
            Command::RemoveTradeCompanyArea { country, expected } => {
                self.commit_trade_company(&country, expected, (false, true), date, sink, ledger)?;
                Ok(CommandOutcome::Applied)
            }
            Command::SetAreaStatus { country, expected } => {
                self.set_area_status(&country, expected, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::UpgradeCore { country, expected } => {
                self.confirm_cores(&country, expected, date, true)?;
                Ok(CommandOutcome::Applied)
            }
            Command::CoreAll { country, expected } => {
                self.confirm_cores(&country, expected, date, false)?;
                Ok(CommandOutcome::Applied)
            }
            Command::StartCoring { country, province } => {
                self.start_coring(&country, province, date)?;
                self.change_log.province(
                    D::MONARCH_PWR | D::PROVINCE_ECO,
                    province,
                    Some(&country),
                );
                Ok(CommandOutcome::Applied)
            }
            Command::CancelCoring { country, province } => {
                self.cancel_coring(&country, province, date)?;
                self.change_log.province(
                    D::MONARCH_PWR | D::PROVINCE_ECO,
                    province,
                    Some(&country),
                );
                Ok(CommandOutcome::Applied)
            }
            Command::ChangeAutonomy {
                country,
                province,
                action,
            } => {
                self.change_autonomy(&country, province, action, date)?;
                self.change_log.province(
                    D::PROVINCE_ECO | D::MANPOWER | D::TREASURY | D::MODIFIERS,
                    province,
                    Some(&country),
                );
                Ok(CommandOutcome::Applied)
            }
            Command::ChangeTradeCenter {
                country,
                province,
                upgrade,
            } => {
                self.change_trade_center(&country, province, upgrade, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::UpgradeGreatProject {
                country,
                province,
                project,
            } => {
                self.upgrade_great_project(&country, province, &project, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::StartConstruction {
                country,
                province,
                building,
            } => {
                self.start_construction(&country, province, &building, date)?;
                self.change_log
                    .province(D::CONSTRUCTION | D::TREASURY, province, Some(&country));
                Ok(CommandOutcome::Applied)
            }
            Command::CancelSpecialShip {
                country,
                province,
                order_id,
            } => {
                self.cancel_special_ship(&country, province, order_id, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::BuildSpecialShip {
                country,
                province,
                class,
            } => {
                self.start_special_ship(&country, province, class, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::BuildShip {
                country,
                province,
                kind,
            } => {
                self.start_ship(&country, province, kind, date)?;
                Ok(CommandOutcome::Applied)
            }
            cmd @ (Command::CastImperialVote { .. }
            | Command::EnactImperialReform { .. }
            | Command::RevokeImperialReform { .. }
            | Command::JoinHre { .. }
            | Command::LeaveHre { .. }
            | Command::SetProvinceInHre { .. }
            | Command::AddAllProvincesToHre { .. }
            | Command::DismantleHre { .. }
            | Command::GrantElectorate { .. }
            | Command::RevokeElectorate { .. }
            | Command::GrantFreeCity { .. }
            | Command::RevokeFreeCity { .. }) => {
                self.imperial_order(cmd, date, humans, sink)?;
                Ok(CommandOutcome::Applied)
            }
            cmd @ (Command::InvestPapalInfluence { .. }
            | Command::TriggerPapalAction { .. }
            | Command::BuyIndulgence { .. }
            | Command::PickGoldenBull { .. }
            | Command::ExcommunicateRuler { .. }
            | Command::LiftExcommunication { .. }
            | Command::CallCrusade { .. }) => {
                self.papal_order(cmd, date, humans, sink)?;
                Ok(CommandOutcome::Applied)
            }
            Command::DemoteCulture { country, culture } => {
                self.change_culture_rank(&country, &culture, false, date)?;
                emit(sink, date, || EventKind::CultureDemoted {
                    country,
                    culture,
                });
                Ok(CommandOutcome::Applied)
            }
            Command::PromoteCulture { country, culture } => {
                self.change_culture_rank(&country, &culture, true, date)?;
                emit(sink, date, || EventKind::CulturePromoted {
                    country,
                    culture,
                });
                Ok(CommandOutcome::Applied)
            }
            Command::CancelFleetMission { country, fleet_id } => {
                self.set_trade_mission(&country, fleet_id, None, date)?;
                emit(sink, date, || EventKind::FleetMissionChanged {
                    country,
                    fleet_id,
                    node_id: None,
                });
                Ok(CommandOutcome::Applied)
            }
            Command::AssignFleetPrivateer {
                country,
                fleet_id,
                node_id,
            } => {
                self.set_trade_mission(
                    &country,
                    fleet_id,
                    Some(crate::FleetMission::Privateer {
                        node_id: node_id.clone(),
                    }),
                    date,
                )?;
                emit(sink, date, || EventKind::FleetMissionChanged {
                    country,
                    fleet_id,
                    node_id: Some(node_id),
                });
                Ok(CommandOutcome::Applied)
            }
            Command::AssignFleetProtectTrade {
                country,
                fleet_id,
                node_id,
            } => {
                self.set_trade_mission(
                    &country,
                    fleet_id,
                    Some(crate::FleetMission::ProtectTrade {
                        node_id: node_id.clone(),
                    }),
                    date,
                )?;
                emit(sink, date, || EventKind::FleetMissionChanged {
                    country,
                    fleet_id,
                    node_id: Some(node_id),
                });
                Ok(CommandOutcome::Applied)
            }
            cmd @ (Command::SelectEstateAgenda { .. }
            | Command::TriggerCrownLandInteraction { .. }
            | Command::RevokeEstatePrivilege { .. }
            | Command::GrantEstatePrivilege { .. }) => {
                self.estate_command(cmd, date, humans, sink, ledger)?;
                Ok(CommandOutcome::Applied)
            }
            Command::MoveFleet {
                country,
                fleet,
                destination,
            } => {
                self.move_fleet(&country, fleet, destination, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::CancelFleetMovement {
                country,
                fleet,
                origin,
            } => {
                self.cancel_fleet_movement(&country, fleet, origin, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::EmbarkArmy {
                country,
                fleet,
                army,
            } => {
                self.embark_army(&country, fleet, army)?;
                Ok(CommandOutcome::Applied)
            }
            Command::CancelLanding {
                country,
                fleet,
                army,
                destination,
            } => {
                self.cancel_landing(&country, fleet, army, destination)?;
                Ok(CommandOutcome::Applied)
            }
            Command::AssaultFort { country, province } => {
                self.start_assault(&country, province)?;
                Ok(CommandOutcome::Applied)
            }
            Command::BuildFlagship {
                country,
                province,
                kind,
            } => {
                self.start_flagship(&country, province, kind, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::LandArmy {
                country,
                fleet,
                army,
                destination,
            } => {
                self.land_army(&country, fleet, army, destination, date, sink)?;
                Ok(CommandOutcome::Applied)
            }
            Command::MergeFleets {
                country,
                fleet,
                other,
            } => {
                self.merge_fleets(&country, fleet, other)?;
                Ok(CommandOutcome::Applied)
            }
            Command::SplitFleet {
                country,
                fleet,
                ships,
            } => {
                let new_fleet_id = self.split_fleet(&country, fleet, ships)?;
                Ok(CommandOutcome::FleetSplit { new_fleet_id })
            }
            Command::CancelConstruction {
                country,
                province,
                building,
                order_id,
                expected_refund,
            } => {
                self.cancel_construction(
                    &country,
                    province,
                    &building,
                    order_id,
                    expected_refund,
                    date,
                )?;
                self.change_log
                    .province(D::CONSTRUCTION | D::TREASURY, province, Some(&country));
                Ok(CommandOutcome::Applied)
            }
            Command::StartRecruitment {
                country,
                class,
                expected,
                province,
                kind,
            } => {
                let q = self.quote_regiment(&country, province, kind, class, date)?;
                if expected.as_deref().is_some_and(|e| e != &q)
                    || (class != Default::default() && expected.is_none())
                {
                    return Err(RecruitmentError::StaleQuote.into());
                }
                self.start_quoted_regiment(&country, &q, date)?;
                self.change_log.province(
                    D::MILITARY | D::TREASURY | D::MANPOWER,
                    province,
                    Some(&country),
                );
                Ok(CommandOutcome::Applied)
            }
            Command::CancelRecruitment {
                country,
                class,
                province,
                order_id,
            } => {
                let order_id = u32::try_from(order_id)
                    .map_err(|_| CommandError::Recruitment(RecruitmentError::UnknownOrder))?;
                if !self
                    .recruitment_queue(province)
                    .iter()
                    .any(|o| o.id() == order_id && o.class == class)
                {
                    return Err(RecruitmentError::UnknownOrder.into());
                }
                self.cancel_recruitment(&country, province, order_id, date)?;
                self.change_log.province(
                    D::MILITARY | D::TREASURY | D::MANPOWER,
                    province,
                    Some(&country),
                );
                Ok(CommandOutcome::Applied)
            }
            Command::MoveArmy {
                country,
                army_id,
                destination,
            } => {
                self.move_army(&country, army_id, destination, date)?;
                self.change_log.army(D::MILITARY, army_id, &country);
                Ok(CommandOutcome::Applied)
            }
            Command::AppendArmyWaypoint {
                country,
                army_id,
                destination,
            } => {
                self.append_army_waypoint(&country, army_id, destination, date)?;
                self.change_log.army(D::MILITARY, army_id, &country);
                Ok(CommandOutcome::Applied)
            }
            Command::RecruitFleetExplorer { country, fleet } => {
                self.recruit_fleet_explorer(&country, fleet)?;
                Ok(CommandOutcome::Applied)
            }
            Command::RecruitAdmiral { country } => {
                self.recruit_leader(&country, true, date)?;
                emit(sink, date, || EventKind::ForcesChanged { country });
                Ok(CommandOutcome::Applied)
            }
            Command::AssignAdmiral {
                country,
                fleet: fleet_id,
                admiral,
            } => {
                self.assign_admiral(&country, fleet_id, admiral)?;
                emit(sink, date, || EventKind::ForcesChanged { country });
                Ok(CommandOutcome::Applied)
            }
            Command::DismissAdmiral { country, admiral } => {
                self.dismiss_admiral(&country, admiral)?;
                emit(sink, date, || EventKind::ForcesChanged { country });
                Ok(CommandOutcome::Applied)
            }
            Command::RecruitGeneral { country } => {
                self.recruit_leader(&country, false, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::HireMercenary { country, expected } => {
                self.hire_mercenary(&country, &expected, date)?;
                emit(sink, date, || EventKind::ForcesChanged { country });
                Ok(CommandOutcome::Applied)
            }
            Command::RecruitOfficer { country, kind } => {
                self.recruit_officer(&country, kind, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::AppointCourtGeneral { country, heir } => {
                self.appoint_court_general(&country, heir, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::DismissOfficer { country, id } => {
                self.dismiss_officer(&country, id)?;
                Ok(CommandOutcome::Applied)
            }
            Command::AssignGeneral {
                country,
                army_id,
                general,
            } => {
                if self.is_mercenary_army(army_id)
                    || general.is_some_and(|g| self.is_mercenary_general(g))
                {
                    return Err(crate::LeaderError::Unavailable.into());
                }
                self.assign_general(&country, army_id, general)?;
                emit(sink, date, || EventKind::ForcesChanged { country });
                Ok(CommandOutcome::Applied)
            }
            Command::StopArmy { country, army_id } => {
                self.stop_army(&country, army_id)?;
                self.change_log.army(D::MILITARY, army_id, &country);
                Ok(CommandOutcome::Applied)
            }
            Command::RetreatArmy { country, army_id } => {
                self.retreat_from_battle(&country, army_id, date)?;
                self.change_log.army(D::MILITARY, army_id, &country);
                Ok(CommandOutcome::Applied)
            }
            Command::MergeArmies {
                country,
                target,
                sources,
            } => {
                self.merge_armies(&country, target, &sources)?;
                self.change_log.army(D::MILITARY, target, &country);
                self.change_log.armies.extend(sources);
                Ok(CommandOutcome::Applied)
            }
            Command::SplitArmy {
                country,
                army_id,
                count,
            } => {
                let new_army_id = self.split_army(&country, army_id, count)?;
                self.change_log.army(D::MILITARY, army_id, &country);
                self.change_log.armies.insert(new_army_id);
                Ok(CommandOutcome::ArmySplit { new_army_id })
            }
            Command::ReorganizeArmy {
                country,
                source_id,
                target_id,
                right_indices,
            } => {
                let (left_army_id, army_id, changed) =
                    self.reorganize_army(&country, source_id, target_id, &right_indices)?;
                if changed {
                    self.change_log.army(D::MILITARY, source_id, &country);
                    self.change_log
                        .armies
                        .insert(if target_id == 0 { army_id } else { target_id });
                }
                Ok(CommandOutcome::ArmyReorganized {
                    army_id,
                    left_army_id,
                    changed,
                })
            }
            Command::DisbandArmy { country, army_id } => {
                let company = self.is_mercenary_army(army_id);
                self.disband_army(&country, army_id)?;
                if company {
                    emit(sink, date, || EventKind::ForcesChanged {
                        country: country.clone(),
                    });
                }
                self.change_log
                    .army(D::MILITARY | D::TREASURY, army_id, &country);
                Ok(CommandOutcome::Applied)
            }
            Command::DiplomaticMission {
                actor,
                target,
                action,
            } => {
                self.issue_diplomatic_action(
                    (&actor, &target),
                    action,
                    date,
                    humans,
                    players,
                    sink,
                )?;
                Ok(CommandOutcome::Applied)
            }
            Command::SendScriptedAction { actor, target, id } => {
                self.issue_scripted_action((&actor, &target), &id, date, humans, players, sink)?;
                Ok(CommandOutcome::Applied)
            }
            Command::RespondDiplomaticOffer {
                actor,
                offer_id,
                accept,
            } => {
                self.respond_diplomatic_offer(&actor, offer_id, accept, date, humans, sink)?;
                Ok(CommandOutcome::Applied)
            }
            Command::OfferTributary { actor, target } => {
                self.issue_diplomatic_action(
                    (&actor, &target),
                    DiplomaticAction::OfferTributary,
                    date,
                    humans,
                    players,
                    sink,
                )?;
                Ok(CommandOutcome::Applied)
            }
            Command::AskForTributary { actor, target } => {
                self.issue_diplomatic_action(
                    (&actor, &target),
                    DiplomaticAction::AskForTributary,
                    date,
                    humans,
                    players,
                    sink,
                )?;
                Ok(CommandOutcome::Applied)
            }
            Command::BreakTributary { actor, target } => {
                self.issue_diplomatic_action(
                    (&actor, &target),
                    DiplomaticAction::BreakTributary,
                    date,
                    humans,
                    players,
                    sink,
                )?;
                Ok(CommandOutcome::Applied)
            }
            Command::RespondTributary {
                actor,
                offer_id,
                accept,
            } => {
                self.respond_tributary(&actor, offer_id, accept, date, humans, sink)?;
                if accept {
                    self.prune_invalid_rivals();
                }
                Ok(CommandOutcome::Applied)
            }
            Command::ChangeRival {
                actor,
                current,
                next,
            } => {
                self.change_rival(&actor, &current, &next, date)
                    .map_err(CommandError::Rival)?;
                Ok(CommandOutcome::Applied)
            }
            Command::SetSendOfficers {
                actor,
                subject,
                enabled,
            } => {
                self.set_send_officers(&actor, &subject, enabled)?;
                Ok(CommandOutcome::Applied)
            }
            Command::UpgradeSubject {
                actor,
                subject,
                id,
                revoke,
            } => {
                if revoke {
                    self.revoke_subject_upgrade(&actor, &subject, &id, date, humans, sink)?;
                } else {
                    self.apply_subject_upgrade(&actor, &subject, &id, date, humans, sink)?;
                }
                Ok(CommandOutcome::Applied)
            }
            Command::DynasticAction {
                actor,
                target,
                action,
            } => {
                if !action.is_dynastic() {
                    return Err(DiplomacyError::InvalidDynasticAction.into());
                }
                self.issue_diplomatic_action(
                    (&actor, &target),
                    action,
                    date,
                    humans,
                    players,
                    sink,
                )?;
                Ok(CommandOutcome::Applied)
            }
            Command::OfferAlliance { actor, target } => {
                self.issue_diplomatic_action(
                    (&actor, &target),
                    DiplomaticAction::OfferAlliance,
                    date,
                    humans,
                    players,
                    sink,
                )?;
                Ok(CommandOutcome::Applied)
            }
            Command::BreakAlliance { actor, target } => {
                self.issue_diplomatic_action(
                    (&actor, &target),
                    DiplomaticAction::BreakAlliance,
                    date,
                    humans,
                    players,
                    sink,
                )?;
                Ok(CommandOutcome::Applied)
            }
            Command::RequestMilitaryAccess { actor, target } => {
                self.issue_diplomatic_action(
                    (&actor, &target),
                    DiplomaticAction::RequestMilitaryAccess,
                    date,
                    humans,
                    players,
                    sink,
                )?;
                Ok(CommandOutcome::Applied)
            }
            Command::CancelMilitaryAccess { actor, target } => {
                self.issue_diplomatic_action(
                    (&actor, &target),
                    DiplomaticAction::CancelMilitaryAccess,
                    date,
                    humans,
                    players,
                    sink,
                )?;
                Ok(CommandOutcome::Applied)
            }
            Command::SendImproveRelations { actor, target } => {
                self.issue_diplomatic_action(
                    (&actor, &target),
                    DiplomaticAction::SendImproveRelations,
                    date,
                    humans,
                    players,
                    sink,
                )?;
                Ok(CommandOutcome::Applied)
            }
            Command::RecallDiplomat { actor, target } => {
                self.issue_diplomatic_action(
                    (&actor, &target),
                    DiplomaticAction::RecallDiplomat,
                    date,
                    humans,
                    players,
                    sink,
                )?;
                Ok(CommandOutcome::Applied)
            }
            Command::DemandVassalization { actor, target } => {
                self.issue_diplomatic_action(
                    (&actor, &target),
                    DiplomaticAction::DemandVassalization,
                    date,
                    humans,
                    players,
                    sink,
                )?;
                Ok(CommandOutcome::Applied)
            }
            Command::ReleaseSubject { actor, target } => {
                self.issue_diplomatic_action(
                    (&actor, &target),
                    DiplomaticAction::ReleaseSubject,
                    date,
                    humans,
                    players,
                    sink,
                )?;
                Ok(CommandOutcome::Applied)
            }
            Command::StartAnnexation { actor, target } => {
                self.issue_diplomatic_action(
                    (&actor, &target),
                    DiplomaticAction::StartAnnexation,
                    date,
                    humans,
                    players,
                    sink,
                )?;
                Ok(CommandOutcome::Applied)
            }
            Command::CancelAnnexation { actor, target } => {
                self.issue_diplomatic_action(
                    (&actor, &target),
                    DiplomaticAction::CancelAnnexation,
                    date,
                    humans,
                    players,
                    sink,
                )?;
                Ok(CommandOutcome::Applied)
            }
            Command::SendInsult { actor, target } => {
                self.issue_diplomatic_action(
                    (&actor, &target),
                    DiplomaticAction::SendInsult,
                    date,
                    humans,
                    players,
                    sink,
                )?;
                Ok(CommandOutcome::Applied)
            }
            Command::SendScornfulInsult { actor, target } => {
                self.issue_diplomatic_action(
                    (&actor, &target),
                    DiplomaticAction::SendScornfulInsult,
                    date,
                    humans,
                    players,
                    sink,
                )?;
                Ok(CommandOutcome::Applied)
            }
            Command::DeclareWar { attacker, defender } => {
                self.declare_war_order(
                    [&attacker, &defender],
                    None,
                    Vec::new(),
                    None,
                    (date, humans, players),
                    sink,
                )?;
                Ok(CommandOutcome::Applied)
            }
            Command::DeclareWarWithOptions {
                attacker,
                defender,
                cb,
                call_allies,
            } => {
                self.declare_war_order(
                    [&attacker, &defender],
                    cb,
                    call_allies,
                    None,
                    (date, humans, players),
                    sink,
                )?;
                Ok(CommandOutcome::Applied)
            }
            Command::DeclareWarQuoted {
                attacker,
                defender,
                cb,
                call_allies,
                expected,
            } => {
                self.declare_war_order(
                    [&attacker, &defender],
                    Some(cb),
                    call_allies,
                    Some(expected),
                    (date, humans, players),
                    sink,
                )?;
                Ok(CommandOutcome::Applied)
            }
            Command::FabricateClaim {
                country,
                target,
                province,
            } => {
                let order = self.quote_covert(
                    &country,
                    &target,
                    crate::espionage::CovertKind::FabricateClaim,
                    crate::espionage::CovertSelection::Province {
                        province,
                        beneficiary: country.clone(),
                    },
                    date,
                )?;
                self.execute_covert(&country, &order, date, sink)?;
                Ok(CommandOutcome::Applied)
            }
            Command::CallToArms {
                war_id,
                caller,
                ally,
            } => {
                self.call_to_arms(war_id, &caller, &ally, date, sink)?;
                Ok(CommandOutcome::Applied)
            }
            Command::SetFortMothballed {
                country,
                province,
                mothballed,
            } => {
                self.set_country_fort_mothballed(&country, province, mothballed)?;
                Ok(CommandOutcome::Applied)
            }
            Command::SetMerchant {
                country,
                node,
                assignment,
            } => {
                self.order_merchant(&country, None, node, assignment, date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::ReassignMerchant {
                country,
                source,
                node,
                assignment,
            } => {
                self.order_merchant(&country, Some(source), node, Some(assignment), date)?;
                Ok(CommandOutcome::Applied)
            }
            Command::SetArmyMaintenance {
                country,
                ratio_permille,
            } => {
                self.set_army_maintenance(&country, ratio_permille)?;
                Ok(CommandOutcome::Applied)
            }
            Command::TakeLoan { country } => {
                let loan_id = self.take_loan(&country, date)?;
                emit(sink, date, || EventKind::LoanTaken {
                    country,
                    loan_id,
                    auto: false,
                });
                Ok(CommandOutcome::Applied)
            }
            Command::RepayLoan { country, loan_id } => {
                self.repay_loan(&country, loan_id)?;
                self.change_log.country(D::TREASURY, &country);
                emit(sink, date, || EventKind::LoanRepaid { country, loan_id });
                Ok(CommandOutcome::Applied)
            }
            Command::DeclareBankruptcy { country } => {
                self.declare_bankruptcy_observed(&country, date, sink)?;
                Ok(CommandOutcome::Applied)
            }
            Command::JoinCoalition { country, target } => {
                self.join_coalition(country, target, date, sink, humans)?;
                Ok(CommandOutcome::Applied)
            }
            Command::LeaveCoalition { country, target } => {
                self.leave_coalition(country, target, date, sink)?;
                Ok(CommandOutcome::Applied)
            }
            Command::RespondPeace {
                actor,
                offer_id,
                accept,
            } => {
                self.respond_peace(&actor, offer_id, accept, (date, humans), sink)?;
                Ok(CommandOutcome::Applied)
            }
            Command::ConcludeRivalryPeace {
                proposer,
                war_id,
                treaty,
                date: expected,
            } => {
                if expected != date || proposer != treaty.winner.tag {
                    return Err(PeaceError::StaleTreaty.into());
                }
                self.make_peace_observed(
                    Some(war_id),
                    (&proposer, &treaty.loser.tag),
                    players,
                    crate::PeaceTerms {
                        rivalry: Some(&treaty),
                        ..Default::default()
                    },
                    (date, humans),
                    sink,
                )?;
                Ok(CommandOutcome::Applied)
            }
            Command::ConcludeRevolutionPeace {
                proposer,
                target,
                war_id,
                terms,
                date: expected,
                cost_milli,
            } => {
                if expected != date
                    || terms.revolution.is_none()
                    || self
                        .quote_treaty_for_seats(
                            war_id,
                            &proposer,
                            &target,
                            terms.as_terms(),
                            date,
                            humans,
                        )?
                        .cost_milli
                        != cost_milli
                {
                    return Err(PeaceError::InvalidRevolutionTreaty.into());
                }
                self.make_peace_observed(
                    Some(war_id),
                    (&proposer, &target),
                    players,
                    terms.as_terms(),
                    (date, humans),
                    sink,
                )?;
                Ok(CommandOutcome::Applied)
            }
            Command::ConcludeCovertPeace { proposer, expected } => {
                self.sign_covert_peace(&proposer, &expected, date, humans, players, sink)?;
                Ok(CommandOutcome::Applied)
            }
            Command::DemandUnion {
                war_id,
                proposer,
                target,
            } => self
                .make_peace_observed(
                    Some(war_id),
                    (&proposer, &target),
                    players,
                    crate::PeaceTerms {
                        covert: &[],
                        form_union: true,
                        ..Default::default()
                    },
                    (date, humans),
                    sink,
                )
                .map(|_| CommandOutcome::Applied)
                .map_err(CommandError::from),

            Command::DemandMandate {
                war_id,
                proposer,
                target,
            } => self
                .make_peace_observed(
                    Some(war_id),
                    (&proposer, &target),
                    players,
                    crate::PeaceTerms {
                        covert: &[],
                        take_mandate: true,
                        ..Default::default()
                    },
                    (date, humans),
                    sink,
                )
                .map(|_| CommandOutcome::Applied)
                .map_err(CommandError::from),
            Command::DemandIndependence { proposer, target } => self
                .make_peace_observed(
                    None,
                    (&proposer, &target),
                    players,
                    crate::PeaceTerms {
                        covert: &[],
                        independence: true,
                        ..Default::default()
                    },
                    (date, humans),
                    sink,
                )
                .map(|_| CommandOutcome::Applied)
                .map_err(CommandError::from),
            Command::NegotiatePeace {
                war_id,
                proposer,
                target,
                offer,
                provinces,
                ducats_loans,
                annul_alliances,
                return_cores,
                special_terms,
            } => self
                .make_peace_observed(
                    Some(war_id),
                    (&proposer, &target),
                    players,
                    crate::PeaceTerms {
                        rivalry: None,
                        revolution: None,
                        covert: &[],
                        independence: false,
                        form_union: false,
                        take_mandate: false,
                        offer,
                        provinces: &provinces,
                        ducats_loans,
                        annul_alliances: &annul_alliances,
                        return_cores: &return_cores,
                        special_terms: &special_terms,
                    },
                    (date, humans),
                    sink,
                )
                .map(|_| CommandOutcome::Applied)
                .map_err(CommandError::from),
            Command::MakePeaceTreaty {
                proposer,
                target,
                provinces,
                ducats_loans,
                annul_alliances,
                return_cores,
            } => self
                .make_peace_observed(
                    None,
                    (&proposer, &target),
                    players,
                    crate::PeaceTerms {
                        rivalry: None,
                        revolution: None,
                        covert: &[],
                        independence: false,
                        form_union: false,
                        take_mandate: false,
                        offer: false,
                        provinces: &provinces,
                        ducats_loans,
                        annul_alliances: &annul_alliances,
                        return_cores: &return_cores,
                        special_terms: &[],
                    },
                    (date, humans),
                    sink,
                )
                .map(|_| CommandOutcome::Applied)
                .map_err(CommandError::from),
            Command::MakePeaceWithDucats {
                proposer,
                target,
                provinces,
                ducats_loans,
            } => self
                .make_peace_observed(
                    None,
                    (&proposer, &target),
                    players,
                    crate::PeaceTerms {
                        provinces: &provinces,
                        ducats_loans,
                        ..Default::default()
                    },
                    (date, humans),
                    sink,
                )
                .map(|_| CommandOutcome::Applied)
                .map_err(CommandError::from),
            Command::MakePeace {
                proposer,
                target,
                provinces,
            } => self
                .make_peace_observed(
                    None,
                    (&proposer, &target),
                    players,
                    crate::PeaceTerms {
                        provinces: &provinces,
                        ..Default::default()
                    },
                    (date, humans),
                    sink,
                )
                .map(|_| CommandOutcome::Applied)
                .map_err(CommandError::from),
        }
    }
}
