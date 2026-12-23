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
var urban := {}
var layouts := {}
var flag_materials := {}
var flag_clip := {}
var _environment := {}
var _animated_materials: Array[ShaderMaterial] = []
var _surface_shader: Shader
var _flag_shader: Shader


func _init(directory: String, definitions: Dictionary) -> void:
	root = directory
	catalog = definitions
	surfaces = preload("res://scenes/map/model_materials.gd").new(root)
	var surface := GameSession.renderer.get_surface_details()
	var surface_graphics: Dictionary = surface.get("graphics", {})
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
					mat = mat.duplicate()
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


func flag_material(tag: String) -> Material:
	if not flag_materials.has(tag):
		var flag := model("flag")
		if flag == null:
			return null
		var original: ShaderMaterial = flag.surface_get_material(0)
		var mat := ShaderMaterial.new()
		mat.shader = MODEL_FX.with_mesh(_flag_shader,original.get_meta("pdx_effect",{}))
		for property: Dictionary in original.shader.get_shader_uniform_list():
			var key: String = property.name
			var value: Variant = original.get_shader_parameter(key)
			if value != null: mat.set_shader_parameter(key,value)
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


func _district_names(districts: Vector3i) -> Array[String]:
	var names: Array[String] = []
	for i in 3:
		if districts[i] > 0:
			names.append("%s_building_%02d" % [["tax","production","manpower"][i],districts[i]])
	return names


func requirements(group: int, rows: Array) -> Dictionary:
	var names := {}
	for row: Dictionary in rows:
		if group == 0 or group == 2:
			names["%s_city_%d" % [row.style,row.tier]] = true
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


func _free(box: Rect2, plots: Array[Rect2]) -> bool:
	for other: Rect2 in plots:
		if box.intersects(other): return false
	return true


func _landmark(row: Dictionary, center: Vector2, yaw: float, plots: Array[Rect2]) -> Array:
	var mesh := model(row.model)
	if mesh == null: return []
	var width: float = _environment.dimensions.x
	var source := Vector2(row.site.x,row.site.y)-center
	source.x = wrapf(source.x,-width*.5,width*.5)
	var reach := 3.5
	var desired := source.limit_length(reach)
	var phase := desired.posmod(.25)
	var angle: float = row.site.w-yaw
	var stock_scale: float = row.landmark_scale
	if desired == source and _dry_plot(row.host,center+source,_footprint(mesh,stock_scale,row.site.w)):
		var offset := source.rotated(yaw)
		var box := _footprint(mesh,stock_scale,angle)
		plots.append(Rect2(offset+box.position,box.size))
		return [mesh,stock_scale,offset,angle,row.site.z]
	for fraction: float in [1.,.9,.8,.7,.6,.5,.4,.3,.2,.12,.06]:
		var factor := stock_scale*fraction
		var local := _footprint(mesh,factor,angle)
		var world := _footprint(mesh,factor,row.site.w)
		var best := desired.rotated(yaw)
		var cost := desired.distance_squared_to(source)
		if _free(Rect2(best+local.position,local.size),plots) and _dry_plot(row.host,center+desired,world):
			plots.append(Rect2(best+local.position,local.size))
			return [mesh,factor,best,angle,row.site.z]
		best = Vector2.INF
		cost = INF
		for z in range(-14,15):
			for x in range(-14,15):
				var at := phase+Vector2(x,z)*.25
				if at.length_squared() > reach*reach+.0001: continue
				var score := at.distance_squared_to(source)
				if score >= cost: continue
				var offset := at.rotated(yaw)
				if not _free(Rect2(offset+local.position,local.size),plots): continue
				if not _dry_plot(row.host,center+at,world): continue
				best = offset
				cost = score
		if best.is_finite():
			plots.append(Rect2(best+local.position,local.size))
			return [mesh,factor,best,angle,row.site.z]
	return []


## 原版城区以单位格排列；仅给城心、独立建筑和奇观保留实际占地。
func _piece(name: String, at: Vector2, heading: float, plots: Array[Rect2], reserve := true) -> Array:
	var mesh := model(name)
	if mesh == null: return []
	var factor: float = catalog[name].scale
	var local := _footprint(mesh,factor,heading)
	local.position += at
	if not _free(local,plots): return []
	if reserve: plots.append(local)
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
	if plan.is_empty() or plan.key != signature:
		plan = _layout_core(row,signature)
		layouts[province] = plan
	if full and plan.has("plots"):
		_fill_streets(row,plan)
	return plan


func _layout_core(row: Dictionary, signature: Array) -> Dictionary:
	var province: int = row.province
	var site: Vector4 = row.site
	var yaw := site.w
	var center := Vector2(site.x,site.y)
	var axis := Vector2(.5,0.).rotated(-yaw)
	var city := []
	var fort := []
	var plots: Array[Rect2] = [FLAG_PLAZA]
	var center_name := "%s_city_%d" % [row.style,row.tier]
	var mesh := model(center_name)
	if mesh != null:
		var factor: float = catalog[center_name].scale
		plots.append(_footprint(mesh,factor,0.))
		city.append([mesh,factor,Vector2.ZERO,0.])
	for landmark: Dictionary in urban.get(province,[]):
		var piece := _landmark(landmark,center,yaw,plots)
		if not piece.is_empty(): city.append(piece)
	var limit := _street_limit(row.budget)
	var valid := {}
	if not row.fort.is_empty():
		var piece := _fort_yard(row,center,axis,limit,plots,valid)
		if not piece.is_empty(): fort.append(piece)
	return {"key":signature,"city":city,"fort":fort,"plots":plots,"valid":valid}


func _street_limit(budget: int) -> int:
	return clampi(ceili(sqrt(float(budget)*2.))+2,5,24)


## 原版先消耗民居预算，再从街区队列末尾回找独立建筑的位置。
func _fort_yard(row: Dictionary, center: Vector2, axis: Vector2, limit: int, plots: Array[Rect2], valid: Dictionary) -> Array:
	var province: int = row.province
	var yaw: float = row.site.w
	var budget: int = row.budget
	var state := province
	var queue: Array[Vector2i] = [Vector2i.ZERO]
	var seen := {Vector2i.ZERO:true}
	var cursor := 0
	while cursor < queue.size() and budget > 0:
		var cell := queue[cursor]
		cursor += 1
		for step: Vector2i in [Vector2i.UP,Vector2i.DOWN,Vector2i.RIGHT,Vector2i.LEFT]:
			var next := cell+step
			if absi(next.x)+absi(next.y) > limit or seen.has(next): continue
			seen[next] = true
			queue.append(next)
		if cell == Vector2i.ZERO: continue
		var at := Vector2(cell)
		var dry: bool = GameSession.session.settlement_cell_dry(province,center+at.rotated(-yaw),axis)
		valid[cell] = dry
		if dry:
			budget -= _house_grade(budget,at)
			state = _city_roll(_city_roll(state).x).x
	var heading := -deg_to_rad(_city_roll(state).y % 360)
	for i in range(queue.size()-1,maxi(cursor,1)-1,-4):
		var cell := queue[i]
		var at := Vector2(cell)
		var dry: bool = GameSession.session.settlement_cell_dry(province,center+at.rotated(-yaw),axis)
		valid[cell] = dry
		if not dry: continue
		var piece := _piece(row.fort,at,heading,plots)
		if not piece.is_empty(): return piece
	for distance in range(1,limit+1):
		for cell: Vector2i in _street_ring(distance):
			var at := Vector2(cell)
			var dry: bool = valid[cell] if valid.has(cell) else GameSession.session.settlement_cell_dry(province,center+at.rotated(-yaw),axis)
			valid[cell] = dry
			if not dry: continue
			var piece := _piece(row.fort,at,heading,plots)
			if not piece.is_empty(): return piece
	return []


func _fill_streets(row: Dictionary, plan: Dictionary) -> void:
	var province: int = row.province
	var site: Vector4 = row.site
	var yaw := site.w
	var center := Vector2(site.x,site.y)
	var axis := Vector2(.5,0.).rotated(-yaw)
	var plots: Array[Rect2] = plan.plots
	var valid: Dictionary = plan.valid
	var city: Array = plan.city
	var budget: int = row.budget
	var state := province
	var remaining := _district_names(row.districts)
	var limit := _street_limit(budget)
	for distance in range(1,limit+1):
		if budget <= 0 and remaining.is_empty(): break
		for cell: Vector2i in _street_ring(distance):
			if budget <= 0 and remaining.is_empty(): break
			var at := Vector2(cell)
			var dry: bool = valid[cell] if valid.has(cell) else GameSession.session.settlement_cell_dry(province,center+at.rotated(-yaw),axis)
			if not dry: continue
			if not remaining.is_empty():
				var piece := _piece(remaining[0],at,0.,plots)
				if not piece.is_empty():
					city.append(piece)
					remaining.pop_front()
					continue
			if budget <= 0: continue
			# 离城心越远越偏向小宅，每档房屋从剩余扩张预算扣除相应点数。
			var grade := _house_grade(budget,at)
			var choice := _city_roll(state)
			var turn := _city_roll(choice.x)
			state = turn.x
			var name := "%s_house_%d_%d" % [row.style,grade,1+(choice.y&3)]
			if not catalog.has(name): continue
			budget -= grade
			var piece := _piece(name,at,float(turn.y&3)*PI*.5,plots,false)
			if not piece.is_empty():
				city.append(piece)
	plan.erase("plots")
	plan.erase("valid")
