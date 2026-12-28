# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested

const SOURCE := "interface/ages_view.gui"
const ROOT := "ages_view"
const OBJECTIVES := "objectives"
const OBJECTIVE_ENTRY := "age_objectives_entry"
const ABILITIES := "abilities"
const ABILITY_ENTRY := "age_ability_entry"
const AGE_WINDOWS := ["age_of_discovery", "age_of_reformation", "age_of_absolutism", "age_of_revolutions"]
const ICON_FALLBACK := "GFX_idea_unknown"
const ABILITY_FALLBACK := "GFX_idea_empty"
const Layout := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")
const Progress := preload("res://ui/runtime/ui_progress.gd")
const DIRTY := (AugustusSession.DIRTY_AGES | AugustusSession.DIRTY_MODIFIERS
	| AugustusSession.DIRTY_PROVINCE_ECO | AugustusSession.DIRTY_INSTITUTIONS
	| AugustusSession.DIRTY_DIPLOMACY | AugustusSession.DIRTY_MAP_CONTROL
	| AugustusSession.DIRTY_MILITARY | AugustusSession.DIRTY_TRADE
	| AugustusSession.DIRTY_GOVERNMENT | AugustusSession.DIRTY_REVOLUTION)

var _runtime: UiRuntime
var _view: UiView
var _window: Control
var _absolutism_art: Texture2D
var _original := false
var _directory := ""
var _pending := false
var _epoch := -1
var _data: Dictionary = {}
var _refresh_id := 0


func setup(directory: String) -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_directory = directory
	_runtime = UiRuntime.new()
	_runtime.responsive = true
	add_child(_runtime)
	var loaded := GameSession.assets.load_ui_document(directory, SOURCE) if not directory.is_empty() else {}
	if loaded.get("ok", false) and not loaded.document.is_empty():
		_original = _mount_original(loaded.document)
	if not _original:
		_mount_fallback()
	_view = _runtime.view
	_window = _runtime.focus if _original else _view.get_control("ages_fallback")
	if _view.has_control("close_button"):
		_view.bind_button("close_button", close_requested.emit)
		_view.set_tooltip("close_button", _loc("CLOSE"))
	if _view.has_control("golden_age"):
		_view.bind_button("golden_age", _start_golden_age)
	close_requested.connect(close)
	if _window != null:
		UiRuntime.set_window_shown(_window, false)
		_refresh_id = _runtime.watch_refresh(self, _window, _matches, _refresh)


func _mount_original(source: Dictionary) -> bool:
	if not source.get("templates", {}).has_all([ROOT, OBJECTIVE_ENTRY, ABILITY_ENTRY]):
		return false
	var document: Dictionary = source.duplicate()
	var window: Dictionary = source.templates[ROOT].duplicate(true)
	document.roots = UiBuilder.direct_markers(source.roots).values() + [window]
	document.coordinate_space = "baseline_1080"
	GameSession.ui_font_cache.use_directory(_directory)
	_runtime.open_spec(document, GameSession.ui_font_cache)
	_runtime.show_window(ROOT)
	var view := _runtime.view
	var background := view.get_control("background") as TextureRect
	if background == null or background.texture == null:
		return false
	background.mouse_filter = Control.MOUSE_FILTER_STOP
	_runtime.focus.mouse_filter = Control.MOUSE_FILTER_STOP
	var authority := view.get_control("icon_absolutism") as TextureRect
	if authority != null:
		_absolutism_art = authority.texture
	var objectives_list := view.get_control(OBJECTIVES) as ScrollContainer
	var abilities_list := view.get_control(ABILITIES) as ScrollContainer
	var close_button := view.get_control("close_button") as Control
	if abilities_list != null:
		abilities_list.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_SHOW_NEVER
	if abilities_list is UiBuilder.STOCK_LIST:
		abilities_list.clip_to_row_height()
	if objectives_list != null:
		var items := objectives_list.get_node("Items") as VBoxContainer
		items.sort_children.connect(func() -> void: UiBuilder.STOCK_LIST.fit_row_extent(items))
	if objectives_list is UiBuilder.STOCK_LIST and close_button != null:
		objectives_list.clip_above(close_button, background)
	for age: String in AGE_WINDOWS:
		if view.has_control(age):
			view.set_visible(age, false)
	view.note_read_source("get_ages_overview", ["title", "desc", "splendor", "splendor_icon",
		"icon_absolutism", "icon_religious", "golden_age", "in_golden_age_banner",
		"after_golden_age_banner", "in_or_after_golden_age_text", OBJECTIVES, ABILITIES])
	return true


func _mount_fallback() -> void:
	_runtime.responsive = false
	var objectives_item := UiSpec.text("objective_row")
	var abilities_item := UiSpec.button("ability_row", {"text": ""})
	_runtime.open_spec(UiSpec.document("ages_fallback", [
		UiSpec.panel("ages_fallback", {"gap": 6, "padding": [16, 16, 16, 16], "theme_token": "panel.card"}, [
			UiSpec.text("fallback_title", {"theme_token": "text.heading"}),
			UiSpec.text("fallback_desc"),
			UiSpec.text("fallback_splendor"),
			UiSpec.text("fallback_authority"),
			UiSpec.text("golden_status"),
			UiSpec.button("golden_age", {"text": GameText.label("START_GOLDEN_AGE")}),
			UiSpec.text("objectives_label", {"text": GameText.label("OBJECTIVES")}),
			UiSpec.list("objectives", {"min_size": Vector2(440, 160), "item_template": objectives_item}),
			UiSpec.text("abilities_label", {"text": tr("AUG_AGES_ABILITIES")}),
			UiSpec.list("abilities", {"min_size": Vector2(440, 140), "item_template": abilities_item}),
			UiSpec.button("close_button", {"text": GameText.label("CLOSE")}),
		]),
	], {"objective_row": objectives_item, "ability_row": abilities_item}))
	_view = _runtime.view
	var panel := _view.get_control("ages_fallback")
	if panel != null:
		panel.set_anchors_and_offsets_preset(Control.PRESET_CENTER, Control.PRESET_MODE_MINSIZE)
		panel.grow_horizontal = Control.GROW_DIRECTION_BOTH
		panel.grow_vertical = Control.GROW_DIRECTION_BOTH
		panel.mouse_filter = Control.MOUSE_FILTER_STOP


func toggle() -> void:
	if _window == null:
		return
	if UiRuntime.is_window_shown(_window):
		close()
	else:
		open()


func open() -> void:
	if _window == null:
		return
	UiRuntime.set_window_shown(_window, true)
	GameSession.ui_refresh.request(_refresh_id)
	_refresh({})


func close() -> void:
	if _window == null or not UiRuntime.is_window_shown(_window):
		return
	UiRuntime.set_window_shown(_window, false)
	GameSession.ui_tooltip_manager.end_hover_within(self)
	GameSession.ui_feedback.play_cue("close_window")


func handle_key(event: InputEvent) -> bool:
	if _window == null or not UiRuntime.is_window_shown(_window):
		return false
	if event.is_action_pressed("ui_cancel") or (
			event is InputEventKey and event.pressed and not event.echo and event.keycode == KEY_ESCAPE):
		close()
		return true
	return false


func layout(extent: Vector2, factor: float) -> void:
	if not _original or _window == null:
		return
	_runtime.set_layout_resolution(extent)
	var background := _view.get_control("background")
	var anchor := extent * Vector2(_window.anchor_left, _window.anchor_top)
	var art := Rect2(Vector2(_window.offset_left, _window.offset_top) + background.position, background.size)
	# 底板和外置滚动条要留在屏幕内，分辨率条件仍按实际窗口尺寸选择。
	for axis in [Vector2.AXIS_X, Vector2.AXIS_Y]:
		if art.position[axis] < 0.0:
			factor = minf(factor, anchor[axis] / -art.position[axis])
		if art.end[axis] > 0.0:
			factor = minf(factor, (extent[axis] - anchor[axis]) / art.end[axis])
	_runtime.fit_window(extent, factor)


func _matches(change: Dictionary) -> bool:
	return change.get("reset", false) or (int(change.get("domains", 0)) & DIRTY) != 0


func _refresh(change: Dictionary) -> void:
	var version: Dictionary = GameSession.session.get_ui_read_version()
	var epoch := int(change.get("epoch", version.epoch)) if change.has("epoch") else int(version.epoch)
	if epoch != _epoch:
		_epoch = epoch
		_pending = false
		_present_authority({})
	var data: Variant = GameSession.session.get_ages_overview() if GameSession.is_started() else {}
	if not data is Dictionary or data.is_empty():
		return
	if bool(data.get("loading", false)):
		return
	_data = data
	_present_authority(_data)
	if _original:
		_present_original(_data)
	else:
		_present_fallback(_data)


func _present_authority(data: Dictionary) -> void:
	var kind := str(data.get("authority", ""))
	var tip := str(data.get("authority_tooltip", ""))
	if not _original:
		_set_visible("fallback_authority", not kind.is_empty())
		_set_text("fallback_authority", str(data.get("authority_text", "")))
		_set_tip("fallback_authority", tip)
		return
	var icon := _view.get_control("icon_absolutism") as TextureRect
	if icon == null:
		return
	var texture := _absolutism_art
	if kind == "revolutionary_zeal":
		texture = _sprite_texture("GFX_icon_revolutionary_zeal")
		if texture == null:
			texture = _sprite_texture(ICON_FALLBACK)
	if icon.texture != texture:
		icon.texture = texture
		Layout.fit_intrinsic_art(icon, texture)
	icon.material = GameSession.ui_feedback.disabled_material() if kind.is_empty() else null
	_set_tip("icon_absolutism", tip)


func _present_original(data: Dictionary) -> void:
	var current_age := str(data.get("current_age", ""))
	var title := str(data.get("current_age_name", current_age))
	for age: String in AGE_WINDOWS:
		_set_visible(age, age == current_age)
	_set_text("title", title)
	_set_text("desc", str(data.get("current_age_desc", "")))
	_set_text("splendor", str(data.get("splendor", 0)))
	var monthly := _dictionary(data.get("monthly_splendor"))
	var splendor_tip := str(monthly.get("tooltip", ""))
	for slot in ["splendor", "splendor_icon"]:
		_set_tip(slot, splendor_tip)
	var picture := _view.get_control("picture") as TextureRect
	if picture != null and not current_age.is_empty():
		var texture := _sprite_texture("GFX_" + current_age)
		if texture == null:
			texture = _sprite_texture("GFX_event_event_test")
		if texture != null:
			picture.texture = texture
			Layout.fit_intrinsic_art(picture, texture)
	var religious_conflicts := bool(data.get("religious_conflicts", false))
	_set_visible("icon_religious", religious_conflicts)
	if religious_conflicts:
		_set_tip("icon_religious", GameSession.assets.localisation_source("AGE_ABSOLUTE_RELIGIOUS_CONFLICTS"))
	_present_golden_age(data)
	var objectives: Array = []
	for objective: Variant in _list(data.get("objectives")):
		if objective is Dictionary and objective.get("allowed", true):
			objectives.append(objective)
	var list := _view.get_control(OBJECTIVES) as ScrollContainer
	if list != null:
		var fit := UiBuilder.STOCK_LIST.fit_row_extent.bind(list.get_node("Items"))
		_view.bind_keyed_list(OBJECTIVES, OBJECTIVE_ENTRY, objectives, "id", _bind_objective, null, fit)
	if _view.has_control(ABILITIES):
		_view.bind_keyed_list(ABILITIES, ABILITY_ENTRY, _list(data.get("abilities")), "id", _bind_ability)


func _present_fallback(data: Dictionary) -> void:
	var title := str(data.get("current_age_name", data.get("current_age", "")))
	_set_text("fallback_title", title)
	_set_text("fallback_desc", str(data.get("current_age_desc", "")))
	var splendor_text := GameSession.assets.localisation_source("CURR_SPLENDOR_AGE_TT").replace(
		"$VAL|Y$", str(data.get("splendor", 0)))
	_set_text("fallback_splendor", splendor_text)
	_present_golden_age(data)
	var objectives: Array = []
	for objective: Variant in _list(data.get("objectives")):
		if objective is Dictionary and objective.get("allowed", true):
			objectives.append(objective)
	if _view.has_control(OBJECTIVES):
		_view.bind_keyed_list(OBJECTIVES, "objective_row", objectives, "id", _bind_fallback_objective)
	if _view.has_control(ABILITIES):
		_view.bind_keyed_list(ABILITIES, "ability_row", _list(data.get("abilities")), "id", _bind_fallback_ability)


func _present_golden_age(data: Dictionary) -> void:
	var until: Variant = data.get("golden_age_until")
	var in_golden := until != null and not str(until).is_empty()
	var ended := not in_golden and bool(data.get("has_had_golden_age", false))
	var can_start := bool(data.get("can_start_golden_age", false)) and not _pending
	var button := _view.get_control("golden_age") as BaseButton
	if button != null:
		UiRuntime.set_window_shown(button, not in_golden and not ended)
		button.disabled = not can_start
		button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if can_start else Control.CURSOR_ARROW
		GameSession.ui_tooltip_manager.set_text_tooltip(button, str(data.get("golden_age_tooltip", "")))
	_set_visible("in_golden_age_banner", in_golden)
	_set_visible("after_golden_age_banner", ended)
	var text := ""
	if in_golden:
		text = GameSession.assets.localisation_source("IN_GOLDEN_ERA_DESC").replace("$UNTIL$", str(until))
	elif ended:
		text = GameSession.assets.localisation_source("ALREADY_GOLDEN_ERA")
	if _original:
		_set_visible("in_or_after_golden_age_text", in_golden or ended)
		_set_text("in_or_after_golden_age_text", text)
	else:
		_set_text("golden_status", text)


func _bind_objective(row: Control, item: Dictionary, _fresh: bool) -> void:
	var box: Vector2 = row.get_meta("eu4_box", row.size)
	row.custom_minimum_size = Vector2(box.x if box.x > 0.0 else row.size.x,
		box.y if box.y > 0.0 else row.size.y)
	var icon := _view.get_control_in(row, "icon") as TextureRect
	if icon != null:
		var texture := _sprite_texture("GFX_" + str(item.get("id", "")))
		if texture == null:
			texture = _sprite_texture(ICON_FALLBACK)
		if texture != null:
			icon.texture = texture
			Layout.fit_intrinsic_art(icon, texture)
	_view.set_text_in_any(row, ["name"], str(item.get("name", item.get("id", ""))))
	_view.set_text_in_any(row, ["desc"], str(item.get("desc", "")))
	var score := _objective_progress(item)
	_view.set_text_in_any(row, ["progress_text"], "%d/%d" % [score.x, score.y])
	if icon != null:
		icon.material = GameSession.ui_feedback.disabled_material() if not item.get("completed", false) else null
	var progress := _view.get_control_in(row, "progress") as TextureRect
	if progress != null:
		var bar: TextureProgressBar = row.get_meta("objective_bar") if row.has_meta("objective_bar") else null
		if bar == null or not is_instance_valid(bar):
			bar = Progress.attach(progress, _view.runtime.font_cache)
			if bar != null:
				row.set_meta("objective_bar", bar)
		if bar != null:
			bar.max_value = maxi(1, score.y)
			bar.value = score.x
	var tip := str(item.get("tooltip", ""))
	for control: Variant in [row, icon, _view.get_control_in(row, "name"), _view.get_control_in(row, "desc"), progress]:
		if control != null:
			GameSession.ui_tooltip_manager.set_text_tooltip(control, tip)


func _bind_ability(row: Control, item: Dictionary, _fresh: bool) -> void:
	var ability_id := str(item.get("id", ""))
	row.set_meta("ability_id", ability_id)
	var box: Vector2 = row.get_meta("eu4_box", row.size)
	row.custom_minimum_size = Vector2(box.x if box.x > 0.0 else row.size.x,
		box.y if box.y > 0.0 else row.size.y)
	row.size_flags_vertical = Control.SIZE_SHRINK_BEGIN
	var unlocked := bool(item.get("unlocked", false))
	var can_unlock := bool(item.get("can_unlock", false))
	var available := can_unlock and not unlocked and not _pending
	var texture := _sprite_texture("GFX_" + ability_id)
	if texture == null:
		texture = _sprite_texture(ABILITY_FALLBACK)
	var icon := _view.get_control_in(row, "icon") as TextureRect
	var can_node := _view.get_control_in(row, "can_unlock")
	if can_node != null:
		can_node.visible = not unlocked and can_unlock
	var cannot_node := _view.get_control_in(row, "cannot_unlock")
	if cannot_node != null:
		cannot_node.visible = not unlocked and not can_unlock
	var button := _view.get_control_in(row, "button") as Button
	var frame := can_node if can_node != null else cannot_node
	if icon != null:
		icon.visible = unlocked or button == null
		if texture != null:
			icon.texture = texture
			icon.size = _ability_art_extent(icon, frame, texture)
	if button != null:
		if texture != null:
			_ability_button_art(button, texture, _ability_art_extent(button, frame, texture))
		button.self_modulate.a = 0.0 if unlocked and icon != null else 1.0
		button.disabled = not available
		button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if available else Control.CURSOR_ARROW
		var handler := _unlock_from_row.bind(row)
		var bound: Variant = button.get_meta("age_ability_handler") if button.has_meta("age_ability_handler") else null
		if not button.pressed.is_connected(handler):
			if bound is Callable and button.pressed.is_connected(bound):
				button.pressed.disconnect(bound)
			button.pressed.connect(handler)
			button.set_meta("age_ability_handler", handler)
			var callbacks: Array = button.get_meta("ui_bound_presses", [])
			if not callbacks.has(handler):
				callbacks.append(handler)
				button.set_meta("ui_bound_presses", callbacks)
	var tip := str(item.get("tooltip", ""))
	for control: Variant in [icon, can_node, cannot_node, button]:
		if control != null:
			GameSession.ui_tooltip_manager.set_text_tooltip(control, tip)


func _bind_fallback_objective(row: Control, item: Dictionary, _fresh: bool) -> void:
	var score := _objective_progress(item)
	var text := "%s  %d/%d" % [str(item.get("name", item.get("id", ""))), score.x, score.y]
	if row is RichTextLabel:
		_view.set_control_text(row, text)
	else:
		row.tooltip_text = text
	GameSession.ui_tooltip_manager.set_text_tooltip(row, str(item.get("tooltip", text)))


func _bind_fallback_ability(row: Control, item: Dictionary, _fresh: bool) -> void:
	var button := row as Button
	if button == null:
		return
	var ability_id := str(item.get("id", ""))
	row.set_meta("ability_id", ability_id)
	button.text = str(item.get("name", ability_id))
	var unlocked := bool(item.get("unlocked", false))
	var available := bool(item.get("can_unlock", false)) and not unlocked and not _pending
	button.disabled = not available
	button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if available else Control.CURSOR_ARROW
	var handler := _unlock_from_row.bind(row)
	var bound: Variant = button.get_meta("age_ability_handler") if button.has_meta("age_ability_handler") else null
	if not button.pressed.is_connected(handler):
		if bound is Callable and button.pressed.is_connected(bound):
			button.pressed.disconnect(bound)
		button.pressed.connect(handler)
		button.set_meta("age_ability_handler", handler)
		var callbacks: Array = button.get_meta("ui_bound_presses", [])
		if not callbacks.has(handler):
			callbacks.append(handler)
			button.set_meta("ui_bound_presses", callbacks)
	GameSession.ui_tooltip_manager.set_text_tooltip(button, str(item.get("tooltip", "")))


func _unlock_from_row(row: Control) -> void:
	_unlock_ability(str(row.get_meta("ability_id", "")))


func _unlock_ability(ability_id: String) -> void:
	if _pending or ability_id.is_empty():
		return
	await _dispatch("unlock_age_ability", {"ability_id": ability_id})


func _start_golden_age() -> void:
	if _pending:
		return
	await _dispatch("start_golden_age", {})


func _dispatch(kind: String, args: Dictionary) -> void:
	if _pending:
		return
	_pending = true
	var epoch := _epoch
	_refresh({})
	await GameSession.dispatch_command(kind, args)
	if epoch != _epoch:
		_pending = false
		return
	_pending = false
	if UiRuntime.is_window_shown(_window):
		_refresh({})


static func _objective_progress(item: Dictionary) -> Vector2i:
	if item.has_all(["progress_current", "progress_required"]):
		return Vector2i(int(item.progress_current), int(item.progress_required))
	return Vector2i(int(bool(item.get("completed", false))), 1)


static func _ability_art_extent(control: Control, frame: Control, texture: Texture2D) -> Vector2:
	var extent := texture.get_size()
	if frame != null and frame.size.x > 0.0 and frame.size.y > 0.0:
		extent = extent.min(frame.size)
	var declared: Vector2 = control.get_meta("eu4_box", Vector2.ZERO)
	return Vector2(declared.x if declared.x > 0.0 else extent.x,
		declared.y if declared.y > 0.0 else extent.y)


func _ability_button_art(button: Button, texture: Texture2D, extent: Vector2) -> void:
	var style := button.get_theme_stylebox("normal") as StyleBoxTexture
	if style == null or style.texture != texture:
		style = StyleBoxTexture.new()
		style.texture = texture
		for state in ["normal", "hover", "pressed", "disabled", "focus"]:
			button.add_theme_stylebox_override(state, style)
	button.flat = false
	# 先更新模板按钮的最小尺寸，旧图标的下限才不会撑大新的点击区域。
	button.custom_minimum_size = extent
	button.size = extent


func _sprite_texture(sprite: String) -> Texture2D:
	if sprite.is_empty():
		return null
	return _runtime.font_cache.texture_for(sprite)


func _set_text(slot: String, text: String) -> void:
	if _view.has_control(slot):
		_view.set_text(slot, text)


func _set_visible(slot: String, shown: bool) -> void:
	if _view.has_control(slot):
		_view.set_visible(slot, shown)


func _set_tip(slot: String, text: String) -> void:
	if _view.has_control(slot):
		GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control(slot), text)


static func _dictionary(value: Variant) -> Dictionary:
	return value if value is Dictionary else {}


static func _list(value: Variant) -> Array:
	return value if value is Array else []


static func _loc(key: String) -> String:
	return GameSession.assets.localise_eu4(key)
