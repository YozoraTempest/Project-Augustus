# SPDX-License-Identifier: GPL-3.0-only
extends Node3D

const TILE := 128
const SPACING := TILE * 0.5
const MAX_FRAME_DELTA := 0.1
const CART := "westerngfx_traderoute_land"
const SHIP := "westerngfx_traderoute_naval"
const FLAG_SIZE := 64
const TRADE_CHANGED := AugustusSession.DIRTY_TRADE | AugustusSession.DIRTY_MAP_CONTROL
const Relief := preload("res://scenes/map/relief_field.gd")

var _library: RefCounted
var _twin: Node3D
var _width: float
var _speed: float
var _phase := 0.0
var _segment_branches := PackedInt32Array()
var _motion := {}
var _tiles := {}
var _visible := PackedByteArray()
var _batches := {}
var _capacity := 0
var _model_poses := PackedVector3Array([Vector3.ZERO, Vector3.ZERO, Vector3.ZERO, Vector3.ZERO])
var _assets_ready := false
var _branches: Array[Dictionary] = []
var _visible_branches := {}
var _visible_branch_ids := PackedInt32Array()
var _flag_sources := PackedStringArray()
var _flag_slots := PackedInt32Array()
var _flag_tags := PackedStringArray()
var _flag_images := {}
var _flag_atlas: ImageTexture
var _flags_dirty := true
var _flag_refresh := 0
var _map_control: Control


## 将源贸易路径按可见块索引；两张循环地图共用实例缓冲。
func bind(library: RefCounted, twin: Node3D, width: float) -> void:
	_library = library
	_twin = twin
	_width = width
	# EU4 1.37.5 (RVA 0x13F81EF)：速度是每秒经过的样条控制点区间数。
	_speed = maxf(library.graphics.get("TRADE_GOODS_SPEED",0.0),0.0)
	var trade := GameSession.renderer.get_trade_map(false)
	var starts := PackedFloat64Array()
	var segments := PackedFloat64Array()
	var branches := PackedFloat64Array()
	for row: Dictionary in trade.get("routes",[]):
		var branch := _branches.size()
		var route: PackedVector2Array = row.path
		var controls: PackedVector2Array = row.points
		var span_count := controls.size()-1
		# 贸易线和船车使用同一条中心线。每两个等参数采样点相隔同样的行进时间。
		var phase_step := float(span_count)/(route.size()-1)
		var first := starts.size()
		var distance := 0.0
		for i in range(1,route.size()):
			var a := route[i-1]
			var offset := route[i]-a
			var length := offset.length()
			if is_zero_approx(length): continue
			var heading := offset / length
			var yaw := atan2(heading.x,heading.y)
			var basis := Basis(Vector3.UP,yaw)
			var pixels_per_phase := length/phase_step
			for start in range(0,ceili(length),TILE):
				var point := a+heading*start
				point.x = fposmod(point.x,_width)
				starts.append((i-1)*phase_step + start/pixels_per_phase)
				segments.append_array(PackedFloat64Array([
					i*phase_step, pixels_per_phase, point.x, point.y, heading.x, heading.y,
					basis.x.x, basis.x.z, basis.z.x, basis.z.z]))
				_index_segment(point,heading,minf(TILE,length-start),branch)
			distance += length
		# 用原有空间间距估计支路的实例数，进度改用控制点区间计量。
		var count := maxi(1,ceili(distance/SPACING))
		branches.append_array(PackedFloat64Array([first, starts.size(), count, float(span_count)/count]))
		_branches.append({"source": row.source, "target": row.target, "count": count})
	_motion = {"starts": starts, "segments": segments, "branches": branches, "width": _width,
		"sea_level": Relief.SEA_LEVEL, "height_scale": Relief.HEIGHT}
	_visible.resize(starts.size())
	_flag_slots.resize(_branches.size())
	set_process(false)


func _ready() -> void:
	_map_control = get_viewport().get_parent() as Control
	_flag_refresh = GameSession.ui_refresh.register(self, [_map_control], _matches_flags, _read_flags)
	GameSession.ui_refresh.set_active(_flag_refresh, not _visible_branches.is_empty())


func _index_segment(a: Vector2, heading: Vector2, length: float, branch: int) -> void:
	var id := _segment_branches.size()
	_segment_branches.append(branch)
	var bounds := Rect2(a,Vector2.ZERO).expand(a+heading*length)
	for shift: float in [-_width,0.0,_width]:
		var min_x := floori((bounds.position.x+shift)/TILE)
		var max_x := floori((bounds.end.x+shift)/TILE)
		for y in range(floori(bounds.position.y/TILE),floori(bounds.end.y/TILE)+1):
			for x in range(maxi(min_x,0),mini(max_x,ceili(_width/TILE)-1)+1):
				var key := Vector2i(x,y)
				if not _tiles.has(key): _tiles[key] = []
				_tiles[key].append(id)


func _matches_flags(change: Dictionary) -> bool:
	return change.get("month_ticked", false) or (int(change.get("domains", 0)) & TRADE_CHANGED) != 0


func _read_flags(_change: Dictionary) -> void:
	if not _flags_dirty and _batches.has(SHIP) and is_visible_in_tree():
		GameSession.ui_refresh.reads.read_source(self, _map_control,
			GameSession.session.read_trade_ship_flags.bind(_flag_sources), _publish_flags)


func _publish_flags(data: Dictionary) -> void:
	_update_ship_flags(_batches[SHIP].mesh, data.nodes)


## 使用贸易节点已经公开的支路商人，未主动转移时使用源节点排名第一的贸易国。
func _update_ship_flags(ship: ArrayMesh, nodes: Dictionary) -> void:
	var tags := PackedStringArray([""])
	var route_tags := {}
	for id: int in _visible_branches:
		var branch := _branches[id]
		var node: Dictionary = nodes.get(branch.source, {})
		var tag: String = node.get(branch.target, node.get("", ""))
		route_tags[id] = tag
		if tag not in tags:
			tags.append(tag)
	tags.sort()
	if tags != _flag_tags:
		_flag_tags = tags
		_bind_ship_atlas(ship, tags)
	for id: int in route_tags:
		_flag_slots[id] = tags.find(route_tags[id])
	_flags_dirty = false


func _bind_ship_atlas(ship: ArrayMesh, tags: PackedStringArray) -> void:
	# 格 0 是白色；没有可见国别或没有旗面文件时保留船原有材质。
	var columns := ceili(sqrt(float(tags.size())))
	var rows := ceili(float(tags.size()) / columns)
	var atlas := Image.create_empty(columns * FLAG_SIZE, rows * FLAG_SIZE, false, Image.FORMAT_RGBA8)
	atlas.fill(Color.WHITE)
	var images := {}
	for slot in range(1, tags.size()):
		var tag := tags[slot]
		var image: Image = _flag_images.get(tag)
		if image == null:
			image = _library.banners.banner_copy(_library.root, tag)
			if image == null:
				continue
			image.convert(Image.FORMAT_RGBA8)
			image.resize(FLAG_SIZE, FLAG_SIZE, Image.INTERPOLATE_LANCZOS)
		images[tag] = image
		atlas.blit_rect(image, Rect2i(Vector2i.ZERO, image.get_size()), Vector2i(slot % columns, slot / columns) * FLAG_SIZE)
	_flag_images = images
	if _flag_atlas != null and _flag_atlas.get_size() == Vector2(atlas.get_size()):
		_flag_atlas.update(atlas)
		return
	_flag_atlas = ImageTexture.create_from_image(atlas)
	for surface in ship.get_surface_count():
		if (ship.surface_get_format(surface) & Mesh.ARRAY_FORMAT_TEX_UV2) == 0:
			continue
		var material := ship.surface_get_material(surface) as ShaderMaterial
		material.set_shader_parameter("banner", _flag_atlas)
		material.set_shader_parameter("trade_banner_grid", Vector2(columns, rows))
		material.set_shader_parameter("national_flag", true)


func set_tiles(ranges: Array) -> void:
	_visible.fill(0)
	_capacity = 0
	var branches := {}
	for area: Rect2i in ranges:
		for y in range(area.position.y,area.end.y):
			for x in range(area.position.x,area.end.x):
				for id: int in _tiles.get(Vector2i(x,y),[]):
					if _visible[id] != 0: continue
					_visible[id] = 1
					var branch := _segment_branches[id]
					if not branches.has(branch):
						branches[branch] = true
						_capacity += _branches[branch].count
	if branches != _visible_branches:
		_visible_branches = branches
		_visible_branch_ids = PackedInt32Array(branches.keys())
		var sources := {}
		for id: int in branches:
			sources[_branches[id].source] = true
		GameSession.ui_refresh.reads.cancel(self)
		GameSession.ui_refresh.set_active(_flag_refresh, not branches.is_empty())
		_flag_sources = PackedStringArray(sources.keys())
		_flags_dirty = true
	set_process(not branches.is_empty() and (not _assets_ready or not _batches.is_empty()))
	if branches.is_empty():
		for batch: MultiMesh in _batches.values(): batch.visible_instance_count = 0


func _process(delta: float) -> void:
	if not is_visible_in_tree(): return
	if not _assets_ready:
		if not _library.prepare({CART:true,SHIP:true},Time.get_ticks_usec()+1000): return
		for model in [CART,SHIP]:
			var mesh: ArrayMesh = _library.model(model)
			if mesh == null: continue
			var batch := MultiMesh.new()
			batch.transform_format = MultiMesh.TRANSFORM_3D
			batch.use_custom_data = true
			batch.mesh = mesh
			var model_scale := float(_library.catalog[model].scale)
			var box: AABB = mesh.get_meta("motion_bounds", mesh.get_aabb())
			var center := box.get_center()
			# 待机骨骼会平移整个模型；用动画的实际中心和最低点对准路径。
			var pivot := Vector3(center.x,box.position.y,center.z)
			if model == CART:
				var footprint := Vector2(box.size.x,box.size.z)*model_scale*0.5
				_model_poses[0] = Vector3(model_scale, footprint.x, footprint.y)
				_model_poses[1] = pivot
			else:
				_model_poses[2] = Vector3(model_scale, 0.0, 0.0)
				_model_poses[3] = pivot
			for parent: Node3D in [self,_twin]:
				var draw := MultiMeshInstance3D.new()
				draw.multimesh = batch
				draw.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_DOUBLE_SIDED
				parent.add_child(draw)
			_batches[model] = batch
		_assets_ready = true
		if _batches.is_empty():
			set_process(false)
			return
	if _flags_dirty and _batches.has(SHIP):
		_update_ship_flags(_batches[SHIP].mesh, GameSession.session.get_trade_ship_flags(_flag_sources))
	# shortcut: 共用时间进度只限帧时长，需要复现极长区间卡帧时的位移上限再跟踪单个实例。
	_phase += minf(delta,MAX_FRAME_DELTA)*_speed
	var relief: RefCounted = GameSession.relief
	GameSession.session.update_trade_models(_motion, _phase, _visible, _visible_branch_ids,
		_flag_slots, relief._data, Vector2i(relief._width, relief._height), relief.fog_heights,
		_batches.get(CART), _batches.get(SHIP), _model_poses, _capacity)
