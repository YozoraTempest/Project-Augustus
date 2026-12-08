# SPDX-License-Identifier: GPL-3.0-only
class_name ProvinceMapView
extends Control

signal mode_changed(mode: MapMode.Type)
signal projection_changed(projection: MapMode.ViewType)
signal selection_changed
signal country_picked(tag: String)
signal movement_requested(army_id: int, destination: int)

const ZOOM_STEP := 1.25
const MAX_ZOOM := 44.0
const EDGE_BAND := 14.0
const ZOOM_RESPONSE := 23.0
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
var _zoom_target := 0.0
var _zoom_speed := 0.0
var _zoom_local := Vector2.ZERO
var _zoom_anchor := Vector2.ZERO
var _pan_speed := Vector2.ZERO
var mode := MapMode.Type.COUNTRY
var projection := MapMode.ViewType.FLAT
var _draw_armies := true
var selected_province := 0
var selected_country := ""
var selected_army := 0
var _backend: AugustusSession
var _renderer: AugustusMapRenderer
var _click_origin := Vector2.INF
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
var _models: Node3D
var _sun: DirectionalLight3D
var surface_terrain := false
var _season_day := -1
var _season_config := {}


func _ready() -> void:
	# 地形、建筑轮廓和树叶用子像素覆盖采样；界面与字体不加全屏模糊。
	map_viewport.msaa_3d = Viewport.MSAA_8X
	globe_view.map_viewport.msaa_3d = Viewport.MSAA_8X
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
	army_markers.army_selected.connect(select_army)
	army_markers.province_targeted.connect(move_selected_to)
	# 容器调整尺寸后再更新相机，确保使用子视口的新尺寸。
	resized.connect(func(): _apply_frontend_camera.call_deferred())
	get_window().focus_exited.connect(_stop_navigation)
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
	_relief.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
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
	_sun = DirectionalLight3D.new()
	_sun.rotation = Basis.looking_at(Vector3(-.98,-1.,-.79).normalized(),Vector3.UP).get_euler()
	_sun.directional_shadow_mode = DirectionalLight3D.SHADOW_ORTHOGONAL
	_sun.directional_shadow_max_distance = 1610.0
	_sun.shadow_bias = .012
	_sun.shadow_normal_bias = .08
	_sun.shadow_blur = .45
	_relief.add_child(_sun)
	_neighbor = Node3D.new()
	map_viewport.add_child(_neighbor)
	var adjacent := MeshInstance3D.new()
	adjacent.mesh = mesh
	adjacent.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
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


func _show_current_preview() -> void:
	if _backend == null:
		return
	_update_season()
	if _models != null:
		_models.invalidate()
		_update_camera()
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
	army_markers.new_map()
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
	_names.show_opening_countries()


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
	_stop_navigation()
	# 不把国家选择隐式转换为任意省份，也不恢复另一个模式的旧选择。
	clear_selection()
	mode_changed.emit(mode)


func set_projection(next_projection: MapMode.ViewType) -> void:
	if projection == next_projection:
		return
	projection = next_projection
	projection_option.select(projection_option.get_item_index(projection))
	_stop_navigation()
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
		if not selected_country.is_empty():
			country_picked.emit(selected_country)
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
	var army := _backend.get_army_order(id)
	if army.is_empty():
		return
	_stop_navigation()
	select_army(id)
	_focus_position(army.position)


func _focus_position(point: Vector2) -> void:
	_stop_navigation()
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
	if _backend == null or not _backend.has_army(id):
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
	army_markers.refresh()
	# 月初损耗可能删掉整支军队。只清除选择，不发出 selection_changed，避免和信息面板循环刷新。
	if selected_army != 0 and not _backend.has_army(selected_army):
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
		army_markers.expect_move(destination)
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
	_stop_navigation()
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
	var base := _zoom_target if _zoom_target > 0.0 else zoom_level
	if (factor - 1.0) * (base - zoom_level) < 0.0:
		base = zoom_level
		_zoom_speed = 0.0
	_zoom_target = clampf(base * factor, 1.0, MAX_ZOOM)
	_zoom_local = local_position
	_zoom_anchor = _ground_at(local_position)


func _zoom_frame(dt: float) -> void:
	# 对数距离上的临界阻尼：相邻滚轮脉冲叠加，帧率不改变终点或起步加速度。
	var gap := log(zoom_level / _zoom_target)
	var impulse := _zoom_speed + ZOOM_RESPONSE * gap
	var decay := exp(-ZOOM_RESPONSE * dt)
	var remaining := (gap + impulse * dt) * decay
	_zoom_speed = (_zoom_speed - ZOOM_RESPONSE * impulse * dt) * decay
	zoom_level = clampf(_zoom_target * exp(remaining), 1.0, MAX_ZOOM)
	if absf(remaining) < .0003 and absf(_zoom_speed) < .012:
		zoom_level = _zoom_target
		_zoom_target = 0.0
		_zoom_speed = 0.0
	var local := _zoom_local
	var anchor := _zoom_anchor
	var pixels := Vector2(map_viewport.size)
	var gain := _cover_scale(pixels, map_sprite.texture.get_size()) * zoom_level
	var pitch := _view_pitch(pixels.y / gain)
	var displacement := (local - pixels * 0.5) / gain
	var altitude: float = GameSession.relief.altitude(anchor) if _relief != null else 0.0
	camera.position = anchor - Vector2(displacement.x, (displacement.y + altitude * sin(pitch)) / cos(pitch))


func _view_pitch(visible_height: float) -> float:
	if _frontend_framed or _relief == null:
		return 0.
	return deg_to_rad(35.) * (1. - smoothstep(130., 1050., visible_height))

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
	_pitch = _view_pitch(viewport_size.y / camera.zoom.y)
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
	# 位置已按倾角和可见范围限位，保留亚像素位置，不把屏幕投影反写给下帧积分。
	camera.force_update_scroll()
	_names.camera_changed()
	if _relief_camera != null:
		_relief_camera.rotation.x = -PI * 0.5 + _pitch
		var camera_distance := 100. + depth*sin(_pitch)
		_relief_camera.near = 4.
		_relief_camera.far = camera_distance + depth*sin(_pitch) + 72.
		_relief_camera.position = Vector3(camera.position.x, 0, camera.position.y) + _relief_camera.basis.z * camera_distance
		_flat_material().set_shader_parameter("pitch", _pitch)
		_relief_camera.size = half_view.y * 2.0
		var model_zoom := zoom_level if not _frontend_framed and not GameSession.preview_active and projection == MapMode.ViewType.FLAT else 0.0
		if _models == null and model_zoom >= preload("res://scenes/map/settlements.gd").ZOOM[0]*.84:
			if GameSession.settlement_library == null:
				GameSession.settlement_library = preload("res://scenes/map/settlement_assets.gd").new(GameSession.game_directory,_backend.settlement_catalog())
			_models = preload("res://scenes/map/settlements.gd").new()
			map_viewport.add_child(_models)
			_models.bind(GameSession.settlement_library,_neighbor,_sun)
		if _models != null:
			var half_ground := Vector2(half_view.x,depth)
			var bounds := Rect2(camera.position-half_ground,half_ground*2.0)
			bounds.size.y += 56.0*tan(_pitch)
			_models.update_view(bounds.grow(12),image_size,offset,model_zoom,GameSession.is_started())
		_sun.directional_shadow_max_distance = camera_distance + depth*sin(_pitch) + 12.
	if _woods != null:
		_woods.visible = camera.zoom.x >= 0.49
		_other_woods.visible = _woods.visible
		if _woods.visible:
			var half_ground := Vector2(half_view.x,depth)
			var bounds := Rect2(camera.position-half_ground,half_ground*2.)
			bounds.size.y += 56.*tan(_pitch)
			GameSession.forest.set_zoom(zoom_level/MAX_ZOOM,bounds.grow(16.),offset)


func _stop_navigation() -> void:
	_zoom_target = 0.0
	_zoom_speed = 0.0
	_pan_speed = Vector2.ZERO
	_click_origin = Vector2.INF


func _notification(what: int) -> void:
	if what == NOTIFICATION_PAUSED:
		_stop_navigation()


## position、extent 使用窗口逻辑像素；四角合成单位向量，斜移与横移的速度相同。
static func _edge_direction(position: Vector2, extent: Vector2) -> Vector2:
	if not Rect2(Vector2.ZERO,extent).has_point(position):
		return Vector2.ZERO
	var start := (Vector2.ONE - position / EDGE_BAND).clamp(Vector2.ZERO,Vector2.ONE)
	var end := (Vector2.ONE - (extent-Vector2.ONE-position) / EDGE_BAND).clamp(Vector2.ZERO,Vector2.ONE)
	return (end-start).limit_length()


func _process(delta: float) -> void:
	if _frontend_framed or not is_visible_in_tree() or map_sprite.texture == null or not get_window().has_focus():
		return
	var mouse := get_viewport().get_mouse_position()
	var extent := get_viewport_rect().size
	if not Rect2(Vector2.ZERO,extent).has_point(mouse) or Input.get_mouse_button_mask() != 0:
		_pan_speed = Vector2.ZERO
	var direction := _edge_direction(mouse,extent) if Input.get_mouse_button_mask() == 0 else Vector2.ZERO
	if direction != Vector2.ZERO and get_viewport().gui_get_hovered_control() != self:
		# 面板附近只保留窗口最外两像素；选按钮和滚动列表不带走地图。
		if Rect2(Vector2(2,2),extent-Vector2(4,4)).has_point(mouse):
			direction = Vector2.ZERO
	_advance_navigation(delta,direction,extent.y)


func _advance_navigation(delta: float, direction: Vector2, screen_height: float) -> void:
	if _zoom_target == 0.0 and direction == Vector2.ZERO and _pan_speed == Vector2.ZERO:
		return
	var dt := minf(delta, .10)
	var goal := direction * screen_height * .95
	var response := 13.0 if direction != Vector2.ZERO else 24.0
	var decay := exp(-response*dt)
	var shift := goal*dt + (_pan_speed-goal)*((1.0-decay)/response)
	_pan_speed = goal + (_pan_speed-goal)*decay
	if goal == Vector2.ZERO and _pan_speed.length_squared() < 1.0:
		_pan_speed = Vector2.ZERO
	if projection == MapMode.ViewType.GLOBE:
		if shift != Vector2.ZERO:
			globe_view.rotate_by(-shift / globe_view.zoom_level)
		return
	if _zoom_target > 0.0:
		_zoom_frame(dt)
	var gain := _cover_scale(Vector2(map_viewport.size),map_sprite.texture.get_size()) * zoom_level
	camera.position += Vector2(shift.x,shift.y/cos(_pitch))/gain
	_update_camera()
	if _zoom_target > 0.0 and shift != Vector2.ZERO:
		_zoom_anchor = _ground_at(_zoom_local)


func _gui_input(event: InputEvent) -> void:
	if map_sprite.texture == null or _frontend_framed:
		return
	if event is InputEventMouseButton:
		if event.button_index == MOUSE_BUTTON_LEFT:
			if event.pressed:
				_stop_navigation()
				_click_origin = event.position
			else:
				if _click_origin.distance_squared_to(event.position) < 25.0:
					var pixel := texture_pixel_at(event.position)
					if pixel.x >= 0:
						select_at(pixel)
				_click_origin = Vector2.INF
			accept_event()
		elif event.pressed and event.button_index in [MOUSE_BUTTON_WHEEL_UP, MOUSE_BUTTON_WHEEL_DOWN]:
			var factor := pow(ZOOM_STEP, event.factor)
			zoom_at(event.position, factor if event.button_index == MOUSE_BUTTON_WHEEL_UP else 1.0 / factor)
			accept_event()
		elif event.pressed and event.button_index == MOUSE_BUTTON_RIGHT:
			var pixel := texture_pixel_at(event.position)
			if pixel.x >= 0:
				request_move_at(pixel)
				accept_event()
