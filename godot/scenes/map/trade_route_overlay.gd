# SPDX-License-Identifier: GPL-3.0-only
extends Node2D

const ROUTE_SHADER := preload("res://scenes/map/trade_route.gdshader")
const SURFACE_SHADER := preload("res://scenes/map/trade_route_surface.gdshader")
const MAP_FX := preload("res://scenes/map/map_fx_material.gd")
const CAMERA_MOTION := preload("res://scenes/map/camera_motion.gd")
const TRADE_MODELS := preload("res://scenes/map/settlement_trade.gd")
# Stock strip width also provides the texture-only fallback for content without an FX file.
const DEFAULT_WIDTH := 5.0
var map: ProvinceMapView
var _paths: Array[Dictionary] = []
var _arrow: Texture2D
var _terrain: Texture2D
var _normal: Texture2D
var _scene_layer: CanvasLayer
var _trade_active := false
var _width := DEFAULT_WIDTH
var _fx: Dictionary
var _stamp := Vector4.INF
var _extent := Vector2.ZERO
var _sight := -1
var _ribbons: Array[MeshInstance3D] = []
var _surface: ShaderMaterial
var _route_shader: Shader


func set_trade_active(active: bool) -> void:
	if _trade_active != active:
		_trade_active = active
		_stamp = Vector4.INF


func set_routes(routes: Array, arrow: Texture2D, terrain: Texture2D, normal: Texture2D, effect: Dictionary) -> void:
	if _scene_layer == null:
		# Route points already use viewport coordinates. Render before the map's Restore/Bloom passes.
		_scene_layer = CanvasLayer.new()
		_scene_layer.custom_viewport = map.map_viewport
		add_child(_scene_layer)
	UiListController.retire_rows(_scene_layer.get_children())
	var old: Array[Node] = []
	for ribbon in _ribbons:
		if is_instance_valid(ribbon):
			old.append(ribbon)
	UiListController.retire_rows(old)
	_ribbons.clear()
	_surface = null
	_route_shader = MAP_FX.with_war_fog(SURFACE_SHADER if map._relief != null else ROUTE_SHADER, map.graphics_defines)
	_route_shader = MAP_FX.with_route_light(_route_shader, effect)
	_paths.clear()
	_arrow = _mipmapped(arrow)
	_terrain = _mipmapped(terrain)
	_normal = _mipmapped(normal)
	_fx = effect
	_width = float(_fx.get("half_width", DEFAULT_WIDTH * 0.5)) * 2.0
	var width := float(map.map_sprite.texture.get_width())
	for route: Dictionary in routes:
		var points := TRADE_MODELS.bake_route(route.points, width, _width)
		if points.size() < 2:
			continue
		var bounds := Rect2(points[0], Vector2.ZERO)
		var provinces := PackedInt64Array()
		var distances := PackedFloat32Array()
		var distance := 0.0
		for i in points.size():
			var point := points[i]
			if i > 0:
				distance += point.distance_to(points[i - 1])
			distances.append(distance)
			bounds = bounds.expand(point)
			if map._relief == null:
				provinces.append(map._backend.province_at(Vector2i(fposmod(point.x, width), point.y)))
		_paths.append({"points": points, "bounds": bounds, "provinces": provinces,
			"distances": distances, "lines": []})
	if map._relief != null and not _paths.is_empty():
		_build_surface(width)
		_paths.clear()
	_sight = -1
	_stamp = Vector4.INF


## 一次烘焙中心线和沿线距离。两侧顶点由着色器展开，地图接缝复用同一批网格。
func _build_surface(width: float) -> void:
	var vertices := PackedVector3Array()
	var sides := PackedVector3Array()
	var uv := PackedVector2Array()
	var uv2 := PackedVector2Array()
	var indices := PackedInt32Array()
	var relief: RefCounted = GameSession.relief
	for path: Dictionary in _paths:
		var points: PackedVector2Array = path.points
		var distances: PackedFloat32Array = path.distances
		for i in points.size():
			var point := points[i]
			var height: float = relief.altitude(Vector2(fposmod(point.x, width), point.y), true)
			var side := points[maxi(0, i-1)].direction_to(points[mini(i+1, points.size()-1)]).orthogonal()
			var start := vertices.size()
			for edge in 2:
				vertices.append(Vector3(point.x, height, point.y))
				sides.append(Vector3(side.x, 0., side.y))
				uv.append(Vector2(distances[i], edge))
				uv2.append(Vector2(distances[-1] - distances[i], 0.))
			if i > 0:
				indices.append_array([start-2, start-1, start, start, start-1, start+1])
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = vertices
	arrays[Mesh.ARRAY_NORMAL] = sides
	arrays[Mesh.ARRAY_TEX_UV] = uv
	arrays[Mesh.ARRAY_TEX_UV2] = uv2
	arrays[Mesh.ARRAY_INDEX] = indices
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	_surface = ShaderMaterial.new()
	_surface.shader = _route_shader
	_surface.render_priority = 4
	_bind_ground(_surface)
	for parent: Node in [map.map_viewport, map._neighbor]:
		var ribbon := MeshInstance3D.new()
		ribbon.mesh = mesh
		ribbon.material_override = _surface
		ribbon.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		ribbon.extra_cull_margin = _width
		ribbon.hide()
		parent.add_child(ribbon)
		_ribbons.append(ribbon)


func _bind_ground(material: ShaderMaterial) -> void:
	material.set_shader_parameter("route_normal", _normal)
	material.set_shader_parameter("fade_in", _fx.get("fade_in", 0.0))
	material.set_shader_parameter("fade_out", _fx.get("fade_out", 0.0))
	if _fx.has("light_direction"):
		material.set_shader_parameter("vLightDir", _fx.light_direction)
	var ground := map._flat_material()
	for key in ["province_ids", "wrap_horizontal", "terrain_map_size", "border_lines", "border_links",
			"border_segments", "height_coast", "clouds", "clouds_ready", "surface_details_ready"]:
		material.set_shader_parameter(key, ground.get_shader_parameter(key))


func _bind_sight(material: ShaderMaterial) -> void:
	material.set_shader_parameter("player_fog", map.visibility_lookup != null)
	material.set_shader_parameter("player_visibility", map.visibility_lookup)
	material.set_shader_parameter("war_fog_levels", map._war_fade.texture)
	material.set_shader_parameter("war_fog_phase", map._war_fade.phase)
	material.set_shader_parameter("war_fog_weight", map._flat_material().get_shader_parameter("war_fog_weight"))


func set_fog_phase(phase: float) -> void:
	if _surface != null:
		_surface.set_shader_parameter("war_fog_phase", phase)
	elif _scene_layer != null:
		for strip: Line2D in _scene_layer.get_children():
			if strip.visible and strip.material != null:
				strip.material.set_shader_parameter("war_fog_phase", phase)


static func _mipmapped(texture: Texture2D) -> Texture2D:
	if texture == null:
		return null
	var image := texture.get_image()
	if image.has_mipmaps():
		return texture
	image.generate_mipmaps()
	return ImageTexture.create_from_image(image)


func update_paths() -> void:
	if _scene_layer == null:
		return
	var texture := _arrow if _trade_active else _terrain
	var cutoff: float = _fx.get("trade_cutoff" if _trade_active else "terrain_cutoff", INF)
	var height := CAMERA_MOTION.height_for_span(map.size.y / map.camera.zoom.y)
	var enabled := texture != null and height <= cutoff
	_scene_layer.visible = enabled and _ribbons.is_empty()
	for ribbon in _ribbons:
		ribbon.visible = enabled
	if not enabled:
		return
	var eye := CAMERA_MOTION.ground_camera_position(map.camera.position)
	var camera_at := Vector3(eye.x, height, eye.y)
	# 纹理坐标沿地图弧长累计，缩放只改变投影，不改变箭头的相位。
	var zoom := map.camera.zoom.x
	if not _ribbons.is_empty():
		if _stamp.z == INF:
			var repeat := float(_fx.get("arrow_repeat" if _trade_active else "terrain_repeat", 0.0))
			var frequency := repeat / (_width * 0.5) if _trade_active else repeat
			_surface.set_shader_parameter("route_texture", texture)
			_surface.set_shader_parameter("half_width", _width * 0.5)
			_surface.set_shader_parameter("frequency", frequency if repeat > 0.0 else 1.0 / _width)
			_surface.set_shader_parameter("scroll", frequency * float(_fx.get("speed", 0.0)) if _trade_active else 0.0)
			_surface.set_shader_parameter("lit_route", _trade_active and _normal != null and _fx.has("light_direction"))
		_surface.set_shader_parameter("vCamPos", camera_at)
		if _stamp.z != zoom or _sight != map._visibility_revision:
			_bind_sight(_surface)
			_stamp.z = zoom
			_sight = map._visibility_revision
		return
	var stamp := Vector4(map.camera.position.x, map.camera.position.y, map.camera.zoom.x, map._pitch)
	if stamp == _stamp and _sight == map._visibility_revision and _extent == map.size:
		return
	_stamp = stamp
	_sight = map._visibility_revision
	_extent = map.size
	var world_width := float(map.map_sprite.texture.get_width())
	var half := map.size * 0.5 / map.camera.zoom.x
	half.y = half.y / cos(map._pitch) + 55.0 * tan(map._pitch)
	var view := Rect2(map.camera.position - half, half * 2.0).grow(_width)
	for path: Dictionary in _paths:
		var bounds: Rect2 = path.bounds
		bounds.position.x += roundf((map.camera.position.x - bounds.get_center().x) / world_width) * world_width
		if not bounds.grow(_width).intersects(view):
			for line: Line2D in path.lines:
				line.hide()
			continue
		var count := 0
		var span := PackedVector2Array()
		var points: PackedVector2Array = path.points
		var provinces: PackedInt64Array = path.provinces
		var distances: PackedFloat32Array = path.distances
		var start := 0
		for i in points.size():
			var revealed := map.province_visibility(provinces[i]) != 0
			var pixel := points[i]
			pixel.x = fposmod(pixel.x, world_width)
			var point := map.project_marker(pixel) if revealed else Vector2.ZERO
			if not revealed or (
					not span.is_empty() and absf(span[-1].x - point.x) > world_width * map.camera.zoom.x * 0.5):
				count = _show_span(path.lines, count, span, texture, distances, start, i - 1)
				span.clear()
				if not revealed:
					continue
			if span.is_empty():
				start = i
			span.append(point)
		count = _show_span(path.lines, count, span, texture, distances, start, points.size() - 1)
		for i in range(count, path.lines.size()):
			path.lines[i].hide()


func _show_span(lines: Array, index: int, span: PackedVector2Array, texture: Texture2D,
		distances: PackedFloat32Array, start: int, end: int) -> int:
	if span.size() < 2:
		return index
	if index == lines.size():
		var line := Line2D.new()
		line.texture_repeat = CanvasItem.TEXTURE_REPEAT_ENABLED
		line.texture_filter = CanvasItem.TEXTURE_FILTER_LINEAR_WITH_MIPMAPS
		lines.append(line)
		_scene_layer.add_child(line)
	var strip: Line2D = lines[index]
	var repeat := float(_fx.get("arrow_repeat" if _trade_active else "terrain_repeat", 0.0))
	if repeat > 0.0:
		var material := strip.material as ShaderMaterial
		if material == null:
			material = ShaderMaterial.new()
			material.shader = _route_shader
			_bind_ground(material)
			strip.material = material
		_bind_sight(material)
		var eye := CAMERA_MOTION.ground_camera_position(map.camera.position)
		var height := CAMERA_MOTION.height_for_span(map.size.y / map.camera.zoom.y)
		material.set_shader_parameter("vCamPos", Vector3(eye.x, height, eye.y))
		material.set_shader_parameter("screen_to_map", map.map_viewport.canvas_transform.affine_inverse())
		material.set_shader_parameter("route_range", Vector3(distances[start], distances[end], distances[-1]))
		material.set_shader_parameter("frequency", repeat / (_width * 0.5) if _trade_active else repeat)
		material.set_shader_parameter("speed", _fx.get("speed", 0.0) if _trade_active else 0.0)
		material.set_shader_parameter("lit_route", _trade_active and _normal != null and _fx.has("light_direction"))
		strip.texture_mode = Line2D.LINE_TEXTURE_STRETCH
	else:
		strip.material = null
		strip.texture_mode = Line2D.LINE_TEXTURE_TILE
	strip.texture = texture
	strip.width = _width * map.camera.zoom.x
	strip.points = span
	strip.show()
	return index + 1
