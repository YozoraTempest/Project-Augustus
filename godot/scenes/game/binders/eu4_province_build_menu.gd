# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const Tooltip := preload("res://scenes/country_select/lobby_tooltip.gd")
const SLOT_TEMPLATE := "building_progress_entry"
const DEFAULT_ART := "GFX_building_default"
# EU4 的建造页选择函数按视口高度 > 0x32d 切到大页。
const SMALL_PICKER_MAX_HEIGHT := 813

signal open_requested
signal close_requested
signal construction_failed(message: String)

var _ui: UiRuntime
var _tooltip: Tooltip
var _picker: Control
var _pickers: Array[Control] = []
var _grid: Control
var _slots: Array[Dictionary] = []
var _choices: Dictionary = {}
var _textures: Dictionary = {}
var _options: Dictionary = {}
var _built := PackedStringArray()
var _project: Dictionary = {}
var _choice_state: Array = []
var _slot_state: Array = []
var _province_id := 0
var _province_name := ""
var _queue: Dictionary
var _queue_name: Label
var _queue_date: Label
var _glow: ShaderMaterial
var _gray: ShaderMaterial
var _red: ShaderMaterial

func _init(ui: UiRuntime, tooltip: Tooltip) -> void:
	_ui = ui
	_tooltip = tooltip
	var view := ui.view
	for name in ["select_building", "select_building_large"]:
		var picker := view.get_control(name)
		_pickers.append(picker)
		if picker == null: continue
		picker.hide()
		view.get_control_in(picker, "background").mouse_filter = Control.MOUSE_FILTER_STOP
		var back := view.get_control_in(picker, "back_button") as Button
		back.disabled = false
		back.pressed.connect(close_requested.emit)
	_picker = _pickers[0] if _pickers[0] != null else _pickers[1]
	var list := _picker_list()
	var host := list.get_node("Items") as VBoxContainer
	_grid = ui.instance_template("new_buildings_entry2", host)
	_grid.custom_minimum_size = _grid.size
	_grid.size_flags_horizontal = Control.SIZE_SHRINK_BEGIN
	for button: Button in _grid.find_children("*", "Button", false, false):
		var key := str(button.get_meta("eu4_name")).trim_prefix("build_")
		button.focus_mode = Control.FOCUS_NONE
		button.pressed.connect(_construct.bind(key))
		var marker := _icon(button)
		marker.set_anchors_preset(Control.PRESET_BOTTOM_RIGHT)
		var cost := view.get_control_in(_grid, key + "_cost") as RichTextLabel
		_choices[key] = {"button": button, "cost": cost, "marker": marker}
	# 原版列表可画到名义宽度之外；滚动区域应覆盖网格中最后一列按钮。
	_grid.resized.connect(_fit_picker_list)
	_glow = _material("COLOR.a *= 0.79 + 0.21 * sin(TIME * 3.8);")
	var shade := "float gray = dot(COLOR.rgb, vec3(0.299, 0.587, 0.114));"
	_gray = _material(shade + "COLOR.rgb = vec3(gray);")
	_red = _material(shade + "COLOR.rgb = mix(vec3(gray), vec3(0.95, 0.09, 0.05), 0.47);")
	_queue = _make_slot(view.get_control("queue_window"))
	_queue.row.position = Vector2(64, 82)
	_queue.row.hide()
	_queue_name = _queue_label(Vector2(125, 92))
	_queue_date = _queue_label(Vector2(125, 112))
	_fit_picker_list()
	fit_resolution(ui.get_viewport_rect().size.y)

func fit_resolution(height: float) -> void:
	var selected := _pickers[int(height > SMALL_PICKER_MAX_HEIGHT)]
	if selected == null or selected == _picker: return
	var opened := picker_visible()
	_picker.hide()
	_picker = selected
	_grid.reparent(_picker_list().get_node("Items"), false)
	_fit_picker_list()
	UiRuntime.WINDOW_MOTION.set_immediate(_picker, opened)

func picker_background() -> Control:
	return _ui.view.get_control_in(_picker, "background")

func _picker_list() -> ScrollContainer:
	return _ui.view.get_control_in(_picker, "list1") as ScrollContainer

func present(province: Dictionary, data: Dictionary, owned: bool) -> void:
	var changed := _province_id != int(province.id)
	_province_id = int(province.id)
	_province_name = str(province.name)
	_options.clear()
	for option: Dictionary in data.get("options", []):
		_options[str(option.id)] = option
	var project: Variant = data.get("project")
	var previous_project := _project
	_project = project if project is Dictionary else {}
	_built = province.get("building_keys", PackedStringArray())
	var in_progress := str(_project.get("id", ""))
	var replaces := str(_project.get("replaces", ""))
	var capacity := int(data.get("slot_capacity", 0))
	var requirements: Array = data.get("slot_requirements", [])
	var count := maxi(int(data.get("slot_count", requirements.size())), capacity)
	var controlled: bool = province.get("controller") == province.get("owner")
	var used := _built.size() + int(not in_progress.is_empty() and replaces.is_empty())
	var state := [_built, capacity, count, requirements, in_progress, replaces, owned, controlled]
	if _slot_state != state:
		_slot_state = state
		_show_slots(capacity, maxi(count, used), requirements, in_progress, replaces, owned, controlled)
	_ui.view.set_text("build_allowed_value", "%d/%d" % [used, capacity] if not data.is_empty() else "—")
	if changed or previous_project.get("id") != _project.get("id") or previous_project.get("completes_on") != _project.get("completes_on"):
		_show_project(in_progress)
	if not in_progress.is_empty():
		var slot_index := _built.find(replaces) if not replaces.is_empty() else _built.size()
		_update_progress(_slots[slot_index])
		_update_progress(_queue)
	if picker_visible(): _show_choices()

func show_picker() -> void:
	_picker.show()
	_choice_state.clear()

func has_project() -> bool:
	return not _project.is_empty()

func hide_picker() -> bool:
	if not picker_visible(): return false
	_picker.hide()
	return true

func picker_visible() -> bool:
	return _picker.visible

func _show_slots(capacity: int, count: int, requirements: Array,
		in_progress: String, replaces: String, owned: bool, controlled: bool) -> void:
	var host := _ui.view.get_control("general_buildings_window")
	var first: Vector2 = _ui.positions["building_start"]
	var step: Vector2 = _ui.positions["building_offset"]
	var columns := int(_ui.positions["building_max_per_row"].x)
	var project_index := -1 if in_progress.is_empty() else (_built.size() if replaces.is_empty() else _built.find(replaces))
	var next_lock := maxi(capacity, maxi(_built.size(), project_index + 1))
	for i in count:
		if i == _slots.size():
			var created := _make_slot(host)
			created.row.position += first + Vector2(i % columns, floori(float(i) / columns)) * step
			created.button.pressed.connect(open_requested.emit)
			_slots.append(created)
		var slot := _slots[i]
		var working := i == project_index
		var id := in_progress if working else (_built[i] if i < _built.size() else "")
		var locked := i >= capacity and id.is_empty()
		var at := int(requirements[i]) if locked and i == next_lock and i < requirements.size() else 0
		var opens_picker := owned and not locked and not working
		slot.row.show()
		slot.button.visible = not locked or at > 0
		if slot.button.visible:
			_art(slot.button, "GFX_locked_building_slot" if locked else _building_art(id))
		slot.button.disabled = not opens_picker
		slot.button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if opens_picker else Control.CURSOR_ARROW
		slot.glow.visible = opens_picker and id.is_empty() and controlled
		slot.active.visible = working
		slot.development.visible = at > 0
		if at > 0: _ui.view.set_text_in_any(slot.row, ["required_development"], str(at))
		var tip := ""
		if working: tip = _project_tip()
		elif not id.is_empty(): tip = _building_name(id)
		elif at > 0: tip = _loc("BUIDLING_SLOT_UNLOCKED_AT_DEVELOPMENT").replace("$VAL$", str(at))
		elif not locked: tip = _loc("EMPTY_BUILDING_SLOT" if owned else "EMPTY_BUILDING_SLOT_OTHER")
		_tip(slot.button, tip)
	for i in range(count, _slots.size()): _slots[i].row.hide()

func _show_choices() -> void:
	var project_id := str(_project.get("id", ""))
	var state := [_province_id, _built, _options.duplicate(), project_id]
	if _choice_state == state: return
	_choice_state = state
	for key: String in _choices:
		var choice: Dictionary = _choices[key]
		var option: Dictionary = _options.get(key, {})
		var button: Button = choice.button
		_art(button, _building_art(key))
		button.disabled = not option.get("can_build", false)
		button.mouse_default_cursor_shape = Control.CURSOR_ARROW if button.disabled else Control.CURSOR_POINTING_HAND
		var status := str(option.get("status", "unavailable"))
		button.material = (_red if status == "unaffordable" else _gray) if button.disabled and key not in _built and key != project_id else null
		var marker: TextureRect = choice.marker
		marker.texture = _ui.font_cache.inline_icon("GFX_building_currentlybuilding") if key == project_id else (
			_ui.font_cache.texture_for("GFX_built_building_icon") if key in _built else (
			_ui.font_cache.texture_for("GFX_obsolete_building_icon") if status == "obsolete" else null))
		if marker.texture:
			marker.offset_left = -marker.texture.get_width()
			marker.offset_top = -marker.texture.get_height()
		var price: Variant = option.get("cost")
		var value := "—" if price == null else str(price)
		if "." in value: value = value.rstrip("0").trim_suffix(".")
		var cost: RichTextLabel = choice.cost
		UiRichText.set_source(cost, value + "¤" if price != null else value, _ui.font_cache)
		var tip := "§Y%s§!" % _building_name(key)
		if key == project_id:
			tip = _project_tip()
		elif key in _built:
			tip += "\n" + _loc("BUILDING_BUILT")
		elif button.disabled:
			tip += "\n" + str(option.get("reason", _loc("MACRO_REQUIREMENT_NOT_FULFILLED").replace("$BUILDING$", _building_name(key))))
		else:
			var replaces := str(option.get("replaces", ""))
			if not replaces.is_empty(): tip += "\n↑ " + _building_name(replaces)
			var date: Variant = option.get("completes_on")
			if date != null: tip += "\n" + _project_line(_building_name(key), str(date))
		_tip(button, tip)
	_fit_picker_list()

func _fit_picker_list() -> void:
	var list := _picker_list()
	var declared: Vector2 = list.get_meta("eu4_box")
	var extent := declared
	extent.y = _grid.get_meta("eu4_box").y
	for item: Control in _grid.get_children():
		var right_bottom := _grid.position + item.position + item.size * item.scale
		extent.y = maxf(extent.y, right_bottom.y)
		if item is Button:
			extent.x = maxf(extent.x, right_bottom.x)
	_grid.custom_minimum_size.y = extent.y
	list.size.x = extent.x

func _construct(key: String) -> void:
	if not picker_visible() or not _options.get(key, {}).get("can_build", false): return
	_tooltip.hide()
	var error := await GameSession.start_construction(_province_id, key)
	if not error.is_empty(): construction_failed.emit(error)

func _show_project(id: String) -> void:
	var active := not id.is_empty()
	_queue.row.visible = active
	_queue_name.visible = active
	_queue_date.visible = active
	if not active: return
	_art(_queue.button, _building_art(id))
	_queue.button.disabled = true
	_queue.active.show()
	_queue_name.text = str(_project.name)
	_queue_date.text = str(_project.completes_on)

func _update_progress(slot: Dictionary) -> void:
	slot.progress.value = clampf(float(_project.get("progress", 0)), 0, 100)
	_tip(slot.button, _project_tip())

func _make_slot(host: Control) -> Dictionary:
	var row := _ui.instance_template(SLOT_TEMPLATE, host)
	var view := _ui.view
	var button := view.get_control_in(row, "building") as Button
	button.focus_mode = Control.FOCUS_NONE
	button.disabled = true
	var glow := view.get_control_in(row, "building_canbuild")
	glow.material = _glow
	glow.hide()
	var development := view.get_control_in(row, "required_development")
	development.hide()
	var active := view.get_control_in(row, "building_currentlybuilding") as TextureRect
	active.hide()
	var meter := view.get_control_in(row, "building_progress")
	meter.hide()
	var progress := attach_progress(meter, _ui.font_cache)
	active.visibility_changed.connect(func() -> void: meter.visible = active.visible)
	return {"row": row, "button": button, "glow": glow, "development": development, "active": active, "progress": progress}

func _queue_label(position: Vector2) -> Label:
	var label := Label.new()
	label.position = position
	label.size.x = 98
	label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var face := _ui.font_cache.font_for("vic_18")
	if face != null:
		label.add_theme_font_override("font", face)
		label.add_theme_font_size_override("font_size", int(face.get_meta("eu4_face")))
	_queue.row.get_parent().add_child(label)
	label.hide()
	return label

func _art(button: Button, sprite: String) -> void:
	if button.get_meta("province_build_art", "") == sprite: return
	button.set_meta("province_build_art", sprite)
	var texture := _build_texture(sprite)
	var style := StyleBoxTexture.new()
	style.texture = texture
	apply_dynamic_sprite_size(button, texture)
	for state in ["normal", "hover", "pressed", "disabled", "focus"]:
		button.add_theme_stylebox_override(state, style)

static func apply_dynamic_sprite_size(control: Control, texture: Texture2D) -> void:
	var declared: Vector2 = control.get_meta("eu4_box", Vector2.ZERO)
	var native := texture.get_size()
	var extent := Vector2(declared.x if declared.x > 0.0 else native.x,
		declared.y if declared.y > 0.0 else native.y)
	control.custom_minimum_size = Vector2.ZERO
	control.size = extent

static func attach_progress(meter: TextureRect, cache: UiFontCache) -> TextureProgressBar:
	var strip := GameSession.assets.resolve_eu4_sprite(str(meter.get_meta("eu4_sprite")))
	var native: Variant = strip.get("size")
	var declared: Vector2 = meter.get_meta("eu4_box", Vector2.ZERO)
	if native is Vector2:
		meter.size = Vector2(declared.x if declared.x > 0.0 else native.x,
			declared.y if declared.y > 0.0 else native.y)
	meter.texture = null
	var progress := TextureProgressBar.new()
	progress.texture_under = cache.texture_from_path(str(strip.get("absolute_path_2", "")))
	progress.texture_progress = cache.texture_from_path(str(strip.get("absolute_path_1", "")))
	progress.nine_patch_stretch = true
	progress.mouse_filter = Control.MOUSE_FILTER_IGNORE
	meter.add_child(progress)
	progress.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	return progress

func _build_texture(sprite: String) -> Texture2D:
	if _textures.has(sprite): return _textures[sprite]
	var asset := GameSession.assets.resolve_eu4_sprite(sprite)
	var path := str(asset.get("absolute_path", ""))
	var texture := _ui.font_cache.texture_from_path(path)
	if texture == null:
		texture = _ui.font_cache.texture_for(DEFAULT_ART)
	elif path.get_extension().to_lower() == "tga":
		var file := FileAccess.open(path, FileAccess.READ)
		if file != null:
			file.seek(16)
			if file.get_8() == 16 and (file.get_8() & 0x0f) == 1:
				# 旧建筑 TGA 的属性位全为 0；Godot 将该位读成透明度，原版用的是 RGB555。
				var pixels := texture.get_image()
				if not pixels.get_used_rect().has_area():
					pixels.convert(Image.FORMAT_RGB8)
					texture = ImageTexture.create_from_image(pixels)
	_textures[sprite] = texture
	return texture

func _tip(control: Control, text: String) -> void:
	if control.get_meta("lobby_tip_text", "") != text: _tooltip.bind_tip(control, text)

func _building_name(id: String) -> String:
	return str(_options[id].name) if _options.has(id) else _loc("building_" + id)

func _project_tip() -> String:
	return _project_line(str(_project.name), str(_project.completes_on))

func _project_line(building: String, date: String) -> String:
	return _loc("OL_BUILDING_CONSTRUCTION").replace("$BUILDING$", building).replace("$PROV$", _province_name).replace("$DATE$", date)

static func _building_art(id: String) -> String:
	return DEFAULT_ART if id.is_empty() else "GFX_" + id

static func _icon(parent: Control) -> TextureRect:
	var rect := TextureRect.new()
	rect.mouse_filter = Control.MOUSE_FILTER_IGNORE
	rect.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	parent.add_child(rect)
	return rect

static func _material(fragment: String) -> ShaderMaterial:
	var shader := Shader.new()
	shader.code = "shader_type canvas_item; void fragment() { %s }" % fragment
	var material := ShaderMaterial.new()
	material.shader = shader
	return material

static func _loc(key: String) -> String:
	return str(GameSession.assets.localisation_source(key))
