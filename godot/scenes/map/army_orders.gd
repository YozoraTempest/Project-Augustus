# SPDX-License-Identifier: GPL-3.0-only
extends Node3D

const METAL := preload("res://scenes/map/army_metal.gdshader")
const RING := preload("res://scenes/map/army_ring.gdshader")
var view: ProvinceMapView
var ring: MeshInstance3D
var arrow: MeshInstance3D
const Ribbon := preload("res://scenes/map/march_ribbon.gd")
var _drawn: Ribbon
var _attack_legs := PackedByteArray()
var _retreat := false
var base_mat: ShaderMaterial
var metal_maps: Dictionary[String,Texture2D] = {}


func _map_texture(folder: String, name_: String) -> Texture2D:
	var path := GameSession.game_directory.path_join(folder).path_join(name_)
	if not metal_maps.has(path):
		var src := GameSession.assets.load_texture(path)
		if src == null: return null
		var img := src.get_image()
		if not img.has_mipmaps(): img.generate_mipmaps()
		metal_maps[path] = ImageTexture.create_from_image(img)
	return metal_maps[path]


func _material(shader: Shader, folder: String, names: Array) -> ShaderMaterial:
	var mat := ShaderMaterial.new()
	mat.shader = shader
	for i in 3:
		mat.set_shader_parameter(["metal_color","metal_normal","metal_spec"][i],_map_texture(folder,names[i]))
	mat.render_priority = 5
	return mat


func bind(map: ProvinceMapView) -> void:
	view = map
	ring = MeshInstance3D.new()
	var plane := PlaneMesh.new()
	plane.size = Vector2.ONE*8.8985
	ring.mesh = plane
	ring.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	var ring_mat := _material(RING,"gfx/models/Mapitems",["Selection_diffuse.dds","Selection_normals.dds","Selection_Spec.dds"])
	ring_mat.set_shader_parameter("is_ring",true)
	ring_mat.render_priority = 6
	ring.material_override = ring_mat
	add_child(ring)
	arrow = MeshInstance3D.new()
	arrow.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	base_mat = _material(METAL,"gfx/mapitems",["movearrow_move.dds","movearrow_normals.dds","movearrow_spec.dds"])
	base_mat.set_shader_parameter("attack_color",_map_texture("gfx/mapitems","movearrow_attack.dds"))
	arrow.material_override = base_mat
	add_child(arrow)


func _ground(p: Vector2) -> Vector3:
	var h: float = GameSession.relief.altitude(Vector2(fposmod(p.x,GameSession.relief.dimensions.x),p.y))
	return Vector3(p.x,h+.19,p.y)


## 选中环使用兵模驻地位置，路线前沿与行军进度都用地图弧长表示。
func show_order(anchor: Vector2, path: Ribbon, retreat: bool, attack_legs: PackedByteArray, tail: float, front: float, passed: float, divider: float) -> void:
	var width := float(view.map_sprite.texture.get_width())
	position.x = roundf((view.camera.position.x-anchor.x)/width)*width
	ring.position = _ground(anchor)
	arrow.visible = path!=null
	if _drawn!=path or _attack_legs!=attack_legs:
		_drawn = path
		_attack_legs = attack_legs
		arrow.mesh = _route_mesh(path,attack_legs) if path!=null else null
	if path==null: return
	# 选中环和路线取同一经线副本。
	var root := path.point_at(tail)
	arrow.position.x = roundf((anchor.x-root.x)/width)*width
	if retreat!=_retreat:
		_retreat = retreat
		var tex := "movearrow_retreat.dds" if retreat else "movearrow_move.dds"
		base_mat.set_shader_parameter("metal_color",_map_texture("gfx/mapitems",tex))
		base_mat.set_shader_parameter("retreat",retreat)
	base_mat.set_shader_parameter("tail",tail)
	base_mat.set_shader_parameter("front",front)
	base_mat.set_shader_parameter("passed",passed)
	base_mat.set_shader_parameter("divider",divider)
	base_mat.set_shader_parameter("head_length",path.half_width*2.5)


func _route_mesh(path: Ribbon, attack_legs: PackedByteArray) -> ArrayMesh:
	var points := PackedVector3Array()
	var uv := PackedVector2Array()
	var styles := PackedVector2Array()
	var indices := PackedInt32Array()
	var attack := 1. if not attack_legs.is_empty() and attack_legs[-1]!=0 else 0.
	for leg in path.ends.size()-1:
		var start := path.ends[leg]
		for i in range(start,path.ends[leg+1]+1):
			var p := path.points[i]
			var previous := path.points[maxi(i-1,0)]
			var next := path.points[mini(i+1,path.points.size()-1)]
			var dir := (previous.direction_to(p)+p.direction_to(next)).normalized()
			var side := dir.orthogonal()*path.widths[i]
			for k in 2:
				points.append(_ground(p+side*(2*k-1)))
				uv.append(Vector2(path.distances[i],float(k)))
				styles.append(Vector2(attack,0.))
			if i>start:
				var k := points.size()-2
				indices.append_array(PackedInt32Array([k-2,k-1,k,k,k-1,k+1]))
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX]=points
	arrays[Mesh.ARRAY_TEX_UV]=uv
	arrays[Mesh.ARRAY_TEX_UV2]=styles
	arrays[Mesh.ARRAY_INDEX]=indices
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES,arrays)
	return mesh
