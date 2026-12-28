# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

const Routes := preload("res://scenes/map/army_order_routes.gd")
var orders := {}


func get_army_order(id: int) -> Dictionary:
	return orders[id]


func province_at(_point: Vector2i) -> int:
	return 0


func _order(origin: Vector2, target: Vector2) -> Dictionary:
	return {"position": origin, "movement": {"started_on": "1444.11.11", "leg_index": 0,
		"to": 3, "destination": 3, "route": [{"from_position": origin, "to_position": target}]}}


func _initialize() -> void:
	var routes := Routes.new()
	var target := Vector2(50, 50)
	orders[1] = _order(Vector2(20, 50), target)
	orders[2] = {"position": Vector2(50, 10), "movement": null}
	routes.select(PackedInt64Array([1]))
	routes.refresh(self, 200, 2)
	routes.select(PackedInt64Array([1, 2]))
	routes.refresh(self, 200, 2)
	if routes.entries.size() != 2 or routes.entries[2].data.position != Vector2(50, 10):
		printerr("Extending the selection must add a second anchor even when the lead army stays selected.")
		quit(1)
		return
	orders[2] = _order(Vector2(50, 10), target)
	routes.moved(PackedInt64Array([2]))
	routes.refresh(self, 200, 2)
	routes.advance(0.1)
	var first := routes.entries[1]
	var second := routes.entries[2]
	if first.ribbon.points[0] != Vector2(20, 50) or second.ribbon.points[0] != Vector2(50, 10) \
			or first.front != first.end or second.front <= 0 or second.front >= second.end:
		printerr("An existing march and a new march to the same province must progress independently.")
		quit(1)
		return
	var progress := second.front
	routes.select(PackedInt64Array([2]))
	routes.refresh(self, 200, 2)
	if routes.entries.has(1) or routes.entries[2].front != progress:
		printerr("Removing the lead army must keep the remaining march in progress.")
		quit(1)
		return
	routes.select(PackedInt64Array())
	if not routes.entries.is_empty() or routes.moving or routes.revealing:
		printerr("Clearing the selection must stop all march overlays.")
		quit(1)
		return
	print("AUGUSTUS_CI_ARMY_MULTISELECT_CHECK_OK")
	quit(0)
