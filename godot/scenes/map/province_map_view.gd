# SPDX-License-Identifier: GPL-3.0-only
class_name ProvinceMapView
extends Control

signal mode_changed(mode: MapMode.Type)
signal selection_changed
signal country_picked(tag: String)
signal movement_requested(army_ids: PackedInt64Array, destination: int, token: RefCounted, append: bool)
signal fleet_movement_requested(fleet_ids: PackedInt64Array, destination: int)
signal fleet_movement_cancel_requested(fleet_ids: PackedInt64Array, origin: int)
signal diplomacy_requested(tag: String)
signal peace_province_picked(province: int)
signal player_visibility_changed
signal macrobuilder_province_clicked(province_id: int, secondary: bool)
signal trade_requested(node_id: String)

enum PeaceTermState { NONE, AVAILABLE, OVER_LIMIT, SELECTED }

const ZOOM_STEP := 1.25
const FRONTEND_MAX_ZOOM := 44.0
const OPENING_FOCUS_HEIGHT := 310.0
const CAMERA_MOTION := preload("res://scenes/map/camera_motion.gd")
const DRAG_THRESHOLD_SQUARED := 25.0
const PROVINCE_MAP := preload("res://scenes/map/province_map.gdshader")
const FLAT_RELIEF := preload("res://scenes/map/flat_relief.gdshader")
const Categories := preload("res://scenes/game/binders/eu4_minimap_category_modes.gd")
const MAP_FX := preload("res://scenes/map/map_fx_material.gd")
const MAP_POST := preload("res://scenes/map/map_post_effects.gd")
const MAP_SHADOW := preload("res://scenes/map/map_shadow_effects.gd")
const SETTLEMENTS := preload("res://scenes/map/settlements.gd")
const RELIEF_NEAR := 4.0
const RELIEF_CLEARANCE := 100.0
const MAP_SHADOW_ATLAS := 8192
const SHADOW_RECEIVER_MARGIN := 24.0
const CLOSE_SHADOW_RADIUS := 96.0
const UnitAssets := preload("res://scenes/map/soldier_assets.gd")
const FleetFigures := preload("res://scenes/map/fleet_figures.gd")

@onready var map_viewport: SubViewport = $ViewportContainer/MapViewport
@onready var map_sprite: Sprite2D = $ViewportContainer/MapViewport/Map
@onready var camera: Camera2D = $ViewportContainer/MapViewport/Camera
@onready var flat_view: SubViewportContainer = $ViewportContainer
@onready var army_markers: ArmyMarkers = $ArmyMarkers

var zoom_level := 1.0
var _navigation := CAMERA_MOTION.new()
var _zoom_local := Vector2.ZERO
var _zoom_anchor := Vector2.ZERO
var _zoom_vertical := false
var mode := MapMode.Type.COUNTRY
var _show_game_overlays := true
var _draw_armies: bool:
	get: return _show_game_overlays and not surface_trade
var selected_province := 0
var selected_country := ""
var selected_fleet := 0
var selected_fleets := PackedInt64Array()
var fleet_markers: Control
var map_markers: Control
var _unit_assets: UnitAssets
var _fleet_figures: FleetFigures
var selected_army := 0
var selected_armies := PackedInt64Array()
var _backend: AugustusSession
var _renderer: AugustusMapRenderer
var _click_origin := Vector2.INF
var _click_counter: BaseButton
var _selection_box: Panel
var _unit_cursor_control: Control
var _unit_cursor_previous := Control.CURSOR_ARROW
var _cursor_probe_position := Vector2.INF
var _cursor_probe_transform := Transform2D.IDENTITY
var _cursor_probe_province := -1
var _cursor_province := -1
var _destination_shape := Control.CURSOR_FORBIDDEN
var _army_mobility_dirty := true
var _army_can_move := false
var fleet_landing_target_active := false:
	set(value):
		if fleet_landing_target_active != value:
			fleet_landing_target_active = value
			_cursor_province = -1
var _macrobuilder_active := false
var _macrobuilder_tips: Dictionary
var _institution_texture: ImageTexture
var _institution_markers: Control
var _institution_id := ""
var _institution_month := 0
var _trade_texture: ImageTexture
var _trade_checkers: Texture2D
var _macro_texture: ImageTexture
var _diplomacy_map_active := false
var _peace_map_active := false
var _peace_camera := Vector3.ZERO
var _peace_drag_button := 0
var _peace_dragging := false
var _peace_owner_texture: ImageTexture
var _peace_term_texture: ImageTexture
var _peace_owner_palette := PackedByteArray()
var _peace_term_palette := PackedByteArray()
var _country_outline_hover := ""
var _camera_target := Vector3.INF
var _neighbor: Node3D
var _other_sprite: Sprite2D
var _other_woods: Node3D
var _woods: Node3D
var _frontend_center := Vector2.ZERO
var _frontend_span := 0.0
var _frontend_framed := false
var _terrain_available := false
var _water_available := false
var _names: Control
var _pitch := 0.0
var _relief: MeshInstance3D
var _relief_camera: Camera3D
var _water_refraction: SubViewport
var _models: Node3D
var _sun: DirectionalLight3D
var graphics_defines: Dictionary = {}
var _surface: MapMode = MapMode.new()
var _theme_texture: ImageTexture
var active_key: String:
	get: return _surface.active_key
var surface_mode: MapMode.Surface:
	get: return _surface.surface
var surface_terrain: bool:
	get: return surface_mode == MapMode.Surface.TERRAIN
var surface_trade: bool:
	get: return surface_mode == MapMode.Surface.TRADE and not _macrobuilder_active and not _peace_map_active
var _institution_hover := 0
var _season_day := -1
var _season_config := {}
var _season_values := {}
var _map_post: TextureRect
var _map_shadow: Node
var _draw_map_shadows := true
var _rims: Array[MultiMeshInstance3D] = []
var visibility_states := PackedByteArray()
var visibility_lookup: ImageTexture
var fog_paper: Texture2D
var _visibility_revision := -1
var _visibility_player := ""
var _visibility_reset := false
var _war_fade := preload("res://scenes/map/war_fog_transition.gd").new()
var _war_tween: Tween
var _exploration_rim: Texture2D
var _exploration_height: ImageTexture
var _exploration_pending := false
var _blank_exploration_rim: ImageTexture
var _blank_exploration_heights := PackedFloat32Array()


func _ready() -> void:
	# 地形、建筑轮廓和树叶用子像素覆盖采样；界面与字体不加全屏模糊。
	map_viewport.msaa_3d = Viewport.MSAA_8X
	_names = preload("res://scenes/map/map_names.gd").new()
	_names.view = self
	GameSession.map_names_changed.connect(_names.rebuild)
	GameSession.preview_changed.connect(_show_current_preview)
	GameSession.world_committed.connect(func(change: Dictionary) -> void:
		var reset: bool = change.get("reset", false)
		if reset: _visibility_reset = true
		_theme_change(change)
		var domains := int(change.get("domains", 0))
		if _institution_surface() and _renderer != null:
			var date := _institution_date()
			@warning_ignore("integer_division")
			if reset or date / 100 != _institution_month or (domains & (
					AugustusSession.DIRTY_INSTITUTIONS | AugustusSession.DIRTY_MAP_CONTROL |
					AugustusSession.DIRTY_DIPLOMACY)) != 0:
				_refresh_institution_surface(date)
		if change.date_changed: _update_season()
		if change.get("reset", false) or domains & (AugustusSession.DIRTY_DIPLOMACY | AugustusSession.DIRTY_MAP_CONTROL):
			_cursor_province = -1
		if surface_trade and (change.get("reset", false) or (domains & (
				AugustusSession.DIRTY_MAP_CONTROL | AugustusSession.DIRTY_MODIFIERS |
				AugustusSession.DIRTY_MONARCH_PWR)) != 0):
			_sync_trade_surface()
		# 贸易地图的节点独立订阅变化，日结只合并请求，不打断在途读取。
		if not surface_trade and (reset or change.date_changed \
				or (domains & (AugustusSession.DIRTY_CONSTRUCTION | AugustusSession.DIRTY_MILITARY
					| AugustusSession.DIRTY_TRADE | AugustusSession.DIRTY_PROVINCE_ECO
					| AugustusSession.DIRTY_MAP_CONTROL)) != 0):
			refresh_map_markers())
	selection_changed.connect(_theme_selection)
	player_visibility_changed.connect(func() -> void:
		if surface_mode == MapMode.Surface.THEMATIC:
			_refresh_theme(true)
		refresh_map_markers()
		if _institution_markers != null:
			_institution_markers.update_positions())
	GameSession.scenario_finished.connect(_on_scenario_finished)
	_names.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_names)
	move_child(_names, army_markers.get_index())
	_names.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	army_markers.army_selected.connect(_on_army_marker_pressed)
	army_markers.province_targeted.connect(_right_click_province)
	_selection_box = Panel.new()
	_selection_box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var border := StyleBoxFlat.new()
	border.bg_color = Color(1.0, 1.0, 1.0, 0.035)
	border.border_color = Color.WHITE
	border.set_border_width_all(1)
	_selection_box.add_theme_stylebox_override("panel", border)
	_selection_box.hide()
	add_child(_selection_box)
	# 容器调整尺寸后再更新相机，确保使用子视口的新尺寸。
	resized.connect(func(): _apply_frontend_camera.call_deferred())
	get_window().focus_exited.connect(_stop_navigation)


func display_rect() -> Rect2:
	if map_sprite.texture == null:
		return Rect2()
	var transform := map_viewport.canvas_transform
	return Rect2(transform * Vector2.ZERO, map_sprite.texture.get_size() * transform.get_scale())


## 返回小地图上的归一化视野范围；横坐标可越过 0 或 1，供界面绘制接缝两端。
func minimap_view_rect() -> Rect2:
	if map_sprite.texture == null:
		return Rect2()
	var dimensions := map_sprite.texture.get_size()
	var half_view := Vector2(map_viewport.size) / camera.zoom / dimensions * 0.5
	half_view.y /= cos(_pitch)
	return Rect2(camera.position / dimensions - half_view, half_view * 2.0)


## 用小地图归一化坐标平移镜头，保持当前缩放和选择。
func pan_to_minimap(uv: Vector2) -> void:
	if map_sprite.texture == null or _frontend_framed:
		return
	_stop_navigation()
	camera.position = uv * map_sprite.texture.get_size()
	_update_camera()


func can_show_terrain() -> bool:
	return _terrain_available


func texture_pixel_at(local_position: Vector2) -> Vector2i:
	if map_sprite.texture == null or not Rect2(Vector2.ZERO, size).has_point(local_position):
		return Vector2i(-1, -1)
	var pixel := _ground_at(local_position)
	if not Rect2(Vector2.ZERO, map_sprite.texture.get_size()).has_point(pixel):
		return Vector2i(-1, -1)
	return Vector2i(pixel.floor())


func _ground_at(local_position: Vector2) -> Vector2:
	var point := map_viewport.canvas_transform.affine_inverse() * local_position
	point.x = fposmod(point.x, map_sprite.texture.get_width())
	if _relief != null:
		point.y = camera.position.y + (point.y - camera.position.y) / cos(_pitch)
		point = GameSession.relief.pick(point, tan(_pitch))
	return point


func present_for_country_pick() -> void:
	_show_game_overlays = false
	mode = MapMode.Type.COUNTRY
	army_markers.hide()
	army_markers.show_armies([])


func select_country(tag: String) -> void:
	if _backend == null:
		return
	mode = MapMode.Type.COUNTRY
	_set_army_selection(PackedInt64Array())
	selected_province = 0
	selected_country = tag
	_update_selection()


static func apply_terrain(material: ShaderMaterial, backend: AugustusSession, renderer: AugustusMapRenderer) -> void:
	var color: Texture2D = renderer.get_terrain_color_texture()
	var atlas: Texture2D = renderer.get_terrain_atlas_texture()
	var indices: Texture2D = renderer.get_terrain_index_texture()
	var ready := color != null and atlas != null and indices != null
	material.set_shader_parameter("wrap_horizontal", true)
	material.set_shader_parameter("sky_ready", GameSession.sea_reflection != null)
	material.set_shader_parameter("sea_sky", GameSession.sea_reflection)
	material.set_shader_parameter("use_terrain", ready)
	material.set_shader_parameter("terrain_ready", ready)
	material.set_shader_parameter("use_water", false)
	material.set_shader_parameter("water_ready", false)
	if not ready:
		return
	material.set_shader_parameter("terrain_color", color)
	material.set_shader_parameter("terrain_atlas", atlas)
	material.set_shader_parameter("terrain_ids", indices)
	var map_size: Vector2i = backend.get_map_size()
	material.set_shader_parameter("terrain_map_size", Vector2(map_size))
	var sea: Texture2D = renderer.get_water_color_texture()
	var bed: Texture2D = renderer.get_water_detail_texture()
	var water := sea != null and bed != null
	material.set_shader_parameter("water_ready", water)
	material.set_shader_parameter("use_water", water and material.get_shader_parameter("use_terrain"))
	if water:
		material.set_shader_parameter("water_color", sea)
		material.set_shader_parameter("water_detail", bed)
		var graphics: Dictionary = renderer.get_surface_details().get("graphics", {})
		if graphics.has("water_light_direction"):
			var direction: Vector3 = graphics.water_light_direction
			material.set_shader_parameter("water_sun", -direction.normalized())
		if graphics.has("lake_provinces"):
			material.set_shader_parameter("lake_provinces", graphics.lake_provinces)
	var country_edge: Texture2D = renderer.get_country_border_texture()
	var province_edge: Texture2D = renderer.get_province_border_texture()
	var borders := country_edge != null and province_edge != null
	material.set_shader_parameter("use_borders", borders)
	if borders:
		material.set_shader_parameter("country_border", country_edge)
		material.set_shader_parameter("province_border", province_edge)
	var details := renderer.get_surface_details()
	var map_graphics: Dictionary = details.get("graphics", {})
	if map_graphics.has("selection_border_color"):
		material.set_shader_parameter("selection_border_color", map_graphics.selection_border_color)
	material.set_shader_parameter("surface_details_ready", details.has("height_coast"))
	material.set_shader_parameter("occupation_mask_ready", details.has("occupation_mask"))
	material.set_shader_parameter("waves_ready", details.has("water_noise"))
	material.set_shader_parameter("foam_ready", details.has("foam"))
	material.set_shader_parameter("ice_ready", details.has_all(["ice_diffuse", "ice_normal", "clouds"]))
	material.set_shader_parameter("rivers_ready", details.has_all(["rivers", "river_bed", "river_surface", "river_normal"]))
	material.set_shader_parameter("clouds_ready", details.has("clouds"))
	material.set_shader_parameter("border_tint_ready", details.has("border_tint"))
	material.set_shader_parameter("terrain_color_next",color)
	for layer: String in details:
		if layer not in ["forest", "seasons", "graphics", "river_color_source", "terrain_lighting_source"]:
			material.set_shader_parameter(layer, details[layer])


func _on_scenario_finished(_error: String) -> void:
	_update_season()
	_refresh_country_outline_hover()


func _create_relief(renderer: AugustusMapRenderer, details: Dictionary) -> void:
	if _water_refraction != null:
		_water_refraction.free()
		_water_refraction = null
	_rims.clear()
	if _models != null:
		_models.free()
		_models = null
	if _neighbor != null:
		_neighbor.free()
		_neighbor = null
	if _other_sprite != null:
		_other_sprite.free()
		_other_sprite = null
	if _woods != null:
		_woods.free()
		_woods = null
	if _relief != null:
		_relief.free()
		_relief_camera.free()
		_relief = null
		_relief_camera = null
	var enabled: bool = GameSession.relief != null and map_sprite.material.get_shader_parameter("surface_details_ready")
	map_sprite.visible = not enabled
	map_viewport.disable_3d = not enabled
	if not enabled:
		_other_sprite = Sprite2D.new()
		_other_sprite.centered = false
		_other_sprite.material = map_sprite.material
		_other_sprite.texture = map_sprite.texture
		map_viewport.add_child(_other_sprite)
		return
	var dimensions := map_sprite.texture.get_size()
	var tile_builder := preload("res://scenes/map/map_relief_tiles.gd")
	if GameSession.relief.tiles.is_empty():
		var plane := PlaneMesh.new()
		plane.size = dimensions
		plane.subdivide_width = GameSession.relief.cells.x - 1
		plane.subdivide_depth = GameSession.relief.cells.y - 1
		GameSession.relief.tiles = tile_builder.from_plane(plane)
	var tiles: Array[ArrayMesh] = GameSession.relief.tiles
	var material := ShaderMaterial.new()
	material.shader = MAP_FX.surface(_relief_shader(), details)
	material.set_shader_parameter("province_ids", renderer.get_map_texture())
	apply_terrain(material, _backend, renderer)
	_relief = MeshInstance3D.new()
	_relief.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	material.set_shader_parameter("height_scale", GameSession.relief.HEIGHT)
	_relief.material_override = material
	_relief.position = Vector3(dimensions.x * 0.5, 0.0, dimensions.y * 0.5)
	_relief.extra_cull_margin = 55.0
	map_viewport.add_child(_relief)
	tile_builder.attach(_relief, tiles, material)
	_relief_camera = Camera3D.new()
	_relief_camera.projection = Camera3D.PROJECTION_ORTHOGONAL
	_relief_camera.rotation_degrees.x = -90.0
	map_viewport.add_child(_relief_camera)
	_relief_camera.make_current()
	_sun = DirectionalLight3D.new()
	var direction: Vector3 = graphics_defines.get("shadow_direction", Vector3(-5., -8., -5.)).normalized()
	_sun.basis = Basis.looking_at(direction, Vector3.BACK if absf(direction.y) > 0.999 else Vector3.UP)
	RenderingServer.directional_shadow_atlas_set_size(MAP_SHADOW_ATLAS,true)
	_sun.directional_shadow_mode = DirectionalLight3D.SHADOW_ORTHOGONAL
	_sun.directional_shadow_fade_start = .95
	_sun.shadow_bias = .012
	_sun.shadow_normal_bias = .08
	_sun.shadow_blur = .65
	_relief.add_child(_sun)
	_neighbor = Node3D.new()
	map_viewport.add_child(_neighbor)
	var adjacent := MeshInstance3D.new()
	adjacent.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	adjacent.material_override = material
	adjacent.position = _relief.position
	adjacent.extra_cull_margin = _relief.extra_cull_margin
	_neighbor.add_child(adjacent)
	tile_builder.attach(adjacent, tiles, material)
	if not GameSession.map_frame.is_empty():
		for parent: Node3D in [_relief,_neighbor]:
			for batch: MultiMesh in GameSession.map_frame:
				var rim := MultiMeshInstance3D.new()
				rim.multimesh = batch
				_rims.append(rim)
				rim.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
				parent.add_child(rim)
				if parent == _relief:
					rim.position = -_relief.position
	if _water_available and graphics_defines.has("underwater_color_source"):
		_water_refraction = preload("res://scenes/map/water_refraction.gd").new()
		map_viewport.add_child(_water_refraction)
		_water_refraction.bind(_relief_camera, _relief, material, graphics_defines)
	if GameSession.forest != null:
		_woods = Node3D.new()
		_woods.set_meta(&"water_reflectable", true)
		map_viewport.add_child(_woods)
		GameSession.forest.attach(_woods)
		_other_woods = Node3D.new()
		_other_woods.set_meta(&"water_reflectable", true)
		_neighbor.add_child(_other_woods)
		GameSession.forest.attach(_other_woods)


func _show_current_preview() -> void:
	if _backend == null:
		return
	_update_season()
	GameSession.apply_preview(_flat_material())
	_refresh_country_outline_hover()
	if GameSession.forest != null:
		for mat: ShaderMaterial in GameSession.forest.canopies.values():
			GameSession.apply_preview(mat)


func _update_season() -> void:
	if _backend == null or _season_config.is_empty():
		return
	var date := GameSession.requested_date if GameSession.preview_active else ""
	if date.is_empty():
		date = str(GameSession.get_clock_state().get("date",_backend.get_start_date()))
	var palette := preload("res://scenes/map/map_season.gd")
	var parts := date.split(".")
	if parts.size() < 3:
		return
	var day := palette.day_of_year(date)
	if day == _season_day:
		return
	_season_day = day
	var values := palette.parameters(_season_config,day,_renderer.get_terrain_color_texture())
	_season_values = values
	if _map_post != null:
		_map_post.set_palette(values)
	if _models != null:
		_models.set_season(values)
	if values.has("hsv_north"):
		for rim in _rims:
			var north: bool = rim.multimesh.get_meta("north_rim")
			rim.set_instance_shader_parameter("rim_hsv",values.hsv_north if north else values.hsv_south)
			rim.set_instance_shader_parameter("rim_balance",values.balance_north if north else values.balance_south)
	for key: String in values:
		if key != "tree_phase":
			_flat_material().set_shader_parameter(key,values[key])
		if GameSession.forest != null:
			for canopy: ShaderMaterial in GameSession.forest.canopies.values():
				canopy.set_shader_parameter(key,values[key])


# 两个渲染入口共享省色表和标记函数，保留地形着色器自己的顶点与光照阶段。
static func _relief_shader() -> Shader:
	var source: String = PROVINCE_MAP.code
	var shared: String = source.substr(source.find("#include")).get_slice("void fragment()", 0)
	var shader: Shader = Shader.new()
	shader.code = FLAT_RELIEF.code.replace("map_color(", "thematic_color(").replace(
		'#include "res://scenes/map/map_colors.gdshaderinc"', shared)
	return shader


func _flat_material() -> ShaderMaterial:
	return map_sprite.material if _relief == null else _relief.material_override


func show_map(backend: AugustusSession, renderer: AugustusMapRenderer) -> void:
	_unit_assets = null
	_backend = backend
	_renderer = renderer
	_institution_texture = null
	if _institution_markers != null:
		_institution_markers.queue_free()
		_institution_markers = null
	if not Categories.matches_renderer(renderer.thematic_keys()):
		push_error("Map mode keys differ from renderer")
	_theme_texture = null
	_trade_texture = null
	_trade_checkers = null
	var details := renderer.get_surface_details()
	graphics_defines = details.get("graphics", {})
	map_sprite.texture = renderer.get_map_texture()
	map_sprite.material.shader = MAP_FX.surface(PROVINCE_MAP, details)
	map_sprite.material.set_shader_parameter("province_ids", renderer.get_map_texture())
	apply_terrain(map_sprite.material, backend, renderer)
	_terrain_available = map_sprite.material.get_shader_parameter("use_terrain")
	_water_available = map_sprite.material.get_shader_parameter("use_water")
	_create_relief(renderer, details)
	_bind_map_post()
	fog_paper = details.get("fog_paper")
	set_country_outline_hover("")
	_season_config = details.get("seasons",{})
	_season_day = -1
	_season_values = {}
	_names.bind_surface()
	if map_markers != null:
		map_markers.set_trade_art(_renderer.get_trade_map(false))
	_sync_player_visibility(true)
	_show_current_preview()
	if _institution_surface():
		_refresh_institution_surface(_institution_date())
	else:
		_apply_surface()
	army_markers.new_map()
	refresh_armies()
	clear_selection()
	_frame_map_start()
	_names.show_opening_countries()


func _bind_map_post() -> void:
	if _map_post != null:
		_map_post.free()
		_map_post = null
	if _map_shadow != null:
		_map_shadow.free()
		_map_shadow = null
	var extensions: Array[Dictionary] = GameSession.assets.load_eu4_custom_map_post_effects(GameSession.game_directory)
	if _relief == null and extensions.is_empty():
		return
	var programs: Dictionary = {} if _relief == null else GameSession.assets.load_eu4_map_post_effects(GameSession.game_directory)
	var options := MAP_POST.stock_options()
	_map_post = MAP_POST.new()
	flat_view.add_child(_map_post)
	_map_post.bind(map_viewport, programs, options.draw_postfx, options.draw_bloom, extensions)
	_map_post.set_palette({})
	_flat_material().set_shader_parameter("use_scene_restore", _map_post.source_available)
	for rim in _rims:
		rim.set_instance_shader_parameter("rim_scene_restore", _map_post.source_available)
	if GameSession.forest != null:
		for canopy: ShaderMaterial in GameSession.forest.canopies.values():
			canopy.set_shader_parameter("use_scene_restore", _map_post.source_available)
	_draw_map_shadows = options.draw_shadows
	if programs.has_all(["ShadowBlurHorizontal", "ShadowBlurVertical", "shadow_receiver", "shadow_cutoff"]):
		_map_shadow = MAP_SHADOW.new()
		map_viewport.add_child(_map_shadow)
		var shadow_receivers: Array[MeshInstance3D] = [_relief, _neighbor.get_child(0) as MeshInstance3D]
		_map_shadow.bind(map_viewport, _relief_camera, _sun, shadow_receivers, GameSession.relief.tiles, programs)


func _frame_map_start() -> void:
	_stop_navigation()
	var center := Vector2(2958, 529) * map_sprite.texture.get_size() / Vector2(5632, 2048)
	var player := _backend.get_player_country()
	if not player.is_empty():
		var capital: Variant = _backend.get_country_info(player).get("capital")
		if capital != null:
			var point := _backend.get_province_position(int(capital))
			if point.x >= 0.0:
				center = point
	zoom_level = maxf(1.5, map_sprite.texture.get_size().y / 850.0)
	camera.position = center
	_update_camera()


func change_surface(key: String) -> void:
	var item: Dictionary = Categories.entry(key)
	if item.renderer.is_empty():
		return
	match item.surface:
		MapMode.Surface.THEMATIC:
			_surface.enter(key, MapMode.Surface.THEMATIC)
			_refresh_theme(true)
			_apply_surface()
		MapMode.Surface.TRADE:
			if active_key == key:
				restore_surface()
			else:
				set_map_mode_trade()
		MapMode.Surface.INSTITUTIONS:
			if surface_mode == MapMode.Surface.INSTITUTIONS:
				cycle_map_institution()
			else:
				set_map_mode_institution()
		MapMode.Surface.TERRAIN, MapMode.Surface.POLITICAL:
			set_surface_terrain(key == "terrain")


func restore_surface() -> void:
	change_surface(_surface.return_key)


func _theme_change(change: Dictionary) -> void:
	if surface_mode != MapMode.Surface.THEMATIC:
		return
	var item: Dictionary = Categories.entry(active_key)
	var domains: int = change.get("domains", 0)
	if change.get("reset", false) or domains & AugustusSession.DIRTY_IDENTITY:
		_refresh_theme(true)
	elif domains & item.domains:
		var ids: PackedInt64Array = change.provinces
		var army_only: bool = item.selection == Categories.Selection.ARMIES and (domains & item.domains) == AugustusSession.DIRTY_MILITARY
		_refresh_theme(ids.is_empty() and not army_only and active_key != "diplomatic", ids)
	elif active_key == "diplomatic" and change.get("date_changed", false) and _renderer.thematic_truce_expired():
		_refresh_theme(false)


func _theme_selection() -> void:
	if surface_mode == MapMode.Surface.THEMATIC and Categories.entry(active_key).selection != Categories.Selection.NONE:
		_refresh_theme(false)


func _refresh_theme(full: bool, ids: PackedInt64Array = PackedInt64Array()) -> void:
	var item: Dictionary = Categories.entry(active_key)
	var focus: String = ""
	var armies: PackedInt64Array = PackedInt64Array()
	if item.selection == Categories.Selection.OWNER:
		focus = selected_country
		if focus.is_empty() and selected_province > 0 and province_visibility(selected_province) > 0:
			focus = _backend.get_province_owner(selected_province)
	elif item.selection == Categories.Selection.ARMIES:
		armies = selected_armies
	_theme_texture = _renderer.thematic_palette(item.renderer, focus, armies, ids, full)
	_institution_hover = -1
	_bind_overlay(_flat_material())


func _bind_overlay(material: ShaderMaterial) -> void:
	var visible_key: String = _surface.visible_key(_macrobuilder_active, _peace_map_active)
	var thematic: bool = visible_key in Categories.THEMES and _theme_texture != null
	var palette: ImageTexture = null
	if visible_key == "macrobuilder":
		palette = _macro_texture
	elif visible_key == "institutions":
		palette = _institution_texture
	elif thematic:
		palette = _theme_texture
	material.set_shader_parameter("institution_palette", palette)
	material.set_shader_parameter("institutions_active", palette != null)
	material.set_shader_parameter("thematic_active", thematic)
	var institution_map := visible_key == "institutions" and palette != null
	material.set_shader_parameter("institution_map_active", institution_map)
	if _institution_markers != null:
		_institution_markers.visible = institution_map
	if palette == null and _institution_hover != 0:
		GameSession.ui_tooltip_manager.set_text_tooltip(self, "")
		_institution_hover = 0


func set_surface_terrain(enabled: bool) -> void:
	_surface.enter("terrain" if enabled else "political", MapMode.Surface.TERRAIN if enabled else MapMode.Surface.POLITICAL)
	_apply_surface()


func set_map_mode_trade() -> void:
	_surface.enter("trade", MapMode.Surface.TRADE)
	_apply_surface()


func set_map_mode_institution() -> void:
	if surface_mode == MapMode.Surface.INSTITUTIONS:
		return
	_institution_id = ""
	_surface.enter("institutions", MapMode.Surface.INSTITUTIONS)
	_refresh_institution_surface(_institution_date())


func cycle_map_institution() -> void:
	var ids := PackedStringArray([""])
	for row: Dictionary in _backend.get_country_institutions().get("institutions", []):
		if row.spawned:
			ids.append(row.id)
	_institution_id = ids[(ids.find(_institution_id) + 1) % ids.size()]
	_refresh_institution_surface(_institution_date())


## An empty id closes the panel's temporary view and restores the selected map mode.
func show_institution_detail(id: String) -> void:
	if _renderer == null or id == _surface.institution_detail:
		return
	_surface.institution_detail = id
	if surface_mode == MapMode.Surface.THEMATIC:
		_refresh_theme(true)
	if _institution_surface():
		_refresh_institution_surface(_institution_date())
	else:
		_apply_surface()


func _institution_surface() -> bool:
	return surface_mode == MapMode.Surface.INSTITUTIONS or surface_mode == MapMode.Surface.INSTITUTION_DETAIL


func _institution_date() -> int:
	return GameSession.date_stamp(str(_backend.get_clock_state().get("date", _backend.get_start_date())))


func _refresh_institution_surface(date: int) -> void:
	@warning_ignore("integer_division")
	_institution_month = date / 100
	var previous := _institution_texture
	var id := _surface.institution_detail if surface_mode == MapMode.Surface.INSTITUTION_DETAIL else _institution_id
	_institution_texture = _renderer.set_map_mode_institution(id, date)
	if _institution_texture == null:
		restore_surface()
		return
	_institution_hover = -1
	if _institution_markers == null:
		_institution_markers = preload("res://scenes/map/institution_markers.gd").new()
		add_child(_institution_markers)
		move_child(_institution_markers, army_markers.get_index())
		_institution_markers.setup(self)
	_institution_markers.set_origins(_renderer.institution_origins())
	if previous != _institution_texture or not bool(_flat_material().get_shader_parameter("institution_map_active")):
		_apply_surface()


func set_macrobuilder_overlay(states: PackedInt64Array, tips: Dictionary = {}) -> void:
	if states.is_empty() and not _macrobuilder_active:
		return
	_macro_texture = null if states.is_empty() else _renderer.set_macrobuilder_overlay(states)
	_macrobuilder_active = _macro_texture != null
	_macrobuilder_tips = tips
	_institution_hover = -1
	_apply_surface()


func _update_institution_hover() -> void:
	var id := 0
	if get_viewport().gui_get_hovered_control() == self:
		var pixel := texture_pixel_at(get_local_mouse_position())
		id = maxi(0, _backend.province_at(pixel))
	if id == _institution_hover:
		return
	_institution_hover = id
	if _macrobuilder_active:
		GameSession.ui_tooltip_manager.set_text_tooltip(self, _macrobuilder_tips.get(id, ""))
		return
	if surface_mode == MapMode.Surface.THEMATIC:
		var tip: String = ""
		if _is_selectable_land(id):
			var details: String = _renderer.thematic_hover(id)
			var legend: String = Categories.entry(active_key).legend
			tip = "\n".join([_backend.get_map_province_name(id), details if not details.is_empty() else "无数据", legend])
		GameSession.ui_tooltip_manager.set_text_tooltip(self, tip)
		return
	var rows: Array = _renderer.institution_hover(id) if _is_selectable_land(id) else []
	var text := ""
	if not rows.is_empty():
		var assets := GameSession.assets
		text = _backend.get_map_province_name(id)
		for row: Dictionary in rows:
			var key := "HAS_EMBRACED_INSTITUTION" if row.progress >= 100000 else "EMBRACING_INSTITUTION"
			text += "\n" + assets.localise_eu4(key).replace("$NAME$", assets.localise_eu4(row.institution)) \
				.replace("$VAL$", "%.1f" % (row.progress / 1000.0))
	GameSession.ui_tooltip_manager.set_text_tooltip(self, text)


func _apply_surface() -> void:
	var enabled := surface_terrain and not _macrobuilder_active
	if surface_trade:
		_sync_trade_surface()
	if map_markers != null:
		map_markers.set_trade_active(surface_trade)
	if fleet_markers != null:
		fleet_markers.visible = not surface_trade
	if _models != null:
		_models.set_trade_view(surface_trade)
	if surface_trade:
		army_markers.hide()
	army_markers.refresh()
	_names.camera_changed()
	if GameSession.forest != null:
		GameSession.forest.set_political(not enabled)
	if map_sprite == null or map_sprite.material == null:
		return
	var show_terrain := enabled and _terrain_available and not _peace_map_active
	var material := _flat_material()
	material.set_shader_parameter("trade_active", surface_trade and _trade_texture != null)
	_bind_overlay(material)
	material.set_shader_parameter("use_terrain", show_terrain)
	material.set_shader_parameter("use_water", show_terrain and _water_available)
	if map_sprite.texture != null:
		_update_camera()


func _sync_trade_surface() -> void:
	if _renderer == null or map_sprite.material == null:
		return
	var data := _renderer.get_trade_map(true)
	_trade_texture = data.get("palette")
	if _trade_checkers == null:
		var checker_image := GameSession.assets.load_texture_image(GameSession.game_directory.path_join("map/terrain/checkers.dds"))
		if checker_image != null:
			if checker_image.is_compressed():
				checker_image.decompress()
			checker_image.generate_mipmaps()
			_trade_checkers = ImageTexture.create_from_image(checker_image)
	var material := _flat_material()
	material.set_shader_parameter("trade_palette", _trade_texture)
	material.set_shader_parameter("trade_active", surface_trade and _trade_texture != null)
	material.set_shader_parameter("trade_checkers", _trade_checkers)
	material.set_shader_parameter("trade_checkers_ready", _trade_checkers != null)


static func add_surface_modes(parent: Node, directory: String, map_view: ProvinceMapView) -> HBoxContainer:
	var row := HBoxContainer.new()
	row.mouse_filter = Control.MOUSE_FILTER_IGNORE
	row.add_theme_constant_override("separation", 6)
	var group := ButtonGroup.new()
	row.set_meta("surface_group", group)
	var terrain := _surface_button(directory, "gfx/interface/mapmode_terrain.dds", "MAPMODE_TERRAIN", group)
	var political := _surface_button(directory, "gfx/interface/mapmode_political.dds", "MAPMODE_POLITICAL", group)
	row.add_child(terrain)
	row.add_child(political)
	parent.add_child(row)
	terrain.button_pressed = map_view.surface_terrain
	political.button_pressed = not map_view.surface_terrain
	terrain.toggled.connect(func(pressed: bool) -> void:
		if pressed:
			map_view.set_surface_terrain(true)
		_mark_surface(terrain, political)
	)
	political.toggled.connect(func(pressed: bool) -> void:
		if pressed:
			map_view.set_surface_terrain(false)
		_mark_surface(terrain, political)
	)
	_mark_surface(terrain, political)
	return row


static func _surface_button(directory: String, relative: String, key: String, group: ButtonGroup) -> Button:
	var button := Button.new()
	button.toggle_mode = true
	button.button_group = group
	button.focus_mode = Control.FOCUS_NONE
	button.tooltip_text = GameSession.assets.localise_eu4(key + "_DESC")
	button.flat = true
	var texture: Texture2D = GameSession.assets.load_texture(directory.path_join(relative))
	if texture:
		var shown := texture
		if texture.get_width() >= texture.get_height() * 2:
			var half := texture.get_width() * 0.5
			var idle := AtlasTexture.new()
			idle.atlas = texture
			idle.region = Rect2(0, 0, half, texture.get_height())
			var active := AtlasTexture.new()
			active.atlas = texture
			active.region = Rect2(half, 0, half, texture.get_height())
			button.set_meta("idle_icon", idle)
			button.set_meta("active_icon", active)
			shown = idle
			button.custom_minimum_size = Vector2(half, texture.get_height())
		else:
			button.custom_minimum_size = texture.get_size()
		button.icon = shown
		button.expand_icon = true
	else:
		button.text = GameSession.assets.localise_eu4(key)
	return button


static func _mark_surface(terrain: Button, political: Button) -> void:
	for button in [terrain, political]:
		var idle: Texture2D = button.get_meta("idle_icon", null)
		var active: Texture2D = button.get_meta("active_icon", null)
		if idle and active:
			button.icon = active if button.button_pressed else idle


func set_mode(next_mode: MapMode.Type) -> void:
	if _change_mode(next_mode):
		clear_selection()
		mode_changed.emit(mode)


func _change_mode(next_mode: MapMode.Type) -> bool:
	if mode == next_mode:
		return false
	mode = next_mode
	_stop_navigation()
	return true


func unit_assets() -> UnitAssets:
	if _unit_assets == null:
		_unit_assets = UnitAssets.new(Callable(_backend, "read_soldier_asset"))
	return _unit_assets


func _settlement_assets() -> RefCounted:
	if GameSession.settlement_library == null:
		GameSession.settlement_library = preload("res://scenes/map/settlement_assets.gd").new(GameSession.game_directory,_backend.settlement_catalog())
	return GameSession.settlement_library


func prepare_model_pipelines() -> void:
	if _relief_camera != null and not map_viewport.disable_3d and DisplayServer.get_name() != "headless":
		unit_assets().prepare_surfaces(_relief_camera)
		_settlement_assets().prepare_surfaces(_relief_camera)


func enable_fleet_markers() -> void:
	fleet_markers = preload("res://scenes/map/fleet_markers.gd").new()
	add_child(fleet_markers)
	move_child(fleet_markers, army_markers.get_index())
	fleet_markers.setup(self)
	fleet_markers.visible = not surface_trade
	_fleet_figures = FleetFigures.new()
	map_viewport.add_child(_fleet_figures)
	_fleet_figures.bind(self, &"fleet_model_spec")
	_fleet_figures.refresh(fleet_markers.fleets)


func enable_map_markers() -> void:
	if map_markers != null:
		return
	map_markers = preload("res://scenes/map/map_markers.gd").new()
	add_child(map_markers)
	var below := fleet_markers.get_index() if fleet_markers != null else army_markers.get_index()
	move_child(map_markers, below)
	map_markers.setup(self)
	if _models != null:
		_models.worksites_placed.connect(map_markers.update_positions)


func refresh_map_markers() -> void:
	if map_markers != null:
		map_markers.refresh()


func refresh_fleets() -> void:
	if fleet_markers == null: return
	_cursor_province = -1
	fleet_markers.refresh()
	selected_fleets = _commandable_fleet_ids(selected_fleets)
	selected_fleet = selected_fleets[0] if not selected_fleets.is_empty() else 0
	_fleet_figures.refresh(fleet_markers.fleets)
	fleet_markers.update_selection()


func select_fleet(id: int) -> void:
	if not _commandable_fleet_ids(PackedInt64Array([id])).is_empty():
		select_fleets(PackedInt64Array([id]))


## 按给定顺序替换舰队选择，第一支用于单舰队详情；只保留可指挥的舰队。
func select_fleets(ids: PackedInt64Array) -> void:
	var own := _commandable_fleet_ids(ids)
	if own == selected_fleets and (not own.is_empty() or selected_armies.is_empty()):
		return
	_set_army_selection(PackedInt64Array(), own)
	selected_province = 0
	selected_country = ""
	_update_selection()


func _commandable_fleet_ids(ids: PackedInt64Array) -> PackedInt64Array:
	var own := PackedInt64Array()
	if fleet_markers == null:
		return own
	for id in ids:
		var row: Dictionary = fleet_markers.fleets.get(id, {})
		if not row.is_empty() and row.get("stance", "own") == "own" and id not in own:
			own.append(id)
	return own


func select_at(pixel: Vector2i, from_map_click := false) -> void:
	if _backend == null:
		return
	var province_id := _backend.province_at(pixel)
	if province_id < 0:
		return
	if _peace_map_active:
		if _is_selectable_land(province_id):
			peace_province_picked.emit(province_id)
		return
	if _diplomacy_map_active:
		_pick_diplomacy_owner(province_id)
		return
	if _macrobuilder_active:
		if _macrobuilder_tips.has(province_id):
			macrobuilder_province_clicked.emit(province_id, false)
		return
	if not _is_selectable_land(province_id):
		clear_selection()
		return
	_set_army_selection(PackedInt64Array())
	if mode == MapMode.Type.COUNTRY:
		selected_province = 0
		selected_country = _backend.get_province_owner(province_id)
		if not selected_country.is_empty():
			country_picked.emit(selected_country)
	else:
		selected_province = province_id
		selected_country = ""
		if from_map_click:
			var owner := _backend.get_province_owner(province_id)
			GameSession.ui_feedback.play_cue("player_province" if not owner.is_empty() and owner==_backend.get_player_country() else "click_enemyprovince")
	_update_selection()


func _is_selectable_land(id: int) -> bool:
	return id > 0 and _backend != null and province_visibility(id) > 0 and _backend.get_province_kind(id) == "land"


func select_province(id: int) -> void:
	if not _is_selectable_land(id):
		clear_selection()
		return
	var changed_mode := _change_mode(MapMode.Type.PROVINCE)
	if not changed_mode and selected_province == id:
		return
	_set_army_selection(PackedInt64Array())
	selected_country = ""
	selected_province = id
	_update_selection()
	if changed_mode:
		mode_changed.emit(mode)


## 外交页开启时，地图左击只切换外交对象，保留当前省份和军队选择。
func set_diplomacy_map_active(active: bool) -> void:
	if _diplomacy_map_active != active:
		_cancel_selection_box()
	_diplomacy_map_active = active
	if not active:
		set_diplomacy_hover("")


func set_diplomacy_hover(tag: String) -> void:
	set_country_outline_hover(tag if _diplomacy_map_active else "")


## 和谈使用独立配色和省份点击，不改动地图原来的选择。
func set_peace_map_active(active: bool) -> void:
	if active == _peace_map_active:
		return
	_stop_navigation()
	_peace_map_active = active
	_institution_hover = -1
	var mouse_behavior := Control.MOUSE_BEHAVIOR_DISABLED if active else Control.MOUSE_BEHAVIOR_INHERITED
	army_markers.mouse_behavior_recursive = mouse_behavior
	if fleet_markers != null:
		fleet_markers.mouse_behavior_recursive = mouse_behavior
	if map_markers != null:
		map_markers.mouse_behavior_recursive = mouse_behavior
	_flat_material().set_shader_parameter("peace_map_active", active)
	_apply_surface()
	if active:
		_peace_camera = Vector3(camera.position.x, camera.position.y, zoom_level)
	else:
		camera.position = Vector2(_peace_camera.x, _peace_camera.y)
		zoom_level = _peace_camera.z
		_update_camera()


## 只上传改动的查找表：国家角色按渲染编号索引，候选状态按省份编号索引。
func set_peace_map_colors(friendly: PackedStringArray, hostile: PackedStringArray, candidates: Dictionary) -> void:
	var owners := PackedByteArray()
	owners.resize(256)
	for side: int in [1, 2]:
		for tag: String in (friendly if side == 1 else hostile):
			var id := _backend.get_country_render_id(tag)
			if id > 0:
				if id >= owners.size():
					owners.resize(((id >> 8) + 1) * 256)
				owners[id] = side
	if owners != _peace_owner_palette:
		_peace_owner_palette = owners
		_set_peace_palette("peace_owner_palette", owners)
	var terms := PackedByteArray()
	terms.resize(256)
	for id: int in candidates:
		if id >= terms.size():
			terms.resize(((id >> 8) + 1) * 256)
		terms[id] = candidates[id]
	if terms != _peace_term_palette:
		_peace_term_palette = terms
		_set_peace_palette("peace_term_palette", terms)


func _set_peace_palette(parameter: StringName, bytes: PackedByteArray) -> void:
	var image := Image.create_from_data(256, bytes.size() >> 8, false, Image.FORMAT_R8, bytes)
	var owner := parameter == &"peace_owner_palette"
	var texture := _peace_owner_texture if owner else _peace_term_texture
	if texture == null:
		texture = ImageTexture.create_from_image(image)
		if owner:
			_peace_owner_texture = texture
		else:
			_peace_term_texture = texture
	elif texture.get_height() != image.get_height():
		texture.set_image(image)
	else:
		texture.update(image)
	_flat_material().set_shader_parameter(parameter, texture)


## 只显示指定国家的脉动红边；空标签关闭红边，不改地图点击模式或选择。
func set_country_outline_hover(tag: String) -> void:
	_country_outline_hover = tag
	_refresh_country_outline_hover()


func clear_country_outline_hover(tag: String) -> void:
	if tag == _country_outline_hover:
		set_country_outline_hover("")


func _refresh_country_outline_hover() -> void:
	if _backend == null:
		return
	var id := 0
	if not _country_outline_hover.is_empty():
		id = (GameSession.get_preview_country_render_id(_country_outline_hover) if GameSession.preview_active
			else _backend.get_country_render_id(_country_outline_hover))
	_flat_material().set_shader_parameter("diplomacy_hover_country", id)


## 平滑移向省份坐标，保留当前选择和目标缩放。
func pan_to_province(id: int) -> void:
	if _backend == null:
		return
	var point := _backend.get_province_position(id)
	if point.x >= 0.0:
		_pan_to_position(point)


func center_on_province(id: int) -> void:
	if _backend == null:
		return
	var point := _backend.get_province_position(id)
	if point.x >= 0.0:
		_focus_position(point)


func focus_province(id: int) -> void:
	var point := _backend.get_province_position(id)
	if point.x < 0.0:
		return
	select_province(id)
	_focus_position(point)


func focus_army(id: int) -> void:
	var army := _player_army(id)
	if army.is_empty():
		return
	if id not in selected_armies:
		select_army(id)
	_pan_to_position(army.position)


## 保持镜头缩放，平移到舰队当前在位的海区或港口。
func focus_fleet(id: int) -> void:
	if fleet_markers == null or map_sprite.texture == null or not fleet_markers.fleets.has(id):
		return
	var fleet: Dictionary = fleet_markers.fleets[id]
	var point: Vector2 = fleet.position
	if point.x < 0.0:
		return
	if id not in selected_fleets:
		select_fleet(id)
	_pan_to_position(point)


## 保留原版 Go to 对相机目标高度的读取；未完成的缩放也沿用。
func _pan_to_position(point: Vector2) -> void:
	if map_sprite.texture == null or _frontend_framed:
		return
	var height := CAMERA_MOTION.height_for_span(_unzoomed_span() / zoom_level)
	if _navigation.zoom_target > 0.0:
		height = _navigation.zoom_target
	elif _camera_target.is_finite():
		height = _camera_target.z
	_focus_camera(point, height)


func _focus_camera(point: Vector2, height: float) -> void:
	_stop_navigation()
	_camera_target = Vector3(point.x, point.y, height)


func _advance_camera_focus(span: float, height: float, response: float) -> void:
	var limits := _camera_height_limits(span)
	var wanted_height := clampf(_camera_target.z, limits.x, limits.y)
	var visible_span := CAMERA_MOTION.span_for_height(wanted_height)
	var pitch := _view_pitch(visible_span)
	var point := Vector2(_camera_target.x, _camera_target.y)
	var width := float(map_sprite.texture.get_width())
	point.x = camera.position.x + wrapf(point.x - camera.position.x, -width * 0.5, width * 0.5)
	point.y -= _ground_altitude(Vector2(_camera_target.x, _camera_target.y)) * tan(pitch)
	point.y = _limited_camera_y(point.y, visible_span * 0.5 / cos(pitch))
	var next_height := lerpf(height, wanted_height, response)
	var next_point := camera.position.lerp(point, response)
	if Vector3(next_point.x - point.x, next_point.y - point.y, next_height - wanted_height).length_squared() <= 0.02:
		next_height = wanted_height
		next_point = point
		_cancel_camera_pan()
	zoom_level = span / CAMERA_MOTION.span_for_height(next_height)
	camera.position = next_point
	_update_camera()


## 复用选国地图，恢复后处理并准备对局镜头与省份点击。
func enter_game_from_lobby() -> void:
	if _map_post != null:
		# 子视口进树时会重新推导父视口；恢复已有后处理链的绘制次序。
		var options := MAP_POST.stock_options()
		_map_post.set_effects(options.draw_postfx, options.draw_bloom)
	set_surface_terrain(false)
	set_country_outline_hover("")
	set_mode(MapMode.Type.PROVINCE)
	var capital: Variant = _backend.get_country_info(_backend.get_player_country()).get("capital")
	if capital == null:
		return
	var point := _backend.get_province_position(int(capital))
	if point.x < 0.0:
		return
	_focus_camera(point, OPENING_FOCUS_HEIGHT)


## HUD 就绪后开启地图操作，并挂载对局专用图层。
func enable_opening_overlays() -> void:
	_show_game_overlays = true
	process_mode = PROCESS_MODE_INHERIT
	army_markers.new_map()
	refresh_armies()
	_update_camera()
	_names.show_opening_countries()
	enable_fleet_markers()
	enable_map_markers()


func _focus_position(point: Vector2) -> void:
	_stop_navigation()
	zoom_level = maxf(zoom_level, 8.0)
	camera.position = point
	_update_camera()


func clear_selection() -> void:
	selected_province = 0
	selected_country = ""
	_set_army_selection(PackedInt64Array())
	_update_selection()


## 州页打开时只上传其成员编号，不改动省份选择或重建边界网格。
func set_area_highlight(members: PackedInt64Array) -> void:
	var mask: ImageTexture
	if not members.is_empty():
		var height := 1
		for id in members: height = maxi(height, (id >> 8) + 1)
		var bytes := PackedByteArray()
		bytes.resize(256 * height)
		for id in members: bytes[id] = 255
		mask = ImageTexture.create_from_image(Image.create_from_data(256, height, false, Image.FORMAT_R8, bytes))
	var material := _flat_material()
	material.set_shader_parameter("show_selected_area", mask != null)
	material.set_shader_parameter("selected_area_mask", mask)


func _update_selection() -> void:
	# 编号纹理只在载入时创建；切换模式和选择只更新着色器参数。
	var country_id := _backend.get_country_render_id(selected_country) if _backend != null and GameSession.is_started() else 0
	var material := _flat_material()
	material.set_shader_parameter("country_mode", mode == MapMode.Type.COUNTRY)
	material.set_shader_parameter("selected_province", selected_province)
	material.set_shader_parameter("selected_country", country_id)
	selection_changed.emit()


func select_army(id: int) -> void:
	if not _player_army(id).is_empty():
		select_armies(PackedInt64Array([id]))


## 用给定编号替换陆军选择，并清除舰队选择。
func select_armies(ids: PackedInt64Array) -> void:
	var own := PackedInt64Array()
	for id in ids:
		if id not in own and not _player_army(id).is_empty():
			own.append(id)
	if own == selected_armies and selected_fleet == 0:
		return
	_set_army_selection(own)
	selected_province = 0
	selected_country = ""
	_update_selection()


func _on_army_marker_pressed(id: int) -> void:
	if _backend == null or not _draw_armies:
		return
	var army := _backend.get_army_counter(id)
	if army.is_empty():
		return
	if army.can_command:
		select_army(id)
		GameSession.ui_feedback.play_cue("army_click")
	else:
		diplomacy_requested.emit(army.country)


func _player_army(id: int) -> Dictionary:
	if id <= 0 or _backend == null or not _draw_armies:
		return {}
	var army := _backend.get_army_counter(id)
	return army if army.get("can_command", false) else {}


func _set_army_selection(ids: PackedInt64Array, fleet_ids := PackedInt64Array()) -> void:
	_cursor_province = -1
	_army_mobility_dirty = true
	selected_armies = ids
	selected_army = ids[0] if not ids.is_empty() else 0
	army_markers.set_selected_armies(ids)
	if selected_fleets != fleet_ids:
		selected_fleets = fleet_ids
		selected_fleet = fleet_ids[0] if not fleet_ids.is_empty() else 0
		_fleet_figures.refresh(fleet_markers.fleets)
		fleet_markers.update_selection()


func province_visibility(id: int) -> int:
	if visibility_states.is_empty(): return 2
	return visibility_states[id] if id >= 0 and id < visibility_states.size() else 0


## 视野变化时上传按省编号索引的单通道贴图。移动镜头和缩放不读取世界数据。
func _sync_player_visibility(force := false) -> bool:
	var playing := GameSession.is_started()
	var player := _backend.get_player_country() if playing else ""
	force = force or _visibility_reset or player != _visibility_player
	_visibility_reset = false
	_visibility_player = player
	var revision := _backend.get_player_visibility_revision() if playing else -1
	if not force and revision == _visibility_revision: return false
	_visibility_revision = revision
	var states := _backend.get_player_visibility() if playing else PackedByteArray()
	if not force and states == visibility_states: return false
	# 国名与森林只区分未知和已探索，战争迷雾的 1 ↔ 2 变化不影响它们。
	var exploration_changed := force or states.size() != visibility_states.size()
	if not exploration_changed:
		for id in states.size():
			if (states[id] == 0) != (visibility_states[id] == 0):
				exploration_changed = true
				break
	visibility_states = states
	if states.is_empty():
		visibility_lookup = null
	else:
		var height := ceili(states.size()/256.0)
		var bytes := states.duplicate()
		bytes.resize(256*height)
		var image := Image.create_from_data(256,height,false,Image.FORMAT_R8,bytes)
		if visibility_lookup != null and visibility_lookup.get_height() == height:
			visibility_lookup.update(image)
		else:
			visibility_lookup = ImageTexture.create_from_image(image)
		if fog_paper == null:
			fog_paper = GameSession.assets.load_texture(GameSession.game_directory.path_join("map/terrain/map_overlay_tile.dds"))
	var new_war_target := _war_fade.retarget(states,force)
	_sync_exploration_surface(states,force)
	for mat: ShaderMaterial in [map_sprite.material,_flat_material()] if _relief != null else [map_sprite.material]:
		mat.set_shader_parameter("player_fog",visibility_lookup != null)
		mat.set_shader_parameter("player_visibility",visibility_lookup)
		mat.set_shader_parameter("war_fog_levels",_war_fade.texture)
		mat.set_shader_parameter("war_fog_phase",_war_fade.phase)
		mat.set_shader_parameter("fog_paper",fog_paper)
	if new_war_target or states.is_empty():
		if _war_tween != null: _war_tween.kill()
		if _war_fade.phase < 1.0:
			_war_tween = create_tween().set_trans(Tween.TRANS_SINE).set_ease(Tween.EASE_IN_OUT)
			_war_tween.tween_method(_set_war_fog_phase,0.0,1.0,_war_fade.DURATION)
	_names.set_player_view(visibility_lookup, exploration_changed)
	if exploration_changed and GameSession.forest != null:
		GameSession.forest.set_player_view(states,visibility_lookup,playing)
	if _models != null:
		_models.set_player_view(states,playing)
		_sync_model_war_fog()
	player_visibility_changed.emit()
	return true


func _set_war_fog_phase(value: float) -> void:
	_war_fade.phase = value
	_flat_material().set_shader_parameter("war_fog_phase",value)
	if map_markers != null:
		map_markers.set_fog_phase(value)
	if _relief != null:
		map_sprite.material.set_shader_parameter("war_fog_phase",value)
	if _models != null:
		_sync_model_war_fog()


func _sync_model_war_fog() -> void:
	_models.set_war_fog(_war_fade.texture,_war_fade.phase,_flat_material().get_shader_parameter("war_fog_weight"))


## 开局身份确定后，先为底图绑定战争和探索迷雾，再切换到对局场景。
func prepare_opening_visibility() -> void:
	var update := _request_exploration(_backend.get_player_visibility(), true)
	while update.get("pending", false):
		await get_tree().process_frame
		var result := _renderer.poll_exploration_surface()
		if not result.is_empty():
			update = result
	_sync_player_visibility()


func _sync_exploration_surface(states: PackedByteArray, rebind: bool) -> void:
	_apply_exploration_update(_request_exploration(states, rebind))


func _request_exploration(states: PackedByteArray, rebind: bool) -> Dictionary:
	var relief: RefCounted = GameSession.relief if _relief != null else null
	var grid: Vector2i = relief.cells + Vector2i.ONE if relief != null else Vector2i.ZERO
	return _renderer.request_exploration_surface(states,grid,relief.heights if relief != null else PackedFloat32Array(),rebind)


func _apply_exploration_update(update: Dictionary) -> bool:
	if update.is_empty(): return false
	_exploration_pending = update.pending
	if not update.has("surface"): return false
	var surface: Dictionary = update.surface
	var rim: Texture2D = surface.get("rim")
	var blank := rim == null and visibility_lookup != null
	if blank:
		if _blank_exploration_rim == null:
			_blank_exploration_rim = ImageTexture.create_from_image(Image.create_empty(1,1,false,Image.FORMAT_R8))
		rim = _blank_exploration_rim
	var changed := rim != _exploration_rim
	if _relief != null:
		var relief: RefCounted = GameSession.relief
		var grid: Vector2i = relief.cells + Vector2i.ONE
		var heights: PackedFloat32Array = surface.get("heights",PackedFloat32Array())
		# 新地图或更换视野时先铺平羊皮，不沿用上一份地形。
		if blank:
			_blank_exploration_heights.resize(grid.x * grid.y)
			heights = _blank_exploration_heights
		relief.fog_heights = heights
		if heights.is_empty():
			_exploration_height = null
		elif changed or _exploration_height == null:
			var image := Image.create_empty(1,1,false,Image.FORMAT_RF) if blank else Image.create_from_data(grid.x,grid.y,false,Image.FORMAT_RF,heights.to_byte_array())
			_exploration_height = ImageTexture.create_from_image(image)
		_flat_material().set_shader_parameter("exploration_height",_exploration_height)
		_flat_material().set_shader_parameter("exploration_height_ready",_exploration_height != null)
		if _map_shadow != null:
			_map_shadow.set_exploration(_exploration_height)
	_exploration_rim = rim
	map_sprite.material.set_shader_parameter("exploration_rim",rim)
	if _relief != null:
		_flat_material().set_shader_parameter("exploration_rim",rim)
	return changed


func refresh_armies(units_changed := true) -> void:
	if _backend == null:
		return
	var visibility_changed := _sync_player_visibility()
	if not units_changed and not visibility_changed:
		return
	_cursor_province = -1
	_army_mobility_dirty = true
	if not _draw_armies:
		army_markers.show_armies([])
		army_markers.hide()
		return
	army_markers.refresh()
	# 军队消失或玩家换国时清除选择；信息面板正在刷新，无需再次发信号。
	var remaining := PackedInt64Array()
	for id in selected_armies:
		if not _player_army(id).is_empty():
			remaining.append(id)
	if remaining != selected_armies:
		_set_army_selection(remaining)


func project_marker(pixel: Vector2) -> Vector2:
	if map_sprite.texture == null:
		return Vector2.INF
	var point := pixel
	if _relief != null:
		point.y = camera.position.y + (pixel.y - camera.position.y) * cos(_pitch) - GameSession.relief.altitude(pixel) * sin(_pitch)
	var width := map_sprite.texture.get_width()
	point.x += roundf((camera.position.x - point.x) / width) * width
	return map_viewport.canvas_transform * point


func project_path_point(from: Vector2, to: Vector2, fraction: float) -> Vector2:
	if map_sprite.texture == null:
		return Vector2.INF
	return project_marker(_path_point(from, to, fraction))


func _path_point(from: Vector2, to: Vector2, fraction: float) -> Vector2:
	var width := map_sprite.texture.get_width()
	var difference := to - from
	# 经地图左右接缝行军时使用较短方向，不横穿整个世界。
	if absf(difference.x) > width * 0.5:
		difference.x -= signf(difference.x) * width
	var point := from + difference * fraction
	point.x = fposmod(point.x, width)
	return point


func move_selected_to(destination: int, append := false) -> bool:
	if not selected_fleets.is_empty():
		fleet_movement_requested.emit(selected_fleets, destination)
		return true
	if _backend == null or _backend.get_province_kind(destination) != "land":
		return false
	var army_ids := PackedInt64Array()
	for id in selected_armies:
		var army := _backend.get_army_info(id)
		if not army.get("can_move", false):
			continue
		army_ids.append(id)
	if army_ids.is_empty():
		return false
	var token := RefCounted.new()
	army_markers.expect_move(destination, token)
	movement_requested.emit(army_ids, destination, token, append)
	return true


func request_move_at(pixel: Vector2i, append := false) -> void:
	if _backend == null:
		return
	var destination := _backend.province_at(pixel)
	if destination > 0:
		_right_click_province(destination, append)


## 右击舰模或兵牌时，只处理点中的已选舰队，不改写其他舰队的航线。
func right_click_fleets(hit: PackedInt64Array) -> bool:
	if not _draw_armies or _peace_map_active or _macrobuilder_active or fleet_landing_target_active:
		return false
	var matched := false
	var by_origin: Dictionary[int, PackedInt64Array] = {}
	for id in selected_fleets:
		if id not in hit:
			continue
		matched = true
		var fleet: Dictionary = fleet_markers.fleets.get(id, {})
		if fleet.get("stance", "own") != "own" or fleet.get("engaged", false) \
				or fleet.get("retreating", false) or fleet.get("mission") != null \
				or fleet.get("leg_elapsed", -1) != 0:
			continue
		var origin: int = fleet.province
		var ids: PackedInt64Array = by_origin.get(origin, PackedInt64Array())
		ids.append(id)
		by_origin[origin] = ids
	for origin in by_origin:
		fleet_movement_cancel_requested.emit(by_origin[origin], origin)
	return matched


func _right_click_province(id: int, append := false) -> void:
	if _macrobuilder_active and not _peace_map_active and not _diplomacy_map_active:
		if _macrobuilder_tips.has(id):
			macrobuilder_province_clicked.emit(id, true)
		return
	if _draw_armies and not move_selected_to(id, append):
		_pick_diplomacy_owner(id)


func _pick_diplomacy_owner(id: int) -> void:
	if not _is_selectable_land(id):
		return
	var owner := _backend.get_province_owner(id)
	if not owner.is_empty():
		diplomacy_requested.emit(owner)


func frame_frontend_camera(center: Vector2, vertical_span: float) -> void:
	_frontend_center = center
	_frontend_span = vertical_span
	_frontend_framed = true
	_flat_material().set_shader_parameter("show_frontiers", false)
	_names.camera_changed()
	_apply_frontend_camera()


## 沿用菜单已画出的地图，恢复选国页的政治色、边界、国名和鼠标输入。
func leave_frontend_camera() -> void:
	_frontend_framed = false
	mouse_filter = Control.MOUSE_FILTER_STOP
	_flat_material().set_shader_parameter("show_frontiers", true)
	set_surface_terrain(false)
	_frame_map_start()
	_names.show_opening_countries()


func _apply_frontend_camera() -> void:
	if not _frontend_framed:
		_update_camera()
		return
	if map_sprite.texture == null or size.x < 2.0 or size.y < 2.0:
		return
	var image_size := map_sprite.texture.get_size()
	var viewport_size := Vector2(map_viewport.size)
	if viewport_size.y < 2.0:
		viewport_size = size
	var fit_scale := _cover_scale(viewport_size, image_size)
	if fit_scale <= 0.0 or _frontend_span <= 1.0:
		return
	zoom_level = clampf(viewport_size.y / (fit_scale * _frontend_span), 1.0, FRONTEND_MAX_ZOOM)
	camera.position = _frontend_center
	_update_camera()


func reset_view() -> void:
	_stop_navigation()
	zoom_level = 1.0
	if map_sprite.texture != null:
		camera.position = map_sprite.texture.get_size() * 0.5
		_update_camera()


func zoom_at(local_position: Vector2, factor: float) -> void:
	if map_sprite.texture == null or _frontend_framed:
		return
	var span := _unzoomed_span()
	var base := span / CAMERA_MOTION.span_for_height(_navigation.zoom_target) if _navigation.zoom_target > 0.0 else zoom_level
	if (factor - 1.0) * (base - zoom_level) < 0.0:
		base = zoom_level
	var limits := _camera_height_limits(span)
	_navigation.zoom_target = clampf(CAMERA_MOTION.height_for_span(span / maxf(base * factor, 1.0)), limits.x, limits.y)
	_navigation.wheel_time = 0.0
	_zoom_vertical = false
	_aim_zoom(local_position)


func _zoom_wheel(local_position: Vector2, steps: float) -> void:
	if steps == 0.0:
		return
	var span := _unzoomed_span()
	var height := CAMERA_MOTION.height_for_span(span / zoom_level)
	if steps > 0.0 and (_navigation.wheel_time == 0.0 or _zoom_vertical):
		_aim_zoom(local_position)
	_zoom_vertical = steps < 0.0
	_cancel_camera_pan()
	var limits := _camera_height_limits(span)
	var bound := limits.y if _zoom_vertical else limits.x
	var remaining := absf(steps)
	while remaining > 0.0:
		var tick := minf(remaining, 1.0)
		var target_offset := Vector2.ZERO
		if not _zoom_vertical:
			var target := _navigation.zoom_target if _navigation.zoom_target > 0.0 else height
			target_offset = _zoom_anchor - _center_for_zoom_anchor(CAMERA_MOTION.span_for_height(target))
		_navigation.wheel_step(tick * signf(steps), height, limits, target_offset)
		if is_equal_approx(_navigation.zoom_target, bound):
			break
		remaining -= tick


func _unzoomed_span() -> float:
	var pixels := Vector2(map_viewport.size)
	return pixels.y / _cover_scale(pixels, map_sprite.texture.get_size())


func _camera_height_limits(span: float) -> Vector2:
	return CAMERA_MOTION.height_limits(span, graphics_defines.get("camera_height", CAMERA_MOTION.DEFAULT_HEIGHT_LIMITS))


func _ground_altitude(point: Vector2) -> float:
	return GameSession.relief.altitude(point) if _relief != null else 0.0


func _aim_zoom(local_position: Vector2) -> void:
	_cancel_camera_pan()
	_zoom_local = local_position
	_zoom_anchor = _ground_at(local_position)


func _zoom_frame(span: float, height: float, limits: Vector2, response: float) -> void:
	_navigation.zoom_target = clampf(_navigation.zoom_target, limits.x, limits.y)
	var next_height := _navigation.zoom_step(height, response)
	var visible_span := CAMERA_MOTION.span_for_height(next_height)
	zoom_level = span / visible_span
	if _zoom_vertical:
		if _relief != null:
			camera.position.y += CAMERA_MOTION.eye_offset(height) - CAMERA_MOTION.eye_offset(next_height)
	else:
		camera.position = _center_for_zoom_anchor(visible_span)


func _center_for_zoom_anchor(visible_span: float) -> Vector2:
	var pixels := Vector2(map_viewport.size)
	var pitch := _view_pitch(visible_span)
	var displacement := (_zoom_local - pixels * 0.5) * (visible_span / pixels.y)
	return _zoom_anchor - Vector2(displacement.x,
		(displacement.y + _ground_altitude(_zoom_anchor) * sin(pitch)) / cos(pitch))


func _view_pitch(visible_height: float) -> float:
	if _frontend_framed or _relief == null:
		return 0.
	return CAMERA_MOTION.pitch_at(CAMERA_MOTION.height_for_span(visible_height))


func _cover_scale(viewport_size: Vector2, image_size: Vector2) -> float:
	if image_size.x <= 0.0 or image_size.y <= 0.0:
		return 0.0
	return maxf(viewport_size.x / image_size.x, viewport_size.y / image_size.y)


func _update_camera() -> void:
	if map_sprite.texture == null or size.x <= 0.0 or size.y <= 0.0:
		return
	var image_size := map_sprite.texture.get_size()
	var viewport_size := Vector2(map_viewport.size)
	var fit_scale := _cover_scale(viewport_size, image_size)
	var maximum_zoom := FRONTEND_MAX_ZOOM
	if not _frontend_framed:
		var span := viewport_size.y / fit_scale
		var limits := _camera_height_limits(span)
		maximum_zoom = span / CAMERA_MOTION.span_for_height(limits.x)
		zoom_level = clampf(zoom_level, span / CAMERA_MOTION.span_for_height(limits.y), maximum_zoom)
	camera.zoom = Vector2.ONE * fit_scale * zoom_level
	_flat_material().set_shader_parameter("war_fog_weight",smoothstep(4.0,8.5,zoom_level))
	_pitch = _view_pitch(viewport_size.y / camera.zoom.y)
	var half_view := viewport_size / camera.zoom * 0.5
	var depth := half_view.y / cos(_pitch)
	var rim := 213.0 if not GameSession.map_frame.is_empty() else 0.0
	camera.position.x = fposmod(camera.position.x, image_size.x)
	camera.position.y = _limited_camera_y(camera.position.y, depth)
	if _map_post != null:
		_map_post.set_latitude(1.0 - 2.0 * (camera.position.y - depth) / image_size.y,
			1.0 - 2.0 * (camera.position.y + depth) / image_size.y)
	camera.limit_left = -ceili(image_size.x)
	camera.limit_right = ceili(image_size.x * 2.0)
	camera.limit_top = -ceili(rim)
	camera.limit_bottom = ceili(image_size.y + minf(rim,145.))
	var offset := -image_size.x if camera.position.x < image_size.x * 0.5 else image_size.x
	var crosses := camera.position.x < half_view.x + 512.0 or camera.position.x + half_view.x + 512.0 > image_size.x
	if _neighbor != null:
		_neighbor.visible = crosses
		_neighbor.position.x = offset
	if _other_sprite != null:
		_other_sprite.visible = crosses
		_other_sprite.position.x = offset
	# 位置已按倾角和可见范围限位，保留亚像素位置，不把屏幕投影反写给下帧积分。
	camera.force_update_scroll()
	if map_markers != null:
		map_markers.update_positions()
	if _institution_markers != null and _institution_markers.visible:
		_institution_markers.update_positions()
	_names.camera_changed()
	if _relief_camera != null:
		_relief_camera.rotation.x = -PI * 0.5 + _pitch
		var model_zoom := zoom_level if not _frontend_framed else 0.0
		var playing := _show_game_overlays and GameSession.is_started()
		var depth_tilt := depth*sin(_pitch)
		var camera_distance := RELIEF_CLEARANCE + depth_tilt
		_relief_camera.set_orthogonal(half_view.y*2.0,RELIEF_NEAR,camera_distance+depth_tilt+72.)
		_relief_camera.position = Vector3(camera.position.x, 0, camera.position.y) + _relief_camera.basis.z * camera_distance
		_flat_material().set_shader_parameter("pitch", _pitch)
		# 阴影随画幅连续收紧；到特写半径后固定光栅，细旗杆不在纹素之间漂移。
		var close_depth := sqrt(maxf(0.0,CLOSE_SHADOW_RADIUS*CLOSE_SHADOW_RADIUS-half_view.length_squared()))
		_sun.directional_shadow_max_distance = maxf(camera_distance+depth_tilt+SHADOW_RECEIVER_MARGIN,RELIEF_NEAR+2.0*close_depth)
		if _models == null and ((playing and surface_trade) or model_zoom >= SETTLEMENTS.ZOOM[0] * .84):
			_models = SETTLEMENTS.new()
			map_viewport.add_child(_models)
			_models.bind(_settlement_assets(),_neighbor,_sun)
			if map_markers != null:
				_models.worksites_placed.connect(map_markers.update_positions)
				_models.set_worksites(map_markers.worksites)
			_models.set_trade_view(surface_trade)
			_models.set_season(_season_values)
			_models.set_player_view(visibility_states,playing)
		if _models != null:
			_sync_model_war_fog()
			var half_ground := Vector2(half_view.x,depth)
			var bounds := Rect2(camera.position-half_ground,half_ground*2.0)
			bounds.size.y += 56.0*tan(_pitch)
			_models.update_view(bounds.grow(12),image_size,offset,model_zoom,playing)
		if not _draw_map_shadows:
			_sun.shadow_enabled = false
		if _map_shadow != null:
			_map_shadow.update_view(_draw_map_shadows and _sun.shadow_enabled,
				CAMERA_MOTION.height_for_span(half_view.y * 2.0))
	if _woods != null:
		_woods.visible = camera.zoom.x >= 0.49
		_other_woods.visible = _woods.visible
		if _woods.visible:
			var half_ground := Vector2(half_view.x,depth)
			var bounds := Rect2(camera.position-half_ground,half_ground*2.)
			bounds.size.y += 56.*tan(_pitch)
			GameSession.forest.set_zoom(zoom_level/maximum_zoom,bounds.grow(16.),offset)
	if _water_refraction != null:
		_water_refraction.sync_camera(_neighbor)


func _limited_camera_y(y: float, depth: float) -> float:
	var rim := 213.0 if not GameSession.map_frame.is_empty() else 0.0
	return clampf(y, depth - rim, maxf(depth - rim, map_sprite.texture.get_height() + minf(rim,145.) - depth))


func _stop_navigation() -> void:
	_cancel_camera_pan()
	_navigation.stop()
	_cancel_selection_box()


func _cancel_camera_pan() -> void:
	_camera_target = Vector3.INF


func _cancel_selection_box() -> void:
	_click_origin = Vector2.INF
	_click_counter = null
	_peace_drag_button = 0
	_peace_dragging = false
	if _selection_box != null:
		_selection_box.hide()


func _notification(what: int) -> void:
	if what == NOTIFICATION_PAUSED:
		_stop_navigation()
		_set_unit_cursor(null)


func _process(delta: float) -> void:
	if (_macrobuilder_active or _institution_surface() or surface_mode == MapMode.Surface.THEMATIC) and not _peace_map_active:
		_update_institution_hover()
	if _exploration_pending and _apply_exploration_update(_renderer.poll_exploration_surface()):
		army_markers.refresh()
		if _models != null: _models.invalidate()
	if not _frontend_framed and is_visible_in_tree() and map_sprite.texture != null and get_window().has_focus():
		var mouse := get_viewport().get_mouse_position()
		var extent := get_viewport_rect().size
		var pressed := Input.get_mouse_button_mask() != 0
		if pressed:
			_navigation.pan_velocity = Vector2.ZERO
		var direction := CAMERA_MOTION.edge_direction(mouse, extent) if not pressed else Vector2.ZERO
		if direction != Vector2.ZERO and get_viewport().gui_get_hovered_control() != self:
			# 面板附近只保留窗口最外两像素；选按钮和滚动列表不带走地图。
			if Rect2(Vector2(2,2),extent-Vector2(4,4)).has_point(mouse):
				direction = Vector2.ZERO
		_advance_navigation(delta, direction)
	if fleet_markers != null:
		_fleet_figures.sync(delta)
		if not surface_trade:
			fleet_markers.update_positions()
	_update_unit_cursor()


func _update_unit_cursor() -> void:
	var selecting := _selection_box.visible
	var has_unit := (selected_fleet != 0 or selected_army != 0) and _backend != null
	if not _draw_armies or _frontend_framed or _peace_map_active or _macrobuilder_active \
			or not (selecting or has_unit) or not is_visible_in_tree() or not get_window().has_focus():
		_set_unit_cursor(null)
		return
	var hovered := get_viewport().gui_get_hovered_control()
	if hovered == null or (hovered != self and not army_markers.is_ancestor_of(hovered) \
			and (fleet_markers == null or not fleet_markers.is_ancestor_of(hovered))):
		_set_unit_cursor(null)
		return
	if selecting:
		_set_unit_cursor(hovered, Control.CURSOR_CROSS)
		return
	var destination := int(hovered.get_meta("fleet_destination", hovered.get_meta("province", -1)))
	if destination < 0:
		var point := get_local_mouse_position()
		var canvas := map_viewport.canvas_transform
		if point != _cursor_probe_position or canvas != _cursor_probe_transform or _cursor_province < 0:
			_cursor_probe_position = point
			_cursor_probe_transform = canvas
			var pixel := texture_pixel_at(point)
			_cursor_probe_province = maxi(_backend.province_at(pixel), 0) if pixel.x >= 0 else 0
		destination = _cursor_probe_province
	if destination != _cursor_province:
		_cursor_province = destination
		_destination_shape = _movement_cursor(destination) if destination > 0 else Control.CURSOR_FORBIDDEN
	_set_unit_cursor(hovered, _destination_shape)


func _movement_cursor(destination: int) -> Control.CursorShape:
	var sailing := selected_fleet != 0 and not fleet_landing_target_active
	if not sailing and not _is_selectable_land(destination):
		return Control.CURSOR_FORBIDDEN
	if selected_fleet == 0:
		if _army_mobility_dirty:
			_army_mobility_dirty = false
			_army_can_move = false
			for id in selected_armies:
				if _backend.get_army_info(id).get("can_move", false):
					_army_can_move = true
					break
		if not _army_can_move:
			return Control.CURSOR_FORBIDDEN
	match _backend.movement_target(destination, sailing):
		"move": return Control.CURSOR_DRAG
		"attack": return Control.CURSOR_CAN_DROP
		_: return Control.CURSOR_FORBIDDEN


func _set_unit_cursor(control: Control, shape := Control.CURSOR_ARROW) -> void:
	if control == null:
		_cursor_probe_position = Vector2.INF
	var changed := _unit_cursor_control != control
	if changed:
		if is_instance_valid(_unit_cursor_control):
			_unit_cursor_control.mouse_default_cursor_shape = _unit_cursor_previous
		_unit_cursor_control = control
		if control != null:
			_unit_cursor_previous = control.mouse_default_cursor_shape
	if control != null and control.mouse_default_cursor_shape != shape:
		control.mouse_default_cursor_shape = shape
		changed = true
	if changed:
		get_viewport().update_mouse_cursor_state()


func _advance_navigation(delta: float, direction: Vector2) -> void:
	_navigation.wheel_time = maxf(0.0, _navigation.wheel_time - delta)
	if not _camera_target.is_finite() and _navigation.zoom_target == 0.0 and direction == Vector2.ZERO and _navigation.pan_velocity == Vector2.ZERO:
		return
	if direction != Vector2.ZERO:
		_cancel_camera_pan()
	var dt := minf(delta, 0.10)
	var span := _unzoomed_span()
	var height := CAMERA_MOTION.height_for_span(span / zoom_level)
	var response := CAMERA_MOTION.response_at(dt)
	var focus_response := CAMERA_MOTION.focus_response_at(delta)
	if _camera_target.is_finite():
		_advance_camera_focus(span, height, focus_response)
		return
	var limits := _camera_height_limits(span)
	var shift := _navigation.pan_step(dt, direction, height, limits.x, response)
	if _navigation.zoom_target > 0.0:
		_zoom_frame(span, height, limits, focus_response)
	camera.position += shift
	_update_camera()
	if not _zoom_vertical and shift != Vector2.ZERO and (_navigation.zoom_target > 0.0 or _navigation.wheel_time > 0.0):
		_zoom_anchor = _ground_at(_zoom_local)


func _input(event: InputEvent) -> void:
	if event.is_action_pressed("ui_cancel"):
		_cancel_selection_box()


## 接收地图本地坐标下的左键输入；地图和兵牌共用一次按下到释放的手势。
func handle_selection_input(event: InputEvent, counter: BaseButton = null) -> bool:
	if map_sprite.texture == null or _frontend_framed:
		return false
	if event is InputEventMouseMotion and _click_origin.is_finite() and _draw_armies:
		if _selection_box.visible or _click_origin.distance_squared_to(event.position) >= DRAG_THRESHOLD_SQUARED:
			var rect := Rect2(_click_origin, event.position - _click_origin).abs()
			_selection_box.position = rect.position
			_selection_box.size = rect.size
			_selection_box.show()
		return true
	if event is InputEventMouseButton and event.button_index == MOUSE_BUTTON_LEFT:
		if event.pressed:
			_stop_navigation()
			_click_origin = event.position
			_click_counter = counter
		else:
			_finish_map_click(event.position, event.ctrl_pressed)
		return true
	return false


func _gui_input(event: InputEvent) -> void:
	if map_sprite.texture == null or _frontend_framed:
		return
	if _peace_map_active and _handle_peace_map_input(event):
		accept_event()
		return
	if handle_selection_input(event):
		accept_event()
		return
	if event is InputEventMouseButton:
		if event.pressed and event.button_index in [MOUSE_BUTTON_WHEEL_UP, MOUSE_BUTTON_WHEEL_DOWN]:
			_zoom_wheel(event.position, event.factor if event.button_index == MOUSE_BUTTON_WHEEL_UP else -event.factor)
			accept_event()
		elif event.pressed and event.button_index == MOUSE_BUTTON_RIGHT:
			if _click_origin.is_finite():
				_cancel_selection_box()
				accept_event()
				return
			if not event.shift_pressed and not selected_fleets.is_empty() and _fleet_figures != null \
					and right_click_fleets(_fleet_figures.ids_in_rect(Rect2(event.position, Vector2.ZERO).grow(1.0))):
				accept_event()
				return
			var pixel := texture_pixel_at(event.position)
			if pixel.x >= 0:
				request_move_at(pixel, event.shift_pressed)
				accept_event()


func _handle_peace_map_input(event: InputEvent) -> bool:
	if event is InputEventMouseMotion and _peace_drag_button != 0:
		var shift: Vector2 = event.relative if _peace_dragging else event.position - _click_origin
		if _peace_dragging or shift.length_squared() >= DRAG_THRESHOLD_SQUARED:
			_peace_dragging = true
			camera.position -= shift / camera.zoom / Vector2(1.0, cos(_pitch))
			_update_camera()
		return true
	if event is InputEventMouseButton:
		if event.button_index == MOUSE_BUTTON_RIGHT:
			return true
		if event.button_index in [MOUSE_BUTTON_LEFT, MOUSE_BUTTON_MIDDLE]:
			if event.pressed:
				_stop_navigation()
				_peace_drag_button = event.button_index
				_click_origin = event.position
			elif _peace_drag_button == event.button_index:
				var clicked: bool = not _peace_dragging and event.button_index == MOUSE_BUTTON_LEFT \
					and _click_origin.distance_squared_to(event.position) < DRAG_THRESHOLD_SQUARED \
					and get_viewport().gui_get_hovered_control() == self
				_cancel_selection_box()
				if clicked:
					var pixel := texture_pixel_at(event.position)
					if pixel.x >= 0:
						select_at(pixel, true)
			return true
	return false


func _finish_map_click(point: Vector2, fleets_only: bool) -> void:
	var start := _click_origin
	var counter := _click_counter
	var dragged := _selection_box.visible or start.distance_squared_to(point) >= DRAG_THRESHOLD_SQUARED
	_cancel_selection_box()
	if not start.is_finite() or not Rect2(Vector2.ZERO, size).has_point(point):
		return
	var hovered := get_viewport().gui_get_hovered_control()
	var over_counter := hovered != null and army_markers.is_ancestor_of(hovered)
	var over_fleet := hovered != null and fleet_markers != null and fleet_markers.is_ancestor_of(hovered)
	if _draw_armies and dragged and (hovered == self or over_counter or over_fleet):
		var rect := Rect2(start, point - start).abs()
		var armies := PackedInt64Array() if fleets_only and not _diplomacy_map_active else army_markers.army_ids_in_rect(rect)
		if armies.is_empty() and not _diplomacy_map_active and _fleet_figures != null:
			var fleets := _fleet_ids_in_rect(rect)
			if not fleets.is_empty():
				select_fleets(fleets)
				return
		select_armies(armies)
		if not selected_armies.is_empty():
			GameSession.ui_feedback.play_cue("army_click")
	elif not dragged and _macrobuilder_active and (hovered == self or over_counter or over_fleet):
		select_at(texture_pixel_at(point), true)
	elif not dragged and is_instance_valid(counter):
		if hovered == counter:
			counter.pressed.emit()
	elif not dragged and (hovered == self or (_diplomacy_map_active and (over_counter or over_fleet))):
		if not _diplomacy_map_active and _fleet_figures != null:
			var fleets := _commandable_fleet_ids(_fleet_figures.ids_in_rect(Rect2(point, Vector2.ZERO).grow(1.0)))
			if not fleets.is_empty():
				fleets.sort()
				for id in fleets:
					if id > selected_fleet:
						select_fleet(id)
						return
				select_fleet(fleets[0])
				return
		var pixel := texture_pixel_at(point)
		if pixel.x >= 0:
			select_at(pixel, true)


func _fleet_ids_in_rect(rect: Rect2) -> PackedInt64Array:
	var ids: PackedInt64Array = fleet_markers.ids_in_rect(rect)
	ids.append_array(_fleet_figures.ids_in_rect(rect))
	ids.sort()
	return _commandable_fleet_ids(ids)
