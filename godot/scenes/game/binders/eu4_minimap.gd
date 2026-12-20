# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal menu_requested
signal ledger_requested
signal bottom_log_toggled
signal hre_requested
signal papacy_requested
signal parliament_requested
signal celestial_requested

const PANEL := "interface/minimappanel.gui"
const FRAME := "interface/menubar.gui"
const HudChanges := preload("res://scenes/game/hud_changes.gd")
const Categories := preload("res://scenes/game/binders/eu4_minimap_category_modes.gd")
const CATEGORY_WINDOW := "mapmode_list_window"
const CATEGORY_ITEM := "mapmode_item"
const BLIP_COLORS := [Color.TRANSPARENT, Color("00b4ff"), Color("5abe00"), Color("ff0000")]
const MODES := [
	["terrain", "MAPMODE_TERRAIN"], ["political", "MAPMODE_POLITICAL"],
	["trade", "MAPMODE_TRADE"], ["areas", "MAPMODE_AREAS"], ["religion", "MAPMODE_RELIGION"],
	["diplomatic", "MAPMODE_DIPLOMACY"], ["culture", "MAPMODE_CULTURE"],
	["institutions", "MAPMODE_INSTITUTIONS"], ["local_autonomy", "MAPMODE_LOCAL_AUTONOMY"],
	["great_projects", "MAPMODE_GREAT_PROJECTS"],
]
const SURFACES := {
	"terrain": MapMode.Surface.TERRAIN,
	"political": MapMode.Surface.POLITICAL,
	"institutions": MapMode.Surface.INSTITUTIONS,
}
const ART := ["minimap_bg", "minimap_pic", "minimap_size"]
const INERT := {
	"history_button": "M_HISTORY_BUTTON", "menubar_modifiers_button": "MODIFIERS_STRATEGIC_EFFECTS",
	"button_goto": "M_GOTO_BUTTON",
	"button_pick_shortcut": "ASSIGN_HOTKEY_TITLE",
}

var _map: ProvinceMapView
var _runtime: UiRuntime
var _view: UiView
var _surface: Control
var _blip_surface: Control
var _blip_size := Vector2i.ZERO
var _blips := PackedVector3Array()
var _blip_colors := PackedColorArray(BLIP_COLORS)
var _blip_edge_alpha := 0.4
var _visibility_material: ShaderMaterial
var _outline := Rect2()
var _dragging := false
var _active_mode := -1
var _mode_shortcuts := {}
var _art_dock: Control
var _frame: TextureRect
var _category_window: Control
var _category_list: ScrollContainer
var _category_close: Button
var _category := ""
var _category_buttons := {}
var _floating := false
var _floating_actions: Array[Signal] = []
var _celestial_title := ""
var _mandate := 0
var _parliament_title := ""
var _parliament_seats := 0
var _hre_data: Dictionary = {}
var _papacy_data: Dictionary = {}


## 从原版窗口加载地图模式，并在屏幕右下角挂载地图底图。
func setup(directory: String, map: ProvinceMapView) -> void:
	var controls := GameSession.assets.load_ui_document(directory, PANEL)
	var art := GameSession.assets.load_ui_document(directory, FRAME)
	if not controls.ok or not art.ok or not controls.document.templates.has("minimap_panel"):
		hide()
		return
	var document: Dictionary = controls.document.duplicate()
	var panel: Dictionary = document.templates.minimap_panel.duplicate()
	panel.children = _panel_buttons(panel.children)
	document.coordinate_space = "baseline_1080"
	document.roots = []
	for node: Dictionary in art.document.roots:
		if node.name in ART:
			document.roots.append(node)
	document.roots.append(panel)
	var floating: Dictionary = _find_node(art.document, "floating_buttons")
	if not floating.is_empty():
		document.roots.append(_floating_root(floating))
	_runtime = UiRuntime.new()
	_runtime.responsive = true
	add_child(_runtime)
	GameSession.ui_font_cache.use_directory(directory)
	_runtime.open_spec(document, GameSession.ui_font_cache)
	_view = _runtime.view
	_setup_floating_buttons()
	for source: Dictionary in panel.children:
		if source.kind == "button" and not source.interaction.tooltip_key:
			_bind_panel_tip(source.name)
	var background := _view.get_control("minimap_bg") as TextureRect
	var world := _view.get_control("minimap_pic") as TextureRect
	if background == null or background.texture == null or world == null or world.texture == null:
		hide()
		return
	_map = map
	_blip_colors = _map.graphics_defines.get("minimap_unit_colors", _blip_colors)
	_blip_edge_alpha = _map.graphics_defines.get("minimap_unit_blend", _blip_edge_alpha)
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	# menubar.gui 的底图使用相对右下角的负坐标，minimap_panel 自己声明了这个锚点。
	_art_dock = Control.new()
	_art_dock.mouse_filter = MOUSE_FILTER_IGNORE
	_runtime.add_child(_art_dock)
	_art_dock.set_anchors_and_offsets_preset(PRESET_BOTTOM_RIGHT)
	_runtime.move_child(_art_dock, 0)
	background.reparent(_art_dock, false)
	world.reparent(_art_dock, false)
	_frame = background
	if _runtime.positions.has("minimap_size"):
		world.size = _runtime.positions.minimap_size
	_visibility_material = ShaderMaterial.new()
	# 与消息闪光一样，在主线程加载着色器，避免后台 preload 泄漏。
	_visibility_material.shader = load("res://scenes/game/binders/eu4_minimap.gdshader")
	world.material = _visibility_material
	_map.player_visibility_changed.connect(_sync_visibility)
	_sync_visibility()
	_blip_size = Vector2i(world.size.round())
	_blip_surface = Control.new()
	_blip_surface.name = "UnitBlips"
	_blip_surface.mouse_filter = Control.MOUSE_FILTER_IGNORE
	world.add_child(_blip_surface)
	_blip_surface.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_blip_surface.draw.connect(_draw_blips)
	_blip_surface.resized.connect(_blip_surface.queue_redraw)
	_map.player_visibility_changed.connect(_sync_blips)
	GameSession.world_committed.connect(_sync_blip_changes)
	_sync_blips()
	_surface = Control.new()
	_surface.name = "WorldNavigation"
	_surface.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	_surface.mouse_force_pass_scroll_events = false
	world.add_child(_surface)
	_surface.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	world.resized.connect(func() -> void:
		_blip_size = Vector2i(world.size.round())
		_sync_blips())
	_surface.gui_input.connect(_navigate)
	_surface.draw.connect(_draw_outline)
	visibility_changed.connect(func(): _dragging = false)
	get_window().focus_exited.connect(func(): _dragging = false)
	_view.bind_button("ledger_button", func(): ledger_requested.emit())
	_view.bind_button("menu_button", func(): menu_requested.emit())
	_view.bind_button("OPENbutton", func(): bottom_log_toggled.emit())
	_view.bind_button("closebutton", func(): bottom_log_toggled.emit())
	set_bottom_log_open(false)
	_view.bind_button("zoom_in", _zoom.bind(ProvinceMapView.ZOOM_STEP))
	_view.bind_button("zoom_out", _zoom.bind(1.0 / ProvinceMapView.ZOOM_STEP))
	for slot: String in INERT:
		_disable(slot, GameSession.assets.localisation_source(INERT[slot]))
	_setup_categories()
	for i in MODES.size():
		var slot := "custom_mapmode_%d" % (i + 1)
		var mode: String = MODES[i][0]
		_bind_mode_sprite(_view.get_control(slot) as Button, mode)
		if not _available(mode):
			_disable(slot)
			continue
		var button := _view.get_control(slot) as Button
		if button != null:
			_view.bind_button(slot, _change_surface.bind(mode))
			var key := OS.find_keycode_from_string(button.get_meta("eu4_shortcut", ""))
			if key != KEY_NONE:
				_mode_shortcuts[key] = mode
	_sync_camera()


func layout_hud(view_size: Vector2, factor: float) -> void:
	if _frame != null:
		_runtime.fit_window(view_size, factor)

func _setup_floating_buttons() -> void:
	if not _view.has_control("floating_buttons"):
		return
	_floating = true
	_view.set_visible("revolution_flag", false)
	for index in range(1, 9):
		var button := "f_button_%d" % index
		if _view.has_control(button):
			_view.bind_button(button, _open_floating.bind(index - 1))
	GameSession.ui_refresh.register(self, [self], _matches_hud, _refresh_hud)
	_refresh_hud({})


func _open_floating(index: int) -> void:
	if index < _floating_actions.size():
		_floating_actions[index].emit()


func set_celestial(title: String, mandate: int) -> void:
	_celestial_title = title
	_mandate = mandate
	_sync_floating()


func set_parliament(title: String, seats: int) -> void:
	_parliament_title = title
	_parliament_seats = seats
	_sync_floating()


## floating_buttons 在原版 menubar.gui 中是 nested fullscreen 窗口，内部控件用 LOWER_RIGHT
## 负偏移贴右下角；改为右下角原点停靠，并按数字声明偏移预留底边安全距，避免数字与底图贴底裁切。
func _floating_root(source: Dictionary) -> Dictionary:
	var spec: Dictionary = source.duplicate(true)
	var number: Dictionary = _find_named(spec, "floating_number_1")
	var inset := 0.0
	var number_mode: Variant = number.get("layout", {}).get("mode", {})
	if number_mode is Dictionary:
		var declared: Variant = number_mode.get("position")
		if declared is Dictionary:
			inset = maxf(0.0, -float(declared.get("y", 0.0)))
	var mode: Dictionary = spec.get("layout", {}).get("mode", {}).duplicate(true)
	mode["fullscreen"] = false
	mode["anchor"] = "LOWER_RIGHT"
	var position := {"x": 0.0, "y": -inset}
	mode["position"] = position
	mode["show_position"] = position.duplicate()
	spec["layout"]["mode"] = mode
	return spec


func _find_node(document: Dictionary, node_name: String) -> Dictionary:
	for root: Variant in document.get("roots", []):
		if root is Dictionary:
			var found := _find_named(root, node_name)
			if not found.is_empty():
				return found
	for template: Variant in document.get("templates", {}).values():
		if template is Dictionary:
			var found := _find_named(template, node_name)
			if not found.is_empty():
				return found
	return {}


func _find_named(node: Dictionary, node_name: String) -> Dictionary:
	if str(node.get("name", "")) == node_name:
		return node
	for child: Variant in node.get("children", []):
		if child is Dictionary:
			var found := _find_named(child, node_name)
			if not found.is_empty():
				return found
	return {}


func _matches_hud(change: Dictionary) -> bool:
	if change.get("reset", false):
		return true
	var mask := AugustusSession.DIRTY_HRE | AugustusSession.DIRTY_PAPACY \
		| AugustusSession.DIRTY_DIPLOMACY | AugustusSession.DIRTY_AGES \
		| AugustusSession.DIRTY_MODIFIERS
	return (int(change.get("domains", 0)) & mask) != 0


func _refresh_hud(change: Dictionary) -> void:
	if change.get("reset", false):
		_hre_data = {}
		_papacy_data = {}
	if not _floating or not GameSession.is_started():
		_sync_floating()
		return
	var hre: Variant = GameSession.session.get_hre_overview()
	if hre is Dictionary and not hre.is_empty() and not bool(hre.get("loading", false)):
		_hre_data = hre
	var papacy: Variant = GameSession.session.get_papacy_overview()
	if papacy is Dictionary and not papacy.is_empty() and not bool(papacy.get("loading", false)):
		_papacy_data = papacy
	_sync_floating()


func _sync_floating() -> void:
	if not _floating:
		return
	var hre_ready: bool = not _hre_data.is_empty() and bool(_hre_data.get("available", false)) \
		and not bool(_hre_data.get("dissolved", false))
	var papacy_ready: bool = not _papacy_data.is_empty() and bool(_papacy_data.get("available", false)) \
		and bool(_papacy_data.get("own_is_catholic", false))
	# 原版浮动条按可见机构连续排列，帧号属于机构，位置属于声明的槽。
	_floating_actions.clear()
	if papacy_ready:
		_add_floating(papacy_requested, 1, GameText.label("AUG_HUD_PAPACY"), int(_papacy_data.get("own_influence_milli", 0)) / 1000)
	if hre_ready:
		_add_floating(hre_requested, 3, GameText.label("AUG_HUD_HRE"), int(_hre_data.get("authority_milli", 0)) / 1000)
	if not _parliament_title.is_empty():
		_add_floating(parliament_requested, 6, _parliament_title, _parliament_seats)
	if not _celestial_title.is_empty():
		_add_floating(celestial_requested, 8, _celestial_title, _mandate)
	if _view.has_control("hre_strip_glow"):
		_view.set_visible("hre_strip_glow", hre_ready and papacy_ready)
	for index in range(1, 9):
		for part in ["f_button_", "floating_number_", "menubar_floating_bg_"]:
			var slot := str(part, index)
			if _view.has_control(slot):
				_view.set_visible(slot, index <= _floating_actions.size())


func _add_floating(action: Signal, frame: int, title: String, number: int) -> void:
	var index := _floating_actions.size() + 1
	var button := "f_button_%d" % index
	if not _view.has_control(button):
		return
	_floating_actions.append(action)
	_view.set_sprite_frame(button, frame)
	_view.set_tooltip(button, title)
	_view.set_text("floating_number_%d" % index, str(number))


func dock_size() -> Vector2:
	return (-_frame.position).max(Vector2.ZERO) if _frame != null else Vector2.ZERO


func set_bottom_log_open(opened: bool) -> void:
	if _view != null:
		_view.set_visible("OPENbutton", not opened)
		_view.set_visible("closebutton", opened)


func _sync_visibility() -> void:
	_visibility_material.set_shader_parameter("player_fog", not _map.visibility_states.is_empty())
	_visibility_material.set_shader_parameter("player_visibility", _map.visibility_lookup)
	_visibility_material.set_shader_parameter("province_ids", _map.map_sprite.texture)
	_visibility_material.set_shader_parameter("fog_paper", _map.fog_paper)


func _sync_blip_changes(change: Dictionary) -> void:
	if change.get("reset", false) or HudChanges.has_domain(change, HudChanges.ARMIES):
		_sync_blips()


func _sync_blips() -> void:
	var points := GameSession.backend.get_minimap_blips(_blip_size)
	if points != _blips:
		_blips = points
		_blip_surface.queue_redraw()


func _draw_blips() -> void:
	var pixel_size := _blip_surface.size / Vector2(_blip_size)
	for point: Vector3 in _blips:
		var color: Color = _blip_colors[int(point.z)]
		var edge := Color(color, _blip_edge_alpha)
		var origin := (Vector2(point.x, point.y) - Vector2.ONE) * pixel_size
		# 十字为实色，四角按原版单位混合值叠到底图。
		for corner: Vector2 in [Vector2.ZERO, Vector2(2, 0), Vector2(0, 2), Vector2(2, 2)]:
			_blip_surface.draw_rect(Rect2(origin + corner * pixel_size, pixel_size), edge)
		_blip_surface.draw_rect(Rect2(origin + Vector2(1, 0) * pixel_size, Vector2(1, 3) * pixel_size), color)
		_blip_surface.draw_rect(Rect2(origin + Vector2(0, 1) * pixel_size, Vector2(3, 1) * pixel_size), color)


func _panel_buttons(children: Array) -> Array:
	var buttons := []
	for source: Dictionary in children:
		var slot: String = source.name
		if slot == CATEGORY_WINDOW:
			buttons.append(source)
			continue
		if slot == "custom_mapmode_overlay" or source.kind != "button":
			continue
		buttons.append(source)
	return buttons


func _bind_panel_tip(slot: String) -> void:
	var key := ""
	if slot.begins_with("custom_mapmode_"):
		var i := int(slot.trim_prefix("custom_mapmode_")) - 1
		if i >= 0 and i < MODES.size():
			key = MODES[i][1]
	elif slot == "zoom_in" or slot == "zoom_out":
		key = slot.to_upper()
	elif slot == "menu_button":
		key = "M_MENU_BUTTON"
	elif slot == "ledger_button":
		key = "M_LEDGER_BUTTON"
	elif slot == "OPENbutton" or slot == "closebutton":
		key = "OPEN_LOG" if slot == "OPENbutton" else "CLOSE_LOG"
	elif slot.begins_with("category_button_"):
		key = "CATEGORY_" + slot.trim_prefix("category_button_").to_upper()
	if not key.is_empty():
		_view.set_tooltip(slot, GameSession.assets.localise_eu4(key))


func _disable(slot: String, title := "") -> void:
	var button := _view.get_control(slot) as Button
	if button == null:
		return
	_mark_unavailable(button, title)


func _mark_unavailable(button: Button, title := "") -> void:
	button.disabled = true
	button.material = GameSession.ui_feedback.disabled_material()
	var caption := button.tooltip_text if title.is_empty() else title
	button.tooltip_text = "\n".join(PackedStringArray([caption, GameText.label("SOCIAL_STATUS_UNAVAILABLE")])).strip_edges()


func _bind_mode_sprite(button: Button, mode: String) -> void:
	if button == null or button.get_meta("eu4_sprite", "") != "GFX_mapmode_notselected":
		return
	var sprite := "GFX_mapmode_" + mode
	var info := GameSession.assets.resolve_eu4_sprite(sprite)
	var sheet := GameSession.ui_font_cache.texture_from_path(str(info.get("absolute_path", "")))
	if sheet != null:
		button.set_meta("eu4_sprite", sprite)
		button.set_meta("eu4_sprite_sheet", sheet)
		button.set_meta("eu4_sprite_frames", info.frames if info.get("frames") != null else 1)
		_view.set_control_frame(button, 1)


func _setup_categories() -> void:
	_category_window = _view.get_control(CATEGORY_WINDOW)
	if _category_window != null:
		_category_window.hide()
		_category_list = _view.get_control_in(_category_window, "list") as ScrollContainer
		_category_close = _view.get_control_in(_category_window, "close_button") as Button
	for category: String in Categories.MODES:
		var slot := "category_button_" + category
		if _category_list == null or _category_close == null or _runtime.top_level_template(CATEGORY_ITEM) == null:
			_disable(slot)
		else:
			_view.bind_button(slot, _toggle_category.bind(category))
	if _category_close != null:
		_category_close.pressed.connect(_close_category)


func _toggle_category(category: String) -> void:
	if UiRuntime.is_window_shown(_category_window) and _category == category:
		_close_category()
		return
	_category = category
	var host := UiListController.replace_contents(_category_list.get_node("Items"))
	_category_buttons.clear()
	var heading := GameSession.assets.localise_eu4("CATEGORY_" + category.to_upper())
	_view.set_text_in_any(_category_window, ["category_title"], heading)
	for mode: String in Categories.MODES[category]:
		var row := _runtime.instance_template(CATEGORY_ITEM, host)
		row.custom_minimum_size.y = row.size.y
		var button := _view.get_control_in(row, "mapmode_button") as Button
		var remove := _view.get_control_in(row, "remove_mapmode_button")
		if remove != null:
			remove.hide()
		if button != null:
			var key := Categories.title_key(mode)
			button.tooltip_text = GameSession.assets.localise_eu4(key)
			_view.set_text_in_any(row, ["name"], button.tooltip_text)
			_bind_mode_sprite(button, mode)
			if _available(mode):
				button.pressed.connect(_change_surface.bind(mode))
				_category_buttons[mode] = button
			else:
				_mark_unavailable(button)
	_category_list.scroll_vertical = 0
	_sync_category_selection()
	UiRuntime.set_window_shown(_category_window, true)


func _close_category() -> void:
	UiRuntime.set_window_shown(_category_window, false)


func _input(event: InputEvent) -> void:
	if not UiRuntime.is_window_shown(_category_window) or not _category_window.is_visible_in_tree():
		return
	var key := OS.find_keycode_from_string(_category_close.get_meta("eu4_shortcut", ""))
	if event is InputEventKey and event.pressed and not event.echo and key != KEY_NONE and event.get_keycode_with_modifiers() == key:
		_close_category()
		get_viewport().set_input_as_handled()


func _sync_category_selection() -> void:
	for mode: String in _category_buttons:
		var button: Button = _category_buttons[mode]
		var frame := int(_map.surface_mode == SURFACES[mode])
		var sheet: Texture2D = button.get_meta("eu4_sprite_sheet", null)
		var frames: int = button.get_meta("eu4_sprite_frames", 1)
		if sheet == null or frames < 2:
			continue
		var style := GameSession.ui_font_cache.frame_style(sheet, frames, frame)
		for state in ["normal", "hover", "pressed", "focus"]:
			button.add_theme_stylebox_override(state, style)


func _available(mode: String) -> bool:
	return mode in SURFACES and (mode != "terrain" or _map.can_show_terrain())


func try_mode_shortcut(key: Key) -> bool:
	if not is_visible_in_tree() or not _mode_shortcuts.has(key):
		return false
	_change_surface(_mode_shortcuts[key])
	return true


func _change_surface(mode: String) -> void:
	if mode == "institutions":
		if _map.surface_mode == MapMode.Surface.INSTITUTIONS:
			_map.cycle_map_institution()
		else:
			_map.set_map_mode_institution()
	else:
		_map.set_surface_terrain(mode == "terrain")
	_sync_camera()


func _zoom(factor: float) -> void:
	_map.zoom_at(_map.size * 0.5, factor)


func _process(_delta: float) -> void:
	if _surface != null and is_visible_in_tree():
		_sync_camera()


func _sync_camera() -> void:
	var next := _map.minimap_view_rect()
	if next != _outline:
		_outline = next
		_surface.queue_redraw()
	if _map.surface_mode != _active_mode:
		_active_mode = _map.surface_mode
		for i in MODES.size():
			var mode: String = MODES[i][0]
			if mode in SURFACES:
				_view.set_sprite_frame("custom_mapmode_%d" % (i + 1), 2 if SURFACES[mode] == _active_mode else 1)
		_sync_category_selection()


func _navigate(event: InputEvent) -> void:
	if event is InputEventMouseButton and event.button_index == MOUSE_BUTTON_LEFT:
		_dragging = event.pressed
		if _dragging:
			_pan_to(event.position)
		_surface.accept_event()
	elif event is InputEventMouseMotion and _dragging:
		if event.button_mask & MOUSE_BUTTON_MASK_LEFT:
			_pan_to(event.position)
		else:
			_dragging = false
		_surface.accept_event()


func _pan_to(local: Vector2) -> void:
	var uv := local / _surface.size
	_map.pan_to_minimap(Vector2(fposmod(uv.x, 1.0), clampf(uv.y, 0.0, 1.0)))
	_sync_camera()


func _draw_outline() -> void:
	if not _outline.has_area():
		return
	var width := _surface.size.x
	var height := _surface.size.y
	var top := _outline.position.y * height
	var bottom := _outline.end.y * height
	if bottom < 0.0 or top > height:
		return
	var y0 := clampf(top, 0.5, height - 0.5)
	var y1 := clampf(bottom, 0.5, height - 0.5)
	var ink := Color(1.0, 0.98, 0.85)
	for shift: int in [-1, 0, 1] if _outline.size.x < 1.0 else [0]:
		var left := (_outline.position.x + shift) * width if _outline.size.x < 1.0 else 0.0
		var right := (_outline.end.x + shift) * width if _outline.size.x < 1.0 else width
		if right <= 0.0 or left >= width:
			continue
		var x0 := clampf(left, 0.5, width - 0.5)
		var x1 := clampf(right, 0.5, width - 0.5)
		if top >= 0.0:
			_surface.draw_line(Vector2(x0, y0), Vector2(x1, y0), ink)
		if bottom <= height:
			_surface.draw_line(Vector2(x0, y1), Vector2(x1, y1), ink)
		if left > 0.0:
			_surface.draw_line(Vector2(x0, y0), Vector2(x0, y1), ink)
		if right < width:
			_surface.draw_line(Vector2(x1, y0), Vector2(x1, y1), ink)
