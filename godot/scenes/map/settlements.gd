# SPDX-License-Identifier: GPL-3.0-only
extends Node3D

const TILE := 128
const HudChanges := preload("res://scenes/game/hud_changes.gd")
const Trade := preload("res://scenes/map/settlement_trade.gd")
const CameraMotion := preload("res://scenes/map/camera_motion.gd")
const TRADE_STATIONS := 4
const TRADE_PORTS := 5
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
var _restore := {}
var _warm_levels := -1
var _history_revision := 0
var _shown_history := 0
var _exploration := PackedByteArray()
var _exploration_lookup: ImageTexture
var _trade: Node3D
var _show_trade := false
var _show_transport := false
var _trade_view := false
const STREAM_USEC := 2800
const RESTORE_BATCH := 12


func bind(library: RefCounted, neighbor: Node3D, sun: DirectionalLight3D) -> void:
	assets = library
	light = sun
	twin = Node3D.new()
	neighbor.add_child(twin)
	GameSession.world_committed.connect(func(change: Dictionary) -> void:
		if HudChanges.has_domain(change, HudChanges.MAP_CONTROL | HudChanges.CONSTRUCTION | HudChanges.PROVINCE_ECO): invalidate())
	GameSession.scenario_finished.connect(_on_scenario_finished)


func set_player_view(states: PackedByteArray, playing: bool) -> void:
	var exploration := states if playing else PackedByteArray()
	if _exploration != exploration:
		_exploration = exploration.duplicate()
		if _exploration.is_empty():
			_exploration_lookup = null
		else:
			var height := ceili(_exploration.size() / 256.0)
			var pixels := _exploration.duplicate()
			pixels.resize(height*256)
			var image := Image.create_from_data(256,height,false,Image.FORMAT_R8,pixels)
			if _exploration_lookup == null or _exploration_lookup.get_height() != height:
				_exploration_lookup = ImageTexture.create_from_image(image)
			else:
				_exploration_lookup.update(image)
	assets.set_player_view(_exploration_lookup,playing)


func set_war_fog(levels: Texture2D, phase: float, weight: float) -> void:
	assets.set_war_fog(levels,phase,weight)


func set_trade_view(enabled: bool) -> void:
	if _trade_view != enabled:
		_trade_view = enabled
		_levels = -1


func set_season(values: Dictionary) -> void:
	assets.set_season(values)


func invalidate() -> void:
	revision += 1
	if not _refresh_queued:
		_refresh_queued = true
		_refresh_visible.call_deferred()


func _on_scenario_finished(error: String) -> void:
	if not error.is_empty(): return
	invalidate()
	_history_revision = revision
	set_process(true)


func _refresh_visible() -> void:
	_refresh_queued = false
	for key: Vector3i in active:
		_queue_tile(key)


static func detail_levels(zoom: float, playing: bool) -> int:
	var levels := 0
	for threshold: float in ZOOM:
		if zoom >= threshold:
			levels += 1
	return levels if playing else mini(levels,3)


## rect 是相机可见的地面范围，wrap 是另一份地图的 X 偏移。整批移出范围就不提交。
func update_view(rect: Rect2, map_size: Vector2, wrap: float, zoom: float, playing: bool) -> void:
	var levels := detail_levels(zoom,playing)
	if light.shadow_enabled != (levels > 0):
		light.shadow_enabled = levels > 0
	var warm := levels
	if levels < (4 if playing else 3) and zoom >= ZOOM[levels]*.84:
		warm += 1
	var camera := get_viewport().get_camera_3d()
	var height := CameraMotion.height_for_span(camera.size) if camera != null else INF
	var cutoff: float = assets.graphics.get("DRAW_TRADEROUTES_CUTOFF",0.)
	var station_cutoff: float = assets.graphics.get("DRAW_TRADEROUTES_CUTOFF_TRADE_MAPMODE",cutoff) if _trade_view else cutoff
	var show_trade := playing and (height <= station_cutoff if station_cutoff > 0. else levels > 1)
	var show_transport := playing and not _trade_view and (height <= cutoff if cutoff > 0. else levels > 1)
	var ranges := []
	if warm > 0 or show_trade or show_transport:
		var domain := Rect2(Vector2.ZERO,map_size)
		for shift: float in [0.0,wrap]:
			var area := Rect2(rect.position - Vector2(shift,0),rect.size).intersection(domain)
			if area.has_area():
				var begin := Vector2i((area.position / TILE).floor())
				var end := Vector2i((area.end / TILE).ceil())
				ranges.append(Rect2i(begin,end-begin))
	if ranges == _ranges and levels == _levels and warm == _warm_levels and show_trade == _show_trade and show_transport == _show_transport: return
	if _trade == null and show_transport and not assets.routes.is_empty():
		_trade = Trade.new()
		_trade.bind(assets,twin,map_size.x)
		add_child(_trade)
	if _trade != null:
		_trade.set_tiles(ranges if show_transport else [])
	_show_trade = show_trade
	_show_transport = show_transport
	_ranges = ranges
	var returning := not _trade_view and _levels == -1
	_levels = levels
	_warm_levels = warm
	var next := {}
	var wanted := {}
	for region: Rect2i in ranges:
		for y in range(region.position.y,region.end.y):
			for x in range(region.position.x,region.end.x):
				for group in warm:
					if _trade_view and group != 3: continue
					var key := Vector3i(x,y,group)
					wanted[key] = true
					if group < levels: next[key] = true
				if show_trade:
					var key := Vector3i(x,y,TRADE_STATIONS)
					wanted[key] = true
					next[key] = true
					if _trade_view and warm >= 4 and assets.catalog.has("coin"):
						var port := Vector3i(x,y,TRADE_PORTS)
						wanted[port] = true
						if levels >= 4: next[port] = true
	for key: Vector3i in active:
		if not next.has(key) and cache.has(key):
			for node: Node3D in cache[key].nodes: node.hide()
	for key: Vector3i in _pending.keys():
		if not wanted.has(key): _discard_job(key)
	for key: Vector3i in _restore.keys():
		if not next.has(key): _restore.erase(key)
	var previous := active
	active = next
	for key: Vector3i in wanted:
		var entry: Dictionary = cache.get(key,{})
		if not entry.is_empty() and entry.history == _shown_history and active.has(key) and not previous.has(key):
			if returning and not entry.nodes.is_empty():
				_restore[key] = true
				set_process(true)
			else:
				for node: Node3D in entry.nodes: node.show()
		if entry.is_empty() or entry.version != revision:
			_queue_tile(key)


func _retire_stands(nodes: Array) -> void:
	var retired: Array[Node] = []
	retired.assign(nodes)
	UiListController.retire_rows(retired)


func _discard_job(key: Vector3i) -> void:
	_retire_stands(_pending[key].get("staged", []))
	_pending.erase(key)


func _queue_tile(key: Vector3i) -> void:
	if not _pending.has(key): _pending[key] = {}
	set_process(true)


## 切回普通地图时按块恢复缓存的模型，再用剩余预算准备新区域。
func _process(_delta: float) -> void:
	if _history_revision != _shown_history and GameSession.scenario_pending(): return
	var deadline := Time.get_ticks_usec()+STREAM_USEC
	var restored := 0
	for key: Vector3i in _restore.keys():
		_restore.erase(key)
		var entry: Dictionary = cache[key]
		if entry.history == _shown_history:
			for node: Node3D in entry.nodes: node.show()
		restored += 1
		if restored >= RESTORE_BATCH or Time.get_ticks_usec() >= deadline: return
	var keys := _pending.keys()
	for visible_first: bool in [true,false]:
		if not visible_first: _publish_history()
		for key: Vector3i in keys:
			if not _pending.has(key) or active.has(key) != visible_first: continue
			_advance_tile(key,deadline)
			if Time.get_ticks_usec() >= deadline:
				_publish_history()
				return
	set_process(not _pending.is_empty())


## 所有可见块就绪后再一起换日期；镜头移动仍按当前已显示版本剔除。
func _publish_history() -> void:
	if _history_revision == _shown_history: return
	for key: Vector3i in active:
		var job: Dictionary = _pending.get(key,{})
		if job.get("version",-1) != revision or not job.get("ready",false): return
	_shown_history = _history_revision
	for key: Vector3i in _pending.keys():
		var job: Dictionary = _pending[key]
		if job.get("version",-1) == revision and job.get("ready",false):
			_publish_tile(key,job)


func _advance_tile(key: Vector3i, deadline: int) -> void:
	var entry: Dictionary = cache.get(key,{})
	var job: Dictionary = _pending[key]
	if job.get("version",-1) != revision:
		var rows: Array = [] if key.z == TRADE_STATIONS else GameSession.session.settlement_tile(Vector2i(key.x,key.y),key.z)
		if key.z == 1 or key.z == TRADE_STATIONS:
			for landmark: Dictionary in assets.landmarks.get(Vector2i(key.x,key.y),[]):
				var station: bool = landmark.model in ["tradenode","tradenode_terrain"]
				if station != (key.z == TRADE_STATIONS): continue
				# 预览归属先于完整历史；奇观与其他建筑统一读已载入的历史。
				if landmark.get("ambient",false) or landmark.host <= 0 or GameSession.session.get_committed_province_owner(landmark.host).is_empty():
					rows.append(landmark)
		if not entry.is_empty() and entry.rows == rows:
			_discard_job(key)
			job = {"ready":true}
			_pending[key] = job
		elif not job.has("rows") or job.rows != rows:
			_discard_job(key)
			job = {"rows":rows,"names":assets.requirements(key.z,rows),"index":0,"batches":{}}
			_pending[key] = job
		job.version = revision
	if job.get("ready",false):
		if _history_revision == _shown_history: _publish_tile(key,job)
		return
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
		_upload(part[0],part[1],part[2],job.staged)
		if Time.get_ticks_usec() >= deadline and not job.uploads.is_empty(): return
	job.ready = true
	if _history_revision == _shown_history: _publish_tile(key,job)


func _publish_tile(key: Vector3i, job: Dictionary) -> void:
	_restore.erase(key)
	var entry: Dictionary = cache.get(key,{})
	if job.has("staged"):
		if not entry.is_empty():
			_retire_stands(entry.nodes)
		entry = {"rows":job.rows,"nodes":job.staged}
		cache[key] = entry
	entry.version = revision
	entry.history = _shown_history
	if active.has(key):
		for node: Node3D in entry.nodes: node.show()
	_pending.erase(key)


func _collect(group: int, row: Dictionary, batches: Dictionary) -> void:
	var site: Vector4 = row.site
	var p := Vector2(site.x,site.y)
	var province: int = row.get("province",0)
	if province == 0:
		province = row.get("host",0)
		if province <= 0:
			province = maxi(0,GameSession.session.province_at(Vector2i(p)))
	var instance := Color(province % 256,province >> 8,float(group != 3),0)
	if group == 0 or group == 2:
		var yaw := site.w
		var plan: Dictionary = assets.layout(row,group == 2)
		var parts: Array = plan.fort if group == 0 else plan.city
		for piece: Array in parts:
			var offset: Vector2 = piece[2]
			var factor: float = piece[1]
			# 原版城镇和堡垒以锚点海拔平移，保留整栋建筑的刚性与模型原点。
			var landmark := piece.size() > 4
			var lift: float = piece[4] if landmark else 0.
			_add(batches,piece[0],null,p+offset.rotated(-yaw),yaw+piece[3],factor,instance,lift,landmark)
	elif group == TRADE_PORTS:
		var coin: ArrayMesh = assets.model(row.model)
		if coin == null: return
		var factor: float = assets.catalog.coin.scale
		var box := coin.get_aabb()
		var diameter := box.size.x * factor
		# 从城市朝省内选取可容纳整摞金币的干地，窄岛沿用城市锚点。
		var axis := Vector2(diameter * 0.5, 0.)
		var anchor := p
		for radius in [6., 3., 1.5]:
			for step in 12:
				var candidate := anchor + Vector2.LEFT.rotated(step * TAU / 12.) * diameter * float(radius)
				if GameSession.session.settlement_cell_dry(province,candidate,axis):
					p = candidate
					break
			if p != anchor: break
		for layer in 6:
			var lift := (box.size.y * layer - box.position.y) * factor
			_add(batches,coin,null,p,site.w + layer * 0.5,factor,instance,lift)
	elif group == 3:
		var flag: ArrayMesh = assets.model("flag")
		if flag != null:
			var stock_scale: float = assets.catalog.flag.scale
			var box := flag.get_aabb()
			_add(batches,flag,assets.flag_material(row.tag),p,0.,stock_scale,instance,-box.position.y*stock_scale)
			if row.capital:
				var crown: ArrayMesh = assets.model("capital_indicator")
				if crown != null:
					var height: float = assets.graphics.get("CAPITAL_INDICATOR_HEIGHT",box.size.y*stock_scale)
					_add(batches,crown,null,p,0.,assets.catalog.capital_indicator.scale,instance,height)
	else:
		var mesh: ArrayMesh = assets.model(row.model)
		if mesh == null:
			return
		var scale_factor: float = row.get("landmark_scale",assets.catalog[row.model].scale)
		var landmark := row.has("landmark_scale")
		_add(batches,mesh,null,p,site.w,scale_factor,instance,site.z if landmark else 0.,
			landmark and row.host > 0 and not row.get("ambient",false),row.model == "tradenode")


## 同一块的网格按预算上传，两份地图共享缓冲，资源就绪后整块同时显现。
func _upload(mesh: ArrayMesh, material: Material, poses: Array, nodes: Array) -> void:
	var mm := MultiMesh.new()
	mm.transform_format = MultiMesh.TRANSFORM_3D
	mm.use_custom_data = true
	mm.mesh = mesh
	mm.instance_count = poses.size()
	var box := mesh.get_aabb()
	if mesh.custom_aabb != AABB(): box = mesh.custom_aabb
	var bounds: AABB = poses[0][0] * box
	var footing_reach := 0.
	for i in poses.size():
		var pose: Transform3D = poses[i][0]
		var instance: Color = poses[i][1]
		mm.set_instance_transform(i,pose)
		mm.set_instance_custom_data(i,instance)
		var world_box := pose*box
		bounds = bounds.merge(world_box)
		if instance.a > .5: footing_reach = maxf(footing_reach,world_box.size.length())
	if footing_reach > 0.:
		var span: float = GameSession.relief.elevation_span(Rect2(Vector2(bounds.position.x,bounds.position.z),
			Vector2(bounds.size.x,bounds.size.z)))
		bounds = bounds.grow(span+footing_reach)
	mm.custom_aabb = bounds.grow(.1)
	for node: Node3D in nodes:
		var batch := MultiMeshInstance3D.new()
		batch.multimesh = mm
		batch.material_override = material
		batch.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_DOUBLE_SIDED
		node.add_child(batch)


func _add(groups: Dictionary, mesh: ArrayMesh, material: Material, point: Vector2, yaw: float, scale_factor: float, instance: Color, lift := 0., ground := false, water := false) -> void:
	if not groups.has(mesh):
		groups[mesh] = {}
	if not groups[mesh].has(material):
		groups[mesh][material] = []
	var height: float = 0.0 if water else GameSession.relief.altitude(point)
	instance.a = float(ground)
	var pose := Transform3D(Basis(Vector3.UP,yaw).scaled(Vector3.ONE*scale_factor),Vector3(point.x,height+lift,point.y))
	groups[mesh][material].append([pose,instance])

