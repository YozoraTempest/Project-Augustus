# SPDX-License-Identifier: GPL-3.0-only
class_name ArmyMarkers
extends Control

signal army_selected(army_id: int)
signal province_targeted(province_id: int)

const Counter := preload("res://scenes/map/army_counter.gd")
const Orders := preload("res://scenes/map/army_orders.gd")
const Ribbon := preload("res://scenes/map/march_ribbon.gd")
const ARRIVAL_TIME := .78
const REVEAL_TIME := .85
const BATCH := 5
const BUILD_USEC := 1600

@onready var view: ProvinceMapView = get_parent()
var _armies: Dictionary[int, Dictionary] = {}
var _buttons: Dictionary[int, BaseButton] = {}
var _arrivals: Dictionary[int, Dictionary] = {}
var _slots: Dictionary[int, int] = {}
var _pending: Dictionary[int, bool] = {}
var _placements: Dictionary[int, Vector2] = {}
var _selected := 0
var _selected_data: Dictionary
var _art: Dictionary
var _orders: Node3D
var _near := false
var _dirty := true
var _needs_refresh := true
var _revision := 0
var _bounds := Rect2()
var _stamp := Vector4.INF
var _extent := Vector2.ZERO
var _last_day := -1.0
var _route_key := []
var _ribbon: Ribbon
var _request_destination := -1
var _reveal := REVEAL_TIME
var _front := 0.
var _passed := 0.
var _divider := 0.
var _tail := 0.
var _leg := 0
var _clock_dirty := false
var _ring_art: Texture2D

func _ready() -> void:
	# 时钟先结算日期，兵牌在同一帧取该日的整日与日内进度，不等信息面板的延迟刷新。
	GameSession.clock_changed.connect(func(): _clock_dirty = true)



func show_armies(armies: Array[Dictionary]) -> void:
	var old := _armies
	var old_slots := _slots
	_armies = {}
	_slots = {}
	var stacks := {}
	for row in armies:
		var id := int(row.id)
		_armies[id] = row
		_slots[id] = stacks.get(row.province,0)
		stacks[row.province] = _slots[id]+1
		if old.has(id) and old[id].province!=row.province and (_placements.has(id) or id==_selected):
			var start := _display_pose(id,old[id].position,old_slots[id])
			var arrival := {"start":start,"elapsed":0.}
			if id==_selected and _ribbon!=null and old[id].province==_selected_data.movement.from and row.province==_selected_data.movement.to:
				arrival.path = _ribbon
				arrival.begin = _ribbon.distances[_ribbon.ends[_leg]]
				arrival.end = _ribbon.distances[_ribbon.ends[_leg+1]]
				# 快速连续抵达时从当前可见位置接着走，不跳回上一段起点。
				if _arrivals.has(id) and _arrivals[id].get("path")==_ribbon:
					arrival.begin = _arrival_distance(_arrivals[id])
			_arrivals[id] = arrival
	for id: int in _arrivals.keys():
		if not _armies.has(id): _arrivals.erase(id)
	for id: int in _placements.keys():
		if not _armies.has(id): _cull(id)
	_dirty = true


func apply_changes(changed: Array, removed_ids: PackedInt64Array) -> void:
	var rows := _armies.duplicate()
	for id in removed_ids:
		rows.erase(id)
		if _selected==id: select_army(0)
	for army: Dictionary in changed: rows[int(army.id)]=army
	_revision += 1
	show_armies(rows.values())


func _cull(id: int) -> void:
	_placements.erase(id)
	_pending.erase(id)
	if _buttons.has(id): _buttons[id].hide()


func visible_ids() -> PackedInt64Array:
	var ids := PackedInt64Array()
	if not _near or not is_visible_in_tree(): return ids
	for id: int in _placements:
		if _buttons.has(id) and _buttons[id].visible: ids.append(id)
	return ids


func select_army(id: int) -> void:
	if _selected == id: return
	_selected = id
	_selected_data = {}
	_request_destination = -1
	_route_key.clear()
	_ribbon = null
	_dirty = true
	if _orders != null: _orders.hide()
	queue_redraw()


func expect_move(destination: int) -> void:
	_request_destination = destination
	_needs_refresh = true
	_dirty = true


func new_map() -> void:
	_armies.clear()
	_arrivals.clear()
	if view._draw_armies:
		if _art.is_empty(): _art = Counter.load_art()
		if not view.map_viewport.disable_3d: _prepare_orders(false)
		else: _ring_art = GameSession.assets.load_texture(GameSession.game_directory.path_join("gfx/models/Mapitems/Selection_diffuse.dds"))
	refresh()


func refresh() -> void:
	_needs_refresh = true
	_dirty = true
	_revision += 1


static func leg_fraction(movement: Dictionary, day: float) -> float:
	return clampf(float(movement.leg_progress)*.01 + day/maxf(1.,movement.leg_days),0.,1.)


func _process(delta: float) -> void:
	if view._backend == null: return
	var globe := view.projection == MapMode.ViewType.GLOBE
	var zoom := view.globe_view.zoom_level if globe else view.zoom_level
	var limit := (1.8 if _near else 2.1) if globe else (3.2 if _near else 3.8)
	if not view._draw_armies or not view.is_visible_in_tree() or zoom < limit:
		if _near:
			_armies.clear()
			_slots.clear()
			_arrivals.clear()
			_needs_refresh = true
		_request_destination = -1
		_near = false
		hide()
		if _orders != null: _orders.hide()
		return
	if not _near:
		_near = true
		show()
		_dirty = true
	var stamp := Vector4(view.globe_view.yaw, view.globe_view.pitch, zoom, -1.) if globe else Vector4(view.camera.position.x, view.camera.position.y, zoom, view._pitch)
	var full := _dirty or _clock_dirty or stamp != _stamp or size != _extent
	if full:
		var wanted := Rect2()
		if not globe:
			var half := (Vector2(view.map_viewport.size)*.5 + Vector2(84,64))/view.camera.zoom
			half.y = half.y / cos(view._pitch) + 55.*tan(view._pitch)
			wanted = Rect2(view.camera.position-half,half*2.)
		if _clock_dirty or _needs_refresh or (globe != (_bounds == Rect2())) or (not globe and not _bounds.encloses(wanted)):
			_bounds = wanted if globe else wanted.grow(96.)
			show_armies(view._backend.army_counter_locations(_bounds))
		if _clock_dirty or _needs_refresh or (_selected != 0 and _selected_data.is_empty()):
			_selected_data = view._backend.get_army_order(_selected) if _selected != 0 else {}
			_sync_route()
		_clock_dirty = false
		_needs_refresh = false
	var day := view._backend.movement_day_fraction() if _ribbon!=null else 0.
	var animated := _reveal < REVEAL_TIME and _ribbon!=null
	var selected_arrived := _arrivals.has(_selected)
	for id: int in _arrivals.keys():
		_arrivals[id].elapsed += delta
		if _arrivals[id].elapsed>=ARRIVAL_TIME: _arrivals.erase(id)
		if not full: _place(id)
	if full:
		_stamp = stamp
		_extent = size
		_dirty = false
		for id: int in _armies: _place(id)
	if full or selected_arrived or day!=_last_day or animated:
		_last_day = day
		if animated: _reveal = minf(REVEAL_TIME,_reveal+delta)
		_update_orders(day,globe)
	if not _pending.is_empty(): _build_visible()


func _sync_route() -> void:
	var destination := _request_destination
	_request_destination = -1
	var m: Variant = _selected_data.get("movement")
	if m==null:
		_route_key.clear()
		_ribbon = null
		return
	var key := [_selected,m.route]
	if key==_route_key and m.leg_index==_leg: return
	_leg = m.leg_index
	var width := float(view.map_sprite.texture.get_width())
	if key!=_route_key:
		_route_key = key
		_ribbon = Ribbon.new()
		_ribbon.build(m.route,width)
		_reveal = 0. if destination==m.destination else REVEAL_TIME
	_divider = _ribbon.next_province_mark(view._backend,m.to,width,_leg)


func _build_visible() -> void:
	var until := Time.get_ticks_usec()+BUILD_USEC
	var batch := _pending.keys()
	if _pending.has(_selected):
		batch.erase(_selected)
		batch.push_front(_selected)
	var count := 0
	for id: int in batch:
		_pending.erase(id)
		var details := _armies[id] if _armies[id].has("strength") else view._backend.get_army_counter(id)
		if details.is_empty():
			_cull(id)
			continue
		var b: BaseButton = _buttons.get(id)
		if b == null:
			b = Counter.new()
			b.setup(_art)
			b.pivot_offset = b.size*.5
			b.pressed.connect(func(): army_selected.emit(id))
			b.gui_input.connect(func(event: InputEvent):
				if event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_RIGHT:
					province_targeted.emit(int(_armies[id].province))
					b.accept_event())
			add_child(b)
			_buttons[id] = b
		b.sync(details)
		b.set_meta("revision",_revision)
		_position_button(b,_placements[id])
		count += 1
		if count >= BATCH or Time.get_ticks_usec() >= until: break


func _position_button(b: BaseButton, point: Vector2) -> void:
	b.position = point
	b.show()


## 将已结算的换省事件映射为一次滑入；镜头变化只重新投影同一世界坐标。
func _arrival_distance(arrival: Dictionary) -> float:
	return lerpf(arrival.begin,arrival.end,clampf(arrival.elapsed/ARRIVAL_TIME,0.,1.))


func _display_pose(id: int, anchor: Vector2, slot: int) -> Vector3:
	var end := Vector3(anchor.x,anchor.y,slot)
	if not _arrivals.has(id): return end
	var arrival := _arrivals[id]
	var start: Vector3 = arrival.start
	var width := float(view.map_sprite.texture.get_width())
	end.x = start.x+wrapf(end.x-start.x,-width*.5,width*.5)
	var pose := start.lerp(end,clampf(arrival.elapsed/ARRIVAL_TIME,0.,1.))
	if arrival.has("path"):
		var on_path: Vector2 = arrival.path.point_at(_arrival_distance(arrival))
		pose.x = on_path.x
		pose.y = on_path.y
	pose.x = fposmod(pose.x,width)
	return pose


func _place(id: int) -> void:
	var pose := _display_pose(id,_armies[id].position,_slots[id])
	var point := view.project_marker(Vector2(pose.x,pose.y))
	var place := point + Vector2(-40.,3.+pose.z*33.)
	if not point.is_finite() or not Rect2(Vector2.ZERO,size).intersects(Rect2(place,Vector2(83,32))):
		_cull(id)
		return
	_placements[id] = place
	var b: BaseButton = _buttons.get(id)
	if b != null: _position_button(b,place)
	if b == null or b.get_meta("revision",-1)!=_revision: _pending[id] = true


func _update_orders(day: float, globe: bool) -> void:
	if _ribbon!=null:
		var start := _ribbon.distances[_ribbon.ends[_leg]]
		var end := _ribbon.distances[_ribbon.ends[_leg+1]]
		_tail = start
		if _arrivals.has(_selected) and _arrivals[_selected].get("path")==_ribbon:
			_tail = _arrival_distance(_arrivals[_selected])
		_front = lerpf(_tail,_ribbon.distances[-1],_reveal/REVEAL_TIME)
		_passed = lerpf(start,end,leg_fraction(_selected_data.movement,day))
	if _selected_data.is_empty() or (not globe and view.map_viewport.disable_3d):
		if _orders != null: _orders.hide()
		queue_redraw()
		return
	_prepare_orders(globe)
	var pose := _display_pose(_selected,_selected_data.position,_slots.get(_selected,0))
	_orders.show_order(Vector2(pose.x,pose.y),_ribbon,_selected_data.retreating,_tail,_front,_passed,_divider)
	_orders.show()


func _prepare_orders(globe: bool) -> void:
	if _orders != null and _orders.sphere == globe: return
	if _orders != null: _orders.free()
	_orders = Orders.new()
	_orders.hide()
	(view.globe_view.map_viewport if globe else view.map_viewport).add_child(_orders)
	_orders.bind(view,globe)


func _draw() -> void:
	if not _near or _selected_data.is_empty() or view.projection!=MapMode.ViewType.FLAT or not view.map_viewport.disable_3d: return
	# 仅带二维底图的场景也沿同一折返路线展开。
	var pose := _display_pose(_selected,_selected_data.position,_slots.get(_selected,0))
	var center := view.project_marker(Vector2(pose.x,pose.y))
	if _ring_art!=null and center.is_finite():
		var ring_size := view.camera.zoom*8.8985
		draw_set_transform(center,0.,Vector2.ONE)
		draw_texture_rect(_ring_art,Rect2(-ring_size*.5,ring_size),false)
		draw_set_transform(Vector2.ZERO,0.,Vector2.ONE)
	if _ribbon==null: return
	var gray := _passed>=_divider
	var color := Color("#888888") if gray else Color("#a47a38")
	var prev := center
	for i in range(1,_ribbon.points.size()):
		var begin := _ribbon.distances[i-1]
		if begin>=_front: break
		var end := _ribbon.distances[i]
		if end<=_tail: continue
		var p := view.project_marker(_ribbon.points[i-1].lerp(_ribbon.points[i],minf(1.,(_front-begin)/(end-begin))))
		if prev.distance_to(p)<size.x*.5:
			draw_line(prev,p,color,3.,true)
			if _front<=end:
				var dir := prev.direction_to(p)
				draw_colored_polygon(PackedVector2Array([p,p-dir*8.+dir.orthogonal()*4.,p-dir*8.-dir.orthogonal()*4.]),color)
		prev=p
