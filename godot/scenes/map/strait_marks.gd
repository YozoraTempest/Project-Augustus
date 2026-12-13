# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const FX := preload("res://ui/runtime/fx_shader.gd")

const FALLBACK := preload("res://scenes/map/strait_marks.gdshader")
const ATLAS := "map/terrain/strait.dds"
const CAMERA_MOTION := preload("res://scenes/map/camera_motion.gd")
# EU4 1.37.5 0x1413bd710: each four-unit strip repeats one tile per four units.
const STRIP_WIDTH := 4.0
# 0x1413bd2f0 tints the crossing by whether both banks protect it; blockade changes the atlas column.
const OPEN_COLOR := Color8(170, 0, 0)
const PROTECTED_COLOR := Color8(60, 40, 40)

var _view: ProvinceMapView
var _main: MeshInstance3D
var _wrap: MeshInstance3D
var _material: ShaderMaterial
var _crossings: Array[Dictionary]
var _styles: Dictionary


func setup(view: ProvinceMapView) -> void:
	_view = view
	if view._relief == null:
		return
	var root := GameSession.game_directory
	var code: String = GameSession.assets.load_eu4_strait_effect(root)
	var image := Image.new()
	var bytes := GameSession.assets.read_content_bytes(root, ATLAS)
	if bytes.is_empty() or image.load_dds_from_buffer(bytes) != OK:
		push_warning("海峡标记缺少地图纹理：" + ATLAS)
		return
	if not image.has_mipmaps():
		image.generate_mipmaps()
	var shader := FALLBACK
	if not code.is_empty():
		shader = FX.candidate(code, Shader.MODE_SPATIAL, "strait marks",
			{"DiffuseTexture": FX.SAMPLER_2D, "strait_camera": TYPE_VECTOR3, "fog_texture_fraction": TYPE_VECTOR2,
			"province_ids": FX.SAMPLER_2D, "clouds": FX.SAMPLER_2D}, FALLBACK)
	_material = ShaderMaterial.new()
	_material.shader = shader
	_material.set_shader_parameter("DiffuseTexture", ImageTexture.create_from_image(image))
	var size := view.map_sprite.texture.get_size()
	_material.set_shader_parameter("terrain_map_size", size)
	_material.set_shader_parameter("fog_texture_fraction", size / Vector2(nearest_po2(int(size.x)), nearest_po2(int(size.y))))
	_material.set_shader_parameter("province_ids", view.map_sprite.texture)
	_material.set_shader_parameter("clouds", GameSession.renderer.get_surface_details().get("clouds"))
	_material.set_shader_parameter("wrap_horizontal", true)
	_main = _instance(view.map_viewport)
	_wrap = _instance(view._neighbor)
	_crossings = GameSession.backend.get_strait_geometry()
	refresh()


func _instance(parent: Node) -> MeshInstance3D:
	var mark := MeshInstance3D.new()
	mark.name = "StraitMarks"
	mark.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	mark.material_override = _material
	parent.add_child(mark)
	return mark


func clear() -> void:
	var marks: Array[Node] = []
	for mark in [_main, _wrap]:
		if is_instance_valid(mark):
			marks.append(mark)
	UiListController.retire_rows(marks)


func refresh() -> void:
	if _material == null:
		return
	_material.set_shader_parameter("player_fog", _view.visibility_lookup != null)
	_material.set_shader_parameter("player_visibility", _view.visibility_lookup)
	_material.set_shader_parameter("war_fog_levels", _view._war_fade.texture)
	var styles: Dictionary = GameSession.backend.get_strait_styles()
	if _styles == styles:
		return
	_styles = styles
	var vertices := PackedVector3Array()
	var colors := PackedColorArray()
	var uv := PackedVector2Array()
	var triangles := PackedInt32Array()
	var relief: RefCounted = GameSession.relief
	var map_width := float(_view.map_sprite.texture.get_width())
	for crossing: Dictionary in _crossings:
		var from: Vector2 = crossing.from
		var to: Vector2 = crossing.to
		to.x = from.x + wrapf(to.x - from.x, -map_width / 2., map_width / 2.)
		var span := from.distance_to(to)
		var repeats := roundf(span / STRIP_WIDTH)
		if repeats == 0.:
			continue
		var side := from.direction_to(to).orthogonal() * (STRIP_WIDTH / 2.)
		var style: int = styles.get(crossing.banks, 0)
		var first_column := 0.5 if (style & 1) != 0 else 0.0
		var color := PROTECTED_COLOR if (style & 2) != 0 else OPEN_COLOR
		var first := vertices.size()
		for p: Vector2 in [from - side, from + side, to - side, to + side]:
			var ground := Vector2(fposmod(p.x, map_width), p.y)
			# 四边形跨过岸线的地形三角面时，留出一个高度图刻度。
			vertices.append(Vector3(p.x, relief.altitude(ground) + relief.HEIGHT, p.y))
			colors.append(color)
		uv.append_array(PackedVector2Array([Vector2(first_column, 0.), Vector2(first_column + .5, 0.),
			Vector2(first_column, repeats), Vector2(first_column + .5, repeats)]))
		triangles.append_array(PackedInt32Array([first, first + 1, first + 3, first, first + 3, first + 2]))
	var mesh := ArrayMesh.new()
	if not vertices.is_empty():
		var arrays := []
		arrays.resize(Mesh.ARRAY_MAX)
		arrays[Mesh.ARRAY_VERTEX] = vertices
		arrays[Mesh.ARRAY_COLOR] = colors
		arrays[Mesh.ARRAY_TEX_UV] = uv
		arrays[Mesh.ARRAY_INDEX] = triangles
		mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	_main.mesh = mesh
	_wrap.mesh = mesh


func update_fog() -> void:
	if _material != null:
		var center := _view.camera.position
		var span := _view.map_viewport.size.y / _view.camera.zoom.y
		var height := CAMERA_MOTION.height_for_span(span)
		_material.set_shader_parameter("strait_camera", Vector3(center.x, height, center.y + CAMERA_MOTION._TILT_OFFSET))
		_material.set_shader_parameter("war_fog_phase", _view._war_fade.phase)
		_material.set_shader_parameter("war_fog_weight", smoothstep(4., 8.5, _view.zoom_level))
