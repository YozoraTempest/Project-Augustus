# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal active_closed

const PROGRESS := preload("res://ui/runtime/ui_progress.gd")
const DRAG := preload("res://ui/runtime/ui_window_drag.gd")
const REPORT := "EndOfLandCombatCompactPopup"
const ACTIVE := "combat"
const REPORT_SLOTS := ["our_side_shield_list", "enemy_side_shield_list"]
const SIDES := ["attacker", "defender"]

var _session: AugustusSession
var _directory := ""
var _flags: UiFlagCache
var _blocked: Callable
var _report: UiRuntime
var _active: UiRuntime
var _report_fallback: PanelContainer
var _active_fallback: PanelContainer
var _report_fallback_text: RichTextLabel
var _active_fallback_text: RichTextLabel
var _report_keys: Array[int] = []
var _active_keys: Array[int] = []
var _morale: Dictionary[String, TextureProgressBar] = {}
var _epoch := -1
var _cursor := 0
var _pending: Array[Dictionary] = []
var _shown_report := false
var _active_id := 0
var _dismissed_id := 0


func setup(directory: String, session: AugustusSession, blocked := Callable()) -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_session = session
	_directory = directory
	_blocked = blocked
	_flags = UiFlagCache.new(GameSession.assets)
	set_process(false)
	_report = _mount("interface/end_of_combat.gui", REPORT, "CenterOK", "combat_result_compact_bg")
	if _report != null:
		for slot: String in ["Settings", "DeclineButton", "AgreeButton", "icon_our_prestige", "icon_army_tradition",
				"icon_war_exhaustion", "our_prestige", "our_tradition", "our_exhaustion", "icon_enemy_prestige",
				"icon_army_tradition2", "icon_war_exhaustion2", "enemy_prestige", "enemy_tradition", "enemy_exhaustion"]:
			_hide_slot(_report.view, slot)
		_report.view.bind_button("CenterOK", _close_report)
		_report_keys = _keys(_report.view.get_control("CenterOK"))
		_report_keys.append_array(_keys(_report.view.get_control("DeclineButton")))
		DRAG.attach(_report.focus, _report.view.get_control("Line1"))
	else:
		_report_fallback_text = RichTextLabel.new()
		_report_fallback = _fallback(_report_fallback_text, _close_report)
		_report_keys = [KEY_ENTER, KEY_KP_ENTER, KEY_ESCAPE]
	_active = _mount("interface/combat.gui", ACTIVE, "closebutton", "combat_bg")
	if _active != null:
		_active.view.bind_button("closebutton", _close_active)
		_active_keys = _keys(_active.view.get_control("closebutton"))
		for slot: String in ["combat_naval_bg", "flagship_1", "flagship_2", "combat_terrain", "combat_terrain_frame",
				"combat_may_retreat", "phase_naval", "combat_width", "naval"]:
			_hide_slot(_active.view, slot)
		for side in SIDES:
			_prepare_active_side(side)
	else:
		_active_fallback_text = RichTextLabel.new()
		_active_fallback = _fallback(_active_fallback_text, _close_active)
		_active_keys = [KEY_ESCAPE]
	# 动态报告永远在进行中的面板之上。
	move_child(_report if _report != null else _report_fallback, -1)
	get_viewport().size_changed.connect(_layout)
	AppSettings.gui_scale_changed.connect(_layout)
	_layout()
	poll()


func poll() -> void:
	var delta := _session.poll_land_battle_reports(_epoch, _cursor)
	if delta.is_empty():
		return
	if delta.epoch != _epoch:
		_pending.clear()
		_close_report()
		_dismissed_id = 0
	_epoch = delta.epoch
	_cursor = delta.cursor
	_pending.append_array(delta.reports)
	_try_show_report()


func present_active(army_id: int, selection_changed := false) -> void:
	if selection_changed:
		_dismissed_id = 0
	var data := _session.get_active_land_battle(army_id) if army_id > 0 else {}
	_active_id = int(data.get("id", 0))
	var shown := _active_id > 0 and _active_id != _dismissed_id
	var panel: Control = _active if _active != null else _active_fallback
	panel.visible = shown
	if not shown:
		return
	var title := _battle_name(data.province_name)
	var phase := _loc("FIRE_PHASE", "火力") if data.fire_phase else _loc("SHOCK_PHASE", "冲击")
	if _active == null:
		var lines: PackedStringArray = [title, phase]
		for side in SIDES:
			lines.append("%s: %s · %d" % [_side_name(side), _country_names(data[side].countries),
				data[side].strength[0] + data[side].strength[1] + data[side].strength[2]])
		_show_fallback(_active_fallback, _active_fallback_text, lines)
		return
	_active.view.set_text("label_battlename", title)
	_active.view.set_text("phase_name", phase)
	for side in SIDES:
		_bind_active_side(side, data[side])


func close_from_key(event: InputEvent) -> bool:
	if not (event is InputEventKey and event.pressed and not event.echo):
		return false
	if get_viewport().gui_get_focus_owner() is LineEdit or get_viewport().gui_get_focus_owner() is TextEdit:
		return false
	var key: int = event.get_keycode_with_modifiers()
	if _shown_report and key in _report_keys:
		_close_report()
		return true
	if not _shown_report and _active_id > 0 and _active_id != _dismissed_id and key in _active_keys:
		_close_active()
		return true
	return false


func is_active_open() -> bool:
	return _active_id > 0 and _active_id != _dismissed_id


func _process(_delta: float) -> void:
	_try_show_report()


func _try_show_report() -> void:
	set_process(not _shown_report and not _pending.is_empty())
	if not is_processing() or (_blocked.is_valid() and _blocked.call()):
		return
	var data: Dictionary = _pending.pop_front()
	_shown_report = true
	set_process(false)
	var title := _battle_name(data.province_name)
	var result := "战斗结束"
	if data.won != null:
		result = _loc("YOU_WON", "胜利") if data.won else _loc("YOU_LOST", "失败")
	if _report == null:
		var lines: PackedStringArray = [title, result]
		for side: Dictionary in data.sides:
			lines.append("%s · %s" % [_country_names(side.countries), _losses(side.losses)])
		_show_fallback(_report_fallback, _report_fallback_text, lines)
		return
	_report.view.set_text("Line1", title)
	_report.view.set_text("winORLose", result)
	for index in REPORT_SLOTS.size():
		var side: Dictionary = data.sides[index]
		_report.view.set_text("OurLost" if index == 0 else "EnemyLost", _losses(side.losses))
		var box := _report.view.get_control(REPORT_SLOTS[index])
		if box != null:
			_report.view.bind_overlapping(REPORT_SLOTS[index], side.countries, _bind_report_flag)
	_report.show()


func _close_report() -> void:
	_shown_report = false
	(_report if _report != null else _report_fallback).hide()
	set_process(not _pending.is_empty())


func _close_active() -> void:
	_dismissed_id = _active_id
	(_active if _active != null else _active_fallback).hide()
	active_closed.emit()


func _mount(path: String, branch: String, close: String, background: String) -> UiRuntime:
	var loaded := GameSession.assets.load_ui_document(_directory, path) if not _directory.is_empty() else {}
	if not loaded.get("ok", false):
		return null
	var document: Dictionary = loaded.document.duplicate()
	# 原版顶部／中心／下边锚点已经包含窗口的负偏移。
	document.coordinate_space = "baseline_1080"
	var runtime := UiRuntime.new()
	runtime.responsive = true
	runtime.hide()
	add_child(runtime)
	GameSession.ui_font_cache.use_directory(_directory)
	if runtime.open_spec(document, GameSession.ui_font_cache, branch):
		runtime.show_window(branch)
		var art := runtime.view.get_control(background) as TextureRect
		if art != null and art.texture != null and runtime.view.get_control(close) is Button:
			runtime.focus.mouse_filter = Control.MOUSE_FILTER_STOP
			return runtime
	runtime.free()
	return null


func _prepare_active_side(side: String) -> void:
	var view := _active.view
	var panel := view.get_control(side)
	if panel == null:
		return
	for child: Control in panel.get_children():
		var slot := str(child.get_meta("eu4_name", ""))
		if slot not in ["shield", "morale", "morale_frame", "morale_label", "maxmorale_icon", "maxmorale_value",
				"unit_type_1", "unit_type_2", "unit_type_3", "unit_type_1_value", "unit_type_2_value", "unit_type_3_value"]:
			child.hide()
	for index in 3:
		var icon := view.get_control_in(panel, "unit_type_%d" % (index + 1)) as TextureRect
		if icon == null:
			continue
		var definition: Dictionary = icon.get_meta("ui_declared_layout", {})
		if definition.get("style", {}).get("frame") == null:
			icon.texture = _active.font_cache.inline_icon(str(icon.get_meta("eu4_sprite")), index + 1)
	var source := view.get_control_in(panel, "morale") as TextureRect
	if source == null:
		return
	var sprite: String = source.get_meta("eu4_sprite", "")
	var art := GameSession.assets.resolve_eu4_sprite(sprite)
	var bar := TextureProgressBar.new()
	bar.mouse_filter = Control.MOUSE_FILTER_STOP
	bar.max_value = 1.0
	bar.step = 0.0
	bar.texture_progress = _active.font_cache.texture_from_path(str(art.get("absolute_path_1", "")))
	bar.texture_under = _active.font_cache.texture_from_path(str(art.get("absolute_path_2", "")))
	bar.nine_patch_stretch = true
	source.self_modulate.a = 0.0
	source.add_child(bar)
	bar.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	PROGRESS.bind(bar, _active.font_cache, sprite)
	_morale[side] = bar


func _bind_active_side(side: String, data: Dictionary) -> void:
	var view := _active.view
	var panel := view.get_control(side)
	if panel == null:
		return
	var shield := view.get_control_in(panel, "shield") as Button
	if shield != null and not data.countries.is_empty():
		_paint_flag(shield, data.countries[0].tag)
		shield.tooltip_text = "%s: %s" % [_side_name(side), _country_names(data.countries)]
		shield.mouse_filter = Control.MOUSE_FILTER_STOP
		shield.mouse_default_cursor_shape = Control.CURSOR_ARROW
	for index: int in data.strength.size():
		view.set_text_in_any(panel, ["unit_type_%d_value" % (index + 1)], str(data.strength[index]))
	view.set_text_in_any(panel, ["maxmorale_value"], "%.2f" % (data.max_morale / 1000.0))
	if _morale.has(side):
		var bar := _morale[side]
		bar.value = float(data.morale) / maxf(1.0, float(data.max_morale))
		bar.tooltip_text = "%s %.2f / %.2f" % [_loc("COMBAT_MORALE", "士气："), data.morale / 1000.0, data.max_morale / 1000.0]


func _bind_report_flag(row: Control, country: Dictionary) -> void:
	var template := row.get_node_or_null("ShieldItem") as Control
	if template == null:
		template = _report.instance_template("diplo_shield_item", row)
		if template == null:
			return
		template.name = "ShieldItem"
	var shield := _report.view.get_control_in(template, "shield") as Button
	if shield == null:
		return
	_paint_flag(shield, country.tag)
	shield.tooltip_text = country.name
	shield.mouse_filter = Control.MOUSE_FILTER_STOP
	shield.mouse_default_cursor_shape = Control.CURSOR_ARROW
	row.custom_minimum_size = (template.position + shield.position + shield.size).max(Vector2.ZERO)


func _paint_flag(shield: Button, tag: String) -> void:
	var texture := _flags.get_flag(_directory, tag, str(shield.get_meta("eu4_sprite", "")))
	shield.text = "" if texture != null else tag
	var style: StyleBoxTexture
	if texture != null:
		style = StyleBoxTexture.new()
		style.texture = texture
	for state in ["normal", "hover", "pressed", "focus", "disabled"]:
		if style != null:
			shield.add_theme_stylebox_override(state, style)
		else:
			shield.remove_theme_stylebox_override(state)
	UiFlagCache.fit_host(shield, texture)
	shield.focus_mode = Control.FOCUS_NONE


func _layout() -> void:
	var extent := get_viewport_rect().size
	for runtime in [_active, _report]:
		if runtime != null:
			var bounds: Vector2 = runtime.focus.size.max(Vector2.ONE)
			runtime.fit_window(extent, minf(AppSettings.gui_scale, minf(extent.x / bounds.x, extent.y / bounds.y)))
	if _active_fallback != null:
		_active_fallback.set_anchors_and_offsets_preset(Control.PRESET_BOTTOM_LEFT, Control.PRESET_MODE_MINSIZE)
	if _report_fallback != null:
		_report_fallback.set_anchors_and_offsets_preset(Control.PRESET_CENTER, Control.PRESET_MODE_MINSIZE)


func _fallback(label: RichTextLabel, close: Callable) -> PanelContainer:
	var panel := PanelContainer.new()
	var body := VBoxContainer.new()
	label.fit_content = true
	label.scroll_active = false
	label.autowrap_mode = TextServer.AUTOWRAP_OFF
	var button := Button.new()
	button.text = GameSession.assets.localise_eu4("OK")
	if button.text.is_empty():
		button.text = "确定"
	panel.add_child(body)
	body.add_child(label)
	body.add_child(button)
	button.pressed.connect(close)
	panel.hide()
	add_child(panel)
	return panel


func _show_fallback(panel: PanelContainer, label: RichTextLabel, lines: PackedStringArray) -> void:
	UiRichText.set_source(label, "\n".join(lines), GameSession.ui_font_cache)
	panel.reset_size()
	panel.show()
	_layout()


func _hide_slot(view: UiView, slot: String) -> void:
	var control := view.get_control(slot)
	if control != null:
		control.hide()


func _keys(button: Control) -> Array[int]:
	var result: Array[int] = []
	if button == null:
		return result
	var keys := [str(button.get_meta("eu4_shortcut", ""))]
	var definition: Dictionary = button.get_meta("ui_declared_layout", {})
	for field: Dictionary in definition.get("extensions", []):
		if str(field.key).to_lower() == "extra_shortcut":
			keys.append(str(field.value.get("value", "")))
	for text: String in keys:
		var key := KEY_ENTER if text.to_upper() == "RETURN" else OS.find_keycode_from_string(text)
		if key != KEY_NONE:
			result.append(key)
		if key == KEY_ENTER:
			result.append(KEY_KP_ENTER)
	return result


func _battle_name(province: String) -> String:
	return "%s %s" % [_loc("BATTLE_OF", "陆战："), province]


func _losses(count: int) -> String:
	return _loc("COMPACT_BATTLE_RESULT_LOSSES", "损失：$NUMBER$").replace("$NUMBER$", str(count))


func _side_name(side: String) -> String:
	return _loc(side.to_upper(), "进攻方" if side == "attacker" else "防守方")


func _country_names(countries: Array) -> String:
	return "、".join(countries.map(func(country: Dictionary) -> String: return country.name))


func _loc(key: String, fallback: String) -> String:
	var text := GameSession.assets.localisation_source(key)
	return fallback if text.is_empty() else text
