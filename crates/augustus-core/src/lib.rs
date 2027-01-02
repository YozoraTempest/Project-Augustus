// SPDX-License-Identifier: GPL-3.0-only

//! 与内容格式和显示引擎无关的国家、省份、归属和游戏时间状态。

mod building;
mod combat;
mod command;
pub mod compute;
mod country;
pub mod debug;
mod diplomacy;
pub use world::{
    AbsorptionCause, Marriage, MarriageEnd, MonarchIdentityKey, SuccessionActorInput,
    SuccessionOutcome, SuccessionPlan, SuccessionRules, SuccessionSyncSnapshot, SuccessionWar,
    resolve_monarch_death_succession,
};
mod dirty;
mod economy;
pub mod espionage;
pub use diplomacy::{SpyAssignment, SpyMission};
mod trade;
pub mod trade_companies;
pub mod trading_policies;
pub use trade::{
    MerchantAssignment, MerchantJourney, MerchantRoute, TradeError, TradeFlow, TradeGraph,
    TradeNode, TradeProjection,
};
pub use trade_companies::*;
pub use trading_policies::*;
pub use world::ProvincePowerInputs;
pub mod climate;
pub mod colony;
pub mod events;
pub use colony::*;
pub mod mission;
pub use mission::*;
pub mod age;
pub mod disaster;
pub mod estate;
pub mod government;
pub mod hre;
pub mod papacy;
pub use age::*;
pub use disaster::*;
pub use estate::*;
pub use government::*;
pub use hre::*;
pub use papacy::*;
mod infrastructure;
pub mod institution;
pub use infrastructure::*;
mod loan;
pub mod lockstep;
mod manpower;
mod military;
pub use institution::*;
mod modifier;
mod movement;
mod naval;
pub mod script;
pub use naval::FlagshipRules;
pub use naval::SpecialShip;
pub use naval::{
    Fleet, FleetMission, NavalError, NavalRules, ShipCondition, ShipDefinition, ShipKind,
    ShipOrder, ShipQuote, TransportLoad, Voyage,
};
mod celestial;
mod organization;
mod parliament;
mod peace;
mod policy;
mod politics;
mod province;
pub mod query;
pub use query::{
    AvailablePrivilegeView, CrownLandInteractionView, EstateAgendaView, EstateBreakdownEntry,
    EstateSlotOverview, EstateTier, EstatesOverview, FaithFocusView, FaithResourceStatus,
    FaithResourcesSummary, FaithResourcesView, GovernmentMechanicAlertView,
    GovernmentMechanicDiagnosticView, GovernmentMechanicInteractionView,
    GovernmentMechanicSummaryView, GovernmentMechanicView, GovernmentMechanicsSummary,
    GovernmentMechanicsView, GovernmentOverview, GovernmentPowerMonthlyView,
    GovernmentPowerSummaryView, GovernmentPowerThresholdView, GovernmentPowerView,
    GovernmentSummary, GovernmentSupportGapView, GrantedPrivilegeView, LedgerPageKind,
    LedgerPolicy, PoliciesSummary, PoliciesView, PolicyActionView, PolicyCatalogSummary,
    PolicyEntryView, PolicyGapCategory, PolicyStatus, ProtectTradeNodeQuote, QueryRequest,
    QueryResponse,
};
pub mod rebel;
pub use rebel::*;
mod religion;
pub use religion::{
    Conversion, ConversionError, Faith, ReligionRules, ReligiousSchool,
    resources::{
        CenterCondition, CenterRule, ChurchAspect, ChurchFlavor, DefenderOfFaithError,
        FAITH_MICRO_PER_UNIT, FaithAssemblyCounts, FaithAssemblyReport, FaithBlockedScope,
        FaithDeclarationKind, FaithDeferredCatalog, FaithDeferredEntry, FaithFeatures,
        FaithGroupDef, FaithIncomeCondition, FaithNumericParams, FaithOverrideRecord,
        FaithParamRecord, FaithParamState, FaithPassiveSegment, FaithReferenceRecord,
        FaithResourceBounds, FaithResourceKind, FaithResourceRules, FaithSourceRecord,
        FaithStaticIncome, FaithSupport, FaithSupportGap, FaithSupportGapCode, FaithSupportScope,
        FaithSupportStatus, FaithSwitchState, FervorFocusDef, FervorParams, HarmonyParams,
        IsolationLevel, KarmaParams, PietyParams, merge_group_scalars,
    },
};
pub mod revolution_types;
pub use crate::world::{great_powers, identity, mercenaries, revolution, rivalry};
pub use identity::{
    CountryLineage, IdentityError, IdentityMigrationResult, IdentitySyncSnapshot, WorldEvent,
};
mod save;
mod simulation;
mod timed_task;
pub mod tradition;
mod unique_map;
mod war;
mod world;
pub use court::{CourtSyncSnapshot, MonarchDeathOutcome, PersonId};
pub use world::campaign;
pub use world::capital::{CapitalAction, CapitalRules, TradeCenter, TradeCentersAndPorts};
pub use world::{
    AspectChange, CenterProgress, ChurchAccount, ChurchState, FaithInteractionsSyncSnapshot, court,
    leaders,
};

pub use building::{
    BuildingDefinition, Construction, ConstructionError, ConstructionQuote, ConstructionRefund,
    ConstructionRules, GreatProjectDefinition, GreatProjectEstimate, GreatProjectState,
    GreatProjectTerms, GreatProjectTier,
};
pub(crate) use combat::ReportedSide;
pub use combat::{
    Battle, BattleOutcome, BattleReport, CombatRules, CountryMilitary, RETREAT_LOCK_DAYS,
    UNSET_MORALE, UnitCombat, UnitModel, UnitPips,
};
pub use country::{
    Country, CourtPerson, DynamicCountryKind, DynamicCountryMeta, is_valid_dynamic_colonial_tag,
};

pub use augustus_engine::rng::RandomStream;
pub use augustus_engine::time::{GameClock, GameDate, GameSpeed};
pub use celestial::*;
pub use command::{
    Command, CommandError, CommandOutcome, FervorExpectation, InteractionExpectation,
    InteractionPaymentExpectation, SubjectReward, SubjectRewardExpectation,
};
pub use diplomacy::{
    AcceptanceFactor, AcceptanceReason, AnnexationCancelReason, AnnexationProgress, BASE_DIPLOMATS,
    BASE_RELATION_SLOTS, DIPLOMAT_RETURN_DAYS, DiplomacyError, DiplomacyRules, DiplomacyState,
    DiplomatPool, DiplomatTask, DiplomaticAction, DiplomaticOffer, DiplomaticOfferKind,
    DiplomaticQuote, KnowledgeSharing, LibertyRules, OpinionModifier, OpinionModifierKind,
    OpinionRule, OpinionRules, RivalRules, SubjectKind, SubjectRelation, SubjectTargetPermissions,
    SubjectTypeRules, SubjectUpgradeError, SubjectUpgradeRules, TributaryOffer, WarGoalFactors,
    WarGoalRules, WarGoalSide,
};
pub use dirty::{DirtyDomains, WorldChangeLog};
pub use economy::{CountryFinances, MonthlyBudget, MonthlySettlement};
pub use events::{EventKind, EventSink, EventType, FervorFocusChangeReason, SimulationEvent};
pub use loan::{
    BankruptcyState, EconomyError, EconomyRules, Loan, PrivateeringRules, SubjectBenefit,
    SubjectBenefits,
};
pub use manpower::{ManpowerPool, ManpowerRules, ManpowerSummary};
pub use military::Landing;
pub use military::{
    Army, ArmyRows, Leader, LeaderError, LeaderHistory, LeaderKind, MilitaryRules, MilitaryState,
    REGIMENT_STRENGTH, Recruitment, RecruitmentError, RecruitmentQuote, RecruitmentRefund,
    Regiment, UnitKind, WarCostRules,
};
pub use modifier::{
    LocalYieldSource, ModifierAccumulator, ModifierBreakdown, ModifierEntry, ModifierKey,
    ModifierScope, ModifierSource, ModifierValue,
};
pub use movement::{ArmyMovement, LandConnection, MovementError, MovementLeg};
pub use organization::{ArmyDisbandQuote, ArmyOrganizationError};
pub use parliament::*;
pub use peace::{
    CovertPeaceOrder, CovertTerm, CovertTreatyRules, PeaceError, PeaceNegotiationSheet, PeaceOffer,
    PeaceQuote, PeaceRules, PeaceSheet, PeaceTerms, ProvinceCost, ProvinceCostBreakdown,
    TradeObligation, TreatyError, WarGoalTerms, WarScoreView, format_warscore_milli, province_cost,
    province_cost_milli,
};
pub use policy::*;
pub use politics::{
    AutonomyAction, Coring, CultureRules, MAX_AUTONOMY_MILLI, MAX_STABILITY, MIN_STABILITY,
    MonarchPowerKind, MonarchPowerPool, NON_CORE_AUTONOMY_MILLI, PoliticsError, PoliticsRules,
};
pub use province::Assault;
pub use province::{
    Development, OCCUPATION_PHASE_DAYS, OccupationProgress, Province, ProvinceKind, SiegeProgress,
    SiegeRoll,
};
pub use rust_decimal::Decimal as Money;
pub use save::{
    RestoredGame, ResumedCapitalOccupation, RulesSelection, SAVE_SCHEMA_VERSION, SaveCodec,
    SaveCodecError, SaveEnvelope, SaveError, SavedGame,
};
pub use simulation::{DayAdvance, Simulation, timing};
pub use timed_task::{RefundPolicy, TaskProgress, TaskRefund, TimedTask};
pub(crate) use war::WarState;
pub use war::{
    BattleScore, CasusBelli, DeclarationCost, HistoricalWarGoal, OpeningWarSpec, Truce, War,
    WarActionError, WarConclusion, WarError, WarLosses, WarParticipant, WarRole, WarSide,
    WarStatus,
};
pub use world::abandon_ideas::AbandonQuote;
pub use world::advisors::{AdvisorQuote, AdvisorRules, AdvisorType, HistoricalAdvisor};
pub use world::prosperity::administration::actions::{
    Centralization, CentralizationRules, StateAction, StateActionQuote,
};
pub use world::prosperity::administration::maintenance::{
    AreaMaintenance, ProvinceMaintenance, StateMaintenanceBreakdown, StateMaintenanceRules,
};
pub use world::{
    AdministrationAssessment, AdministrationRules, ExpandAdministrationQuote,
    GoverningBuildingRule, ProvinceGoverningCost,
};
pub use world::{
    ArmyChoice, GovernmentAiCandidateTrace, GovernmentAiTrace, LandSupplyRules, NodeSiegeModifiers,
    PeaceAiAction, PeaceAiDecision, PeaceAiTrace, PeaceChoice, RecruitChoice, ScriptedActionQuote,
    SiegeContext, SupplyForecast, TECHNOLOGY_BRANCHES, TechnologyError, TechnologyLevel,
    TechnologyQuote, TechnologyRules, WarAiDecision, WarDiplomacyChoice, World, WorldError,
};
pub use world::{CultureConversion, CultureError, CultureStatus, UnitSelectionError};
pub use world::{
    FaithBalance, FaithBalanceSource, FaithBalanceView, FaithBlock, FaithChangeOrigin,
    FaithHistoryIssue, FaithHistoryIssueCode, FaithHistoryOp, FaithMonthlyBreakdown,
    FaithMonthlySource, FaithResourceState, FervorFocusQuote, FervorFocusStop, Isolationism,
};
pub use world::{
    GovernmentDiagnostic, GovernmentError, GovernmentHistory, GovernmentHistoryOp,
    GovernmentInvariantViolation, GovernmentModifierLine, GovernmentNextTierQuote,
    GovernmentProgressBreakdown, GovernmentProgressError, GovernmentProgressPolicy,
    GovernmentProgressRules, GovernmentProgressSource, GovernmentPublic, GovernmentReformAction,
    GovernmentReformBlock, GovernmentReformQuote, GovernmentReplay, GovernmentReplayIssue,
    GovernmentReplayIssueKind, GovernmentSourceSummary, REFORM_PROGRESS_MILLI_PER_POINT,
    REFORM_PROGRESS_REMAINDER_DENOMINATOR, default_base_rank, default_government_history,
    effective_rank_for, replay_government_history,
};
pub use world::{
    GovernmentInteractionQuote, GovernmentMechanicState, MechanicBlock, MechanicError,
    MechanicStateError, POWER_MICRO_PER_MILLI, POWER_REMAINDER_LIMIT, PowerBalance,
    PowerBalanceView, PowerChange, PowerChangeOutcome, PowerEdge, PowerMonthlyBreakdown,
    PowerMonthlySource, RULER_MONTHLY_MICRO_PER_SKILL, validate_mechanic_state,
};
pub use world::{
    Idea, IdeaEffect, IdeaError, IdeaGroup, IdeaGroupProgress, IdeaQuote, IdeaRules,
    NationalIdeaRules, NationalIdeaSelector,
};
pub use world::{MultiSeatFog, SeatViewKind, SeatVisibility, SightDelta, sync};
pub use world::{
    POLICY_KINDS, PolicyBudget, PolicyBudgetItem, PolicyCapacity, PolicyChangeReason,
    PolicyExpectation, PolicyFreeBaseSource, PolicyKindBudget, PolicyKindCapacity,
    PolicyModifierEvidence, PolicyPlannedStop, PolicyQuote, PolicySettlement, SeatPlan,
};
