# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const Ribbon := preload("res://scenes/map/march_ribbon.gd")

## 每支陆军独立保存路线与展开进度，兵牌、兵模和两种地图共用这份状态。
class Route:
	var data: Dictionary
	var ribbon: Ribbon
	var reveal_pending := false
	var reveal_rate := 0.
	var front := 0.
	var passed := 0.
	var divider := 0.
	var tail := 0.
	var start := 0.
	var end := 0.

	func sync(order: Dictionary, backend: Object, width: float, speed: float) -> void:
		var previous: Variant = data.get("movement")
		var movement: Variant = order.get("movement")
		var reveal := reveal_pending
		reveal_pending = false
		data = order
		if movement == null:
			ribbon = null
			return
		var leg: int = movement.leg_index
		var old := ribbon
		if old == null or previous.get("started_on") != movement.get("started_on") or previous.route != movement.route:
			ribbon = Ribbon.new()
			ribbon.build(movement.route, width)
			if ribbon.points.size() < 2:
				ribbon = null
				return
		elif previous.leg_index == leg:
			return
		start = ribbon.distances[ribbon.ends[leg]]
		end = ribbon.distances[ribbon.ends[leg + 1]]
		divider = ribbon.next_province_mark(backend, movement.to, width, leg)
		if old == ribbon: return
		var shared := 0
		if old != null:
			var limit := mini(previous.route.size(), movement.route.size())
			while shared < limit and previous.route[shared] == movement.route[shared]:
				shared += 1
		passed = maxf(start, ribbon.distance_from(old, passed, shared)) if shared > leg else start
		if reveal and (previous == null or previous.destination != movement.destination):
			front = start
		elif shared > 0 and front < old.distances[-1]:
			front = maxf(start, ribbon.distance_from(old, front, shared))
		else:
			front = ribbon.distances[-1]
		reveal_rate = (ribbon.distances[-1] - start) * speed


var entries: Dictionary[int, Route] = {}
var moving := false
var revealing := false


func select(ids: PackedInt64Array) -> void:
	var previous := entries
	entries = {}
	if ids.is_empty():
		moving = false
		revealing = false
	for id in ids:
		entries[id] = previous[id] if previous.has(id) else Route.new()


func moved(ids: PackedInt64Array) -> void:
	for id in ids:
		if entries.has(id): entries[id].reveal_pending = true


func refresh(backend: Object, width: float, speed: float) -> void:
	moving = false
	revealing = false
	for id: int in entries:
		var route := entries[id]
		route.sync(backend.get_army_order(id), backend, width, speed)
		if route.ribbon == null: continue
		moving = true
		if route.front < route.ribbon.distances[-1]: revealing = true


func advance(delta: float) -> void:
	revealing = false
	for id: int in entries:
		var route := entries[id]
		if route.ribbon == null: continue
		var length := route.ribbon.distances[-1]
		route.front = minf(length, route.front + delta * route.reveal_rate)
		if route.front < length: revealing = true
