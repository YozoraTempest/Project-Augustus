# SPDX-License-Identifier: GPL-3.0-only
extends Node3D

const TILE := 128
# 由远到近：堡垒、港口、城镇、国旗及王冠。
const ZOOM := [4.0,6.0,7.5,9.0]
var assets: RefCounted
var twin: Node3D
var light: DirectionalLight3D
var active := {}
var cache := {}
var revision := 0
var _ranges: Array = []
var _levels := -1
var _refresh_queued := false
var _pending := {}
var _warm_levels := -1
const STREAM_USEC := 2800


func bind(library: RefCounted, neighbor: Node3D, sun: DirectionalLight3D) -> void:
	assets = library
	light = sun
	twin = Node3D.new()
	neighbor.add_child(twin)
	GameSession.world_changed.connect(invalidate)
	GameSession.clock_changed.connect(invalidate)


func invalidate() -> void:
	revision += 1
	if not _refresh_queued:
		_refresh_queued = true
		_refresh_visible.call_deferred()


func _refresh_visible() -> void:
	_refresh_queued = false
	for key: Vector3i in active:
		_queue_tile(key)


## rect 是相机可见的地面范围，wrap 是另一份地图的 X 偏移。整批移出范围就不提交。
func update_view(rect: Rect2, map_size: Vector2, wrap: float, zoom: float, playing: bool) -> void:
	var levels := 0
	for threshold: float in ZOOM:
		if zoom >= threshold:
			levels += 1
	if not playing:
		levels = mini(levels,3)
	light.shadow_enabled = levels > 0
	var warm := levels
	if levels < (4 if playing else 3) and zoom >= ZOOM[levels]*.84:
		warm += 1
	var ranges := []
	if warm > 0:
		var domain := Rect2(Vector2.ZERO,map_size)
		for shift: float in [0.0,wrap]:
			var area := Rect2(rect.position - Vector2(shift,0),rect.size).intersection(domain)
			if area.has_area():
				var begin := Vector2i((area.position / TILE).floor())
				var end := Vector2i((area.end / TILE).ceil())
				ranges.append(Rect2i(begin,end-begin))
	if ranges == _ranges and levels == _levels and warm == _warm_levels: return
	_ranges = ranges
	_levels = levels
	_warm_levels = warm
	var next := {}
	var wanted := {}
	for region: Rect2i in ranges:
		for y in range(region.position.y,region.end.y):
			for x in range(region.position.x,region.end.x):
				for group in warm:
					var key := Vector3i(x,y,group)
					wanted[key] = true
					if group < levels: next[key] = true
	for key: Vector3i in active:
		if not next.has(key) and cache.has(key):
			for node: Node3D in cache[key].nodes: node.hide()
	for key: Vector3i in _pending.keys():
		if not wanted.has(key): _discard_job(key)
	active = next
	for key: Vector3i in wanted:
		if cache.has(key) and cache[key].version == revision:
			if active.has(key):
				for node: Node3D in cache[key].nodes: node.show()
		else:
			_queue_tile(key)


func _discard_job(key: Vector3i) -> void:
	for node: Node3D in _pending[key].get("staged",[]): node.free()
	_pending.erase(key)


func _queue_tile(key: Vector3i) -> void:
	if not _pending.has(key): _pending[key] = {}
	set_process(true)


## 新区按帧预算备好整块实例再显示；缓存回访在 update_view 直接显隐，不经过任务队列。
func _process(_delta: float) -> void:
	var deadline := Time.get_ticks_usec()+STREAM_USEC
	var keys := _pending.keys()
	for visible_first: bool in [true,false]:
		for key: Vector3i in keys:
			if active.has(key) != visible_first: continue
			_advance_tile(key,deadline)
			if Time.get_ticks_usec() >= deadline: return
	set_process(not _pending.is_empty())


func _advance_tile(key: Vector3i, deadline: int) -> void:
	var entry: Dictionary = cache.get(key,{})
	var job: Dictionary = _pending[key]
	if job.get("version",-1) != revision:
		var rows := GameSession.session.settlement_tile(Vector2i(key.x,key.y),key.z)
		if key.z == 1:
			for landmark: Dictionary in assets.landmarks.get(Vector2i(key.x,key.y),[]):
				if landmark.host <= 0 or GameSession.session.get_province_owner(landmark.host).is_empty():
					rows.append(landmark)
		if not entry.is_empty() and entry.rows == rows:
			entry.version = revision
			if active.has(key):
				for node: Node3D in entry.nodes: node.show()
			_discard_job(key)
			return
		if job.is_empty() or job.rows != rows:
			_discard_job(key)
			job = {"rows":rows,"names":assets.requirements(key.z,rows),"index":0,"batches":{}}
			_pending[key] = job
		job.version = revision
	if not job.names.is_empty():
		if not assets.prepare(job.names,deadline): return
		job.names.clear()
	while job.index < job.rows.size():
		_collect(key.z,job.rows[job.index],job.batches)
		job.index += 1
		if Time.get_ticks_usec() >= deadline: return
	if not job.has("staged"):
		job.staged = []
		job.uploads = []
		for mesh: ArrayMesh in job.batches:
			for material in job.batches[mesh]:
				job.uploads.append([mesh,material,job.batches[mesh][material]])
		if not job.uploads.is_empty():
			for parent: Node3D in [self,twin]:
				var stand := Node3D.new()
				stand.hide()
				parent.add_child(stand)
				job.staged.append(stand)
	while not job.uploads.is_empty():
		var part: Array = job.uploads.pop_back()
		_upload(key.z,part[0],part[1],part[2],job.staged)
		if Time.get_ticks_usec() >= deadline and not job.uploads.is_empty(): return
	var nodes: Array = job.staged
	if active.has(key):
		for node: Node3D in nodes: node.show()
	if not entry.is_empty():
		for node: Node3D in entry.nodes: node.free()
	cache[key] = {"rows":job.rows,"nodes":nodes,"version":revision}
	_pending.erase(key)


func _collect(group: int, row: Dictionary, batches: Dictionary) -> void:
	var site: Vector4 = row.site
	var p := Vector2(site.x,site.y)
	if group == 0 or group == 2:
		var yaw := site.w - (.56 + .19*sin(row.province*2.4))
		var plan: Dictionary = assets.layout(row.style,row.tier,row.districts,row.fort,row.province,yaw,site)
		var box: Rect2 = plan.box
		var fit: float = assets.town_fit(box,yaw,site.z)
		var parts: Array = plan.fort if group == 0 else plan.city
		for piece: Array in parts:
			var offset: Vector2 = piece[2]-box.get_center()
			_add(batches,piece[0],null,p+offset.rotated(-yaw)*fit,yaw+piece[3],piece[1]*fit)
	elif group == 3:
		p += Vector2(.80,.53) * site.z
		var flag: ArrayMesh = assets.model("flag")
		if flag != null:
			_add(batches,flag,assets.flag_material(row.tag),p,0.,assets.catalog.flag.scale)
			if row.capital:
				var crown: ArrayMesh = assets.model("capital_indicator")
				if crown != null:
					_add(batches,crown,null,p,0.,assets.catalog.capital_indicator.scale,5.8)
	else:
		var mesh: ArrayMesh = assets.model(row.model)
		if mesh == null:
			return
		var scale_factor: float = row.get("landmark_scale",assets.catalog[row.model].scale * 1.3)
		_add(batches,mesh,null,p,site.w,scale_factor,site.z if row.has("landmark_scale") else 0.)


## 同一块的网格按预算上传，两份地图共享缓冲，资源就绪后整块同时显现。
func _upload(group: int, mesh: ArrayMesh, material: Material, poses: Array, nodes: Array) -> void:
	var mm := MultiMesh.new()
	mm.transform_format = MultiMesh.TRANSFORM_3D
	mm.mesh = mesh
	mm.instance_count = poses.size()
	var box := mesh.get_aabb()
	var bounds: AABB = poses[0] * box
	for i in poses.size():
		mm.set_instance_transform(i,poses[i])
		bounds = bounds.merge(poses[i]*box)
	mm.custom_aabb = bounds.grow(.1)
	for node: Node3D in nodes:
		var batch := MultiMeshInstance3D.new()
		batch.multimesh = mm
		batch.material_override = material
		batch.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_DOUBLE_SIDED if group != 3 else GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		node.add_child(batch)


func _add(groups: Dictionary, mesh: ArrayMesh, material: Material, point: Vector2, yaw: float, scale_factor: float, lift := 0.) -> void:
	if not groups.has(mesh):
		groups[mesh] = {}
	if not groups[mesh].has(material):
		groups[mesh][material] = []
	var height: float = GameSession.relief.altitude(point)
	groups[mesh][material].append(Transform3D(Basis(Vector3.UP,yaw).scaled(Vector3.ONE*scale_factor),Vector3(point.x,height+lift,point.y)))

