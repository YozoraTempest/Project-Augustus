# SPDX-License-Identifier: GPL-3.0-only
extends Node

const LIST := "revolters_listbox"
const DETAIL := "cv_governmentrebels_handlerebels"
const ACTIVE := "countrystabilityview_revolterlistitem"
const POSSIBLE := "countrystabilityview_nonactiverevolterlistitem"
const ACTIONS := {
	"accept_rebel_demands": "acceptdemands",
	"harsh_treatment": "harshtreatments",
	"provoke_revolt": "provokerevolt",
}
const DOMAINS := (AugustusSession.DIRTY_REBELS | AugustusSession.DIRTY_MONARCH_PWR
	| AugustusSession.DIRTY_MILITARY | AugustusSession.DIRTY_MAP_CONTROL)
const Progress := preload("res://ui/runtime/ui_progress.gd")
const StockDialog := preload("res://scenes/save/stock_dialog.gd")

var _view: UiView
var _directory: String
var _flags: UiFlagCache
var _list: ScrollContainer
var _detail: Control
var _demand: Control
var _actions: Dictionary[String, BaseButton] = {}
var _models: Dictionary = {}
var _rows: Dictionary = {}
var _meters: Dictionary = {}
var _selected := 0
var _pending := false
var _subscription: int


func setup(view: UiView, directory: String) -> void:
	_view = view
	_directory = directory
	_flags = UiFlagCache.new(GameSession.assets)
	_list = view.get_control(LIST)
	_detail = view.get_control(DETAIL)
	if _list.get_meta("ui_declared_layout").layout.responsive_rules.is_empty():
		get_viewport().size_changed.connect(_fit_list)
		_fit_list()
	_detail.hide()
	view.get_control_in(_detail, "domesticpanel_overlay").mouse_filter = Control.MOUSE_FILTER_STOP
	view.bind_button_in_any(_detail, ["back_button"], _select.bind(0))
	_demand = view.mount_clipped_list_template("demand_entry", "demands_listbox", _detail)
	for kind: String in ACTIONS:
		var row := view.mount_clipped_list_template(DETAIL + "_" + ACTIONS[kind], "handle_listbox", _detail)
		if row != null:
			_actions[kind] = view.get_control_in(row, "accept")
			view.bind_button_in_any(row, ["accept"], _dispatch.bind(kind))
	_subscription = GameSession.ui_refresh.register(self, [view.root], _matches, _refresh)


func _fit_list() -> void:
	var extension := 0.0
	for band in ["huge", "large"]:
		var marker := _view.runtime.position_marker("countrystabilityview_scaling_%s_min_inc" % band)
		if get_viewport().get_visible_rect().size.y >= marker.x:
			extension = marker.y
			break
	_list.size.y = _list.get_meta("eu4_box").y + extension


func _matches(change: Dictionary) -> bool:
	# A one-month treatment cooldown can expire between monthly updates.
	return (int(change.domains) & DOMAINS) != 0 or (change.get("date_changed", false)
		and _models.values().any(func(model: Dictionary) -> bool: return model.harsh_cooldown))


func _refresh(change: Dictionary) -> void:
	if change.get("reset", false):
		_selected = 0
		_pending = false
	var next := {}
	var rebuild := false
	for model: Dictionary in GameSession.session.get_country_rebels():
		var id: int = model.faction_id
		next[id] = model
		rebuild = rebuild or not _models.has(id) or _models[id].active != model.active
	_models = next
	# Active and possible factions have different authored row templates and heights.
	if rebuild or _rows.keys() != next.keys():
		UiListController.replace_contents(_list.get_node("Items"))
		_rows.clear()
		_meters.clear()
		for model: Dictionary in next.values():
			_add_row(model)
	for id: int in _rows:
		_update_row(_rows[id], next[id])
	_select(_selected)


func _add_row(model: Dictionary) -> void:
	var row := _view.instance_template(ACTIVE if model.active else POSSIBLE, _list)
	if row == null:
		return
	_view.runtime.clip_template_list_cross_axis(row)
	var id: int = model.faction_id
	_rows[id] = row
	for slot in ["subject_revolter_icon", "subject_revolter_shield"]:
		_view.get_control_in(row, slot).hide()
	if model.active:
		_meters[id] = Progress.attach(_view.get_control_in(row, "progress_target"), _view.runtime.font_cache)
	for slot in ["handlethem", "revolter_shield"]:
		_view.bind_button_in_any(row, [slot], _select.bind(id))
	_shield(row, model.flag)


func _shield(parent: Control, tag: String) -> void:
	var shield := _view.get_control_in(parent, "revolter_shield") as BaseButton
	var texture := _flags.bind_button(shield, _directory, tag, shield.get_meta("eu4_sprite"))
	UiFlagCache.fit_host(shield, texture)


func _update_row(row: Control, model: Dictionary) -> void:
	_view.set_text_in_any(row, ["name"], model.name)
	_view.set_text_in_any(row, ["progress_target_name"], model.demand)
	_view.set_text_in_any(row, ["uprising_progress"], "%d%%" % model.progress)
	_view.set_text_in_any(row, ["army_num"], str(model.men if model.active else model.expected_men))
	_view.set_text_in_any(row, ["controlled_provs", "provinces"], str(model.occupied if model.active else model.provinces))
	if model.active:
		_view.get_control_in(row, "army_leader").visible = model.has_leader
		var meter: TextureProgressBar = _meters[model.faction_id]
		meter.max_value = model.break_days
		meter.value = model.enforce_days
		GameSession.ui_tooltip_manager.set_text_tooltip(meter.get_parent(), model.enforce)
	GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control_in(row, "handlethem"), model.name, model.summary)


func _select(id: int) -> void:
	_selected = id if _models.has(id) else 0
	var shown := _selected != 0
	if UiRuntime.is_window_shown(_detail) != shown:
		UiRuntime.set_window_shown(_detail, shown)
	_list.visible = not shown
	if _view.has_control("sub_title"):
		_view.set_visible("sub_title", not shown)
	if not shown:
		return
	var model: Dictionary = _models[id]
	_shield(_detail, model.flag)
	_view.set_text_in_any(_detail, ["rebels_header"], model.name)
	_view.set_text_in_any(_detail, ["rebels_info"], model.summary)
	_view.set_text_in_any(_detail, ["uprising_progress"], "%d%%" % model.progress)
	_view.set_text_in_any(_detail, ["rebels_progress"], model.enforce)
	_view.set_text_in_any(_detail, ["rebelsize_desc"], model.size_text)
	_view.set_text_in_any(_detail, ["onsiegewon_desc"], model.siege)
	_view.set_text_in_any(_demand, ["demand_text"], model.effects)
	for kind: String in _actions:
		var button := _actions[kind]
		button.disabled = _pending or not model[kind].enabled
		GameSession.ui_tooltip_manager.set_text_tooltip(button, model[kind].tooltip)


func _dispatch(kind: String) -> void:
	if _pending or not _models.has(_selected) or not _models[_selected][kind].enabled:
		return
	var model: Dictionary = _models[_selected]
	_pending = true
	_select(_selected)
	var result := await GameSession.dispatch_command(kind, {"faction_id": _selected})
	_pending = false
	GameSession.ui_refresh.request(_subscription)
	if not result.ok and _detail.is_visible_in_tree():
		StockDialog.open(_detail, model.name, result.message)
