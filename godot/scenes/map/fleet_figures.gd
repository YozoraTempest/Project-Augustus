# SPDX-License-Identifier: GPL-3.0-only
extends "res://scenes/map/unit_figures.gd"

const BATTLE_OFFSET := 10.0
const Ribbon := preload("res://scenes/map/march_ribbon.gd")
const FleetOrders := preload("res://scenes/map/fleet_orders.gd")

var _groups := {}
var _dirty := true
var _camera_transform: Transform2D
var _size: Vector2
var _pitch: float
var _orders: Array[Node3D] = []
var _selection := FleetOrders.new()
var _order_entries: Dictionary[int, Dictionary] = {}
var _stationary: Dictionary[int, int] = {}
var _departures: Dictionary[int, Dictionary] = {}
var _revealing := false
var _has_active_orders := false
var _last_day := 0.0


## 同一驻地只构建当前代表舰队。
func refresh(fleets: Dictionary) -> void:
	_groups.clear()
	var selected := _view.selected_fleets
	_selection.refresh(fleets, selected)
	var stationary := _stationary
	_stationary = {}
	for id: int in _departures.keys():
		var row: Dictionary = fleets.get(id, {})
		if not row.has("destination_position") or row.engaged or row.province != _departures[id].province:
			_departures.erase(id)
	for row: Dictionary in fleets.values():
		if not row.has("destination_position"):
			_stationary[row.id] = row.province
		elif not row.engaged and stationary.get(row.id) == row.province:
			_departures[row.id] = {"province":row.province, "distance":0.0}
		if not row.has("model_key"):
			continue
		var key: int = row.province
		var priority := 1 if row.engaged else 0
		if row.id == _view.selected_fleet:
			priority = 3
		elif _selection.has(row.id):
			priority = 2
		if not _groups.has(key):
			_groups[key] = {"row":row, "members":[], "priority":priority}
		var group: Dictionary = _groups[key]
		group.members.append(row.id)
		if priority > group.priority:
			group.row = row
			group.priority = priority
	_dirty = true


func sync(delta: float) -> void:
	var departing := not _departures.is_empty()
	if departing:
		var speed: float = _view.graphics_defines.get("naval_unit_movement_speed", 0.0)
		for id: int in _departures.keys():
			_departures[id].distance += speed * delta
			if speed <= 0.0 or _departures[id].distance >= ArmyMarkers.MARCH_LEAN:
				_departures.erase(id)
	var viewport := _view.map_viewport
	if _view.zoom_level < NEAR_ZOOM or viewport.disable_3d or not _view._draw_armies \
			or _view.map_sprite.texture == null or not GameSession.is_started():
		if visible:
			clear()
			hide()
		return
	var changed := not visible or _dirty or departing or _camera_transform != viewport.canvas_transform \
			or _size != _view.size or _pitch != _view._pitch
	if changed:
		show()
		_dirty = false
		_camera_transform = viewport.canvas_transform
		_size = _view.size
		_pitch = _view._pitch
		_wanted.clear()
		_tasks.clear()
		var width := float(_view.map_sprite.texture.get_width())
		var rect := Rect2(Vector2.ZERO, _size).grow(_view.camera.zoom.x * (BATTLE_OFFSET + 15.0))
		_order_entries = _selection.project(width, _view._backend, _departures, _view.province_visibility)
		for group: Dictionary in _groups.values():
			_project(group.row, group.members, width, rect)
		_sync_orders()
	_update_visible(delta, changed)
	var day: float = _view._backend.movement_day_fraction() \
		if _has_active_orders or (changed and not _order_entries.is_empty()) else 0.0
	if changed or _revealing or day != _last_day:
		_last_day = day
		_revealing = false
		_has_active_orders = false
		var i := 0
		for id: int in _order_entries:
			_show_order(_orders[i], _order_entries[id], delta, day)
			i += 1


## 兵牌与舰模用同一世界坐标和 3D 相机；二维地图仍使用底图投影。
func project_badge(row: Dictionary) -> Vector2:
	var entry: Dictionary = _wanted.get(row.province, {})
	var camera := _view.map_viewport.get_camera_3d()
	if camera != null and not entry.is_empty() and row.engaged == entry.row.engaged:
		return camera.unproject_position(entry.position)
	return _view.project_marker(row.position)


func _project(row: Dictionary, members: Array, width: float, rect: Rect2) -> void:
	if _view.province_visibility(row.province) != 2:
		return
	# 启航只前移一小段；日期进度只填充箭头，下一驻地由模拟确认。
	var anchor: Vector2 = row.position
	var yaw: Variant = null
	if row.has("destination_position"):
		var direction := _direction(anchor, row.destination_position, width)
		yaw = atan2(direction.x, direction.y)
		if _order_entries.has(row.id):
			anchor = _order_entries[row.id].anchor
		elif not row.engaged:
			var distance: float = _departures.get(row.id, {}).get("distance", ArmyMarkers.MARCH_LEAN)
			anchor += direction.normalized() * minf(distance, direction.length() * 0.5)
			anchor.x = fposmod(anchor.x, width)
	if not rect.has_point(_view.project_marker(anchor)):
		return
	var x := anchor.x + roundf((_view.camera.position.x - anchor.x) / width) * width
	var at := Vector3(x, GameSession.relief.altitude(anchor), anchor.y)
	var key: int = row.province
	if row.engaged:
		yaw = PI * 0.5
		var opponent: Dictionary = row.get("opponent", {})
		if opponent.has("model_key"):
			# 两舷相向，敌舰只作展示，点击仍选中对应的己方海战兵牌。
			_request(-key, {"id":opponent.id, "members":members, "model":opponent.model_key,
				"state":"attack", "position":at + Vector3.RIGHT * BATTLE_OFFSET, "yaw":-yaw})
			at.x -= BATTLE_OFFSET
	_request(key, {"id":row.id, "members":members, "model":row.model_key,
		"state":row.model_state, "position":at, "yaw":yaw, "scale":row.get("scale", 1.0), "row":row})


func clear() -> void:
	super.clear()
	_orders.clear()
	_order_entries.clear()
	_revealing = false
	_has_active_orders = false
	_last_day = 0.0


func _sync_orders() -> void:
	while _orders.size() < _order_entries.size():
		_view.army_markers._prepare_orders()
		var order: Node3D = _view.army_markers._orders.copy_for_fleet()
		add_child(order)
		_orders.append(order)
	for index in range(_order_entries.size(), _orders.size()):
		_orders[index].hide()
		_orders[index].process_mode = Node.PROCESS_MODE_DISABLED


func _show_order(order: Node3D, entry: Dictionary, delta: float, day: float) -> void:
	var row: Dictionary = entry.row
	var route: Dictionary = entry.route
	if route.get("fresh", false):
		delta = 0.0
		route.fresh = false
	var path: Ribbon = route.get("ribbon")
	var anchor: Vector2 = entry.anchor
	if row.engaged and row.get("opponent", {}).has("model_key"):
		anchor.x = fposmod(anchor.x - BATTLE_OFFSET, _view.map_sprite.texture.get_width())
	var front := 0.0
	var passed := 0.0
	var divider := 0.0
	if path != null:
		_has_active_orders = true
		var length: float = route.length
		var speed: float = _view.graphics_defines.get("arrow_speed", ArmyMarkers.ARROW_MOVEMENT_SPEED)
		front = minf(length, float(route.front) + delta * speed * length)
		route.front = front
		_revealing = _revealing or front < length
		passed = float(route.leg_length) * clampf((float(row.leg_elapsed) + day) / float(row.leg_days), 0.0, 1.0)
		divider = route.divider
	# 裁切起点与进度分开，已经通过的部分才能在箭头上填色。
	order.show_order(anchor, path, row.retreating, false, PackedByteArray(),
		entry.tail, front, passed, divider)
	order.process_mode = Node.PROCESS_MODE_INHERIT
	order.show()
