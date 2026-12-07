# SPDX-License-Identifier: GPL-3.0-only
class_name TopbarBinder
extends Control

const UI_RUNTIME_SCRIPT := preload("res://ui/runtime/ui_runtime.gd")
const CREAM := Color(0.96, 0.91, 0.78)
const DEBT := Color(0.86, 0.28, 0.24)

var runtime: UiRuntime
var view: UiView
var _directory := ""
var _fallback_finance: Label
var _fallback_manpower: Label
var _fallback_panel: PanelContainer
var _speed_controls: SpeedControlsBinder


func setup(directory: String) -> void:
	_directory = directory
	_speed_controls = get_node_or_null("SpeedControlsBinder") as SpeedControlsBinder
	if GameSession.backend == null or GameSession.assets == null or directory.is_empty():
		_build_fallback()
		_setup_speed_controls()
		return
	runtime = UI_RUNTIME_SCRIPT.new()
	runtime.mouse_filter = Control.MOUSE_FILTER_PASS
	runtime.size = Vector2(748, 108)
	add_child(runtime)
	if not runtime.open(directory, "interface/topbar.gui", GameSession.assets) or not _show_window():
		runtime.queue_free()
		runtime = null
		_build_fallback()
	else:
		view = runtime.view
		_bind_named_controls()
	_setup_speed_controls()
	if not GameSession.clock_changed.is_connected(_refresh):
		GameSession.clock_changed.connect(_refresh)
	if not GameSession.world_changed.is_connected(_refresh):
		GameSession.world_changed.connect(_refresh)
	_refresh()


func _show_window() -> bool:
	if runtime == null or runtime.view == null:
		return false
	for window_name in ["topbar", "augustus_topbar"]:
		if runtime.view.has_control(window_name):
			runtime.show_window(window_name)
			return true
	return false


func _setup_speed_controls() -> void:
	if _speed_controls != null:
		_speed_controls.setup(runtime, view)


func _bind_named_controls() -> void:
	for name in ["admin_power", "text_ADM", "diplomatic_power", "text_DIP", "military_power", "text_MIL", "text_stability", "text_prestige", "text_merchants", "text_sailors", "text_diplomats", "text_missionaries"]:
		if view.has_control(name):
			view.set_text(name, "—")
			view.set_tooltip(name, "M1/M2 待接入")
			view.set_visible(name, true)


func _refresh() -> void:
	var country := GameSession.get_player_country()
	if country.is_empty() or GameSession.backend == null:
		if _fallback_finance != null:
			_fallback_finance.text = "国库：—"
		if _fallback_manpower != null:
			_fallback_manpower.text = "人力：—"
		return
	var finances: Dictionary = GameSession.backend.get_country_finances(country)
	var manpower: Dictionary = GameSession.backend.get_country_manpower(country)
	var treasury := _value(finances, "treasury")
	var negative := bool(finances.get("treasury_negative", false))
	var finance_tooltip := _finance_tooltip(finances)
	_set_text(["text_gold", "treasury"], treasury, DEBT if negative else CREAM)
	_set_tooltip(["text_gold", "treasury"], finance_tooltip)
	_set_sprite_frame(["icon_gold", "treasury_icon"], 2 if negative else 1)
	_set_tooltip(["icon_gold", "treasury_icon"], finance_tooltip)
	var available := _value(manpower, "available")
	var manpower_tooltip := "可用人力：%s\n人力上限：%s\n每月恢复：+%s" % [available, _value(manpower, "capacity"), _value(manpower, "monthly_recovery")]
	_set_text(["text_manpower", "manpower"], available, CREAM)
	_set_tooltip(["text_manpower", "manpower"], manpower_tooltip)
	if _fallback_finance != null:
		_fallback_finance.text = "国库：%s" % treasury
		_fallback_finance.tooltip_text = finance_tooltip
	if _fallback_manpower != null:
		_fallback_manpower.text = "人力：%s / %s" % [available, _value(manpower, "capacity")]
		_fallback_manpower.tooltip_text = manpower_tooltip


func _finance_tooltip(finances: Dictionary) -> String:
	return "国库：%s\n月度税收：+%s\n基础军费：-%s\n超额军费：-%s\n月度净收支：%s\n最近月结：%s\n最近结算明细：税收 +%s，基础军费 -%s，超额军费 -%s，净收支 %s\n结算日期：%s" % [
		_value(finances, "treasury"),
		_value(finances, "monthly_tax"),
		_value(finances, "base_army_maintenance"),
		_value(finances, "excess_army_maintenance"),
		_value(finances, "monthly_balance"),
		_value(finances, "last_settlement_month"),
		_value(finances, "last_tax"),
		_value(finances, "last_base_maintenance"),
		_value(finances, "last_excess_maintenance"),
		_value(finances, "last_balance"),
		_value(finances, "last_settlement_date"),
	]


func _value(values: Dictionary, key: String) -> String:
	var value: Variant = values.get(key, null)
	return "—" if value == null else str(value)


func _set_text(names: Array, text: String, color: Color = Color.TRANSPARENT) -> void:
	if view == null:
		return
	for name: String in names:
		if view.has_control(name):
			view.set_text(name, text, color)
			return


func _set_tooltip(names: Array, text: String) -> void:
	if view == null:
		return
	for name: String in names:
		if view.has_control(name):
			view.set_tooltip(name, text)
			return


func _set_sprite_frame(names: Array, frame: int) -> void:
	if view == null:
		return
	for name: String in names:
		if view.has_control(name):
			view.set_sprite_frame(name, frame)


func _build_fallback() -> void:
	if _fallback_panel != null:
		return
	_fallback_panel = PanelContainer.new()
	_fallback_panel.custom_minimum_size = Vector2(748, 72)
	add_child(_fallback_panel)
	var rows := VBoxContainer.new()
	rows.add_theme_constant_override("separation", 4)
	_fallback_panel.add_child(rows)
	var finance_row := HBoxContainer.new()
	finance_row.add_theme_constant_override("separation", 18)
	rows.add_child(finance_row)
	_fallback_finance = Label.new()
	_fallback_finance.text = "国库：—"
	_fallback_finance.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	finance_row.add_child(_fallback_finance)
	_fallback_manpower = Label.new()
	_fallback_manpower.text = "人力：—"
	finance_row.add_child(_fallback_manpower)
	var note := Label.new()
	note.text = "顶栏资产不可用，已切换为最小状态条"
	note.tooltip_text = "缺少 EU4 安装目录或界面资源"
	rows.add_child(note)
