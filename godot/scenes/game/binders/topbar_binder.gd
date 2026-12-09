# SPDX-License-Identifier: GPL-3.0-only
class_name TopbarBinder
extends Control

const TOOLTIPS := {
	"treasury": {"id": "finance.treasury", "scope": "player"},
	"manpower": {"id": "country.manpower", "scope": "player"},
	"adm": {"id": "country.power.adm", "scope": "player"},
	"dip": {"id": "country.power.dip", "scope": "player"},
	"mil": {"id": "country.power.mil", "scope": "player"},
	"stability": {"id": "country.stability", "scope": "player"},
}
const BINDINGS := {
	"treasury": {"aliases": ["text_gold"], "text": "finances.treasury", "tooltip_ref": TOOLTIPS.treasury,
		"color": {"if_true": "finances.treasury_negative", "true": "debt", "false": "positive"}},
	"monthly_balance": {"aliases": ["text_monthly_balance"], "text": "finances.monthly_balance",
		"tooltip_ref": TOOLTIPS.treasury,
		"color": {"if_true": "finances.balance_negative", "true": "debt", "false": "positive"}},
	"monthly_tax": {"text": "finances.monthly_tax"},
	"army_maintenance": {"text": "finances.army_maintenance"},
	"treasury_icon": {"aliases": ["icon_gold"], "tooltip_ref": TOOLTIPS.treasury,
		"sprite_frame": {"frame_if": "finances.treasury_negative", "true": 2, "false": 1}},
	"monthly_balance_icon": {"sprite_frame": {"frame_if": "finances.balance_negative", "true": 2, "false": 1}},
	"manpower": {"aliases": ["text_manpower"], "text": "manpower.available", "tooltip_ref": TOOLTIPS.manpower},
	"admin_power": {"aliases": ["text_ADM"], "text": "politics.adm", "tooltip_ref": TOOLTIPS.adm},
	"diplomatic_power": {"aliases": ["text_DIP"], "text": "politics.dip", "tooltip_ref": TOOLTIPS.dip},
	"military_power": {"aliases": ["text_MIL"], "text": "politics.mil", "tooltip_ref": TOOLTIPS.mil},
	"stability": {"aliases": ["text_stability"], "text": "politics.stability", "tooltip_ref": TOOLTIPS.stability},
	"diplomats": {"aliases": ["text_diplomats"], "text": {"loc": "外交官：{0}/{1}", "args": ["diplomacy.country.diplomats_available", "diplomacy.country.diplomats_total"]}, "tooltip_ref": {"id": "diplomacy.diplomats", "scope": "player"}},
	"boost_stability": {"button_text": {"value": "提升稳定度"}, "tooltip_ref": TOOLTIPS.stability},
	"open_economy": {"button_text": {"value": "财政"}, "disabled": {"path": "finances.treasury", "predicate": "eq", "operand": null}},
	"open_diplomacy": {"button_text": {"value": "外交"}},
}
const ACTIONS := {
	"boost_stability": {"trigger": "click", "command": "boost_stability",
		"disabled": {"not": "politics.can_boost_stability"}, "feedback_channel": "topbar"},
	"open_economy": {"trigger": "click", "command": "open_economy", "feedback_channel": "topbar"},
	"open_diplomacy": {"trigger": "click", "command": "open_diplomacy", "feedback_channel": "topbar"},
}
const CAPTIONS := {"treasury": "国库", "monthly_balance": "月净收支", "manpower": "人力",
	"admin_power": "行政", "diplomatic_power": "外交", "military_power": "军事", "stability": "稳定度"}

var runtime: UiRuntime
var view: UiView
var _toggle_economy: Callable
var _toggle_diplomacy: Callable
var _feedback_id: int


func setup(directory: String, toggle_economy: Callable = Callable(), toggle_diplomacy: Callable = Callable()) -> void:
	if view != null:
		return
	_toggle_economy = toggle_economy
	_toggle_diplomacy = toggle_diplomacy
	runtime = UiRuntime.new()
	add_child(runtime)
	var original := _open_original(directory)
	var speed_controls := get_node_or_null("SpeedControlsBinder") as SpeedControlsBinder
	if speed_controls != null:
		speed_controls.setup(runtime, runtime.view if original else null)
	var bindings := BINDINGS.duplicate()
	var rows: Array = []
	for name: String in CAPTIONS:
		if not original or runtime.view.get_control_any(_names(name)) == null:
			if original:
				runtime.diagnostics.missing_control(name)
			rows.append(UiSpec.row("", {"gap": 4}, [UiSpec.text("", {"text": CAPTIONS[name]}), UiSpec.text(name)]))
	var buttons: Array = []
	for name: String in ACTIONS:
		if not original or not runtime.view.get_control(name) is BaseButton:
			if original:
				runtime.diagnostics.missing_control(name)
			buttons.append(UiSpec.button(name))
	if not original:
		for name in ["monthly_tax", "army_maintenance", "treasury_icon", "monthly_balance_icon"]:
			bindings.erase(name)
		_open_slots(runtime, rows, buttons)
	elif not rows.is_empty() or not buttons.is_empty():
		var supplement := UiRuntime.new()
		runtime.view.root.add_child(supplement)
		_open_slots(supplement, rows, buttons)
		# The mounted EU4 root spans the map. Lay out the extra row below the visible HUD, not below that root.
		supplement.set_anchors_and_offsets_preset(Control.PRESET_TOP_LEFT)
		var summary := supplement.find_named("topbar_summary")
		supplement.position.y = size.y
		var fit_summary := func() -> void:
			custom_minimum_size.y = supplement.position.y + summary.get_combined_minimum_size().y
		summary.minimum_size_changed.connect(fit_summary)
		fit_summary.call()
	for name in ["text_prestige", "text_merchants", "text_sailors", "text_diplomats", "text_missionaries"]:
		if runtime.view.has_control(name):
			runtime.view.set_text(name, "—")
			runtime.view.set_tooltip(name, "M2 待接入")
	view = runtime.view
	var context := GameSession.ui_root_context.create_child("topbar")
	runtime.attach_context(context)
	for slice in ["finances", "manpower", "politics", "diplomacy.country"]:
		context.subscribe(slice, "player")
	runtime.bind_sheet({"BINDINGS": bindings, "ACTIONS": ACTIONS}, context, _dispatch)
	_feedback_id = GameSession.ui_feedback_bus.register_consumer("topbar", _show_error)


func _exit_tree() -> void:
	GameSession.ui_feedback_bus.unregister_consumer("topbar", _feedback_id)


func _open_original(directory: String) -> bool:
	if runtime.open(directory, "interface/topbar.gui", GameSession.assets):
		for name in ["topbar", "augustus_topbar"]:
			if runtime.view.has_control(name):
				runtime.show_window(name)
				return true
		runtime.diagnostics.missing_control("topbar")
	return false


func _open_slots(target: UiRuntime, rows: Array, buttons: Array) -> void:
	target.open_spec(UiSpec.document("m1.topbar", [UiSpec.panel("topbar_summary", {"gap": 4}, [
		UiSpec.row("resources", {"gap": 8}, rows), UiSpec.row("actions", {"gap": 6}, buttons),
		UiSpec.text("topbar_error"),
	])]), GameSession.ui_font_cache)


func _names(name: String) -> Array[String]:
	return Array(BINDINGS[name].get("aliases", []) + [name], TYPE_STRING, "", null)


func _dispatch(command: String, args: Dictionary) -> Dictionary:
	if view.has_control("topbar_error"):
		view.set_text("topbar_error", "")
	if command == "open_economy":
		if _toggle_economy.is_valid():
			_toggle_economy.call()
		return {"ok": true}
	if command == "open_diplomacy":
		if _toggle_diplomacy.is_valid():
			_toggle_diplomacy.call()
		return {"ok": true}
	return GameSession.dispatch_command(command, args)


func _show_error(_code: String, message: String) -> void:
	if view.has_control("topbar_error"):
		view.set_text("topbar_error", message)
		return
	var dialog := AcceptDialog.new()
	dialog.dialog_text = message
	add_child(dialog)
	dialog.confirmed.connect(dialog.queue_free)
	dialog.canceled.connect(dialog.queue_free)
	dialog.popup_centered()
