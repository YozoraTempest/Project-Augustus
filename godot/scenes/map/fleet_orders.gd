# SPDX-License-Identifier: GPL-3.0-only
## 舰模按驻地合并，选中环、航线及其展开进度按舰队编号独立保存。
extends RefCounted

const Ribbon := preload("res://scenes/map/march_ribbon.gd")

var _entries: Dictionary[int, Dictionary] = {}


func refresh(fleets: Dictionary, selected: PackedInt64Array) -> void:
	var previous := _entries
	_entries = {}
	for id in selected:
		if not fleets.has(id):
			continue
		var row: Dictionary = fleets[id]
		var entry: Dictionary = previous.get(id, {})
		if entry.is_empty():
			# 正在航行的舰队重新选中时直接展示整条路线；原地接令时从起点展开。
			entry.route = {} if row.has("route_positions") else {"province": row.province}
		entry.row = row
		_entries[id] = entry


func has(id: int) -> bool:
	return _entries.has(id)


func project(width: float, backend: Object, departures: Dictionary, visibility: Callable) -> Dictionary[int, Dictionary]:
	var orders: Dictionary[int, Dictionary] = {}
	for id: int in _entries:
		var entry := _entries[id]
		var row: Dictionary = entry.row
		if visibility.call(row.province) != 2:
			continue
		var route: Dictionary = entry.route
		_sync_route(route, row, width, backend)
		var path: Ribbon = route.get("ribbon")
		var anchor: Vector2 = row.position
		entry.tail = 0.0
		if path != null and not row.engaged:
			var distance: float = departures.get(id, {}).get("distance", ArmyMarkers.MARCH_LEAN)
			entry.tail = minf(distance, route.leg_length * 0.5)
			anchor = path.point_at(entry.tail)
			anchor.x = fposmod(anchor.x, width)
		entry.anchor = anchor
		orders[id] = entry
	return orders


func _sync_route(route: Dictionary, row: Dictionary, width: float, backend: Object) -> void:
	var points: PackedVector2Array = row.get("route_positions", PackedVector2Array())
	var previous_province: int = route.get("province", 0)
	if points != route.get("points", PackedVector2Array()) or row.province != previous_province:
		var previous: Ribbon = route.get("ribbon")
		var previous_legs: Array = route.get("legs", [])
		var previous_front: float = route.get("front", 0.0)
		route.points = points
		route.province = row.province
		route.ribbon = null
		var legs: Array = []
		for i in range(1, points.size()):
			if points[i - 1] != points[i]:
				legs.append({"from_position": points[i - 1], "to_position": points[i]})
		route.legs = legs
		if not legs.is_empty():
			var ribbon := Ribbon.new()
			ribbon.build(legs, width)
			if ribbon.points.size() > 1:
				route.ribbon = ribbon
				route.length = ribbon.distances[-1]
				route.front = route.length
				var first_leg := points[0] != points[1]
				route.leg_length = ribbon.distances[ribbon.ends[1]] if first_leg else 0.0
				# 停泊点已在港外海格内；用首段终点作分隔，避免刚离港整条箭头就变灰。
				route.divider = route.length
				if first_leg:
					route.divider = route.leg_length if row.get("in_port",false) else ribbon.next_province_mark(backend, row.next, width, 0)
				if previous_province == row.province:
					var shared := 0
					while shared < mini(previous_legs.size(), legs.size()) and previous_legs[shared] == legs[shared]:
						shared += 1
					# 航线改令时保留共同航段已经显示的部分。
					route.front = ribbon.distance_from(previous, previous_front, shared) \
						if previous != null and shared > 0 else 0.0
		# 新建路线的第一帧从起点开始，而不是直接跳过一次帧步长。
		route.fresh = true
