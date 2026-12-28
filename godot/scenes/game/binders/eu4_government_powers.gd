# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const Progress := preload("res://ui/runtime/ui_progress.gd")
const LIST := "specific_governments_list"
const BACKGROUND := "government_mechanics_bg"

var _view: UiView
var _directory: String
var _list: ScrollContainer
var _templates_loaded := false
var _layout: Array[String] = []
var _rows: Array[Node] = []
var _bars: Dictionary[int, TextureProgressBar] = {}


func setup(runtime: UiRuntime, directory: String) -> void:
	_view = runtime.view
	_directory = directory
	_list = _view.get_control(LIST) as ScrollContainer
	if _list != null:
		_list.hide()
		_list.get_viewport().size_changed.connect(_place_list)
		_place_list()
	if _view.has_control(BACKGROUND):
		_view.set_visible(BACKGROUND, false)


func _place_list() -> void:
	var origin := _view.runtime.position_marker(LIST + "_position", _list)
	if origin.is_finite():
		_list.position = origin


func present(_change: Dictionary) -> void:
	if _list == null:
		return
	var data: Dictionary = GameSession.session.get_government_powers()
	var powers: Array = data.get("powers", []) \
			if data.get("tag", "") == GameSession.get_player_country() else []
	if not powers.is_empty() and not _templates_loaded and data.get("documents") is Array:
		for path: String in data.documents:
			if not _view.runtime.register_templates_from(_directory, path, GameSession.assets):
				_view.diagnostics.skipped_binding("government:" + path)
		_templates_loaded = true
	var layout: Array[String] = []
	for power: Dictionary in powers:
		layout.append(power.gui)
	if layout != _layout:
		_rebuild(layout)
	for index: int in _bars:
		var bar := _bars[index]
		var meter := bar.get_parent() as TextureRect
		var power: Dictionary = powers[index]
		# 缺少结算报价时只显示原版底图，避免将未知余额当作零。
		bar.visible = power.value_milli != null
		meter.texture = null if bar.visible else bar.texture_under
		if bar.visible:
			bar.min_value = power.min_milli
			bar.max_value = power.max_milli
			bar.value = power.value_milli
		GameSession.ui_tooltip_manager.set_text_tooltip(meter, power.tooltip, power.detail)


func _rebuild(layout: Array[String]) -> void:
	UiListController.retire_rows(_rows)
	_rows.clear()
	_bars.clear()
	_layout = layout
	for index in layout.size():
		var row := _view.mount_clipped_list_template(layout[index], LIST, _list)
		if row == null:
			continue
		_rows.append(row)
		var interaction := _view.get_control_in(row, "government_interaction_button") as BaseButton
		if interaction != null:
			interaction.disabled = true
		var meter := _view.get_control_in(row, "government_power_bar") as TextureRect
		if meter == null:
			row.hide()
			_view.diagnostics.skipped_binding(layout[index] + ":government_power_bar")
			continue
		_bars[index] = Progress.attach(meter, _view.runtime.font_cache)
	_list.visible = not _bars.is_empty()
	if _view.has_control(BACKGROUND):
		_view.set_visible(BACKGROUND, _list.visible)
