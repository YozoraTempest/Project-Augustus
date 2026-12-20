# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal entrance_changed(title: String, mandate: int)
signal country_requested(tag: String)

const WINDOW := "celestial_window"
const SHIELD := "tributary_shield"
const BOX := "tributary_shield_box"
const DECREE := "celestial_decree_entry"
const REFORM := "celestial_decision_entry"
const DIRTY := AugustusSession.DIRTY_CELESTIAL | AugustusSession.DIRTY_GOVERNMENT \
	| AugustusSession.DIRTY_DIPLOMACY | AugustusSession.DIRTY_SCRIPT \
	| AugustusSession.DIRTY_MAP_CONTROL | AugustusSession.DIRTY_MODIFIERS \
	| AugustusSession.DIRTY_TREASURY | AugustusSession.DIRTY_MONARCH_PWR \
	| AugustusSession.DIRTY_PROVINCE_ECO | AugustusSession.DIRTY_DYNAMIC_COUNTRIES

var _runtime := UiRuntime.new()
var _view: UiView
var _window: Control
var _directory: String
var _flags: UiFlagCache
var _shield_sprite := ""
var _emperor_sprite := ""
var _order := preload("res://scenes/game/binders/celestial_order.gd").new()
var _data := {}


func setup(directory: String) -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_runtime.responsive = true
	add_child(_runtime)
	_directory = directory
	_flags = UiFlagCache.new(GameSession.assets)
	var loaded := GameSession.assets.load_ui_document(directory, "interface/celestialempireview.gui")
	if not loaded.get("ok", false):
		return
	var document: Dictionary = loaded.document.duplicate()
	document.coordinate_space = "baseline_1080"
	document.templates = document.templates.duplicate()
	for spec: Dictionary in document.roots:
		if spec.name == SHIELD and spec.kind == "button" and not document.templates.has(SHIELD):
			document.templates[SHIELD] = spec
			break
	_shield_sprite = document.templates.get(SHIELD, {}).get("style", {}).get("sprite", "")
	for spec: Dictionary in document.templates.get(WINDOW, {}).get("children", []):
		if spec.name == "emperor_shield":
			_emperor_sprite = spec.style.sprite
	GameSession.ui_font_cache.use_directory(directory)
	if not _runtime.open_spec(document, GameSession.ui_font_cache, WINDOW):
		return
	_runtime.show_window(WINDOW)
	_view = _runtime.view
	_window = _view.get_control(WINDOW)
	if _window == null:
		return
	_window.mouse_filter = Control.MOUSE_FILTER_STOP
	_window.hide()
	_view.bind_button("close_button", close)
	_view.bind_button("emperor_shield", _open_emperor)
	_prepare_list("decree_listbox", DECREE)
	_prepare_list("decisions_listbox", REFORM)
	GameSession.ui_refresh.register(self, [self], _matches, _refresh)


func _prepare_list(slot: String, key: String) -> void:
	var list := _view.get_control(slot) as ScrollContainer
	var template := _runtime.top_level_template(key)
	if list == null or template == null:
		return
	template.custom_minimum_size.y = template.size.y
	var top := 0.0
	for child in template.get_children():
		if child is Control:
			top = minf(top, child.position.y)
	var panel := list.get_theme_stylebox("panel")
	if panel != null and panel.get_margin(SIDE_TOP) < -top:
		var padded := panel.duplicate() as StyleBox
		padded.set_content_margin(SIDE_TOP, -top)
		list.add_theme_stylebox_override("panel", padded)


func layout(extent: Vector2, factor: float) -> void:
	if _window != null:
		_runtime.fit_window(extent, factor)


func toggle() -> void:
	if _window == null:
		return
	if _window.visible:
		close()
	elif _data.has("holder"):
		_window.show()
		_refresh({})


func close() -> void:
	_order.dismiss()
	if _window != null and _window.visible:
		GameSession.ui_tooltip_manager.end_hover_within(self)
		_window.hide()


func handle_key(event: InputEvent) -> bool:
	if _window == null or not _window.visible or not event.is_action_pressed("ui_cancel"):
		return false
	close()
	return true


func _matches(change: Dictionary) -> bool:
	return change.get("date_changed", false) or (int(change.get("domains", 0)) & DIRTY) != 0


func _refresh(change: Dictionary) -> void:
	var next: Dictionary = GameSession.session.get_celestial_overview(_window.visible) if GameSession.is_started() else {}
	if change.get("reset", false) or next.get("focus") != _data.get("focus") \
			or next.get("read_only") != _data.get("read_only") or next.get("holder") != _data.get("holder"):
		close()
	if next != _data:
		_order.dismiss()
		GameSession.ui_tooltip_manager.end_hover_within(self)
	_data = next
	entrance_changed.emit(str(next.get("title", "")), int(float(next.get("mandate", "0"))))
	if not _window.visible:
		return
	_view.set_text("emperor_label", next.emperor)
	_view.set_text("influence_value", next.mandate)
	_view.set_text("influence_growth", next.get("growth", ""))
	_view.set_text("tributary_label", next.tributes)
	_view.set_text("meritocracy_value", next.get("meritocracy", ""))
	_view.set_visible("meritocracy_icon", next.has("meritocracy"))
	for slot in ["influence_value", "influence_growth"]:
		GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control(slot), next.get("mandate_tip", ""))
	for slot in ["meritocracy_value", "meritocracy_icon"]:
		GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control(slot), next.get("merit_tip", ""))
	var emperor := _view.get_control("emperor_shield") as BaseButton
	if emperor != null:
		_bind_flag(emperor, next.holder, _emperor_sprite)
		GameSession.ui_tooltip_manager.set_text_tooltip(emperor, next.emperor)
	if not _shield_sprite.is_empty() and _view.has_control(BOX):
		_view.set_list_grid_step(BOX, _runtime.position_marker("tributary_shield_offset"))
		_view.bind_keyed_list(BOX, SHIELD, next.shields, "id", _bind_shield)
	if _runtime.top_level_template(DECREE) != null:
		_view.bind_keyed_list("decree_listbox", DECREE, next.decrees, "id", _bind_decree)
	if _runtime.top_level_template(REFORM) != null:
		_view.bind_keyed_list("decisions_listbox", REFORM, next.reforms, "id", _bind_reform)


func _open_emperor() -> void:
	if _data.has("holder"):
		_open_country(_data.holder)


func _open_country(tag: String) -> void:
	if _window.visible:
		close()
		country_requested.emit(tag)


func _bind_flag(button: BaseButton, tag: String, sprite: String) -> void:
	var flag := _flags.bind_button(button, _directory, tag, sprite)
	button.visible = flag != null
	if flag != null:
		UiFlagCache.fit_host(button, flag)
		button.custom_minimum_size = button.size


func _bind_shield(row: Control, item: Dictionary, fresh: bool) -> void:
	if row is BaseButton:
		_bind_flag(row, item.id, _shield_sprite)
		GameSession.ui_tooltip_manager.set_text_tooltip(row, item.name)
		if fresh:
			_view.bind_button_in_any(row, [SHIELD], _open_country.bind(item.id))


func _bind_decree(row: Control, item: Dictionary, fresh: bool) -> void:
	var button := _view.get_control_in(row, "select_button") as Button
	if button == null:
		return
	button.text = item.title
	button.add_theme_color_override("font_disabled_color", button.get_theme_color("font_color"))
	button.disabled = not item.has("order")
	GameSession.ui_tooltip_manager.set_text_tooltip(button, item.title + "\n" + item.tip)
	for slot in ["decree_button_seal", "decree_button_check"]:
		var icon := _view.get_control_in(row, slot)
		if icon != null:
			icon.visible = item.get("active", false)
	if fresh:
		_view.bind_button_in_any(row, ["select_button"], _choose.bind("decrees", "enact_celestial_decree", item.id))


func _bind_reform(row: Control, item: Dictionary, fresh: bool) -> void:
	_view.set_control_text(_view.get_control_in(row, "title"), item.title)
	var conflict := _view.get_control_in(row, "mutualy_exclusive_reforms")
	if conflict != null:
		conflict.visible = item.get("conflict", false)
	var enacted := _view.get_control_in(row, "enacted_decision")
	if enacted != null:
		enacted.visible = item.get("enacted", false)
	var button := _view.get_control_in(row, "select_button") as BaseButton
	if button == null:
		return
	button.disabled = not item.has("order")
	GameSession.ui_tooltip_manager.set_text_tooltip(button, item.title + "\n" + item.tip)
	if fresh:
		_view.bind_button_in_any(row, ["select_button"], _choose.bind("reforms", "enact_celestial_reform", item.id))


func _choose(collection: String, kind: String, id: String) -> void:
	for item: Dictionary in _data.get(collection, []):
		if item.id == id:
			_order.confirm(_window, kind, item, _refresh.bind({}))
			return
