# SPDX-License-Identifier: GPL-3.0-only
extends SubViewport

const FX := preload("res://ui/runtime/fx_shader.gd")

const MODELS := preload("res://scenes/map/settlements.gd")
const FIGURES := preload("res://scenes/map/army_figures.gd")
const MIRROR_LAYER := 19
const Y_REFLECT := Vector3(1, -1, 1)
var _map: SubViewport
var _source: Camera3D
var _bed_camera: Camera3D
var _bed_neighbor: MeshInstance3D
var _mirrored: SubViewport
var _mirror_camera: Camera3D
var _mirror_composite: Sprite2D
var _mirror_y := 0.0
var _cutoff := 0.0
var _distance := INF
var _material: ShaderMaterial


## 水下地形沿用地图的地形坐标、纹理和相机投影；槽 5 只读取这个离屏视口。
func bind(source: Camera3D, relief: MeshInstance3D, terrain: ShaderMaterial, graphics: Dictionary) -> void:
	_source = source
	_map = source.get_viewport()
	_material = terrain
	_cutoff = graphics.get("refraction_cutoff", 250.0)
	name = "WaterRefraction"
	disable_3d = false
	own_world_3d = true
	transparent_bg = true
	render_target_update_mode = UPDATE_DISABLED
	var bed_shader := FX.candidate("shader_type spatial;\nrender_mode unshaded;\n" + graphics.underwater_color_source +
		'#include "res://scenes/map/water_floor.gdshaderinc"\n', Shader.MODE_SPATIAL, "water floor",
		{"height_coast": FX.SAMPLER_2D, "world_normal": FX.SAMPLER_2D, "water_color": FX.SAMPLER_2D,
		"water_detail": FX.SAMPLER_2D, "terrain_map_size": TYPE_VECTOR2, "height_scale": TYPE_FLOAT, "water_sun": TYPE_VECTOR3})
	if bed_shader == null:
		return
	var bed_material := ShaderMaterial.new()
	bed_material.shader = bed_shader
	for key in ["height_coast", "world_normal", "water_color", "water_detail", "terrain_map_size", "height_scale", "water_sun"]:
		bed_material.set_shader_parameter(key, terrain.get_shader_parameter(key))
	_add_floor(relief, bed_material)
	_bed_neighbor = _add_floor(relief, bed_material)
	_bed_camera = Camera3D.new()
	add_child(_bed_camera)
	# EU4 1.37.5 RVA 0x12DAEFF/0x1581D25：引擎用海拔 19.0 镜像相机和其观察点。
	_mirror_y = (19.0 * 5.0 - 93.7) * float(bed_material.get_shader_parameter("height_scale"))
	_mirrored = SubViewport.new()
	_mirrored.name = "MirroredScene"
	_mirrored.world_3d = _map.find_world_3d()
	_mirrored.transparent_bg = true
	_mirrored.render_target_update_mode = UPDATE_DISABLED
	add_child(_mirrored)
	_mirror_camera = Camera3D.new()
	_mirror_camera.cull_mask = 1 << (MIRROR_LAYER - 1)
	_mirrored.add_child(_mirror_camera)
	_mirror_composite = Sprite2D.new()
	_mirror_composite.texture = _mirrored.get_texture()
	_mirror_composite.centered = false
	_mirror_composite.flip_h = true
	var composite := CanvasItemMaterial.new()
	composite.blend_mode = CanvasItemMaterial.BLEND_MODE_PREMULT_ALPHA
	_mirror_composite.material = composite
	_mirror_composite.hide()
	add_child(_mirror_composite)
	terrain.set_shader_parameter("water_refraction", get_texture())
	terrain.set_shader_parameter("refraction_ready", true)
	get_tree().node_added.connect(_register_reflectable)
	AppSettings.reflections_changed.connect(_sync_mirror)


func _add_floor(relief: MeshInstance3D, material: ShaderMaterial) -> MeshInstance3D:
	var floor_mesh := MeshInstance3D.new()
	floor_mesh.position = relief.position
	floor_mesh.material_override = material
	floor_mesh.extra_cull_margin = relief.extra_cull_margin
	floor_mesh.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	add_child(floor_mesh)
	for tile: Node in relief.get_children():
		if not tile is MeshInstance3D:
			continue
		var floor_tile := MeshInstance3D.new()
		floor_tile.mesh = tile.mesh
		floor_tile.material_override = material
		floor_tile.extra_cull_margin = tile.extra_cull_margin
		floor_tile.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		floor_mesh.add_child(floor_tile)
	return floor_mesh


func _register_reflectable(node: Node) -> void:
	if not node is GeometryInstance3D or node.get_viewport() != _map:
		return
	var parent := node.get_parent()
	while parent != _map:
		if parent.get_script() in [MODELS, FIGURES] or parent.has_meta(&"water_reflectable"):
			node.set_layer_mask_value(MIRROR_LAYER, true)
			return
		parent = parent.get_parent()


## 镜像只修改相机，保留真实网格、当前可见性、骨骼和材质。
func sync_camera(neighbor: Node3D) -> void:
	if _bed_camera == null:
		return
	size = _map.size
	_mirrored.size = size
	_bed_neighbor.position.x = float(_material.get_shader_parameter("terrain_map_size").x) * .5 + neighbor.position.x
	_bed_neighbor.visible = neighbor.visible
	_bed_camera.set_orthogonal(_source.size, _source.near, _source.far)
	_bed_camera.transform = _source.transform
	# 正交主画面用原版 0.785 弧度透视视角反算观察距离。
	_distance = _source.size / (2.0 * tan(0.785 * 0.5))
	_material.set_shader_parameter("refraction_eye_distance", _distance)
	_material.set_shader_parameter("refraction_near", _source.near)
	_sync_mirror()


func _sync_mirror() -> void:
	if _mirror_camera == null:
		return
	# 原版先画床面；只有 draw_reflections 且原版投影距离小于 cutoff 才追加倒影。
	var enabled := AppSettings.draw_reflections and _distance < _cutoff
	render_target_update_mode = UPDATE_WHEN_VISIBLE if enabled else UPDATE_ONCE
	_mirror_composite.visible = enabled
	_mirrored.render_target_update_mode = UPDATE_WHEN_PARENT_VISIBLE if enabled else UPDATE_DISABLED
	if enabled:
		var source_basis := _source.basis
		var origin := _source.position * Y_REFLECT + Vector3.UP * (2.0 * _mirror_y)
		_mirror_camera.set_orthogonal(_source.size, _source.near, _source.far)
		_mirror_camera.transform = Transform3D(Basis(-source_basis.x * Y_REFLECT,
			source_basis.y * Y_REFLECT, source_basis.z * Y_REFLECT), origin)
