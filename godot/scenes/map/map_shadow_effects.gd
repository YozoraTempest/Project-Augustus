# SPDX-License-Identifier: GPL-3.0-only
extends Node

const FX := preload("res://ui/runtime/fx_shader.gd")

const POST := preload("res://scenes/map/map_post_effects.gd")
const RELIEF := preload("res://scenes/map/flat_relief.gdshader")
const DEPTH_COPY := preload("res://scenes/map/map_shadow_depth.gdshader")
const MASK_LAYER := 1 << 19
const DEPTH_LAYER := 1 << 17
const DEPTH_EXTENT := 2048 # shadow.fxh 中五点采样使用的投影深度图尺寸。
# EU4 1.37.5.0: 0x15A4B6C–0x15A4BA6 supplies offsets and weights for both axes.
const TAP_1 := 1.384615421295166
const TAP_2 := 3.230769157409668
const WEIGHT_0 := 0.227027028799057
const WEIGHT_1 := 0.31621623039245605
const WEIGHT_2 := 0.07027027010917664
const KERNEL_DISTANCE := 700.0 # 0x10A592B

var _main: SubViewport
var _depth: SubViewport
var _coarse_depth: SubViewport
var _source: SubViewport
var _horizontal: SubViewport
var _vertical: SubViewport
var _camera: Camera3D
var _light_camera: Camera3D
var _coarse_camera: Camera3D
var _scene_camera: Camera3D
var _sun: DirectionalLight3D
var _material: ShaderMaterial
var _capture_material: ShaderMaterial
var _h: ShaderMaterial
var _v: ShaderMaterial
var _cutoff: float


func bind(scene: SubViewport, camera: Camera3D, sun: DirectionalLight3D,
		terrain: Array[MeshInstance3D], programs: Dictionary) -> void:
	_main = scene
	_scene_camera = camera
	_sun = sun
	_material = terrain[0].material_override
	_cutoff = programs.shadow_cutoff
	var receiver := FX.candidate(FX.inject_include(_material.shader.code.replace(FX.SENTINEL_DECLARATION, "\n"),
		"#define STOCK_SHADOW_RECEIVER\n" +
		"uniform sampler2D stock_shadow_mask : filter_linear, repeat_disable;\n" +
		"uniform float stock_shadow_opacity;\nuniform bool stock_shadows_ready;\n" +
		"#define saturate(x) clamp(x, 0.0, 1.0)\n" + programs.shadow_receiver),
		Shader.MODE_SPATIAL, "shadow receiver",
		{"stock_shadow_mask": FX.SAMPLER_2D, "stock_shadow_opacity": TYPE_FLOAT, "stock_shadows_ready": TYPE_BOOL})
	var mask_type := FX.directive(RELIEF.code, "shader_type")
	var mask_source := ""
	if mask_type.x >= 0:
		mask_source = FX.inject_include(RELIEF.code.insert(mask_type.y, "\n#define STOCK_SHADOW_CAPTURE\n"),
			programs.shadow_receiver)
	var mask := FX.candidate(mask_source, Shader.MODE_SPATIAL, "shadow capture",
		{"height_coast": FX.SAMPLER_2D, "terrain_map_size": TYPE_VECTOR2, "height_scale": TYPE_FLOAT,
		"stock_shadow_depth": FX.SAMPLER_2D})
	var blur_uniforms := {"BlurSample": FX.SAMPLER_2D}
	_h = POST.material_for(programs.ShadowBlurHorizontal, blur_uniforms, "horizontal shadow blur")
	_v = POST.material_for(programs.ShadowBlurVertical, blur_uniforms, "vertical shadow blur")
	if receiver == null or mask == null or _h == null or _v == null:
		return
	# Both programs must be usable before installing either.
	_capture_material = _material.duplicate()
	_copy_elevation(mask)
	_material.shader = receiver
	_scene_camera.cull_mask &= ~(MASK_LAYER | DEPTH_LAYER)
	for surface in terrain:
		for tile: Node in surface.get_children():
			if not tile is MeshInstance3D:
				continue
			tile.layers = MASK_LAYER
			tile.material_override = _capture_material
			tile.show()
	_vertical = POST.target_for(self, "ShadowBlurVertical", _v)
	_horizontal = POST.target_for(_vertical, "ShadowBlurHorizontal", _h)
	_source = SubViewport.new()
	_source.name = "MapShadowMask"
	_source.world_3d = _main.find_world_3d()
	_source.render_target_update_mode = SubViewport.UPDATE_DISABLED
	_horizontal.add_child(_source)
	_camera = Camera3D.new()
	_camera.cull_mask = MASK_LAYER
	_source.add_child(_camera)
	_camera.make_current()
	_light_camera = _create_depth_camera("MapShadowDepth")
	_depth = _light_camera.get_viewport()
	_capture_material.set_shader_parameter("stock_shadow_depth", _depth.get_texture())
	_h.set_shader_parameter("BlurSample", _source.get_texture())
	_v.set_shader_parameter("BlurSample", _horizontal.get_texture())
	_material.set_shader_parameter("stock_shadow_mask", _vertical.get_texture())
	for caster in _main.find_children("*", "GeometryInstance3D", true, false):
		_register_caster(caster)
	get_tree().node_added.connect(_register_caster)


func _create_depth_camera(target_name: String) -> Camera3D:
	var target := SubViewport.new()
	target.name = target_name
	target.world_3d = _main.find_world_3d()
	target.size = Vector2i.ONE * DEPTH_EXTENT
	target.use_hdr_2d = true
	target.render_target_update_mode = SubViewport.UPDATE_DISABLED
	_source.add_child(target)
	var camera := Camera3D.new()
	camera.cull_mask = DEPTH_LAYER
	target.add_child(camera)
	camera.make_current()
	var quad := MeshInstance3D.new()
	var plane := QuadMesh.new()
	plane.size = Vector2(2.0, 2.0)
	quad.mesh = plane
	quad.layers = DEPTH_LAYER
	quad.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	var depth_material := ShaderMaterial.new()
	depth_material.shader = DEPTH_COPY
	quad.material_override = depth_material
	quad.position.z = -1.0
	camera.add_child(quad)
	return camera


func _register_caster(node: Node) -> void:
	if not (node is MultiMeshInstance3D or node is MeshInstance3D) or node.get_viewport() != _main:
		return
	var caster := node as GeometryInstance3D
	if caster.cast_shadow in [GeometryInstance3D.SHADOW_CASTING_SETTING_OFF, GeometryInstance3D.SHADOW_CASTING_SETTING_SHADOWS_ONLY]:
		return
	# 光源相机直接读取主地图的模型，保留同一网格、骨骼和当前显隐。
	caster.layers |= DEPTH_LAYER


func _copy_elevation(mask: Shader) -> void:
	var elevation := {}
	for name in ["terrain_map_size", "height_coast", "height_scale"]:
		elevation[name] = _capture_material.get_shader_parameter(name)
	_capture_material.shader = mask
	for name in elevation:
		_capture_material.set_shader_parameter(name, elevation[name])


func set_exploration(height: Texture2D) -> void:
	if _capture_material == null:
		return
	_capture_material.set_shader_parameter("exploration_height", height)
	_capture_material.set_shader_parameter("exploration_height_ready", height != null)


func update_view(show_shadows: bool, camera_height: float) -> void:
	if _capture_material == null:
		return
	var active := show_shadows and camera_height < _cutoff
	_material.set_shader_parameter("stock_shadows_ready", active)
	for target: SubViewport in [_depth, _source, _horizontal, _vertical]:
		POST._update_target(target, active)
	if not active:
		POST._update_target(_coarse_depth, false)
		return
	_camera.global_transform = _scene_camera.global_transform
	_camera.set_orthogonal(_scene_camera.size, _scene_camera.near, _scene_camera.far)
	_fit_light_camera()
	var extent := _main.size.max(Vector2i(2, 2))
	for target: SubViewport in [_source, _horizontal, _vertical]:
		target.size = extent
	var distance := clampf(camera_height / KERNEL_DISTANCE, 0.0, 1.0)
	var scale := 1.0 - distance
	_h.set_shader_parameter("vGaussianOffsetsWeights", _kernel(scale / extent.x))
	_v.set_shader_parameter("vGaussianOffsetsWeights", _kernel(scale / extent.y))
	_material.set_shader_parameter("stock_shadow_opacity", 1.0)


func _fit_light_camera() -> void:
	var basis := _sun.global_basis
	var light_view := basis.transposed()
	var extent := Vector2(_main.size)
	var bounds := AABB(light_view * _scene_camera.project_position(Vector2.ZERO, _scene_camera.near), Vector3.ZERO)
	for depth in [_scene_camera.near, _scene_camera.far]:
		for corner in [Vector2.ZERO, Vector2(extent.x, 0.0), Vector2(0.0, extent.y), extent]:
			bounds = bounds.expand(light_view * _scene_camera.project_position(corner, depth))
	var required_span := maxf(bounds.size.x, bounds.size.y) * DEPTH_EXTENT / (DEPTH_EXTENT - 2)
	var span := float(nearest_po2(ceili(required_span)))
	# 每档保持同一世界纹素间距；放大到下一档前淡接同一套 PCF 的相邻光栅。
	var coarse_weight := smoothstep(span * 0.875, span, required_span)
	if coarse_weight > 0.0:
		if _coarse_camera == null:
			_coarse_camera = _create_depth_camera("MapShadowCoarseDepth")
			_coarse_depth = _coarse_camera.get_viewport()
			_capture_material.set_shader_parameter("stock_shadow_coarse_depth", _coarse_depth.get_texture())
		_capture_material.set_shader_parameter("stock_world_to_coarse_shadow",
			_project_light(_coarse_camera, basis, bounds, span * 2.0))
	POST._update_target(_coarse_depth, coarse_weight > 0.0)
	_capture_material.set_shader_parameter("stock_shadow_coarse_weight", coarse_weight)
	_capture_material.set_shader_parameter("stock_world_to_shadow",
		_project_light(_light_camera, basis, bounds, span))


static func _project_light(camera: Camera3D, basis: Basis, bounds: AABB, span: float) -> Projection:
	var texel := span / DEPTH_EXTENT
	var center := bounds.get_center().snapped(Vector3(texel, texel, 0.0))
	center.z = bounds.end.z + 1.0
	var depth_range := bounds.size.z + 2.0
	camera.global_transform = Transform3D(basis, basis * center)
	camera.set_orthogonal(span, 0.1, depth_range + 0.1)
	var light_to_uv := Projection(
		Vector4(1.0 / span, 0.0, 0.0, 0.0),
		Vector4(0.0, -1.0 / span, 0.0, 0.0),
		Vector4(0.0, 0.0, -1.0 / depth_range, 0.0),
		Vector4(0.5, 0.5, -0.1 / depth_range, 1.0))
	return light_to_uv * Projection(camera.global_transform.affine_inverse())


static func _kernel(texel: float) -> Array[Vector4]:
	return [Vector4(0.0, TAP_1 * texel, TAP_2 * texel, WEIGHT_0), Vector4(WEIGHT_1, WEIGHT_2, 1.0, 1.0)]
