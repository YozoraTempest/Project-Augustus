# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const UiValue := preload("res://ui/runtime/ui_value.gd")
const ArmyView := preload("res://scenes/game/binders/eu4_army_view.gd")
const ACTIONS := {
	"general": "button_recruit_general", "conquistador": "button_recruit_conquistador",
	"admiral": "button_recruit_admiral", "explorer": "button_recruit_explorer",
	"ruler": "button_makerulergeneral", "heir": "button_makeheirgeneral",
}
const SKILLS := ["fire", "shock", "maneuver", "siege"]

var _view: UiView
var _page: Control
var _state: Dictionary = {"country": ""}
var _fleet_names := PackedStringArray()
var _pending := false


func setup(runtime: UiRuntime, _directory: String) -> void:
	_view = runtime.view
	_page = _view.get_control("countrymilitaryview")
	var template := runtime.top_level_template("leader_list_entry")
	if template != null:
		template.custom_minimum_size.y = template.size.y
	for kind: String in ACTIONS:
		var button := _view.get_control_in(_page, ACTIONS[kind]) as BaseButton
		if button != null:
			button.disabled = true
			button.pressed.connect(_recruit.bind(kind, button))
	for skill: String in SKILLS:
		var icon := _view.get_control_in(_page, "icon_leader_" + skill)
		GameSession.ui_tooltip_manager.set_text_tooltip(icon, _loc(skill.to_upper()))


func present() -> void:
	if _page == null:
		return
	var data: Dictionary = {}
	if GameSession.is_started() and not GameSession.is_observer():
		data = GameSession.session.get_military_officers()
	if _state == data:
		return
	if _state.get("country") != data.get("country"):
		_fleet_names.clear()
		if not data.is_empty():
			_fleet_names = GameSession.backend.get_player_outliner_names().get("fleet_names", PackedStringArray())
	_state = data
	for branch: String in ["army", "navy"]:
		var text := _loc(branch.to_upper())
		if not data.is_empty():
			var count := int(data[branch])
			var free := int(data[branch + "_free"])
			text = _loc(branch.to_upper() + "_LEADER_LABEL").replace("$MISSION$", "") \
				.replace("$CURR$", UiValue.styled(str(count), "limit", count, free)) \
				.replace("$FREE$", UiValue.highlight(str(free)))
		_view.set_text_in_any(_page, [branch + "_label"], text)
	for kind: String in ACTIONS:
		var button := _view.get_control_in(_page, ACTIONS[kind]) as BaseButton
		if button == null:
			continue
		var action: Dictionary = data.get("actions", {}).get(kind, {})
		button.disabled = not action.get("enabled", false)
		var key := kind.to_upper()
		var tip := ""
		var details := ""
		if kind in ["ruler", "heir"]:
			tip = _loc("DEFINE_" + key + "_TO_GENERAL_EFFECT")
			if not str(action.get("name", "")).is_empty():
				tip += ": " + UiValue.highlight(action.name)
			elif kind == "heir":
				tip += "\n" + _loc("NO_HEIR")
			details = _loc("CONVERT_" + key + "_DRO")
		else:
			tip = _loc("RECRUIT_" + key)
			if action.has("cost"):
				tip = _loc("RECRUIT_" + key + "_IRO").replace("$COST$", str(action.cost)).strip_edges()
			elif action.has("message"):
				tip += "\n" + action.message
			elif action.get("reason") == "leader.exploration_unavailable":
				tip += "\n" + UiValue.negative(_loc("MODIFIER_MAY_EXPLORE"))
			details = _loc("RECRUIT_" + key + "_DRO")
		GameSession.ui_tooltip_manager.set_text_tooltip(button, tip, details)
	_view.bind_keyed_list("leaderlist", "leader_list_entry", data.get("leaders", []), "id", _bind_row, _page)


func _bind_row(row: Control, leader: Dictionary) -> void:
	var unit: Dictionary = leader.get("unit", {})
	var assignment := str(unit.get("name", ""))
	if unit.has("fleet_id"):
		assignment = _fleet_name(unit)
	_view.set_text_in_any(row, ["leader_name"], leader.name)
	_view.set_text_in_any(row, ["leader_assignment"], assignment)
	var kind := str(leader.kind)
	if not leader.role.is_empty():
		kind = leader.role
	var tip := _loc("FE_RULER" if kind == "ruler" else kind.to_upper()) + ": " + UiValue.highlight(leader.name)
	if leader.has("since"):
		tip += " (" + leader.since + ")"
	tip += "\n" + ArmyView.leader_stats(leader, leader.naval)
	tip += "\n" + (_loc("NOT_CURRENTLY_ASSIGNED") if unit.is_empty() else assignment + " — " + unit.location)
	if leader.has("personality"):
		tip += "\n" + _loc(leader.personality)
	for field: String in ["leader_gender", "leader_personality"]:
		var icon := _view.get_control_in(row, field)
		if icon != null:
			icon.hide()
	for field: String in ["leader_banner2", "leader_types", "leader_name", "leader_assignment"]:
		GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control_in(row, field), tip)
	var badge := _view.get_control_in(row, "leader_types")
	if badge != null and badge.has_meta("eu4_sprite_sheet"):
		_view.set_control_frame(badge, ["general", "admiral", "conquistador", "explorer", "ruler", "heir"].find(kind) + 1)
	for skill: String in SKILLS:
		var field := "leader_maneuever" if skill == "maneuver" else "leader_" + skill
		var icon := _view.get_control_in(row, field)
		if icon != null and icon.has_meta("eu4_sprite_sheet"):
			_view.set_control_frame(icon, int(leader[skill]) + 1)
	var dismiss: String = _loc("DISMISS") + ": " + leader.name
	if not leader.can_dismiss:
		var reason := str({"ruler": "NOTKING", "heir": "NOTHEIR"}.get(leader.role, "NOTCOMM"))
		dismiss = _loc("CV_MILITARY_DISMISS_LEADER_" + reason)
	_bind_button(row, "leader_dismiss", leader.can_dismiss, dismiss, "dismiss_officer", {"leader_id": leader.id})
	var detach := _loc("CV_MILITARY_DETACH_LEADER_NOATTACHED")
	if not unit.is_empty():
		detach = _loc("CV_MILITARY_DETACH").replace("$ARMY|Y$", UiValue.highlight(assignment)) \
			.replace("$LOCATION|Y$", UiValue.highlight(unit.location))
	var args := {"fleet_id": unit.get("fleet_id")} if leader.naval else {"army_id": unit.get("army_id")}
	_bind_button(row, "leader_detach", unit.get("can_detach", false), detach,
		"assign_admiral" if leader.naval else "assign_general", args)


func _fleet_name(unit: Dictionary) -> String:
	if unit.slot < _fleet_names.size():
		return _fleet_names[unit.slot].replace("$PROVINCE$", unit.location)
	var number := int(unit.slot) + 1
	var order := "TH"
	if (number % 100 < 11 or number % 100 > 13) and number % 10 <= 3:
		order = ["TH", "ST", "ND", "RD"][number % 10]
	return _loc("NAVY_NAME").replace("$NUM$", str(number)).replace("$ORDER$", _loc(order))


func _bind_button(row: Control, field: String, enabled: bool, tip: String, command: String, args: Dictionary) -> void:
	var button := _view.get_control_in(row, field) as BaseButton
	if button == null:
		return
	button.disabled = not enabled
	GameSession.ui_tooltip_manager.set_text_tooltip(button, tip)
	if not button.has_meta("officer_command"):
		button.pressed.connect(_row_action.bind(button))
	button.set_meta("officer_command", [command, args])


func _row_action(button: BaseButton) -> void:
	var action: Array = button.get_meta("officer_command")
	_dispatch(button, action[0], action[1])


func _recruit(kind: String, button: BaseButton) -> void:
	if kind in ["ruler", "heir"]:
		_dispatch(button, "appoint_court_general", {"heir": kind == "heir"})
	else:
		_dispatch(button, "recruit_officer", {"leader_kind": kind})


func _dispatch(button: BaseButton, command: String, args: Dictionary) -> void:
	if _pending or button.disabled or _state.get("country") != GameSession.get_player_country():
		return
	_pending = true
	var result := await GameSession.dispatch_command(command, args)
	_pending = false
	present()
	if not result.ok and is_instance_valid(button):
		GameSession.ui_tooltip_manager.set_text_tooltip(button, result.message)


func _loc(key: String) -> String:
	return GameSession.assets.localisation_source(key)
