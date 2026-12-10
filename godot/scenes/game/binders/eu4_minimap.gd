# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal menu_requested

const PANEL := "interface/minimappanel.gui"
const FRAME := "interface/menubar.gui"
const MAP_VISIBILITY := preload("res://scenes/game/binders/eu4_minimap.gdshader")
const HudChanges := preload("res://scenes/game/hud_changes.gd")
# common/defines.lua: MINIMAP_FRIENDLY/PLAYER/ENEMY_COLOR 与 MINIMAP_UNIT_COLOR_BASE_LERP。
const BLIP_COLORS := [Color.TRANSPARENT, Color("00b4ff"), Color("5abe00"), Color("ff0000")]
const BLIP_EDGE_ALPHA := 0.4
const MODES := [
	["terrain", "MAPMODE_TERRAIN"], ["political", "MAPMODE_POLITICAL"],
	["trade", "MAPMODE_TRADE"], ["areas", "MAPMODE_AREAS"], ["religion", "MAPMODE_RELIGION"],
	["diplomatic", "MAPMODE_DIPLOMACY"], ["culture", "MAPMODE_CULTURE"],
	["coalition", "MAPMODE_COALITION"], ["local_autonomy", "MAPMODE_LOCAL_AUTONOMY"],
	["great_projects", "MAPMODE_GREAT_PROJECTS"],
]
const ART := ["minimap_bg", "minimap_pic", "minimap_size"]
const INERT := {
	"history_button": "M_HISTORY_BUTTON", "menubar_modifiers_button": "MODIFIERS_STRATEGIC_EFFECTS",
	"ledger_button": "M_LEDGER_BUTTON", "button_goto": "M_GOTO_BUTTON",
	"button_pick_shortcut": "ASSIGN_HOTKEY_TITLE", "OPENbutton": "OPEN_LOG",
	"category_button_political": "政治地图模式", "category_button_map": "军事地图模式",
	"category_button_geographical": "地理地图模式", "category_button_economical": "经济地图模式",
}

var _map: ProvinceMapView
var _runtime: UiRuntime
var _view: UiView
var _surface: Control
var _blip_surface: Control
var _blip_size := Vector2i.ZERO
var _blips := PackedVector3Array()
var _visibility_material: ShaderMaterial
var _outline := Rect2()
var _dragging := false
var _active_mode := -1
var _art_dock: Control
var _frame: TextureRect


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
	_runtime = UiRuntime.new()
	_runtime.responsive = true
	add_child(_runtime)
	GameSession.ui_font_cache.use_directory(directory)
	_runtime.open_spec(document, GameSession.ui_font_cache)
	_view = _runtime.view
	var background := _view.get_control("minimap_bg") as TextureRect
	var world := _view.get_control("minimap_pic") as TextureRect
	if background == null or background.texture == null or world == null or world.texture == null:
		hide()
		return
	_map = map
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
	_visibility_material.shader = MAP_VISIBILITY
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
	_view.bind_button("menu_button", func(): menu_requested.emit())
	_view.bind_button("zoom_in", _zoom.bind(ProvinceMapView.ZOOM_STEP))
	_view.bind_button("zoom_out", _zoom.bind(1.0 / ProvinceMapView.ZOOM_STEP))
	_view.bind_button("custom_mapmode_1", _change_surface.bind(true))
	_view.bind_button("custom_mapmode_2", _change_surface.bind(false))
	for slot: String in INERT:
		var key: String = INERT[slot]
		_disable(slot, key if slot.begins_with("category_button_") else GameSession.assets.localisation_source(key))
	for i in range(2, MODES.size()):
		_disable("custom_mapmode_%d" % (i + 1))
	if not _map.can_show_terrain():
		_disable("custom_mapmode_1")
	_sync_camera()


func layout_hud(view_size: Vector2, factor: float) -> void:
	if _frame != null:
		_runtime.fit_window(view_size, factor)


func dock_size() -> Vector2:
	return (-_frame.position).max(Vector2.ZERO) if _frame != null else Vector2.ZERO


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
		var color: Color = BLIP_COLORS[int(point.z)]
		var edge := Color(color, BLIP_EDGE_ALPHA)
		var origin := (Vector2(point.x, point.y) - Vector2.ONE) * pixel_size
		# 原版十字中心和四边为实色，四角以相同颜色向底图混合 40%。
		for corner: Vector2 in [Vector2.ZERO, Vector2(2, 0), Vector2(0, 2), Vector2(2, 2)]:
			_blip_surface.draw_rect(Rect2(origin + corner * pixel_size, pixel_size), edge)
		_blip_surface.draw_rect(Rect2(origin + Vector2(1, 0) * pixel_size, Vector2(1, 3) * pixel_size), color)
		_blip_surface.draw_rect(Rect2(origin + Vector2(0, 1) * pixel_size, Vector2(3, 1) * pixel_size), color)


func _panel_buttons(children: Array) -> Array:
	var buttons := []
	for source: Dictionary in children:
		var slot: String = source.name
		if slot == "closebutton" or slot == "custom_mapmode_overlay" or source.kind != "button":
			continue
		var node := source.duplicate(true)
		if slot.begins_with("custom_mapmode_"):
			var mode_index := int(slot.trim_prefix("custom_mapmode_")) - 1
			if mode_index >= 0 and mode_index < MODES.size():
				if node.style.sprite == "GFX_mapmode_notselected":
					node.style.sprite = "GFX_mapmode_" + MODES[mode_index][0]
				if not node.interaction.tooltip_key:
					node.interaction.tooltip_key = MODES[mode_index][1]
		elif slot == "zoom_in" or slot == "zoom_out":
			node.interaction.tooltip_key = slot.to_upper()
		elif slot == "menu_button":
			node.interaction.tooltip_key = "M_MENU_BUTTON"
		buttons.append(node)
	return buttons


func _disable(slot: String, title := "") -> void:
	var button := _view.get_control(slot) as Button
	if button == null:
		return
	button.disabled = true
	button.material = GameSession.ui_feedback.disabled_material()
	button.tooltip_text = (button.tooltip_text if title.is_empty() else title) + "（尚未接入）"


func _change_surface(terrain: bool) -> void:
	_map.set_surface_terrain(terrain)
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
	var mode := 1 if _map.surface_terrain else 2
	if mode != _active_mode:
		_view.set_sprite_frame("custom_mapmode_1", 2 if mode == 1 else 1)
		_view.set_sprite_frame("custom_mapmode_2", 2 if mode == 2 else 1)
		_active_mode = mode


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
