# SPDX-License-Identifier: GPL-3.0-only
extends Node3D

const FX := preload("res://ui/runtime/fx_shader.gd")

const METAL := preload("res://scenes/map/army_metal.gdshader")
const RING := preload("res://scenes/map/army_ring.gdshader")
var view: ProvinceMapView
var ring: Node3D
var _ring_builders: Dictionary[String, Callable] = {}
var _fleet_route := false
var arrow: MeshInstance3D
const Ribbon := preload("res://scenes/map/march_ribbon.gd")
var _drawn: Ribbon
var _attack_legs := PackedByteArray()
var _retreat := false
var base_mat: ShaderMaterial
var _declared_arrows: Dictionary = {}
var metal_maps: Dictionary[String,Texture2D] = {}


func _map_texture(relative_path: String) -> Texture2D:
	var path := GameSession.game_directory.path_join(relative_path)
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
		mat.set_shader_parameter(["metal_color","metal_normal","metal_spec"][i],_map_texture(folder.path_join(names[i])))
	mat.render_priority = 5
	return mat


func bind(map: ProvinceMapView) -> void:
	view = map
	ring = _selection_ring(GameSession.game_directory, "selection")
	add_child(ring)
	arrow = MeshInstance3D.new()
	arrow.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	base_mat = _material(METAL,"gfx/mapitems",["movearrow_move.dds","movearrow_normals.dds","movearrow_spec.dds"])
	base_mat.set_shader_parameter("attack_color",_map_texture("gfx/mapitems/movearrow_attack.dds"))
	var stock: Dictionary = GameSession.assets.load_eu4_map_ink_effect(GameSession.game_directory)
	var shaders := {}
	var fade_offset := RegEx.create_from_string("vProgress_MoveArmy\\s*\\.\\s*z\\s*\\+\\s*([0-9.]+)\\s*;")
	for key: String in stock.arrows:
		var declaration: Dictionary = stock.arrows[key]
		var diffuse := _map_texture(declaration.diffuse)
		var normal := _map_texture(declaration.normal)
		var specular := _map_texture(declaration.specular)
		if diffuse == null or normal == null or specular == null:
			push_error("原版箭头缺少贴图：" + key)
			continue
		var program: String = declaration.program
		if not shaders.has(program):
			var code := FX.inject_slot(METAL.code, "SOURCE_ARROW", "// EU4_ARROW_PROGRAM", program)
			shaders[program] = FX.candidate(code, Shader.MODE_SPATIAL, "arrow " + key,
				{"DiffuseTexture": FX.SAMPLER_2D, "NormalMap": FX.SAMPLER_2D, "SpecularMap": FX.SAMPLER_2D,
				"vLightDir": TYPE_VECTOR3, "vProgress_MoveArmy": TYPE_VECTOR4, "fOffsetX": TYPE_FLOAT})
			var fade := fade_offset.search(program)
			if shaders[program] != null and fade != null:
				shaders[program].set_meta("tail_fade_offset", float(fade.get_string(1)))
		if shaders[program] == null:
			continue
		var material := ShaderMaterial.new()
		material.shader = shaders[program]
		material.render_priority = 5
		material.set_shader_parameter("DiffuseTexture", diffuse)
		material.set_shader_parameter("NormalMap", normal)
		material.set_shader_parameter("SpecularMap", specular)
		material.set_shader_parameter("vLightDir", stock.light_direction)
		_declared_arrows[key] = material
	arrow.material_override = base_mat
	add_child(arrow)


func copy_for_fleet() -> Node3D:
	return _copy_order(true)


func copy_for_army() -> Node3D:
	return _copy_order(false)


## 陆海军共享纹理和程序，每个实例用独立材质记录箭头进度。
func _copy_order(fleet: bool) -> Node3D:
	var copy: Node3D = get_script().new()
	copy.view = view
	copy._fleet_route = fleet
	copy.metal_maps = metal_maps
	copy.base_mat = base_mat.duplicate()
	copy._retreat = _retreat
	for key: String in _declared_arrows:
		var material: ShaderMaterial = _declared_arrows[key].duplicate()
		if fleet: material.set_shader_parameter("anchor_to_ground", true)
		copy._declared_arrows[key] = material
	copy.ring = _selection_ring(GameSession.game_directory, "selection_navy" if fleet else "selection")
	copy.add_child(copy.ring)
	copy.arrow = MeshInstance3D.new()
	copy.arrow.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	copy.arrow.material_override = copy.base_mat
	copy.add_child(copy.arrow)
	return copy


func _selection_ring(root: String, key: String) -> Node3D:
	if _ring_builders.has(key):
		return _ring_builders[key].call()
	var items := GameSession.assets.load_eu4_map_items(root,false)
	var spec: Dictionary = items.models.get(key,{})
	var surfaces := preload("res://scenes/map/model_materials.gd").new(root)
	var models := preload("res://scenes/map/soldier_assets.gd").new(
		func(path: String): return GameSession.assets.read_content_bytes(root,path))
	var stock := models.create_selection(spec,surfaces.for_selection)
	if stock != null:
		# 直接复制节点会丢失蒙皮姿势；只重建骨架，复用网格、材质和动画。
		var mesh: MeshInstance3D = stock.get_meta("hit_pieces")[0][0]
		var materials: Array[ShaderMaterial] = []
		for i in mesh.mesh.get_surface_count():
			materials.append(mesh.get_surface_override_material(i))
		var ring_spec := {"mesh":spec.mesh,"scale":spec.scale,"animations":{"idle":spec.idle}}
		_ring_builders[key] = func() -> Node3D:
			var instance := models.create(ring_spec, materials)
			var piece: MeshInstance3D = instance.get_meta("hit_pieces")[0][0]
			piece.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
			models.play(instance, "idle")
			return instance
		return stock
	var plane := PlaneMesh.new()
	plane.size = Vector2.ONE*8.8985
	var ring_mat := _material(RING,"gfx/models/Mapitems",["Selection_diffuse.dds","Selection_normals.dds","Selection_Spec.dds"])
	ring_mat.set_shader_parameter("is_ring",true)
	ring_mat.render_priority = 6
	_ring_builders[key] = func() -> Node3D:
		var instance := MeshInstance3D.new()
		instance.mesh = plane
		instance.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		instance.material_override = ring_mat
		return instance
	return _ring_builders[key].call()


func _ground(p: Vector2) -> Vector3:
	var h: float = GameSession.relief.altitude(Vector2(fposmod(p.x,GameSession.relief.dimensions.x),p.y))
	return Vector3(p.x,h+.19,p.y)


## 选中环使用兵模驻地位置，路线前沿与行军进度都用地图弧长表示。
func show_order(anchor: Vector2, path: Ribbon, retreat: bool, shattered: bool, attack_legs: PackedByteArray, tail: float, front: float, passed: float, divider: float) -> void:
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
	var offset := roundf((anchor.x-root.x)/width)*width
	var attack := not attack_legs.is_empty() and attack_legs[-1] != 0
	var key := "retreatShatteredArrow" if shattered else "retreatArrow" if retreat else "attackArrow" if attack else "moveArrow"
	var stock: ShaderMaterial = _declared_arrows.get(key)
	if stock != null:
		arrow.material_override = stock
		arrow.position.x = 0.
		var bounds := arrow.mesh.get_aabb()
		bounds.position.x += offset
		arrow.custom_aabb = bounds.grow(2.)
		stock.set_shader_parameter("fOffsetX", offset)
		# 原版淡入从裁切点之后开始；海军把淡入起点对到选中环中心。
		var fade: float = stock.shader.get_meta("tail_fade_offset", 0.0) if _fleet_route else 0.0
		var clip_start := maxf(tail, 0.001) - fade if fade > 0.0 else tail
		stock.set_shader_parameter("vProgress_MoveArmy", Vector4(front, passed, clip_start, divider))
		# 攻击的已走路段失去颜色；普通路线跨过下一省分隔线后，该省段转灰。
		var gray_end := passed if attack else front if divider <= passed else 0.
		stock.set_shader_parameter("vDesaturationLengths", Vector4(tail, gray_end, 0., 0.))
		return
	arrow.material_override = base_mat
	arrow.custom_aabb = AABB()
	arrow.position.x = offset
	if retreat!=_retreat:
		_retreat = retreat
		var tex := "movearrow_retreat.dds" if retreat else "movearrow_move.dds"
		base_mat.set_shader_parameter("metal_color",_map_texture("gfx/mapitems".path_join(tex)))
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
			var center_height := _ground(p).y if _fleet_route else 0.0
			for k in 2:
				var edge := p+side*(2*k-1)
				points.append(Vector3(edge.x, center_height, edge.y) if _fleet_route else _ground(edge))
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
