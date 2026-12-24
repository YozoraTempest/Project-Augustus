# SPDX-License-Identifier: GPL-3.0-only
extends Node3D

const TILE := 128
const SPACING := TILE * 0.5
const ROUTE_WIDTH := 5.0
const CART := "westerngfx_traderoute_land"
const SHIP := "westerngfx_traderoute_naval"

var _library: RefCounted
var _twin: Node3D
var _width: float
var _speed: float
var _phase := 0.0
var _segments: Array[Dictionary] = []
var _tiles := {}
var _visible: Array[int] = []
var _batches := {}
var _capacity := 0
var _scales := {}
var _pivots := {}
var _cart_footprint := Vector2.ZERO
var _assets_ready := false


## 依照同一条平滑贸易线取样；先把跨经线顶点展开到连续坐标。
static func bake_route(control: PackedVector2Array, width: float, interval: float) -> PackedVector2Array:
	var continuous := control.duplicate()
	var curve := Curve2D.new()
	curve.bake_interval = interval
	for i in range(1,continuous.size()):
		continuous[i].x += roundf((continuous[i-1].x-continuous[i].x)/width)*width
	for i in continuous.size():
		var tangent := (continuous[mini(i+1,continuous.size()-1)]-continuous[maxi(i-1,0)])/6.0
		curve.add_point(continuous[i],-tangent,tangent)
	return curve.get_baked_points()


## 将源贸易路径按可见块索引；两张循环地图共用实例缓冲。
func bind(library: RefCounted, twin: Node3D, width: float) -> void:
	_library = library
	_twin = twin
	_width = width
	_speed = library.graphics.get("TRADE_GOODS_SPEED",0.0) * TILE
	var trade := GameSession.renderer.get_trade_map(false)
	var effect: Dictionary = trade.get("route_effect",{})
	var interval := float(effect.get("half_width",ROUTE_WIDTH*0.5))*2.0
	for row: Dictionary in trade.get("routes",[]):
		var route := bake_route(row.points,width,interval)
		var distance := 0.0
		for i in range(1,route.size()):
			var a := route[i-1]
			var offset := route[i]-a
			var length := offset.length()
			if is_zero_approx(length): continue
			var heading := offset / length
			var yaw := atan2(heading.x,heading.y)
			# 长航道分块后只处理靠近相机的那一段，距离仍沿整条路线累计。
			for start in range(0,ceili(length),TILE):
				_index_segment(a+heading*start,heading,minf(TILE,length-start),distance+start,yaw)
			distance += length
	set_process(false)


func _index_segment(a: Vector2, heading: Vector2, length: float, distance: float, yaw: float) -> void:
	a.x = fposmod(a.x,_width)
	var id := _segments.size()
	_segments.append({"start":a,"heading":heading,"length":length,"distance":distance,"basis":Basis(Vector3.UP,yaw)})
	var bounds := Rect2(a,Vector2.ZERO).expand(a+heading*length)
	for shift: float in [-_width,0.0,_width]:
		var min_x := floori((bounds.position.x+shift)/TILE)
		var max_x := floori((bounds.end.x+shift)/TILE)
		for y in range(floori(bounds.position.y/TILE),floori(bounds.end.y/TILE)+1):
			for x in range(maxi(min_x,0),mini(max_x,ceili(_width/TILE)-1)+1):
				var key := Vector2i(x,y)
				if not _tiles.has(key): _tiles[key] = []
				_tiles[key].append(id)


func set_tiles(ranges: Array) -> void:
	_visible.clear()
	_capacity = 0
	var seen := {}
	for area: Rect2i in ranges:
		for y in range(area.position.y,area.end.y):
			for x in range(area.position.x,area.end.x):
				for id: int in _tiles.get(Vector2i(x,y),[]):
					if not seen.has(id):
						seen[id] = true
						_visible.append(id)
						_capacity += ceili(_segments[id].length/SPACING)
	set_process(not _visible.is_empty() and (not _assets_ready or not _batches.is_empty()))
	if _visible.is_empty():
		for batch: MultiMesh in _batches.values(): batch.visible_instance_count = 0


func _ground(relief: RefCounted, point: Vector2) -> float:
	point.x = fposmod(point.x,_width)
	return relief.altitude(point)


## 以车底四角拟合坡面；用最高余差抬起底面，避免凸地削掉车轮。
func _cart_pose(relief: RefCounted, point: Vector2, yaw: Basis) -> Transform3D:
	var right := Vector2(yaw.x.x,yaw.x.z)*_cart_footprint.x
	var forward := Vector2(yaw.z.x,yaw.z.z)*_cart_footprint.y
	var a := _ground(relief,point+right+forward)
	var b := _ground(relief,point+right-forward)
	var c := _ground(relief,point-right+forward)
	var d := _ground(relief,point-right-forward)
	var center := (a+b+c+d)*0.25
	var slope_x := (a+b-c-d)/(4.0*_cart_footprint.x)
	var slope_z := (a-b+c-d)/(4.0*_cart_footprint.y)
	var up := (Vector3.UP-yaw.x*slope_x-yaw.z*slope_z).normalized()
	var along := (yaw.z+Vector3.UP*slope_z).normalized()
	var across := up.cross(along)
	var basis := Basis(across,up,along).scaled(Vector3.ONE*_scales[CART])
	# 倾斜后各轮的水平位置略向中心收拢；按转动后的四角补足三角面余差。
	var height := _ground(relief,point)
	for x: float in [-_cart_footprint.x,_cart_footprint.x]:
		for z: float in [-_cart_footprint.y,_cart_footprint.y]:
			var corner := across*x+along*z
			height = maxf(height,_ground(relief,point+Vector2(corner.x,corner.z))-corner.y)
	return Transform3D(basis,Vector3(point.x,maxf(height,center),point.y)-basis*_pivots[CART])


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
			_scales[model] = model_scale
			# 待机骨骼会平移整个模型；用动画的实际中心和最低点对准路径。
			var pivot := Vector3(center.x,box.position.y,center.z)
			if model == CART:
				_cart_footprint = Vector2(box.size.x,box.size.z)*model_scale*0.5
			_pivots[model] = pivot
			for parent: Node3D in [self,_twin]:
				var draw := MultiMeshInstance3D.new()
				draw.multimesh = batch
				parent.add_child(draw)
			_batches[model] = batch
		_assets_ready = true
		if _batches.is_empty():
			set_process(false)
			return
	_phase = fposmod(_phase + delta*_speed,SPACING)
	for batch: MultiMesh in _batches.values():
		if batch.instance_count < _capacity: batch.instance_count = _capacity
	var carts := 0
	var ships := 0
	var relief: RefCounted = GameSession.relief
	var session := GameSession.session
	for id in _visible:
		var segment := _segments[id]
		var distance := fposmod(_phase-segment.distance,SPACING)
		if distance >= segment.length: continue
		var a: Vector2 = segment.start
		var heading: Vector2 = segment.heading
		var yaw: Basis = segment.basis
		while distance < segment.length:
			var point := a+heading*distance
			point.x = fposmod(point.x,_width)
			distance += SPACING
			# 只查询当前实例所踩的像素；不会把邻岸或斜穿海峡的采样分给它。
			var pixel := Vector2i(point.floor())
			var province := session.province_at(pixel)
			if province <= 0: continue
			var water_level: float = relief.water_level_at(pixel)
			var at_sea := water_level >= 0.0
			var model := SHIP if at_sea else CART
			var batch: MultiMesh = _batches.get(model)
			if batch == null: continue
			var index := ships if at_sea else carts
			var frame: Transform3D
			if at_sea:
				var basis := yaw.scaled(Vector3.ONE*_scales[SHIP])
				# 岸边深度来自地形三角面，单像素水位可能比渲染表面低。
				var surface := maxf(water_level, relief.altitude(point))
				frame = Transform3D(basis,Vector3(point.x,surface,point.y)-basis*_pivots[SHIP])
			else:
				frame = _cart_pose(relief,point,yaw)
			batch.set_instance_transform(index,frame)
			batch.set_instance_custom_data(index,Color(province%256,province>>8,0,0))
			if at_sea: ships += 1
			else: carts += 1
	if _batches.has(CART): _batches[CART].visible_instance_count = carts
	if _batches.has(SHIP): _batches[SHIP].visible_instance_count = ships
