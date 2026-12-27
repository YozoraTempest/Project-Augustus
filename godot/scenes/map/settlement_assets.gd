# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const PDX := preload("res://scenes/map/forest.gd")
const MODEL_FX := preload("res://scenes/map/model_fx.gd")
const MAP_FX := preload("res://scenes/map/map_fx_material.gd")
const SETTLEMENT_SHADER := preload("res://scenes/map/settlement.gdshader")
const FLAG_SHADER := preload("res://scenes/map/settlement_flag.gdshader")
const FLAG_MOTION := preload("res://scenes/map/flag_motion.gd")
const FLAG_PLAZA := Rect2(-.14,-.14,.28,.28)
var catalog: Dictionary
var root: String
var banners: UiFlagCache
var meshes := {}
var _jobs := {}
var surfaces: RefCounted
var landmarks: Dictionary
var routes: Array
var graphics: Dictionary
var detail_cutoff: float
var urban := {}
var layouts := {}
var flag_materials := {}
var flag_clip := {}
var _environment := {}
var _animated_materials: Array[ShaderMaterial] = []
var _surface_uniforms := {}
var _surface_shader: Shader
var _flag_shader: Shader


func _init(directory: String, definitions: Dictionary) -> void:
	root = directory
	catalog = definitions
	surfaces = preload("res://scenes/map/model_materials.gd").new(root)
	var surface := GameSession.renderer.get_surface_details()
	var surface_graphics: Dictionary = surface.get("graphics", {})
	detail_cutoff = float(surface_graphics.get("detailed_cutoff", 0.0))
	_surface_shader = MAP_FX.with_war_fog(SETTLEMENT_SHADER, surface_graphics)
	_flag_shader = MAP_FX.with_war_fog(FLAG_SHADER, surface_graphics)
	var relief = GameSession.relief
	var points: Vector2i = relief.cells+Vector2i.ONE
	var elevations := Image.create_from_data(points.x,points.y,false,Image.FORMAT_RF,relief.heights.to_byte_array())
	_environment = {"height_coast":surface.height_coast,"light_field":surface.light_field,
		"dimensions":relief.dimensions,"footing_field":ImageTexture.create_from_image(elevations),
		"terrain_map_size":relief.dimensions,"wrap_horizontal":true,
		"province_ids":GameSession.renderer.get_map_texture(),
		"border_lines":surface.border_lines,"border_links":surface.border_links,"border_segments":surface.border_segments,
		"clouds":surface.get("clouds"),"clouds_ready":surface.has("clouds")}
	var index := GameSession.session.landmark_index()
	landmarks = index.tiles
	urban = index.urban
	routes = index.get("routes",[])
	graphics = index.get("graphics",{})
	catalog.merge(index.models,true)
	banners = UiFlagCache.new(GameSession.assets)


## 城镇、贸易站和旗帜在载入时预热；标准模型既有单层纹理也有双层纹理。
func prepare_surfaces(camera: Camera3D) -> void:
	var basic: Array[Shader] = []
	var atlas: Array[Shader] = []
	for tag: String in ["PdxMeshAlphaBlend", "PdxMeshStandard", "PdxMeshSnow", "PdxMeshColor"]:
		var shader := MODEL_FX.with_mesh(_surface_shader, MODEL_FX.mesh_effect(surfaces.programs, tag, false))
		if shader not in basic:
			basic.append(shader)
		if tag == "PdxMeshStandard":
			atlas.append(shader)
			basic.append(MODEL_FX.with_mesh(_surface_shader, MODEL_FX.mesh_effect(surfaces.programs, tag, true)))
	var paint := MODEL_FX.with_mesh(_surface_shader, MODEL_FX.mesh_effect(surfaces.programs, "PdxMeshTextureAtlas", false))
	if paint not in atlas:
		atlas.append(paint)
	atlas.append(MODEL_FX.with_mesh(_flag_shader, MODEL_FX.mesh_effect(surfaces.programs, "PdxMeshTextureAtlas", true)))
	MODEL_FX.prepare_pipelines(camera, basic, atlas, true)


func set_player_view(lookup: Texture2D, playing: bool) -> void:
	_set_environment({"exploration":lookup,"use_exploration":lookup != null,"model_snow":playing})


func set_war_fog(levels: Texture2D, phase: float, weight: float) -> void:
	_set_environment({"war_fog_levels":levels,"war_fog_phase":phase,"war_fog_weight":weight})


func set_season(values: Dictionary) -> void:
	_set_environment({"winter_strength":values.get("winter_strength",0.),"austral_winter_strength":values.get("austral_winter_strength",0.)})


func _set_environment(values: Dictionary) -> void:
	for key: String in values:
		if _environment.get(key) == values[key]: continue
		_environment[key] = values[key]
		for mat: ShaderMaterial in surfaces.materials.values():
			mat.set_shader_parameter(key,values[key])
		for mat: ShaderMaterial in flag_materials.values():
			mat.set_shader_parameter(key,values[key])
		for mat: ShaderMaterial in _animated_materials:
			mat.set_shader_parameter(key,values[key])


## 工作线程只处理内存中的模型和动画，材质和网格由主线程上传。
static func _decode(path: String, bytes: PackedByteArray, output: Array, animation: PackedByteArray) -> void:
	var parts := PDX._parts(bytes,true)
	for diffuse: String in parts:
		for record: Dictionary in parts[diffuse]:
			# 原版权重位于 mesh/skin；骨骼则在同一形状的 skeleton 节点。
			var clip := FLAG_MOTION.bake(bytes,animation,record.p) if not animation.is_empty() else {}
			if not clip.is_empty():
				record.skinned = true
			output.append([record,PDX._mesh_arrays(record,true),clip])
	var file_name := path.get_file()
	_group_footings(output,"_citycenter_" in file_name or "_buildings_" in file_name)


static func _root(parents: PackedInt32Array, at: int) -> int:
	while parents[at] != at:
		at = parents[at]
	return at


## 城区模型可含多栋建筑。相连或共用台基的部件使用同一占地和坡度。
static func _group_footings(parts: Array, cluster: bool) -> void:
	var vertices := PackedVector3Array()
	var parents := PackedInt32Array()
	var weld := {}
	for part: Array in parts:
		var points: PackedVector3Array = part[1][Mesh.ARRAY_VERTEX]
		var start := vertices.size()
		vertices.append_array(points)
		if not cluster: continue
		var indices: PackedInt32Array = part[1][Mesh.ARRAY_INDEX]
		for i in points.size():
			var point := points[i].snapped(Vector3.ONE*.001)
			if not weld.has(point): weld[point] = start+i
			parents.append(weld[point])
		for i in range(0,indices.size(),3):
			var a := _root(parents,start+indices[i])
			parents[_root(parents,start+indices[i+1])] = a
			parents[_root(parents,start+indices[i+2])] = a
	var bounds := {}
	if cluster:
		for i in vertices.size():
			var id := _root(parents,i)
			var box: AABB = bounds.get(id,AABB(vertices[i],Vector3.ZERO))
			bounds[id] = box.expand(vertices[i])
		for id: int in bounds:
			var roof: AABB = bounds[id]
			var footprint := Rect2(Vector2(roof.position.x,roof.position.z),Vector2(roof.size.x,roof.size.z))
			for other: int in bounds:
				var base: AABB = bounds[other]
				if roof.position.y <= base.position.y or roof.position.y > base.end.y+.06:
					continue
				var ground := Rect2(Vector2(base.position.x,base.position.z),Vector2(base.size.x,base.size.z))
				if ground.grow(.06).encloses(footprint):
					parents[id] = other
					break
		bounds.clear()
	for i in vertices.size():
		var id := _root(parents,i) if cluster else 0
		var box: AABB = bounds.get(id,AABB(vertices[i],Vector3.ZERO))
		bounds[id] = box.expand(vertices[i])
	var at := 0
	for part: Array in parts:
		var footing := PackedFloat32Array()
		var height := PackedFloat32Array()
		var points: PackedVector3Array = part[1][Mesh.ARRAY_VERTEX]
		for i in points.size():
			var box: AABB = bounds[_root(parents,at+i) if cluster else 0]
			var center := box.get_center()
			footing.append_array([center.x,center.z,box.size.x*.5,box.size.z*.5])
			height.append_array([box.position.y,box.size.y])
		part[1][Mesh.ARRAY_CUSTOM0] = footing
		part[1][Mesh.ARRAY_CUSTOM1] = height
		at += points.size()


func _request(name: String) -> void:
	if not catalog.has(name): return
	var def: Dictionary = catalog[name]
	var path: String = def.file
	var layer_id: String = def.get("layer_id","")
	var key := _mesh_key(def)
	if meshes.has(key) or _jobs.has(key): return
	var mesh_id := GameSession.assets.request_asset_bytes(root,layer_id,path)
	var animation_id := 0
	var animation: String = def.get("animation","")
	if not animation.is_empty():
		animation_id = GameSession.assets.request_asset_bytes(root,def.animation_layer_id,animation)
	_jobs[key] = {"state":"reading","mesh_id":mesh_id,"animation_id":animation_id,
		"bytes":null,"result":[]}


func _mesh_key(def: Dictionary) -> Array:
	return [def.get("layer_id",""),def.file,def.get("animation_layer_id",""),def.get("animation","")]


func _start_decode(path: String, job: Dictionary, wait: bool) -> bool:
	if job.state == "decoding": return true
	var assets := GameSession.assets
	if job.bytes == null:
		job.bytes = assets.wait_asset_bytes(job.mesh_id) if wait else assets.poll_asset_bytes(job.mesh_id)
		if job.bytes == null: return false
	var animation: Variant = PackedByteArray()
	if job.animation_id != 0:
		animation = assets.wait_asset_bytes(job.animation_id) if wait else assets.poll_asset_bytes(job.animation_id)
		if animation == null: return false
	job.task = WorkerThreadPool.add_task(_decode.bind(path,job.bytes,job.result,animation),false,"Map model: "+path.get_file())
	job.erase("bytes")
	job.state = "decoding"
	return true


func _notification(what: int) -> void:
	if what == NOTIFICATION_PREDELETE:
		for job: Dictionary in _jobs.values():
			if job.state == "decoding":
				WorkerThreadPool.wait_for_task_completion(job.task)


## 调用方先请求整个分块的共享资源，再在每帧预算内提交已解码网格。
func prepare(names: Dictionary, deadline: int) -> bool:
	for name: String in names:
		_request(name)
	var ready := true
	for name: String in names:
		if not catalog.has(name): continue
		var def: Dictionary = catalog[name]
		var job: Dictionary = _jobs.get(_mesh_key(def),{})
		if job.is_empty(): continue
		if not _start_decode(def.file,job,false) or not WorkerThreadPool.is_task_completed(job.task) or Time.get_ticks_usec() >= deadline:
			ready = false
		else:
			model(name)
	return ready


## 同文件的多个实体共享一份网格；材质绑定和 GPU 提交仅发生在主线程。
func model(name: String) -> ArrayMesh:
	var def: Dictionary = catalog.get(name, {})
	if def.is_empty():
		return null
	var path: String = def.file
	var layer_id: String = def.get("layer_id","")
	var mesh_key := _mesh_key(def)
	if not meshes.has(mesh_key):
		var mesh := ArrayMesh.new()
		_request(name)
		var job: Dictionary = _jobs[mesh_key]
		_start_decode(path,job,true)
		WorkerThreadPool.wait_for_task_completion(job.task)
		var pdx_building := name not in ["flag","capital_indicator","coin","tradenode","tradenode_terrain"] and not "_traderoute_" in name
		var animated_bounds := AABB()
		var animated := false
		if name == "flag":
			flag_clip = {"fps":0.0}
		for part: Array in job.result:
			var mat: ShaderMaterial = surfaces.for_surface(path.get_base_dir(),part[0],layer_id,pdx_building,_surface_shader)
			for key: String in _environment:
				mat.set_shader_parameter(key,_environment[key])
			var clip: Dictionary = part[2]
			if not clip.is_empty():
				var motion := ImageTexture.create_from_image(clip.image)
				animated_bounds = animated_bounds.merge(clip.bounds) if animated else clip.bounds
				animated = true
				if name == "flag":
					flag_clip = {"fps":clip.fps,"texture":motion}
				else:
					mat = _copy_surface(mat, mat.shader)
					mat.set_shader_parameter("cloth_frames",motion)
					mat.set_shader_parameter("clip_fps",clip.fps)
					_animated_materials.append(mat)
			var flags := MODEL_FX.FOOTING_FORMAT if part[1][Mesh.ARRAY_CUSTOM0] != null else 0
			mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES,part[1],[],{},flags)
			mesh.surface_set_material(mesh.get_surface_count()-1,mat)
		if name == "flag" and flag_clip.fps == 0.0:
			push_warning("缺少旗帜的骨骼或待机动画：" + path)
		if animated:
			mesh.custom_aabb = mesh.get_aabb().merge(animated_bounds)
			mesh.set_meta("motion_bounds", animated_bounds)
		_jobs.erase(mesh_key)
		meshes[mesh_key] = mesh if mesh.get_surface_count() > 0 else null
		if meshes[mesh_key] == null:
			push_warning("省份模型没有可用网格：" + path)
	return meshes[mesh_key]


## 反射参数列表会等待渲染线程。每个程序只读一次，纹理与季节参数仍取当前材质。
func _copy_surface(source: ShaderMaterial, shader: Shader) -> ShaderMaterial:
	if not _surface_uniforms.has(source.shader):
		_surface_uniforms[source.shader] = source.shader.get_shader_uniform_list()
	var mat := ShaderMaterial.new()
	mat.shader = shader
	for property: Dictionary in _surface_uniforms[source.shader]:
		var value: Variant = source.get_shader_parameter(property.name)
		if value != null:
			mat.set_shader_parameter(property.name, value)
	return mat


func flag_material(tag: String) -> Material:
	if not flag_materials.has(tag):
		var flag := model("flag")
		if flag == null:
			return null
		var original: ShaderMaterial = flag.surface_get_material(0)
		var mat := _copy_surface(original, MODEL_FX.with_mesh(_flag_shader,original.get_meta("pdx_effect",{})))
		mat.set_shader_parameter("national_flag",true)
		mat.set_shader_parameter("banner",banners.get_banner(root,tag))
		if flag_clip.fps > 0.0:
			mat.set_shader_parameter("cloth_frames",flag_clip.texture)
			mat.set_shader_parameter("clip_fps",flag_clip.fps)
		flag_materials[tag] = mat
	return flag_materials[tag]


## 返回模型按实际比例和角度得到的水平占地。
func _footprint(mesh: ArrayMesh, factor: float, yaw: float) -> Rect2:
	var b: AABB = Transform3D(Basis(Vector3.UP,yaw).scaled(Vector3.ONE*factor),Vector3.ZERO) * mesh.get_aabb()
	return Rect2(Vector2(b.position.x,b.position.z),Vector2(b.size.x,b.size.z))


func _dry_plot(province: int, origin: Vector2, box: Rect2) -> bool:
	var start := Vector2i((origin+box.position).floor())
	var end := Vector2i((origin+box.end).ceil())
	return GameSession.session.settlement_plot_dry(province,Rect2i(start,end-start))


## 包围矩形跨岸时，只检查与旋转地基实际相交的地图像素。
func _dry_rotated_plot(province: int, origin: Vector2, bounds: Rect2, base: Rect2, yaw: float, outline := PackedVector2Array()) -> bool:
	var start := Vector2i((origin+bounds.position).floor())
	var end := Vector2i((origin+bounds.end).ceil())
	var margin := (absf(cos(yaw))+absf(sin(yaw)))*.5
	var half := base.size*.5+Vector2.ONE*margin
	var center := base.get_center()
	for y in range(start.y,end.y):
		var first := end.x
		var last := start.x
		for x in range(start.x,end.x):
			var cell := ((Vector2(x,y)+Vector2(.5,.5)-origin).rotated(yaw)-center).abs()
			if cell.x < half.x and cell.y < half.y:
				first = mini(first,x)
				last = x+1
		if first < last and not GameSession.session.settlement_plot_dry(province,Rect2i(first,y,last-first,1)):
			if outline.is_empty(): return false
			for x in range(first,last):
				if not GameSession.session.settlement_plot_dry(province,Rect2i(x,y,1,1)) and _overlaps(outline,Rect2(Vector2(x,y)-origin,Vector2.ONE)):
					return false
	return true


func _district_names(districts: Vector3i) -> Array[String]:
	var names: Array[String] = []
	for i in 3:
		if districts[i] > 0:
			names.append("%s_building_%02d" % [["tax","production","manpower"][i],districts[i]])
	return names


func requirements(group: int, rows: Array) -> Dictionary:
	var names := {}
	for row: Dictionary in rows:
		if group == 0 or group == 2 or row.has("work"):
			names["%s_city_%d" % [row.style,row.tier]] = true
			if row.has("work"):
				for name: String in row.work: names[name] = true
			if group == 2:
				for grade in range(1,5):
					for variant in range(1,5):
						var house := "%s_house_%d_%d" % [row.style,grade,variant]
						if grade <= row.budget and catalog.has(house): names[house] = true
				for name: String in _district_names(row.districts): names[name] = true
			if not row.fort.is_empty(): names[row.fort] = true
			for landmark: Dictionary in urban.get(row.province,[]): names[landmark.model] = true
		elif group == 3:
			names.flag = true
			if row.capital: names.capital_indicator = true
		else:
			names[row.model] = true
	return names


## 按原版四邻入列顺序走各圈；镜像地图 Z 轴后，对应北、南、东、西。
static func _street_ring(distance: int) -> Array[Vector2i]:
	var cells: Array[Vector2i] = []
	for side: int in [-1,1]:
		for x in distance:
			var z := side*(distance-x)
			cells.append(Vector2i(x,z))
			if x != 0: cells.append(Vector2i(-x,z))
	cells.append(Vector2i(distance,0))
	cells.append(Vector2i(-distance,0))
	return cells


## 只取地面以上的城墙轮廓。倾斜的墙角、地下台基外沿不占满整个矩形。
func _fort_outline(mesh: ArrayMesh) -> PackedVector2Array:
	if not mesh.has_meta("fort_outline"):
		var points := PackedVector2Array()
		for i in mesh.get_surface_count():
			for vertex: Vector3 in mesh.surface_get_arrays(i)[Mesh.ARRAY_VERTEX]:
				if vertex.y >= 0.: points.append(Vector2(vertex.x,vertex.z))
		mesh.set_meta("fort_outline",Geometry2D.convex_hull(points))
	return mesh.get_meta("fort_outline")


static func _overlaps(outline: PackedVector2Array, box: Rect2) -> bool:
	var corners := PackedVector2Array([box.position,Vector2(box.end.x,box.position.y),
		box.end,Vector2(box.position.x,box.end.y)])
	return not Geometry2D.intersect_polygons(outline,corners).is_empty()


func _reserve_landmark(row: Dictionary, center: Vector2, yaw: float, plots: Array[Rect2]) -> void:
	var mesh := model(row.model)
	if mesh == null: return
	var width: float = _environment.dimensions.x
	var source := Vector2(row.site.x,row.site.y)-center
	source.x = wrapf(source.x,-width*.5,width*.5)
	var footprint := _footprint(mesh,row.landmark_scale,row.site.w-yaw)
	footprint.position += source.rotated(yaw)
	plots.append(footprint)


## 城心需要校验完整占地；民居和发展建筑已经按旋转街格通过地形检查。
func _piece(row: Dictionary, name: String, at: Vector2, heading: float, plots: Array[Rect2], hub := false) -> Array:
	var mesh := model(name)
	if mesh == null: return []
	var factor: float = catalog[name].scale
	var local := Rect2(at-Vector2(.5,.5),Vector2.ONE)
	for other: Rect2 in plots:
		if local.intersects(other): return []
	if hub:
		var site: Vector4 = row.site
		var point := Vector2(site.x,site.y)+at.rotated(-site.w)
		var yaw := heading+site.w
		var bounds := _footprint(mesh,factor,yaw)
		if not _dry_plot(row.province,point,bounds) and not _dry_rotated_plot(row.province,point,bounds,_footprint(mesh,factor,0.),yaw):
			return []
		plots.append(local)
	return [mesh,factor,at,heading]


func _fort_at(row: Dictionary, at: Vector2, heading: float, plots: Array[Rect2]) -> Array:
	var mesh := model(row.fort)
	if mesh == null: return []
	var factor: float = catalog[row.fort].scale
	var site: Vector4 = row.site
	var yaw := heading+site.w
	var point := Vector2(site.x,site.y)+at.rotated(-site.w)
	var bounds := _footprint(mesh,factor,yaw)
	var outline := Transform2D(-heading,Vector2.ZERO).scaled(Vector2.ONE*factor) * _fort_outline(mesh)
	if not _dry_plot(row.province,point,bounds):
		var ground := Transform2D(-site.w,Vector2.ZERO) * outline
		if not _dry_rotated_plot(row.province,point,bounds,_footprint(mesh,factor,0.),yaw,ground):
			return []
	var walls := Transform2D(0.,at) * outline
	for plot: Rect2 in plots:
		if _overlaps(walls,plot): return []
	return [mesh,factor,at,heading]


## 原版以省份编号初始化随机序列，每个抽样合并两次更新的高 15 位。
static func _city_roll(state: int) -> Vector2i:
	var first := (state*214013+2531011)&0xffffffff
	var second := (first*214013+2531011)&0xffffffff
	return Vector2i(second,((first >> 16)&0x7fff)|(((second >> 16)&0x7fff) << 15))


static func _house_grade(budget: int, at: Vector2) -> int:
	var grade := clampi(floori(float(budget)/at.length())+1,1,4)
	while grade > 1 and grade*3 >= budget: grade -= 1
	return grade


## 地块或建设数据未变化时，堡垒与城区共享同一份布局。
func layout(row: Dictionary, full := true) -> Dictionary:
	var province: int = row.province
	var signature := [row.site,row.style,row.tier,row.budget,row.districts,row.fort]
	var plan: Dictionary = layouts.get(province,{})
	if plan.is_empty() or plan.key != signature or (row.has("work") and plan.get("work") != row.work):
		plan = _layout_core(row,signature)
		layouts[province] = plan
	if full and plan.has("pending"):
		# 堡垒的城墙外沿会伸入相邻街格，不应把已排好的塔楼挤回居民区。
		for lot: Array in plan.pending:
			var piece := _piece(row,lot[0],lot[1],lot[2],plan.plots)
			if not piece.is_empty(): plan.city.append(piece)
		plan.erase("pending")
		plan.erase("plots")
	return plan


func _layout_core(row: Dictionary, signature: Array) -> Dictionary:
	var site: Vector4 = row.site
	var city := []
	var fort := []
	var plots: Array[Rect2] = []
	for landmark: Dictionary in urban.get(row.province,[]):
		_reserve_landmark(landmark,Vector2(site.x,site.y),site.w,plots)
	var center_name := "%s_city_%d" % [row.style,row.tier]
	var limit := _street_limit(row.budget)
	var origin := Vector2.ZERO
	var hub := _piece(row,center_name,origin,0.,plots,true)
	if hub.is_empty() and catalog.has(center_name):
		hub = _nearby_piece(row,center_name,origin,0.,limit,plots)
	if not hub.is_empty():
		city.append(hub)
	plots.append(FLAG_PLAZA)
	var plan := {"key":signature,"city":city,"fort":fort,"plots":plots,"pending":[]}
	_fill_streets(row,plan)
	return plan


func _street_limit(budget: int) -> int:
	return clampi(ceili(sqrt(float(budget)*2.))+2,5,24)


## 只在锚点放不下时由近及远找城心地块。
func _nearby_piece(row: Dictionary, name: String, origin: Vector2, heading: float, limit: int, plots: Array[Rect2]) -> Array:
	for distance in range(1,limit+1):
		for cell: Vector2i in _street_ring(distance):
			var piece := _piece(row,name,origin+Vector2(cell),heading,plots,true)
			if not piece.is_empty(): return piece
	return []


## 先按四邻扩展住宅，再沿外圈倒取堡垒与发展建筑的地块。远景只记地块，不加载民房模型。
func _fill_streets(row: Dictionary, plan: Dictionary) -> void:
	var province: int = row.province
	var site: Vector4 = row.site
	var center := Vector2(site.x,site.y)
	var axis := Vector2(.5,0.).rotated(-site.w)
	var budget: int = row.budget
	var state := province
	var districts := _district_names(row.districts)
	var need_fort := not str(row.fort).is_empty() and catalog.has(row.fort)
	const STEPS := [Vector2i.UP,Vector2i.DOWN,Vector2i.RIGHT,Vector2i.LEFT]
	var queue: Array[Vector2i] = []
	queue.assign(STEPS)
	var seen := {Vector2i.ZERO:true}
	for step: Vector2i in STEPS: seen[step] = true
	var sites_left: int = row.work.size() if row.has("work") else 0
	var occupied: Array[Rect2] = []
	var footprints: Array[Rect2] = []
	var spare := PackedVector2Array()
	if sites_left:
		plan.work = row.work
		plan.sites = PackedVector2Array()
		for name: String in row.work:
			var mesh := model(name)
			footprints.append(_footprint(mesh,catalog[name].scale,0.) if mesh != null else Rect2())
	var cursor := 0
	var pick := -1
	while cursor < queue.size() and (budget > 0 or need_fort or not districts.is_empty() or sites_left > 0):
		if budget <= 0:
			pick = queue.size()-1 if pick < 4 else maxi(pick-4,cursor)
			var swap := queue[pick]
			queue[pick] = queue[cursor]
			queue[cursor] = swap
		var cell := queue[cursor]
		cursor += 1
		var at := Vector2(cell)
		var point := center+at.rotated(-site.w)
		# 入列与建造是两步。沿海不可建的格子也参与排队，不能改变下一圈的取位顺序。
		for step: Vector2i in STEPS:
			var next := cell+step
			if absi(next.x) > 25 or absi(next.y) > 25 or seen.has(next): continue
			seen[next] = true
			queue.append(next)
		if not GameSession.session.settlement_cell_dry(province,point,axis,true):
			continue
		if budget <= 0 and not need_fort and districts.is_empty():
			# EU4 0x1413253D3：沿街区队列倒取空格，朝城外再偏移半格。
			var anchor := point + (point - center).normalized() * 0.5
			var box := footprints[occupied.size()]
			box.position += anchor
			# 相邻街格放不下两座施工模型时继续取格，窄岛保留原候选。
			if occupied.any(func(other: Rect2) -> bool: return box.intersects(other)):
				if spare.size() < sites_left: spare.append(anchor)
				continue
			occupied.append(box)
			plan.sites.append(anchor)
			sites_left -= 1
			continue
		var choice := _city_roll(state)
		if budget > 0:
			var grade := _house_grade(budget,Vector2(cell))
			var turn := _city_roll(choice.x)
			state = turn.x
			var name := "%s_house_%d_%d" % [row.style,grade,1+(choice.y&3)]
			plan.pending.append([name,at,float(turn.y&3)*PI*.5])
			budget -= grade
			continue
		var heading := -deg_to_rad(choice.y % 360)
		if need_fort:
			var fort := _fort_at(row,at,heading,plan.plots)
			if fort.is_empty(): continue
			plan.fort.append(fort)
			need_fort = false
		else:
			plan.pending.append([districts.pop_front(),at,heading])
		state = choice.x
	for i in mini(sites_left,spare.size()):
		plan.sites.append(spare[i])
	# 小岛或窄海岸没有完整外圈时，先让出最外围的住宅用地。
	if need_fort:
		var heading := -deg_to_rad(_city_roll(state).y % 360)
		for i in range(plan.pending.size()-1,-1,-1):
			var fort := _fort_at(row,plan.pending[i][1],heading,plan.plots)
			if not fort.is_empty():
				plan.fort.append(fort)
				plan.pending.remove_at(i)
				break
	for i in mini(districts.size(),plan.pending.size()):
		var choice := _city_roll(state)
		var lot: Array = plan.pending[-i-1]
		lot[0] = districts[i]
		lot[2] = -deg_to_rad(choice.y % 360)
		state = choice.x
