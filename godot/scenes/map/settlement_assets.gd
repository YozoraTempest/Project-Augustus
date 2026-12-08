# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const PDX := preload("res://scenes/map/forest.gd")
var catalog: Dictionary
var root: String
var banners: UiFlagCache
var meshes := {}
var _jobs := {}
var surfaces: RefCounted
var landmarks: Dictionary
var urban := {}
var towns := {}
var layouts := {}
var flag_materials := {}
var flag_clip := {}


func _init(directory: String, definitions: Dictionary) -> void:
	root = directory
	catalog = definitions
	surfaces = preload("res://scenes/map/model_materials.gd").new(root)
	landmarks = preload("res://scenes/map/map_landmarks.gd").index(root,catalog,GameSession.relief.dimensions,urban)
	banners = UiFlagCache.new(GameSession.assets)


## 后台读取模型并解码顶点。每个压缩包任务使用自己的读取器；上传材质和网格由主线程完成。
static func _decode(path: String, file: String, archive: String, bytes: PackedByteArray, output: Array) -> void:
	if not archive.is_empty():
		var reader := ZIPReader.new()
		if reader.open(archive) == OK: bytes = reader.read_file(path,false)
	elif not file.is_empty():
		bytes = FileAccess.get_file_as_bytes(file)
	var parts := PDX._parts(bytes,true)
	for diffuse: String in parts:
		for record: Dictionary in parts[diffuse]:
			output.append([record,PDX._mesh_arrays(record,true)])


func _request(name: String) -> void:
	if not catalog.has(name): return
	var def: Dictionary = catalog[name]
	var path: String = def.file
	if meshes.has(path) or _jobs.has(path): return
	var archive: String = def.get("archive","")
	var file := ""
	var bytes := PackedByteArray()
	if archive.is_empty():
		var relative := path.simplify_path()
		if relative.begins_with("gfx/") and FileAccess.file_exists(root.path_join(relative)):
			file = root.path_join(relative)
		else:
			bytes = GameSession.assets.read_content_bytes(root,path)
	var result := []
	var task := WorkerThreadPool.add_task(_decode.bind(path,file,archive,bytes,result),false,"Map model: "+path.get_file())
	_jobs[path] = [task,result]


func _notification(what: int) -> void:
	if what == NOTIFICATION_PREDELETE:
		for job: Array in _jobs.values():
			WorkerThreadPool.wait_for_task_completion(job[0])


## 调用方先请求整个分块的共享资源，再在每帧预算内提交已解码网格。
func prepare(names: Dictionary, deadline: int) -> bool:
	for name: String in names:
		_request(name)
	var ready := true
	for name: String in names:
		if not catalog.has(name): continue
		var path: String = catalog[name].file
		if not _jobs.has(path): continue
		if not WorkerThreadPool.is_task_completed(_jobs[path][0]) or Time.get_ticks_usec() >= deadline:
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
	if not meshes.has(path):
		var mesh := ArrayMesh.new()
		var pack: ZIPReader = def.get("pack")
		_request(name)
		var job: Array = _jobs[path]
		WorkerThreadPool.wait_for_task_completion(job[0])
		for part: Array in job[1]:
			var mat: ShaderMaterial = surfaces.for_surface(path.get_base_dir(),part[0],pack)
			mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES,part[1])
			mesh.surface_set_material(mesh.get_surface_count()-1,mat)
		_jobs.erase(path)
		meshes[path] = mesh if mesh.get_surface_count() > 0 else null
		if meshes[path] == null:
			push_warning("省份模型没有可用网格：" + path)
	return meshes[path]


func flag_material(tag: String) -> Material:
	if not flag_materials.has(tag):
		var flag := model("flag")
		if flag == null:
			return null
		if flag_clip.is_empty():
			var path: String = catalog.flag.file
			flag_clip = preload("res://scenes/map/flag_motion.gd").bake(GameSession.assets.read_content_bytes(root,path),
				GameSession.assets.read_content_bytes(root,path.get_basename()+"_idle.anim"))
			if flag_clip.is_empty():
				push_warning("缺少旗帜的骨骼或待机动画：" + path)
				flag_clip = {"fps":0.0}
			else:
				flag.custom_aabb = flag.get_aabb().merge(flag_clip.bounds)
		var mat: ShaderMaterial = flag.surface_get_material(0).duplicate()
		mat.set_shader_parameter("national_flag",true)
		mat.set_shader_parameter("banner",banners.get_banner(root,tag))
		if flag_clip.fps > 0.0:
			mat.set_shader_parameter("cloth_frames",flag_clip.texture)
			mat.set_shader_parameter("clip_fps",flag_clip.fps)
		flag_materials[tag] = mat
	return flag_materials[tag]


## 取变换后的模型水平包围盒，以实际占地沿街拼接民居、中心建筑和堡垒。
func _footprint(mesh: ArrayMesh, factor: float, yaw: float) -> Rect2:
	var b: AABB = Transform3D(Basis(Vector3.UP,yaw).scaled(Vector3.ONE*factor),Vector3.ZERO) * mesh.get_aabb()
	return Rect2(Vector2(b.position.x,b.position.z),Vector2(b.size.x,b.size.z))


func _pack(box: Rect2, occupied: Array, target: Vector2, wall := false, dry := Callable()) -> Vector2:
	if occupied.is_empty():
		return Vector2.ZERO if not dry.is_valid() or dry.call(Vector2.ZERO) else Vector2.INF
	var best := Vector2.INF
	var cost := INF
	for prev: Rect2 in occupied:
		var mid := prev.get_center()
		var half := (prev.size+box.size)*.5+Vector2(.065,.065)
		for side: Vector2 in [Vector2(half.x,0),Vector2(-half.x,0),Vector2(0,half.y),Vector2(0,-half.y)]:
			var center := mid+side
			var d := (center-target)*Vector2(1.,1.14)
			var candidate := Rect2(center-box.size*.5,box.size)
			var clear := true
			var contact := 0.
			for other: Rect2 in occupied:
				if candidate.intersects(other):
					clear = false
					break
				if wall:
					var shared := candidate.grow(.08).intersection(other)
					if shared.has_area(): contact += maxf(shared.size.x,shared.size.y)
			var score := d.length_squared() - contact*box.size.length()
			if clear and score < cost and (not dry.is_valid() or dry.call(candidate.position-box.position)):
				cost = score
				best = candidate.position-box.position
	return best


func _town_names(style: String, tier: int, districts: Vector3i) -> Array:
	var names := ["%s_city_%d" % [style,tier]]
	for i in [4,9,17][tier-1]:
		names.append("%s_house_%d_%d" % [style,tier,1+i%4])
	for i in 3:
		if districts[i] > 0:
			names.append("%s_building_%02d" % [["tax","production","manpower"][i],districts[i]])
	return names


func requirements(group: int, rows: Array) -> Dictionary:
	var names := {}
	for row: Dictionary in rows:
		if group == 0 or group == 2:
			for name: String in _town_names(row.style,row.tier,row.districts): names[name] = true
			if not row.fort.is_empty(): names[row.fort] = true
			for landmark: Dictionary in urban.get(row.province,[]): names[landmark.model] = true
		elif group == 3:
			names.flag = true
			if row.capital: names.capital_indicator = true
		else:
			names[row.model] = true
	return names


func _town(style: String, tier: int, districts: Vector3i) -> Dictionary:
	var key := [style,tier,districts]
	if towns.has(key): return towns[key]
	var pieces := []
	var occupied := []
	var names := _town_names(style,tier,districts)
	var count: int = [4,9,17][tier-1]
	var whole := Rect2()
	var first := 0
	if districts != Vector3i.ZERO:
		var core := _town(style,tier,Vector3i.ZERO)
		pieces = core.pieces.duplicate()
		occupied = core.plots.duplicate()
		whole = core.box
		first = count+1
	for i in range(first,names.size()):
		var name: String = names[i]
		var mesh := model(name)
		if mesh == null:
			continue
		var factor: float = catalog[name].scale * 1.35
		var yaw := [0.,PI,-.04,PI*.5][i%4] as float
		var box := _footprint(mesh,factor,yaw)
		var target := Vector2(.25,-.10) if i<=count else [Vector2(-2,-2),Vector2(-2,1.8),Vector2(2,1.8)][i-count-1] as Vector2
		var at := _pack(box,occupied,target)
		box.position += at
		whole = box if occupied.is_empty() else whole.merge(box)
		occupied.append(box)
		pieces.append([mesh,factor,at,yaw])
	towns[key] = {"pieces":pieces,"box":whole,"plots":occupied}
	return towns[key]


## 城区和堡垒按同一块已知干地缩放；奇观不能改变它们的位置或尺寸。
static func town_fit(box: Rect2, yaw: float, radius: float) -> float:
	var edge := box.size*.5
	var c := absf(cos(yaw))
	var s := absf(sin(yaw))
	return minf(1.,radius*.96/maxf(.01,maxf(c*edge.x+s*edge.y,s*edge.x+c*edge.y)))


func _dry_position(at: Vector2, world_box: Rect2, province: int, site: Vector4, yaw: float, center: Vector2, fit: float) -> bool:
	var origin := Vector2(site.x,site.y)+(at-center).rotated(-yaw)*fit
	var start := Vector2i((origin+world_box.position).floor())
	var end := Vector2i((origin+world_box.end).ceil())
	return GameSession.session.settlement_plot_dry(province,Rect2i(start,end-start))


## 同一省的地块、城级、文化、街区和堡垒不变时，直接复用上次成功的奇观摆位。
func layout(style: String, tier: int, districts: Vector3i, fort: String, province: int, yaw: float, site: Vector4) -> Dictionary:
	var key := [style,tier,districts,fort,province,site,yaw] if urban.has(province) else [style,tier,districts,fort]
	if layouts.has(key):
		return layouts[key]
	var town := _town(style,tier,districts)
	var area: Rect2 = town.box
	var plots: Array = town.plots.duplicate()
	var city: Array = town.pieces.duplicate()
	var castle := []
	if not fort.is_empty():
		var mesh := model(fort)
		if mesh != null:
			var factor: float = catalog[fort].scale * 1.35
			var box := _footprint(mesh,factor,0.)
			var at := _pack(box,town.plots,area.get_center()+area.size*Vector2(.24,-.4),true)
			box.position += at
			castle.append([mesh,factor,at,0.0])
			plots.append(box)
			area = area.merge(box)
	for row: Dictionary in urban.get(province,[]):
		var mesh := model(row.model)
		if mesh == null: continue
		var angle: float = row.site.w-yaw
		var fit := town_fit(area,yaw,site.z)
		for fraction: float in [1.,.90,.80,.70,.60,.50,.40,.30,.20,.12,.06]:
			var factor: float = row.landmark_scale*fraction/fit
			var box := _footprint(mesh,factor,angle)
			var world_box := _footprint(mesh,factor*fit,yaw+angle)
			var dry := _dry_position.bind(world_box,province,site,yaw,area.get_center(),fit)
			var at := _pack(box,plots,town.box.get_center()-town.box.size*.18,true,dry)
			if not at.is_finite(): continue
			box.position += at
			city.append([mesh,factor,at,angle])
			plots.append(box)
			break
	layouts[key] = {"city":city,"fort":castle,"box":area}
	return layouts[key]

