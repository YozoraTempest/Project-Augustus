# SPDX-License-Identifier: GPL-3.0-only
class_name ProvinceMapView
extends Control

signal mode_changed(mode: MapMode.Type)
signal projection_changed(projection: MapMode.ViewType)
signal selection_changed
signal movement_requested(army_id: int, destination: int)

const ZOOM_STEP := 1.25
const MAX_ZOOM := 32.0
const FLAT_RELIEF := preload("res://scenes/map/flat_relief.gdshader")

@onready var map_viewport: SubViewport = $ViewportContainer/MapViewport
@onready var map_sprite: Sprite2D = $ViewportContainer/MapViewport/Map
@onready var camera: Camera2D = $ViewportContainer/MapViewport/Camera
@onready var mode_option: OptionButton = %MapMode
@onready var projection_option: OptionButton = %Projection
@onready var flat_view: SubViewportContainer = $ViewportContainer
@onready var globe_view: GlobeMapView = $GlobeView
@onready var army_markers: ArmyMarkers = $ArmyMarkers

var zoom_level := 1.0
var mode := MapMode.Type.COUNTRY
var projection := MapMode.ViewType.FLAT
var _draw_armies := true
var selected_province := 0
var selected_country := ""
var selected_army := 0
var _backend: AugustusSession
var _renderer: AugustusMapRenderer
var _dragging := false
var _drag_button := 0
var _drag_origin := Vector2.ZERO
var _neighbor: Node3D
var _other_sprite: Sprite2D
var _other_woods: Node3D
var _woods: Node3D
var _close_trees := false
var _frontend_center := Vector2.ZERO
var _frontend_span := 0.0
var _frontend_framed := false
var _terrain_available := false
var _water_available := false
var _names: Control
var _pitch := 0.0
var _relief: MeshInstance3D
var _relief_camera: Camera3D
var surface_terrain := false
var _season_day := -1
var _season_config := {}


func _ready() -> void:
	_names = preload("res://scenes/map/map_names.gd").new()
	_names.view = self
	GameSession.map_names_changed.connect(_names.rebuild)
	GameSession.preview_changed.connect(_show_current_preview)
	GameSession.clock_changed.connect(_update_season)
	GameSession.scenario_finished.connect(_on_scenario_finished)
	_names.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_names)
	move_child(_names, army_markers.get_index())
	_names.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	army_markers.project_point = project_marker
	army_markers.project_path = project_path_point
	army_markers.army_selected.connect(select_army)
	army_markers.province_targeted.connect(move_selected_to)
	# 容器调整尺寸后再更新相机，确保使用子视口的新尺寸。
	resized.connect(func(): _apply_frontend_camera.call_deferred())
	get_window().focus_exited.connect(_end_drag)
	mode_option.add_item("国家模式", MapMode.Type.COUNTRY)
	mode_option.add_item("省份模式", MapMode.Type.PROVINCE)
	mode_option.item_selected.connect(func(index: int): set_mode(mode_option.get_item_id(index)))
	projection_option.add_item("平面地图", MapMode.ViewType.FLAT)
	projection_option.add_item("球形地图", MapMode.ViewType.GLOBE)
	projection_option.item_selected.connect(func(index: int): set_projection(projection_option.get_item_id(index)))


func display_rect() -> Rect2:
	if map_sprite.texture == null:
		return Rect2()
	var transform := map_viewport.canvas_transform
	return Rect2(transform * Vector2.ZERO, map_sprite.texture.get_size() * transform.get_scale())


func texture_pixel_at(local_position: Vector2) -> Vector2i:
	if projection == MapMode.ViewType.GLOBE:
		return globe_view.texture_pixel_at(local_position)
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
	# 选国家只留平面国家地图，不画军队，也不提供模式切换。
	_draw_armies = false
	mode = MapMode.Type.COUNTRY
	projection = MapMode.ViewType.FLAT
	flat_view.show()
	globe_view.hide()
	$ModeToolbar.hide()
	army_markers.hide()
	army_markers.show_armies([])


func select_country(tag: String) -> void:
	if _backend == null:
		return
	mode = MapMode.Type.COUNTRY
	selected_army = 0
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
	var country_edge: Texture2D = renderer.get_country_border_texture()
	var province_edge: Texture2D = renderer.get_province_border_texture()
	var borders := country_edge != null and province_edge != null
	material.set_shader_parameter("use_borders", borders)
	if borders:
		material.set_shader_parameter("country_border", country_edge)
		material.set_shader_parameter("province_border", province_edge)
	var details := renderer.get_surface_details()
	material.set_shader_parameter("surface_details_ready", details.has("height_coast"))
	material.set_shader_parameter("waves_ready", details.has("water_noise"))
	material.set_shader_parameter("foam_ready", details.has("foam"))
	material.set_shader_parameter("rivers_ready", details.has_all(["rivers", "river_bed", "river_surface", "river_normal"]))
	material.set_shader_parameter("clouds_ready", details.has("clouds"))
	material.set_shader_parameter("border_tint_ready", details.has("border_tint"))
	material.set_shader_parameter("terrain_color_next",color)
	for layer: String in details:
		if layer != "forest" and layer != "seasons":
			material.set_shader_parameter(layer, details[layer])


func _on_scenario_finished(_error: String) -> void:
	_update_season()


func _create_relief(renderer: AugustusMapRenderer) -> void:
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
	var mesh := PlaneMesh.new()
	mesh.size = dimensions
	mesh.subdivide_width = GameSession.relief.cells.x - 1
	mesh.subdivide_depth = GameSession.relief.cells.y - 1
	var material := ShaderMaterial.new()
	material.shader = FLAT_RELIEF
	material.set_shader_parameter("province_ids", renderer.get_map_texture())
	material.set_shader_parameter("owner_ids", renderer.get_owner_texture())
	material.set_shader_parameter("political_colors", renderer.get_political_texture())
	apply_terrain(material, _backend, renderer)
	_relief = MeshInstance3D.new()
	_relief.mesh = mesh
	material.set_shader_parameter("height_scale", GameSession.relief.HEIGHT)
	_relief.material_override = material
	_relief.position = Vector3(dimensions.x * 0.5, 0.0, dimensions.y * 0.5)
	_relief.extra_cull_margin = 55.0
	map_viewport.add_child(_relief)
	_relief_camera = Camera3D.new()
	_relief_camera.projection = Camera3D.PROJECTION_ORTHOGONAL
	_relief_camera.rotation_degrees.x = -90.0
	map_viewport.add_child(_relief_camera)
	_relief_camera.make_current()
	_neighbor = Node3D.new()
	map_viewport.add_child(_neighbor)
	var adjacent := MeshInstance3D.new()
	adjacent.mesh = mesh
	adjacent.material_override = material
	adjacent.position = _relief.position
	adjacent.extra_cull_margin = _relief.extra_cull_margin
	_neighbor.add_child(adjacent)
	if not GameSession.map_frame.is_empty():
		for parent: Node3D in [_relief,_neighbor]:
			for batch: MultiMesh in GameSession.map_frame:
				var rim := MultiMeshInstance3D.new()
				rim.multimesh = batch
				rim.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
				parent.add_child(rim)
				if parent == _relief:
					rim.position = -_relief.position
	if GameSession.forest != null:
		_woods = Node3D.new()
		map_viewport.add_child(_woods)
		GameSession.forest.attach(_woods)
		_other_woods = Node3D.new()
		_neighbor.add_child(_other_woods)
		GameSession.forest.attach(_other_woods)
		GameSession.forest.set_close(false)


func _show_current_preview() -> void:
	if _backend == null:
		return
	_update_season()
	_names.set_preview()
	for material: ShaderMaterial in [_flat_material(),globe_view.surface_material]:
		GameSession.apply_preview(material)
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
	for key: String in values:
		if key != "tree_phase":
			_flat_material().set_shader_parameter(key,values[key])
			globe_view.surface_material.set_shader_parameter(key,values[key])
		if GameSession.forest != null and key not in ["winter_strength","austral_winter_strength"]:
			for canopy: ShaderMaterial in GameSession.forest.canopies.values():
				canopy.set_shader_parameter(key,values[key])


func _flat_material() -> ShaderMaterial:
	return map_sprite.material if _relief == null else _relief.material_override


func show_map(backend: AugustusSession, renderer: AugustusMapRenderer) -> void:
	_backend = backend
	_renderer = renderer
	map_sprite.texture = renderer.get_map_texture()
	map_sprite.material.set_shader_parameter("province_ids", renderer.get_map_texture())
	map_sprite.material.set_shader_parameter("owner_ids", renderer.get_owner_texture())
	map_sprite.material.set_shader_parameter("political_colors", renderer.get_political_texture())
	apply_terrain(map_sprite.material, backend, renderer)
	_terrain_available = map_sprite.material.get_shader_parameter("use_terrain")
	_water_available = map_sprite.material.get_shader_parameter("use_water")
	_create_relief(renderer)
	globe_view.show_map(backend, renderer)
	_season_config = renderer.get_surface_details().get("seasons",{})
	_season_day = -1
	_names.bind_surface()
	_show_current_preview()
	set_surface_terrain(surface_terrain)
	refresh_armies()
	clear_selection()
	reset_view()
	var center := Vector2(2958, 529) * map_sprite.texture.get_size() / Vector2(5632, 2048)
	var player := backend.get_player_country()
	if not player.is_empty():
		var capital: Variant = backend.get_country_info(player).get("capital")
		if capital != null:
			var point := backend.get_province_position(int(capital))
			if point.x >= 0.0:
				center = point
	zoom_level = maxf(1.5, map_sprite.texture.get_size().y / 850.0)
	camera.position = center
	_update_camera()


func set_surface_terrain(enabled: bool) -> void:
	surface_terrain = enabled
	_names.camera_changed()
	if GameSession.forest != null:
		GameSession.forest.set_political(not enabled)
	if map_sprite == null or map_sprite.material == null:
		return
	var show_terrain := enabled and _terrain_available
	for material: ShaderMaterial in [_flat_material(), globe_view.surface_material]:
		material.set_shader_parameter("use_terrain", show_terrain)
		material.set_shader_parameter("use_water", show_terrain and _water_available)


static func add_surface_modes(parent: Node, directory: String, map_view: ProvinceMapView) -> HBoxContainer:
	var row := HBoxContainer.new()
	row.mouse_filter = Control.MOUSE_FILTER_IGNORE
	row.add_theme_constant_override("separation", 6)
	var group := ButtonGroup.new()
	row.set_meta("surface_group", group)
	var terrain := _surface_button(directory, "gfx/interface/mapmode_terrain.dds", "地形", group)
	var political := _surface_button(directory, "gfx/interface/mapmode_political.dds", "政治", group)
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


static func _surface_button(directory: String, relative: String, tip: String, group: ButtonGroup) -> Button:
	var button := Button.new()
	button.toggle_mode = true
	button.button_group = group
	button.focus_mode = Control.FOCUS_NONE
	button.tooltip_text = tip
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
		button.text = tip
	return button


static func _mark_surface(terrain: Button, political: Button) -> void:
	for button in [terrain, political]:
		var idle: Texture2D = button.get_meta("idle_icon", null)
		var active: Texture2D = button.get_meta("active_icon", null)
		if idle and active:
			button.icon = active if button.button_pressed else idle


func set_mode(next_mode: MapMode.Type) -> void:
	if mode == next_mode:
		return
	mode = next_mode
	mode_option.select(mode_option.get_item_index(mode))
	_end_drag()
	# 不把国家选择隐式转换为任意省份，也不恢复另一个模式的旧选择。
	clear_selection()
	mode_changed.emit(mode)


func set_projection(next_projection: MapMode.ViewType) -> void:
	if projection == next_projection:
		return
	projection = next_projection
	projection_option.select(projection_option.get_item_index(projection))
	_end_drag()
	flat_view.visible = projection == MapMode.ViewType.FLAT
	globe_view.visible = projection == MapMode.ViewType.GLOBE
	# 显示方式切换保留选择和各自的相机位置；显示后再适配子视口尺寸。
	_update_camera.call_deferred()
	globe_view.update_camera.call_deferred()
	projection_changed.emit(projection)


func select_at(pixel: Vector2i) -> void:
	var province_id := _backend.province_at(pixel)
	if province_id < 0:
		return
	selected_army = 0
	if mode == MapMode.Type.COUNTRY:
		selected_province = 0
		selected_country = _backend.get_province_owner(province_id)
	else:
		selected_province = province_id
		selected_country = ""
	_update_selection()


func select_province(id: int) -> void:
	set_mode(MapMode.Type.PROVINCE)
	selected_army = 0
	selected_country = ""
	selected_province = id
	_update_selection()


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
	var army := _backend.get_army_info(id)
	if army.is_empty():
		return
	_end_drag()
	select_army(id)
	# 行军中的军队定位到当前路段进度，与地图标记使用同一投影方式。
	if army.movement != null:
		var fraction: float = army.movement.leg_progress / 100.0
		if projection == MapMode.ViewType.GLOBE:
			globe_view.focus_path(army.position, army.destination_position, fraction)
		else:
			_focus_position(_path_point(army.position, army.destination_position, fraction))
	else:
		_focus_position(army.position)


func _focus_position(point: Vector2) -> void:
	_end_drag()
	if projection == MapMode.ViewType.GLOBE:
		globe_view.focus_pixel(point)
	else:
		zoom_level = maxf(zoom_level, 8.0)
		camera.position = point
		_update_camera()


func clear_selection() -> void:
	selected_province = 0
	selected_country = ""
	selected_army = 0
	_update_selection()


func _update_selection() -> void:
	army_markers.select_army(selected_army)
	# 编号纹理只在载入时创建；切换模式和选择只更新着色器参数。
	var country_id := _backend.get_country_render_id(selected_country) if _backend != null and GameSession.is_started() else 0
	for material: ShaderMaterial in [_flat_material(), globe_view.surface_material]:
		material.set_shader_parameter("country_mode", mode == MapMode.Type.COUNTRY)
		material.set_shader_parameter("selected_province", selected_province)
		material.set_shader_parameter("selected_country", country_id)
	selection_changed.emit()


func select_army(id: int) -> void:
	if _backend == null or _backend.get_army_info(id).is_empty():
		return
	selected_army = id
	selected_province = 0
	selected_country = ""
	_update_selection()


func refresh_armies() -> void:
	if _backend == null:
		return
	if not _draw_armies:
		army_markers.show_armies([])
		army_markers.hide()
		return
	var update: Dictionary = _backend.changed_army_markers(army_markers.visible_ids())
	army_markers.apply_changes(update.get("markers", []), update.get("removed", PackedInt64Array()))
	# 月初损耗可能删掉整支军队。只清除选择，不发出 selection_changed，避免和信息面板循环刷新。
	if selected_army != 0 and _backend.get_army_info(selected_army).is_empty():
		selected_army = 0
		army_markers.select_army(0)


func project_marker(pixel: Vector2) -> Vector2:
	if map_sprite.texture == null:
		return Vector2.INF
	if projection == MapMode.ViewType.GLOBE:
		return globe_view.project_marker(pixel)
	var point := pixel
	if _relief != null:
		point.y = camera.position.y + (pixel.y - camera.position.y) * cos(_pitch) - GameSession.relief.altitude(pixel) * sin(_pitch)
	var width := map_sprite.texture.get_width()
	point.x += roundf((camera.position.x - point.x) / width) * width
	return map_viewport.canvas_transform * point


func project_path_point(from: Vector2, to: Vector2, fraction: float) -> Vector2:
	if map_sprite.texture == null:
		return Vector2.INF
	if projection == MapMode.ViewType.GLOBE:
		return globe_view.project_path_point(from, to, fraction)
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


func move_selected_to(destination: int) -> void:
	if selected_army != 0:
		movement_requested.emit(selected_army, destination)


func request_move_at(pixel: Vector2i) -> void:
	if _backend == null:
		return
	var destination := _backend.province_at(pixel)
	if destination >= 0:
		move_selected_to(destination)


func frame_frontend_camera(center: Vector2, vertical_span: float) -> void:
	_frontend_center = center
	_frontend_span = vertical_span
	_frontend_framed = true
	_flat_material().set_shader_parameter("show_frontiers", false)
	_names.camera_changed()
	_apply_frontend_camera()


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
	zoom_level = clampf(viewport_size.y / (fit_scale * _frontend_span), 1.0, MAX_ZOOM)
	camera.position = _frontend_center
	_update_camera()


func reset_view() -> void:
	_end_drag()
	if projection == MapMode.ViewType.GLOBE:
		globe_view.reset_view()
		return
	zoom_level = 1.0
	if map_sprite.texture != null:
		camera.position = map_sprite.texture.get_size() * 0.5
		_update_camera()


func zoom_at(local_position: Vector2, factor: float) -> void:
	if map_sprite.texture == null:
		return
	if projection == MapMode.ViewType.GLOBE:
		globe_view.zoom_by(factor)
		return
	var next_zoom := clampf(zoom_level * factor, 1.0, MAX_ZOOM)
	if is_equal_approx(next_zoom, zoom_level):
		return
	var anchor := _ground_at(local_position)
	zoom_level = next_zoom
	_update_camera()
	# 补偿相机中心的变化，使鼠标指向的地图位置保持不动；到边界时由相机限位。
	var delta := (project_marker(anchor) - local_position) / camera.zoom
	camera.position += Vector2(delta.x, delta.y / cos(_pitch))
	_update_camera()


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
	camera.zoom = Vector2.ONE * fit_scale * zoom_level
	_pitch = 0.0 if _frontend_framed or _relief == null else deg_to_rad(35.0) * smoothstep(0.85, 5.0, camera.zoom.x)
	var half_view := viewport_size / camera.zoom * 0.5
	var depth := half_view.y / cos(_pitch)
	var rim := 213.0 if not GameSession.map_frame.is_empty() else 0.0
	camera.position.x = fposmod(camera.position.x, image_size.x)
	camera.position.y = clampf(camera.position.y, depth - rim, maxf(depth - rim, image_size.y + minf(rim,145.) - depth))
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
	camera.force_update_scroll()
	# 限位可能改变实际视图中心，将其同步回位置，拖到边缘后反向移动可以立即响应。
	camera.position = camera.get_screen_center_position()
	camera.force_update_scroll()
	_names.camera_changed()
	if _relief_camera != null:
		_relief_camera.rotation.x = -PI * 0.5 + _pitch
		_relief_camera.position = Vector3(camera.position.x, 0, camera.position.y) + _relief_camera.basis.z * 1400.0
		_flat_material().set_shader_parameter("pitch", _pitch)
		_relief_camera.size = half_view.y * 2.0
	if _woods != null:
		_woods.visible = camera.zoom.x >= 0.49
		_other_woods.visible = _woods.visible
		var close := camera.zoom.x >= 3.2
		if close != _close_trees:
			GameSession.forest.set_close(close)
			_close_trees = close


func _end_drag() -> void:
	_drag_button = 0
	_dragging = false
	mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND


func _notification(what: int) -> void:
	# 设置窗口暂停场景时结束拖动，避免暂停期间松开中键后仍保留拖动状态。
	if what == NOTIFICATION_PAUSED:
		_end_drag()


func _input(event: InputEvent) -> void:
	if _drag_button == 0:
		return
	if event is InputEventMouseMotion:
		var local := get_global_transform_with_canvas().affine_inverse() * event.position as Vector2
		var delta := event.relative as Vector2
		if not _dragging:
			delta = local - _drag_origin
			if delta.length_squared() < 25.0:
				return
			_dragging = true
			mouse_default_cursor_shape = Control.CURSOR_DRAG
		if projection == MapMode.ViewType.GLOBE:
			globe_view.rotate_by(delta)
		else:
			camera.position -= Vector2(delta.x, delta.y / cos(_pitch)) / camera.zoom
			_update_camera()
		get_viewport().set_input_as_handled()
	elif event is InputEventMouseButton and event.button_index == _drag_button and not event.pressed:
		var click := _drag_button == MOUSE_BUTTON_LEFT and not _dragging
		_end_drag()
		if click:
			var pixel := texture_pixel_at(get_global_transform_with_canvas().affine_inverse() * event.position)
			if pixel.x >= 0:
				select_at(pixel)
		get_viewport().set_input_as_handled()


func _gui_input(event: InputEvent) -> void:
	if map_sprite.texture == null:
		return
	if event is InputEventMouseButton:
		if event.pressed and event.button_index in [MOUSE_BUTTON_MIDDLE, MOUSE_BUTTON_LEFT]:
			_drag_button = event.button_index
			_drag_origin = event.position
			_dragging = _drag_button == MOUSE_BUTTON_MIDDLE
			accept_event()
		elif event.pressed and event.button_index in [MOUSE_BUTTON_WHEEL_UP, MOUSE_BUTTON_WHEEL_DOWN]:
			var factor := pow(ZOOM_STEP, event.factor)
			zoom_at(event.position, factor if event.button_index == MOUSE_BUTTON_WHEEL_UP else 1.0 / factor)
			accept_event()
		elif event.pressed and event.button_index == MOUSE_BUTTON_RIGHT and not _dragging:
			var pixel := texture_pixel_at(event.position)
			if pixel.x >= 0:
				request_move_at(pixel)
				accept_event()
