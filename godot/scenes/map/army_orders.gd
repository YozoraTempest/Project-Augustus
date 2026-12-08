# SPDX-License-Identifier: GPL-3.0-only
extends Node3D

const METAL := preload("res://scenes/map/army_metal.gdshader")
var view: ProvinceMapView
var ring: MeshInstance3D
var arrow: MeshInstance3D
const Ribbon := preload("res://scenes/map/march_ribbon.gd")
var _drawn: Ribbon
var _retreat := false
var base_mat: ShaderMaterial
var sphere := false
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


func _material(folder: String, names: Array) -> ShaderMaterial:
	var mat := ShaderMaterial.new()
	mat.shader = METAL
	mat.set_shader_parameter("on_globe",sphere)
	for i in 3:
		mat.set_shader_parameter(["metal_color","metal_normal","metal_spec"][i],_map_texture(folder,names[i]))
	mat.render_priority = 5
	return mat


func bind(map: ProvinceMapView, globe: bool) -> void:
	view = map
	sphere = globe
	ring = MeshInstance3D.new()
	var plane := PlaneMesh.new()
	plane.size = Vector2.ONE*8.8985
	plane.subdivide_width = 7
	plane.subdivide_depth = 7
	ring.mesh = plane
	ring.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	ring.material_override = _material("gfx/models/Mapitems",["Selection_diffuse.dds","Selection_normals.dds","Selection_Spec.dds"])
	ring.material_override.set_shader_parameter("is_ring",true)
	ring.material_override.render_priority = 6
	if not sphere:
		var mat := ring.material_override as ShaderMaterial
		mat.set_shader_parameter("drape",true)
		mat.set_shader_parameter("height_coast", view._flat_material().get_shader_parameter("height_coast"))
		mat.set_shader_parameter("map_size", GameSession.relief.dimensions)
		mat.set_shader_parameter("cells", Vector2(GameSession.relief.cells))
		mat.set_shader_parameter("height_scale", GameSession.relief.HEIGHT)
	add_child(ring)
	arrow = MeshInstance3D.new()
	arrow.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	base_mat = _material("gfx/mapitems",["movearrow_move.dds","movearrow_normals.dds","movearrow_spec.dds"])
	arrow.material_override = base_mat
	add_child(arrow)


func _ground(p: Vector2) -> Vector3:
	if sphere: return view.globe_view._surface_point(p)*1.0018
	var h: float = GameSession.relief.altitude(Vector2(fposmod(p.x,GameSession.relief.dimensions.x),p.y))
	return Vector3(p.x,h+.19,p.y)


## 位置来自驻省或抵达动画；路线前沿、行军进度都用地图弧长表示。
func show_order(anchor: Vector2, path: Ribbon, retreat: bool, tail: float, front: float, passed: float, divider: float) -> void:
	var width := float(view.map_sprite.texture.get_width())
	position.x = roundf((view.camera.position.x-anchor.x)/width)*width if not sphere else 0.
	ring.position = _ground(anchor)
	if sphere:
		var up := ring.position.normalized()
		var right := Vector3.UP.cross(up).normalized()
		ring.basis = Basis(right,up,right.cross(up)).scaled(Vector3.ONE*TAU/width)
	arrow.visible = path!=null
	if _drawn!=path:
		_drawn = path
		arrow.mesh = _route_mesh(path) if path!=null else null
	if path==null: return
	# 路线和环各取最近的经线副本，抵达动画跨接缝时也不会拉长箭头。
	arrow.position.x = roundf((anchor.x-path.point_at(tail).x)/width)*width if not sphere else 0.
	if retreat!=_retreat:
		_retreat = retreat
		var tex := "movearrow_retreat.dds" if retreat else "movearrow_move.dds"
		base_mat.set_shader_parameter("metal_color",_map_texture("gfx/mapitems",tex))
	base_mat.set_shader_parameter("tail",tail)
	base_mat.set_shader_parameter("front",front)
	base_mat.set_shader_parameter("passed",passed)
	base_mat.set_shader_parameter("divider",divider)
	base_mat.set_shader_parameter("head_length",path.half_width*2.5)


func _route_mesh(path: Ribbon) -> ArrayMesh:
	var points := PackedVector3Array()
	var uv := PackedVector2Array()
	var indices := PackedInt32Array()
	for i in path.points.size():
		var p := path.points[i]
		var previous := path.points[maxi(i-1,0)]
		var next := path.points[mini(i+1,path.points.size()-1)]
		var dir := (previous.direction_to(p)+p.direction_to(next)).normalized()
		var side := dir.orthogonal()*path.half_width
		for k in 2:
			points.append(_ground(p+side*(2*k-1)))
			uv.append(Vector2(path.distances[i],float(k)))
		if i>0:
			var k := points.size()-2
			indices.append_array(PackedInt32Array([k-2,k-1,k,k,k-1,k+1]))
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX]=points
	arrays[Mesh.ARRAY_TEX_UV]=uv
	arrays[Mesh.ARRAY_INDEX]=indices
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES,arrays)
	return mesh
