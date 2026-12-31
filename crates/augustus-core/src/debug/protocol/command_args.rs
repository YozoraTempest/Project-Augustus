// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeSet;

use crate::{
    AutonomyAction, Command, ConstructionRefund, FervorExpectation, GameDate,
    InteractionExpectation, InteractionPaymentExpectation, UnitKind,
};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use super::Failure;

pub struct Args<'a> {
    values: &'a Map<String, Value>,
    code: &'static str,
}

impl<'a> Args<'a> {
    pub fn new(values: &'a Map<String, Value>, code: &'static str) -> Self {
        Self { values, code }
    }

    pub fn invalid(&self, field: &str) -> Failure {
        Failure::new(self.code, format!("Invalid argument: {field}"))
    }

    pub fn has(&self, field: &str) -> bool {
        self.values.contains_key(field)
    }

    pub fn required<T: DeserializeOwned>(&self, field: &str) -> Result<T, Failure> {
        self.optional(field)?.ok_or_else(|| self.invalid(field))
    }

    pub fn optional<T: DeserializeOwned>(&self, field: &str) -> Result<Option<T>, Failure> {
        self.values
            .get(field)
            .filter(|value| !value.is_null())
            .map(|value| T::deserialize(value).map_err(|_| self.invalid(field)))
            .transpose()
    }

    pub fn identifier(&self, field: &str) -> Result<String, Failure> {
        let value = self.required::<String>(field)?;
        if value.is_empty() || value.trim() != value {
            return Err(self.invalid(field));
        }
        Ok(value)
    }

    // 报价由服务端原样回填。禁止结构体按位置解码或集合静默合并重复项。
    fn quoted_expected<T: DeserializeOwned + serde::Serialize>(
        &self,
        allowed: &[&str],
    ) -> Result<T, Failure> {
        if let Some(key) = self
            .values
            .keys()
            .find(|key| !allowed.contains(&key.as_str()))
        {
            return Err(self.invalid(key));
        }
        let expected: T = self.required("expected")?;
        if serde_json::to_value(&expected).ok().as_ref() != self.values.get("expected") {
            return Err(self.invalid("expected"));
        }
        Ok(expected)
    }

    pub fn boolean(&self, field: &str) -> Result<bool, Failure> {
        self.required(field)
    }
}

pub(crate) fn unit_kind(kind: &str) -> Option<UnitKind> {
    UnitKind::ALL.into_iter().find(|unit| unit.id() == kind)
}

/// Mirrors Godot's dispatch_command schema, including signed-64-bit integers and
/// sorted, deduplicated peace provinces. The caller supplies the active country.
pub fn decode(kind: &str, values: &Map<String, Value>, country: &str) -> Result<Command, Failure> {
    let args = Args::new(values, "command.invalid_argument");
    let invalid = |field| args.invalid(field);
    let integer = |field| args.required::<i64>(field);
    let id = |field| u32::try_from(integer(field)?).map_err(|_| invalid(field));
    let text = |field| {
        args.required::<String>(field).and_then(|value| {
            if value.trim().is_empty() {
                Err(invalid(field))
            } else {
                Ok(value)
            }
        })
    };
    let list = |field| {
        args.required::<Vec<i64>>(field)?
            .into_iter()
            .map(u32::try_from)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| invalid(field))
    };
    let country = country.to_owned();
    let province = || id("province_id");
    let army = || id("army_id");
    Ok(match kind {
        "set_war_taxes" => Command::SetWarTaxes {
            country,
            active: args.boolean("active")?,
            monthly_mil: integer("monthly_mil")?,
        },
        "change_church_aspect" => Command::ChangeChurchAspect {
            country,
            action: args.required("action")?,
            revision: args.required("revision")?,
        },
        "royal_marriage" => Command::DynasticAction {
            actor: country,
            target: text("target")?,
            action: crate::DiplomaticAction::RoyalMarriage,
        },
        "break_marriage" => Command::DynasticAction {
            actor: country,
            target: text("target")?,
            action: crate::DiplomaticAction::BreakMarriage,
        },
        "claim_throne" => Command::DynasticAction {
            actor: country,
            target: text("target")?,
            action: crate::DiplomaticAction::ClaimThrone,
        },
        "accept_succession" => Command::DynasticAction {
            actor: country,
            target: text("target")?,
            action: crate::DiplomaticAction::AcceptSuccession,
        },
        "decline_succession" => Command::DynasticAction {
            actor: country,
            target: text("target")?,
            action: crate::DiplomaticAction::DeclineSuccession,
        },

        "conclude_covert_peace" => Command::ConcludeCovertPeace {
            proposer: country,
            expected: args.quoted_expected(&["expected"])?,
        },
        "buy_trade_company_investment" => Command::BuyTradeCompanyInvestment {
            country,
            expected: args.quoted_expected(&["expected"])?,
        },
        "set_trading_policy" => Command::SetTradingPolicy {
            country,
            expected: args.quoted_expected(&["expected"])?,
        },
        "claim_defender_of_faith" => Command::ClaimDefenderOfFaith {
            country,
            expected: args.quoted_expected(&["expected"])?,
        },
        "piety_action" => Command::PietyAction {
            country,
            legalism: args.boolean("legalism")?,
            revision: args.required("revision")?,
            expected: args.quoted_expected(&["expected", "legalism", "revision"])?,
        },
        "hire_advisor" => Command::HireAdvisor {
            country,
            expected: args.quoted_expected(&["expected"])?,
        },
        "dismiss_advisor" => Command::DismissAdvisor {
            country,
            expected: args.quoted_expected(&["expected"])?,
        },
        "promote_advisor" => Command::PromoteAdvisor {
            country,
            expected: args.quoted_expected(&["expected"])?,
        },
        "remove_advisor_candidate" => Command::RemoveAdvisorCandidate {
            country,
            expected: args.quoted_expected(&["expected"])?,
        },
        "start_spy_network" => Command::StartSpyNetwork {
            country,
            expected: args.quoted_expected(&["expected"])?,
        },
        "recall_spy_network" => Command::RecallSpyNetwork {
            country,
            expected: args.quoted_expected(&["expected"])?,
        },
        "start_counterespionage" => Command::StartCounterespionage {
            country,
            expected: args.quoted_expected(&["expected"])?,
        },
        "recall_counterespionage" => Command::RecallCounterespionage {
            country,
            expected: args.quoted_expected(&["expected"])?,
        },
        "cancel_covert_operation" => Command::CancelCovertOperation {
            country,
            expected: args.quoted_expected(&["expected"])?,
        },
        "covert_order" => Command::CovertOrder {
            country,
            expected: args.quoted_expected(&["expected"])?,
        },
        "set_area_status" => Command::SetAreaStatus {
            country,
            expected: args.quoted_expected(&["expected"])?,
        },
        "expand_administration" => Command::ExpandAdministration {
            country,
            expected: args.quoted_expected(&["expected"])?,
        },
        "upgrade_core" => Command::UpgradeCore {
            country,
            expected: args.quoted_expected(&["expected"])?,
        },
        "core_all" => Command::CoreAll {
            country,
            expected: args.quoted_expected(&["expected"])?,
        },
        "add_trade_company_province" => Command::AddTradeCompanyProvince {
            country,
            expected: args.quoted_expected(&["expected"])?,
        },
        "remove_trade_company_province" => Command::RemoveTradeCompanyProvince {
            country,
            expected: args.quoted_expected(&["expected"])?,
        },
        "add_trade_company_area" => Command::AddTradeCompanyArea {
            country,
            expected: args.quoted_expected(&["expected"])?,
        },
        "remove_trade_company_area" => Command::RemoveTradeCompanyArea {
            country,
            expected: args.quoted_expected(&["expected"])?,
        },
        "set_native_policy" => Command::SetNativePolicy {
            country,
            policy: args.required("policy")?,
        },
        "send_colonist" => Command::SendColonist {
            country,
            province: province()?,
        },
        "recall_colonist" => Command::RecallColonist {
            country,
            province: province()?,
        },
        "abandon_colony" => Command::AbandonColony {
            country,
            province: province()?,
        },
        "complete_mission" => Command::CompleteMission {
            country,
            mission_id: text("mission_id")?,
        },
        "enact_decision" => Command::EnactDecision {
            country,
            decision_id: text("decision_id")?,
        },
        "resolve_event_option" => Command::ResolveEventOption {
            country,
            instance_id: args.required("instance_id")?,
            option_index: args.required("option_index")?,
        },
        "trigger_custom_gui" => Command::TriggerCustomGui {
            country,
            widget_name: text("widget_name")?,
            scope_country: args.optional("scope_country")?,
            scope_province: args.optional("scope_province")?,
        },
        "select_land_unit" => Command::SelectLandUnit {
            country,
            kind: args.required("kind")?,
            unit: text("unit")?,
        },
        "select_idea_group" => Command::SelectIdeaGroup {
            country,
            group: text("group")?,
        },
        "abandon_idea_group" => Command::AbandonIdeaGroup {
            country,
            expected: args.quoted_expected(&["expected"])?,
        },
        "buy_idea" => Command::BuyIdea {
            country,
            group: text("group")?,
            idea: text("idea")?,
            quoted_cost: id("quoted_cost")?,
        },
        "embrace_institution" => Command::EmbraceInstitution {
            country,
            institution: text("institution")?,
        },
        "change_infrastructure" => Command::ChangeInfrastructure {
            country,
            expected: args.quoted_expected(&["expected"])?,
        },
        "develop_province" => Command::DevelopProvince {
            country,
            province: if args.has("province") {
                id("province")?
            } else {
                province()?
            },
            kind: args.required("kind")?,
        },
        "advance_technology" => Command::AdvanceTechnology {
            country,
            branch: args.required("branch")?,
            level: id("level")?,
            quoted_cost: id("quoted_cost")?,
        },
        "set_merchant" => Command::SetMerchant {
            country,
            node: text("node")?,
            assignment: Some(match text("mode")?.as_str() {
                "collect" => crate::MerchantAssignment::Collect,
                "steer" => crate::MerchantAssignment::Steer {
                    target: text("target")?,
                },
                _ => return Err(invalid("mode")),
            }),
        },
        "recall_merchant" => Command::SetMerchant {
            country,
            node: text("node")?,
            assignment: None,
        },
        "harsh_treatment" => Command::HarshTreatment {
            country,
            faction_id: id("faction_id")?,
        },
        "accept_rebel_demands" => Command::AcceptRebelDemands {
            country,
            faction_id: id("faction_id")?,
        },
        "provoke_revolt" => Command::ProvokeRevolt {
            country,
            faction_id: id("faction_id")?,
        },
        "unlock_age_ability" => Command::UnlockAgeAbility {
            country,
            ability_id: text("ability_id")?,
        },
        "start_golden_age" => Command::StartGoldenAge { country },
        "boost_stability" => Command::BoostStability { country },
        "start_culture_conversion" => Command::StartCultureConversion {
            country,
            province: province()?,
        },
        "cancel_culture_conversion" => Command::CancelCultureConversion {
            country,
            province: province()?,
        },
        "start_conversion" => Command::StartConversion {
            country,
            province: province()?,
        },
        "cancel_conversion" => Command::CancelConversion {
            country,
            province: province()?,
        },
        "start_coring" => Command::StartCoring {
            country,
            province: province()?,
        },
        "cancel_coring" => Command::CancelCoring {
            country,
            province: province()?,
        },
        "change_autonomy" => Command::ChangeAutonomy {
            country,
            province: province()?,
            action: match text("action")?.as_str() {
                "raise" => AutonomyAction::Raise,
                "lower" => AutonomyAction::Lower,
                _ => return Err(invalid("action")),
            },
        },
        "set_fort_mothballed" => Command::SetFortMothballed {
            country,
            province: province()?,
            mothballed: args.boolean("mothballed")?,
        },
        "set_army_maintenance" => Command::SetArmyMaintenance {
            country,
            ratio_permille: id("ratio_permille")?,
        },
        "take_loan" => Command::TakeLoan { country },
        "repay_loan" => Command::RepayLoan {
            country,
            loan_id: id("loan_id")?,
        },
        "declare_bankruptcy" => Command::DeclareBankruptcy { country },
        "change_trade_center" => Command::ChangeTradeCenter {
            country,
            province: province()?,
            upgrade: args.boolean("upgrade")?,
        },
        "upgrade_great_project" => Command::UpgradeGreatProject {
            country,
            province: province()?,
            project: text("project")?,
        },
        "start_construction" => Command::StartConstruction {
            country,
            province: province()?,
            building: text("building")?,
        },
        "cancel_construction" => Command::CancelConstruction {
            country,
            province: province()?,
            building: text("building")?,
            order_id: id("order_id")?,
            expected_refund: ConstructionRefund {
                permille: id("refund_permille")?,
                money: text("refund")?.parse().map_err(|_| invalid("refund"))?,
            },
        },
        "build_special_ship" => Command::BuildSpecialShip {
            country,
            province: province()?,
            class: args.required("class")?,
        },
        "cancel_special_ship" => Command::CancelSpecialShip {
            country,
            province: province()?,
            order_id: id("order_id")?,
        },
        "assign_fleet_privateer" => Command::AssignFleetPrivateer {
            country,
            fleet_id: id("fleet_id")?,
            node_id: text("node_id")?,
        },
        "cancel_fleet_mission" => Command::CancelFleetMission {
            country,
            fleet_id: id("fleet_id")?,
        },
        "build_ship" => Command::BuildShip {
            country,
            province: province()?,
            kind: args.required("kind")?,
        },
        "move_fleet" => Command::MoveFleet {
            country,
            fleet: id("fleet_id")?,
            destination: id("destination")?,
        },
        "cancel_fleet_movement" => Command::CancelFleetMovement {
            country,
            fleet: id("fleet_id")?,
            origin: id("origin")?,
        },
        "recruit_fleet_explorer" => Command::RecruitFleetExplorer {
            country,
            fleet: id("fleet_id")?,
        },
        "embark_army" => Command::EmbarkArmy {
            country,
            fleet: id("fleet_id")?,
            army: id("army_id")?,
        },
        "cancel_landing" => Command::CancelLanding {
            country,
            fleet: id("fleet_id")?,
            army: id("army_id")?,
            destination: id("destination")?,
        },
        "assault_fort" => Command::AssaultFort {
            country,
            province: province()?,
        },
        "build_flagship" => Command::BuildFlagship {
            country,
            province: province()?,
            kind: args.required("kind")?,
        },
        "land_army" => Command::LandArmy {
            country,
            fleet: id("fleet_id")?,
            army: id("army_id")?,
            destination: id("destination")?,
        },
        "merge_fleets" => Command::MergeFleets {
            country,
            fleet: id("fleet_id")?,
            other: id("other")?,
        },
        "split_fleet" => Command::SplitFleet {
            country,
            fleet: id("fleet_id")?,
            ships: list("ships")?,
        },
        "great_power_take_on_debt" => Command::GreatPowerTakeOnDebt {
            country,
            expected: args.required("expected")?,
        },
        "great_power_influence_nation" => Command::GreatPowerInfluenceNation {
            country,
            expected: args.required("expected")?,
        },
        "great_power_break_alliance" => Command::GreatPowerBreakAlliance {
            country,
            expected: args.required("expected")?,
        },
        "great_power_intervene_in_war" => Command::GreatPowerInterveneInWar {
            country,
            expected: args.required("expected")?,
        },
        "embrace_revolution" => Command::EmbraceRevolution {
            country,
            expected: args.required("expected")?,
        },
        "claim_revolution_target" => Command::ClaimRevolutionTarget {
            country,
            expected: args.required("expected")?,
        },
        "strengthen_revolutionary_zeal" => Command::StrengthenRevolutionaryZeal {
            country,
            expected: args.required("expected")?,
        },
        "set_slacken_recruitment" => Command::SetSlackenRecruitment {
            country,
            enabled: args.boolean("enabled")?,
        },
        "scorch_earth" => Command::ScorchEarth {
            country,
            army_id: army()?,
            province: province()?,
        },
        "build_supply_depot" => Command::BuildSupplyDepot {
            country,
            army_id: army()?,
            province: province()?,
        },
        "state_action" => Command::StateAction {
            country,
            expected: args.required("expected")?,
        },
        "revoke_imperial_reform" => Command::RevokeImperialReform {
            country,
            reform_id: text("reform_id")?,
        },
        "set_army_drill" => Command::SetArmyDrill {
            country,
            expected: args.required("expected")?,
            army_id: army()?,
            enabled: args.boolean("enabled")?,
        },
        "start_guard_recruitment" | "start_recruitment" => Command::StartRecruitment {
            class: args.optional("class")?.unwrap_or_default(),
            expected: args.optional("expected")?,
            country,
            province: province()?,
            kind: unit_kind(&text("kind")?).ok_or_else(|| invalid("kind"))?,
        },
        "cancel_recruitment" => Command::CancelRecruitment {
            class: args.optional("class")?.unwrap_or_default(),
            country,
            province: province()?,
            order_id: u64::try_from(integer("order_id")?).map_err(|_| invalid("order_id"))?,
        },
        "move_army" => Command::MoveArmy {
            country,
            army_id: army()?,
            destination: id("destination")?,
        },
        "append_army_waypoint" => Command::AppendArmyWaypoint {
            country,
            army_id: army()?,
            destination: id("destination")?,
        },
        "recruit_admiral" => Command::RecruitAdmiral { country },
        "dismiss_admiral" => Command::DismissAdmiral {
            country,
            admiral: id("admiral_id")?,
        },
        "hire_mercenary" => Command::HireMercenary {
            country,
            expected: args.required("expected")?,
        },
        "recruit_general" => Command::RecruitGeneral { country },
        "recruit_officer" => Command::RecruitOfficer {
            country,
            kind: args.required("leader_kind")?,
        },
        "appoint_court_general" => Command::AppointCourtGeneral {
            country,
            heir: args.boolean("heir")?,
        },
        "dismiss_officer" => Command::DismissOfficer {
            country,
            id: id("leader_id")?,
        },
        "assign_admiral" => Command::AssignAdmiral {
            country,
            fleet: id("fleet_id")?,
            admiral: args
                .has("admiral_id")
                .then(|| id("admiral_id"))
                .transpose()?,
        },
        "assign_general" => Command::AssignGeneral {
            country,
            army_id: army()?,
            general: if args.values.contains_key("general_id") {
                Some(id("general_id")?)
            } else {
                None
            },
        },
        "stop_army" => Command::StopArmy {
            country,
            army_id: army()?,
        },
        "retreat_army" => Command::RetreatArmy {
            country,
            army_id: army()?,
        },
        "merge_armies" => Command::MergeArmies {
            country,
            target: id("target")?,
            sources: list("sources")?,
        },
        "split_army" => Command::SplitArmy {
            country,
            army_id: army()?,
            count: usize::try_from(integer("count")?).map_err(|_| invalid("count"))?,
        },
        "reorganize_army" => Command::ReorganizeArmy {
            country,
            source_id: id("source_id")?,
            target_id: if args.has("target_id") {
                id("target_id")?
            } else {
                0
            },
            right_indices: list("right_indices")?,
        },
        "disband_army" => Command::DisbandArmy {
            country,
            army_id: army()?,
        },
        "send_insult" => Command::SendInsult {
            actor: country,
            target: text("target")?,
        },
        "send_scornful_insult" => Command::SendScornfulInsult {
            actor: country,
            target: text("target")?,
        },
        "set_send_officers" => Command::SetSendOfficers {
            actor: country,
            subject: text("subject")?,
            enabled: args.boolean("enabled")?,
        },
        "offer_alliance" => Command::OfferAlliance {
            actor: country,
            target: text("target")?,
        },
        "break_alliance" => Command::BreakAlliance {
            actor: country,
            target: text("target")?,
        },
        "request_military_access" => Command::RequestMilitaryAccess {
            actor: country,
            target: text("target")?,
        },
        "cancel_military_access" => Command::CancelMilitaryAccess {
            actor: country,
            target: text("target")?,
        },
        "improve_relations" => Command::SendImproveRelations {
            actor: country,
            target: text("target")?,
        },
        "recall_diplomat" => Command::RecallDiplomat {
            actor: country,
            target: text("target")?,
        },
        "demand_vassalization" => Command::DemandVassalization {
            actor: country,
            target: text("target")?,
        },
        "release_subject" => Command::ReleaseSubject {
            actor: country,
            target: text("target")?,
        },
        "start_annexation" => Command::StartAnnexation {
            actor: country,
            target: text("target")?,
        },
        "cancel_annexation" => Command::CancelAnnexation {
            actor: country,
            target: text("target")?,
        },
        "fabricate_claim" => Command::FabricateClaim {
            country,
            target: text("target")?,
            province: province()?,
        },
        "call_to_arms" => Command::CallToArms {
            war_id: id("war_id")?,
            caller: country,
            ally: text("ally")?,
        },
        "join_coalition" => Command::JoinCoalition {
            country,
            target: text("target")?,
        },
        "leave_coalition" => Command::LeaveCoalition {
            country,
            target: text("target")?,
        },
        "capital_action" | "rivalry" | "conclude_rivalry_peace" => {
            let cmd: Command = args.quoted_expected(&["expected"])?;
            if !matches!(&cmd,Command::CapitalAction{country:a,..} if a==&country&&kind=="capital_action")
                && !matches!(&cmd,Command::Rivalry{country:a,..} if a==&country&&kind=="rivalry")
                && !matches!(&cmd,Command::ConcludeRivalryPeace{proposer,..} if proposer==&country&&kind=="conclude_rivalry_peace")
            {
                return Err(invalid("expected"));
            }
            cmd
        }
        "conclude_revolution_peace" => {
            let cmd: Command = args.quoted_expected(&["expected"])?;
            if !matches!(&cmd,Command::ConcludeRevolutionPeace{proposer,..} if proposer==&country) {
                return Err(invalid("expected"));
            }
            cmd
        }
        "declare_war" if args.has("cb") => Command::DeclareWarWithOptions {
            attacker: country,
            defender: text("defender")?,
            cb: Some(match text("cb")?.as_str() {
                "cb_humiliate_rotw" => crate::CasusBelli::HumiliateRival,
                "cb_trade_war" => crate::CasusBelli::TradeWar,
                "cb_forced_break_alliance" => crate::CasusBelli::ForcedBreakAlliance,
                "cb_spread_the_revolution" => {
                    crate::CasusBelli::Revolution(crate::revolution::war::RevolutionCb::Spread)
                }
                "cb_crush_the_revolution" => {
                    crate::CasusBelli::Revolution(crate::revolution::war::RevolutionCb::Crush)
                }
                _ => return Err(invalid("cb")),
            }),
            call_allies: vec![],
        },
        "declare_war" => Command::DeclareWar {
            attacker: country,
            defender: text("defender")?,
        },
        "demand_independence" => Command::DemandIndependence {
            proposer: country,
            target: text("target")?,
        },
        "make_peace" => {
            let provinces = if args.has("provinces") {
                list("provinces")?
                    .into_iter()
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect()
            } else {
                Vec::new()
            };
            let target = text("target")?;
            match args.has("ducats_loans") {
                true => Command::MakePeaceWithDucats {
                    proposer: country,
                    target,
                    provinces,
                    ducats_loans: id("ducats_loans")?,
                },
                false => Command::MakePeace {
                    proposer: country,
                    target,
                    provinces,
                },
            }
        }
        "upgrade_government_rank" => {
            let expected: crate::GovernmentRankQuote = args.quoted_expected(&["expected"])?;
            if expected.country != country {
                return Err(Failure::new(
                    crate::GovernmentReformBlock::NoPermission.error_code(),
                    "Only the active player country can upgrade its own government rank",
                ));
            }
            Command::UpgradeGovernmentRank { country, expected }
        }
        "enact_government_reform" => {
            if let Some(explicit) = args.optional::<String>("country")?
                && explicit != country
            {
                return Err(Failure::new(
                    "government.no_permission",
                    "Only the active player country can enact its own reform",
                ));
            }
            let optional_text = |field: &str| -> Result<Option<String>, Failure> {
                match args.optional::<String>(field)? {
                    Some(value) if value.trim().is_empty() => Err(args.invalid(field)),
                    other => Ok(other),
                }
            };
            let expected_cost_milli = match args.optional::<i64>("expected_cost_milli")? {
                Some(cost) if cost < 0 => return Err(invalid("expected_cost_milli")),
                other => other,
            };
            Command::EnactGovernmentReform {
                country,
                reform_id: text("reform_id")?,
                expected_government: optional_text("expected_government")?,
                expected_current: optional_text("expected_current")?,
                expected_cost_milli,
            }
        }
        "use_government_interaction" => decode_government_interaction(values, &country)?,
        "set_fervor_focus" => decode_fervor_focus(values, &country)?,
        "start_parliament_debate" => {
            let issue_id = args.identifier("issue_id")?;
            let expected: crate::ParliamentIssueQuote =
                args.quoted_expected(&["issue_id", "expected"])?;
            if expected.country != country {
                return Err(Failure::new(
                    "parliament.invalid_scope",
                    "Foreign issue quote",
                ));
            }
            if expected.issue_id != issue_id {
                return Err(Failure::new(
                    crate::DebateBlock::StaleQuote.error_code(),
                    "Issue quote mismatch",
                ));
            }
            Command::StartParliamentDebate {
                country,
                issue_id,
                expected,
            }
        }
        "concede_parliament_seat" => {
            let bribe_id = args.identifier("bribe_id")?;
            let province = id("province")?;
            if province == 0 {
                return Err(invalid("province"));
            }
            let expected: crate::ParliamentBribeQuote =
                args.quoted_expected(&["province", "bribe_id", "expected"])?;
            if expected.country != country {
                return Err(Failure::new(
                    "parliament.invalid_scope",
                    "Foreign concession quote",
                ));
            }
            if expected.bribe_id != bribe_id || expected.province != province {
                return Err(Failure::new(
                    crate::DebateBlock::StaleQuote.error_code(),
                    "Concession quote mismatch",
                ));
            }
            Command::ConcedeParliamentSeat {
                country,
                province,
                bribe_id,
                expected,
            }
        }
        "assign_parliament_seat" => {
            if let Some(key) = values
                .keys()
                .find(|k| !matches!(k.as_str(), "province" | "expected"))
            {
                return Err(invalid(key));
            }
            let province = id("province")?;
            if province == 0 {
                return Err(invalid("province"));
            }
            // Option 字段也必须在报价中显式给出，避免缺项被解成合法的未知发展度。
            if !values
                .get("expected")
                .and_then(Value::as_object)
                .is_some_and(|v| v.contains_key("development"))
            {
                return Err(invalid("expected"));
            }
            let expected: crate::SeatExpectation = args.required("expected")?;
            if expected.owner != country {
                return Err(Failure::new(
                    "parliament.invalid_scope",
                    "Foreign seat quote",
                ));
            }
            if expected.province != province {
                return Err(Failure::new(
                    crate::ParliamentActionBlock::StaleQuote.error_code(),
                    "Seat quote mismatch",
                ));
            }
            Command::AssignParliamentSeat {
                country,
                province,
                expected,
            }
        }
        "set_policy" => decode_set_policy(values, &country)?,
        _ => {
            return Err(Failure::new(
                "command.unknown_kind",
                format!("Unsupported command: {kind}"),
            ));
        }
    })
}

fn valid_mechanic_identifier(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 128
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
}

fn invalid_mechanic_argument(field: &str) -> Failure {
    Failure::new(
        "command.invalid_argument",
        format!("Invalid argument: {field}"),
    )
}

/// 严格解析 `use_government_interaction`：动作国只取当前席位，完整 `expected`
/// 必须与 `InteractionExpectation` 形状一致，拒绝额外目标、畸形 ID、缺参与多余字段。
fn decode_government_interaction(
    values: &Map<String, Value>,
    country: &str,
) -> Result<Command, Failure> {
    for key in values.keys() {
        match key.as_str() {
            "mechanic_id" | "interaction_id" | "expected" => {}
            "country" => {
                let Some(explicit) = values.get("country").and_then(Value::as_str) else {
                    return Err(invalid_mechanic_argument("country"));
                };
                if explicit != country {
                    return Err(Failure::new(
                        crate::MechanicBlock::NoPermission.error_code(),
                        "Only the active player country can use its own government mechanics",
                    ));
                }
            }
            other => return Err(invalid_mechanic_argument(other)),
        }
    }
    let identifier = |field: &str| -> Result<String, Failure> {
        let Some(text) = values.get(field).and_then(Value::as_str) else {
            return Err(invalid_mechanic_argument(field));
        };
        if !valid_mechanic_identifier(text) {
            return Err(invalid_mechanic_argument(field));
        }
        Ok(text.to_owned())
    };
    let mechanic_id = identifier("mechanic_id")?;
    let interaction_id = identifier("interaction_id")?;
    let expected_map = values
        .get("expected")
        .and_then(Value::as_object)
        .ok_or_else(|| invalid_mechanic_argument("expected"))?;
    const EXPECTED_KEYS: [&str; 6] = [
        "government_kind",
        "serial",
        "payment",
        "token",
        "ready_on",
        "cooldown_years",
    ];
    if expected_map
        .keys()
        .any(|key| key != "subject_reward" && !EXPECTED_KEYS.contains(&key.as_str()))
        || EXPECTED_KEYS
            .iter()
            .any(|key| !expected_map.contains_key(*key))
    {
        return Err(invalid_mechanic_argument("expected"));
    }
    let Some(government_kind) = expected_map.get("government_kind").and_then(Value::as_str) else {
        return Err(invalid_mechanic_argument("expected"));
    };
    if !government_kind.is_empty() && !valid_mechanic_identifier(government_kind) {
        return Err(invalid_mechanic_argument("expected"));
    }
    let serial = expected_map
        .get("serial")
        .and_then(Value::as_u64)
        .ok_or_else(|| invalid_mechanic_argument("expected"))?;
    let token = expected_map
        .get("token")
        .and_then(Value::as_str)
        .filter(|token| valid_mechanic_identifier(token))
        .ok_or_else(|| invalid_mechanic_argument("expected"))?
        .to_owned();
    let cooldown_years = expected_map
        .get("cooldown_years")
        .and_then(Value::as_u64)
        .and_then(|value| u32::try_from(value).ok())
        .ok_or_else(|| invalid_mechanic_argument("expected"))?;
    let ready_on = match expected_map.get("ready_on") {
        Some(Value::Null) => None,
        Some(value) => Some(
            serde_json::from_value::<GameDate>(value.clone())
                .map_err(|_| invalid_mechanic_argument("expected"))?,
        ),
        None => return Err(invalid_mechanic_argument("expected")),
    };
    let payment = match expected_map.get("payment") {
        Some(Value::String(kind)) if kind == "none" => InteractionPaymentExpectation::None,
        Some(Value::Object(payment)) => {
            if payment.len() != 1 {
                return Err(invalid_mechanic_argument("expected"));
            }
            let Some(Value::Object(power)) = payment.get("power") else {
                return Err(invalid_mechanic_argument("expected"));
            };
            const PAYMENT_KEYS: [&str; 4] =
                ["power_id", "cost_milli", "balance_milli", "remainder_micro"];
            if power.len() != PAYMENT_KEYS.len()
                || power
                    .keys()
                    .any(|key| !PAYMENT_KEYS.contains(&key.as_str()))
            {
                return Err(invalid_mechanic_argument("expected"));
            }
            let power_id = power
                .get("power_id")
                .and_then(Value::as_str)
                .filter(|id| valid_mechanic_identifier(id))
                .ok_or_else(|| invalid_mechanic_argument("expected"))?
                .to_owned();
            let cost_milli = power
                .get("cost_milli")
                .and_then(Value::as_i64)
                .filter(|cost| *cost >= 0)
                .ok_or_else(|| invalid_mechanic_argument("expected"))?;
            let balance_milli = power
                .get("balance_milli")
                .and_then(Value::as_i64)
                .ok_or_else(|| invalid_mechanic_argument("expected"))?;
            let remainder_micro = power
                .get("remainder_micro")
                .and_then(Value::as_i64)
                .filter(|remainder| {
                    (-(crate::POWER_REMAINDER_LIMIT - 1)..=(crate::POWER_REMAINDER_LIMIT - 1))
                        .contains(remainder)
                })
                .and_then(|remainder| i16::try_from(remainder).ok())
                .ok_or_else(|| invalid_mechanic_argument("expected"))?;
            InteractionPaymentExpectation::Power {
                power_id,
                cost_milli,
                balance_milli,
                remainder_micro,
            }
        }
        _ => return Err(invalid_mechanic_argument("expected")),
    };
    Ok(Command::UseGovernmentInteraction {
        country: country.to_owned(),
        mechanic_id,
        interaction_id,
        expected: InteractionExpectation {
            government_kind: government_kind.to_owned(),
            serial,
            payment,
            token,
            ready_on,
            cooldown_years,
            subject_reward: expected_map
                .get("subject_reward")
                .map(|value| {
                    serde_json::from_value(value.clone())
                        .map_err(|_| invalid_mechanic_argument("expected"))
                })
                .transpose()?,
        },
    })
}

fn invalid_policy_argument(field: &str) -> Failure {
    Failure::new(
        "command.invalid_argument",
        format!("Invalid argument: {field}"),
    )
}

fn policy_identifier(value: Option<&Value>, field: &str) -> Result<String, Failure> {
    value
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty() && text.trim() == *text)
        .map(str::to_owned)
        .ok_or_else(|| invalid_policy_argument(field))
}

fn policy_u32(value: Option<&Value>, field: &str) -> Result<u32, Failure> {
    value
        .and_then(Value::as_u64)
        .and_then(|value| u32::try_from(value).ok())
        .ok_or_else(|| invalid_policy_argument(field))
}

fn policy_u64(value: Option<&Value>, field: &str) -> Result<u64, Failure> {
    value
        .and_then(Value::as_u64)
        .ok_or_else(|| invalid_policy_argument(field))
}

fn policy_date(value: Option<&Value>, field: &str) -> Result<GameDate, Failure> {
    match value {
        Some(value @ Value::String(_)) => serde_json::from_value::<GameDate>(value.clone())
            .map_err(|_| invalid_policy_argument(field)),
        _ => Err(invalid_policy_argument(field)),
    }
}

fn optional_policy_date(value: Option<&Value>, field: &str) -> Result<Option<GameDate>, Failure> {
    match value {
        Some(Value::Null) => Ok(None),
        Some(value @ Value::String(_)) => serde_json::from_value::<GameDate>(value.clone())
            .map(Some)
            .map_err(|_| invalid_policy_argument(field)),
        _ => Err(invalid_policy_argument(field)),
    }
}

/// 严格解析 `set_policy`：动作国只取当前玩家，完整 `expected` 必须与
/// `PolicyExpectation` 同形，拒绝未知字段、错类型、伪造国家与畸形日期。
fn decode_set_policy(values: &Map<String, Value>, country: &str) -> Result<Command, Failure> {
    for key in values.keys() {
        match key.as_str() {
            "policy_id" | "active" | "expected" => {}
            "country" => {
                let Some(explicit) = values.get("country").and_then(Value::as_str) else {
                    return Err(invalid_policy_argument("country"));
                };
                if explicit != country {
                    return Err(Failure::new(
                        crate::PolicyBlock::InvalidScope.error_code(),
                        "Only the active player country can set its own policies",
                    ));
                }
            }
            other => return Err(invalid_policy_argument(other)),
        }
    }
    let policy_id = policy_identifier(values.get("policy_id"), "policy_id")?;
    let active = values
        .get("active")
        .and_then(Value::as_bool)
        .ok_or_else(|| invalid_policy_argument("active"))?;
    let expected_map = values
        .get("expected")
        .and_then(Value::as_object)
        .ok_or_else(|| invalid_policy_argument("expected"))?;
    const EXPECTED_KEYS: [&str; 15] = [
        "policy_id",
        "active",
        "date",
        "revision",
        "power",
        "previous_started_on",
        "limit",
        "free",
        "used",
        "total_limit",
        "total_used",
        "balance_before",
        "charge_now",
        "monthly_after",
        "earliest_revoke_on",
    ];
    if expected_map.len() != EXPECTED_KEYS.len()
        || EXPECTED_KEYS
            .iter()
            .any(|key| !expected_map.contains_key(*key))
    {
        return Err(invalid_policy_argument("expected"));
    }
    let expected_policy_id = policy_identifier(expected_map.get("policy_id"), "expected")?;
    let expected_active = expected_map
        .get("active")
        .and_then(Value::as_bool)
        .ok_or_else(|| invalid_policy_argument("expected"))?;
    let date = policy_date(expected_map.get("date"), "expected")?;
    let revision = policy_u64(expected_map.get("revision"), "expected")?;
    let power = match expected_map.get("power") {
        Some(Value::String(text)) => match text.as_str() {
            "adm" => crate::MonarchPowerKind::Adm,
            "dip" => crate::MonarchPowerKind::Dip,
            "mil" => crate::MonarchPowerKind::Mil,
            _ => return Err(invalid_policy_argument("expected")),
        },
        _ => return Err(invalid_policy_argument("expected")),
    };
    let previous_started_on =
        optional_policy_date(expected_map.get("previous_started_on"), "expected")?;
    let limit = policy_u32(expected_map.get("limit"), "expected")?;
    let free = policy_u32(expected_map.get("free"), "expected")?;
    let used = policy_u32(expected_map.get("used"), "expected")?;
    let total_limit = policy_u32(expected_map.get("total_limit"), "expected")?;
    let total_used = policy_u32(expected_map.get("total_used"), "expected")?;
    let balance_before = policy_u32(expected_map.get("balance_before"), "expected")?;
    let charge_now = policy_u64(expected_map.get("charge_now"), "expected")?;
    let monthly_after = policy_u64(expected_map.get("monthly_after"), "expected")?;
    let earliest_revoke_on =
        optional_policy_date(expected_map.get("earliest_revoke_on"), "expected")?;
    Ok(Command::SetPolicy {
        country: country.to_owned(),
        policy_id,
        active,
        expected: crate::PolicyExpectation {
            policy_id: expected_policy_id,
            active: expected_active,
            date,
            revision,
            power,
            previous_started_on,
            limit,
            free,
            used,
            total_limit,
            total_used,
            balance_before,
            charge_now,
            monthly_after,
            earliest_revoke_on,
        },
    })
}

fn invalid_fervor_argument(field: &str) -> Failure {
    Failure::new(
        "command.invalid_argument",
        format!("Invalid argument: {field}"),
    )
}

/// 严格解析 `set_fervor_focus`：动作国只取当前席位，完整 `expected` 必须与
/// `FervorExpectation` 同形，拒绝未知字段、错类型与额外目标。
fn decode_fervor_focus(values: &Map<String, Value>, country: &str) -> Result<Command, Failure> {
    for key in values.keys() {
        match key.as_str() {
            "focus_id" | "active" | "expected" => {}
            "country" => {
                let Some(explicit) = values.get("country").and_then(Value::as_str) else {
                    return Err(invalid_fervor_argument("country"));
                };
                if explicit != country {
                    return Err(Failure::new(
                        crate::FaithBlock::InvalidScope.error_code(),
                        "Only the active player country can set its own fervor focus",
                    ));
                }
            }
            other => return Err(invalid_fervor_argument(other)),
        }
    }
    let focus_id = values
        .get("focus_id")
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty() && text.trim() == *text)
        .ok_or_else(|| invalid_fervor_argument("focus_id"))?
        .to_owned();
    let active = values
        .get("active")
        .and_then(Value::as_bool)
        .ok_or_else(|| invalid_fervor_argument("active"))?;
    let expected_map = values
        .get("expected")
        .and_then(Value::as_object)
        .ok_or_else(|| invalid_fervor_argument("expected"))?;
    const EXPECTED_KEYS: [&str; 7] = [
        "focus_id",
        "active",
        "religion",
        "revision",
        "balance_micro",
        "cost_micro",
        "previously_active",
    ];
    if expected_map.len() != EXPECTED_KEYS.len()
        || EXPECTED_KEYS
            .iter()
            .any(|key| !expected_map.contains_key(*key))
    {
        return Err(invalid_fervor_argument("expected"));
    }
    let expected_focus = expected_map
        .get("focus_id")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| invalid_fervor_argument("expected"))?
        .to_owned();
    let expected_active = expected_map
        .get("active")
        .and_then(Value::as_bool)
        .ok_or_else(|| invalid_fervor_argument("expected"))?;
    let religion = expected_map
        .get("religion")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid_fervor_argument("expected"))?
        .to_owned();
    let revision = expected_map
        .get("revision")
        .and_then(Value::as_u64)
        .ok_or_else(|| invalid_fervor_argument("expected"))?;
    let balance_micro = expected_map
        .get("balance_micro")
        .and_then(Value::as_i64)
        .ok_or_else(|| invalid_fervor_argument("expected"))?;
    let cost_micro = expected_map
        .get("cost_micro")
        .and_then(Value::as_i64)
        .ok_or_else(|| invalid_fervor_argument("expected"))?;
    let previously_active = expected_map
        .get("previously_active")
        .and_then(Value::as_bool)
        .ok_or_else(|| invalid_fervor_argument("expected"))?;
    Ok(Command::SetFervorFocus {
        country: country.to_owned(),
        focus_id,
        active,
        expected: FervorExpectation {
            focus_id: expected_focus,
            active: expected_active,
            religion,
            revision,
            balance_micro,
            cost_micro,
            previously_active,
        },
    })
}
