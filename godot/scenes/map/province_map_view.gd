# SPDX-License-Identifier: GPL-3.0-only
class_name ProvinceMapView
extends Control

signal mode_changed(mode: MapMode.Type)
signal projection_changed(projection: MapMode.ViewType)
signal selection_changed
signal movement_requested(army_id: int, destination: int)

const ZOOM_STEP := 1.25
const MAX_ZOOM := 32.0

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
var _frontend_look := Vector3.ZERO
var _frontend_eye := Vector3.ZERO
var _frontend_framed := false
var _terrain_available := false
var _water_available := false
var surface_terrain := true


func _ready() -> void:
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
	# 反向使用绘制地图的相机变换，缩放、平移后仍查询原始像素。
	var pixel := map_viewport.canvas_transform.affine_inverse() * local_position
	if not Rect2(Vector2.ZERO, map_sprite.texture.get_size()).has_point(pixel):
		return Vector2i(-1, -1)
	return Vector2i(pixel.floor())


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
	globe_view.show_map(backend, renderer)
	set_surface_terrain(surface_terrain)
	refresh_armies()
	clear_selection()
	reset_view()


func set_surface_terrain(enabled: bool) -> void:
	surface_terrain = enabled
	if map_sprite == null or map_sprite.material == null:
		return
	var show_terrain := enabled and _terrain_available
	for material: ShaderMaterial in [map_sprite.material, globe_view.surface_material]:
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
	var assets = preload("res://ui/eu4/eu4_ui_assets.gd").new()
	var texture: Texture2D = assets.texture_from_file(directory.path_join(relative))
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
	var country_id := _backend.get_country_render_id(selected_country) if _backend != null else 0
	for material: ShaderMaterial in [map_sprite.material, globe_view.surface_material]:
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
	if projection == MapMode.ViewType.GLOBE:
		return globe_view.project_marker(pixel)
	return map_viewport.canvas_transform * pixel


func project_path_point(from: Vector2, to: Vector2, fraction: float) -> Vector2:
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


# 欧陆主菜单摄像机在地图平面上：X 向东，Z 向北，Y 是高度。图像行从上往下数，所以像素行是地图高度减 Z。
# defines.lua 没有菜单视场角，按 45 度垂直视场把 FRONTEND_POS 的高度换成能看到的地面范围。
func frame_frontend_camera(look: Vector3, eye: Vector3) -> void:
	_frontend_look = look
	_frontend_eye = eye
	_frontend_framed = true
	_apply_frontend_camera()


func _apply_frontend_camera() -> void:
	if not _frontend_framed:
		_update_camera()
		return
	if map_sprite.texture == null or size.x < 2.0 or size.y < 2.0:
		return
	var image_size := map_sprite.texture.get_size()
	var pixel := Vector2(_frontend_look.x, image_size.y - _frontend_look.z)
	var height := maxf(_frontend_eye.y - _frontend_look.y, 1.0)
	var visible_height := 2.0 * height * tan(deg_to_rad(45.0) * 0.5)
	var viewport_size := Vector2(map_viewport.size)
	if viewport_size.y < 2.0:
		viewport_size = size
	var fit_scale := _cover_scale(viewport_size, image_size)
	if fit_scale <= 0.0 or visible_height <= 1.0:
		return
	zoom_level = clampf(viewport_size.y / (fit_scale * visible_height), 1.0, MAX_ZOOM)
	camera.position = pixel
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
	var anchor := map_viewport.canvas_transform.affine_inverse() * local_position
	zoom_level = next_zoom
	_update_camera()
	# 补偿相机中心的变化，使鼠标指向的地图位置保持不动；到边界时由相机限位。
	camera.position += anchor - map_viewport.canvas_transform.affine_inverse() * local_position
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
	var half_view := viewport_size / camera.zoom * 0.5
	var opposite_edge := image_size - half_view
	# 铺满窗口：宽和高都至少盖住视口，多出来的一边裁掉，不留黑边。
	var minimum := Vector2(minf(half_view.x, opposite_edge.x), minf(half_view.y, opposite_edge.y))
	var maximum := Vector2(maxf(half_view.x, opposite_edge.x), maxf(half_view.y, opposite_edge.y))
	camera.position = camera.position.clamp(minimum, maximum)
	# 相机限位使用整数，先按浮点范围约束中心，再向外取整以保留亚像素精度。
	camera.limit_left = floori(minf(0.0, image_size.x - half_view.x * 2.0))
	camera.limit_top = floori(minf(0.0, image_size.y - half_view.y * 2.0))
	camera.limit_right = ceili(maxf(image_size.x, half_view.x * 2.0))
	camera.limit_bottom = ceili(maxf(image_size.y, half_view.y * 2.0))
	camera.force_update_scroll()
	# 限位可能改变实际视图中心，将其同步回位置，拖到边缘后反向移动可以立即响应。
	camera.position = camera.get_screen_center_position()
	camera.force_update_scroll()


func _end_drag() -> void:
	_dragging = false
	mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND


func _notification(what: int) -> void:
	# 设置窗口暂停场景时结束拖动，避免暂停期间松开中键后仍保留拖动状态。
	if what == NOTIFICATION_PAUSED:
		_end_drag()


func _input(event: InputEvent) -> void:
	# 在地图外松开中键或窗口失焦，也应结束拖拽。
	if event is InputEventMouseButton and event.button_index == MOUSE_BUTTON_MIDDLE and not event.pressed:
		_end_drag()


func _gui_input(event: InputEvent) -> void:
	if map_sprite.texture == null:
		return
	if event is InputEventMouseMotion and _dragging:
		if projection == MapMode.ViewType.GLOBE:
			globe_view.rotate_by(event.relative)
		else:
			camera.position -= event.relative / camera.zoom
			_update_camera()
		accept_event()
	elif event is InputEventMouseButton:
		if event.button_index == MOUSE_BUTTON_MIDDLE:
			_dragging = event.pressed
			mouse_default_cursor_shape = Control.CURSOR_DRAG if _dragging else Control.CURSOR_POINTING_HAND
			accept_event()
		elif event.pressed and event.button_index in [MOUSE_BUTTON_WHEEL_UP, MOUSE_BUTTON_WHEEL_DOWN]:
			var factor := pow(ZOOM_STEP, event.factor)
			zoom_at(event.position, factor if event.button_index == MOUSE_BUTTON_WHEEL_UP else 1.0 / factor)
			accept_event()
		elif event.pressed and event.button_index == MOUSE_BUTTON_LEFT and not _dragging:
			var pixel := texture_pixel_at(event.position)
			if pixel.x >= 0:
				select_at(pixel)
				accept_event()
		elif event.pressed and event.button_index == MOUSE_BUTTON_RIGHT and not _dragging:
			var pixel := texture_pixel_at(event.position)
			if pixel.x >= 0:
				request_move_at(pixel)
				accept_event()
