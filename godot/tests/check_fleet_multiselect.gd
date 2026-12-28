# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var selection = load("res://scenes/map/fleet_orders.gd").new()
	var visible := func(_province: int) -> int: return 2
	var port := Vector2(20, 30)
	var east := Vector2(40, 30)
	var south := Vector2(20, 55)
	var fleets := {
		1: {"position": port, "province": 10, "in_port": true, "engaged": false},
		2: {"position": port, "province": 10, "in_port": true, "engaged": false},
		3: {"position": east, "province": 11, "engaged": false},
	}
	var ids := PackedInt64Array([1, 2, 3])
	selection.refresh(fleets, ids)
	fleets[1].route_positions = PackedVector2Array([port, east])
	fleets[2].route_positions = PackedVector2Array([port, south])
	selection.refresh(fleets, ids)
	var departures := {1: {"distance": 1.0}, 2: {"distance": 2.0}}
	var orders: Dictionary = selection.project(100.0, null, departures, visible)
	if orders.size() != 3 or not orders[1].anchor.is_equal_approx(Vector2(21, 30)) \
			or not orders[2].anchor.is_equal_approx(Vector2(20, 32)) or orders[3].anchor != east \
			or orders[1].route.front != 0.0 or orders[2].route.front != 0.0 \
			or orders[1].route.ribbon.points[-1] != east or orders[2].route.ribbon.points[-1] != south:
		printerr("Selected fleets must retain their own ring and route even in a shared port.")
		quit(1)
		return
	var fog := func(province: int) -> int: return 2 if province == 10 else 1
	orders = selection.project(100.0, null, departures, fog)
	if orders.size() != 2 or orders.has(3):
		printerr("Only fleets in visible provinces may display orders.")
		quit(1)
		return
	fleets[1] = {"position": east, "province": 11, "engaged": false}
	selection.refresh(fleets, PackedInt64Array([1, 2]))
	orders = selection.project(100.0, null, departures, visible)
	if orders.has(3) or orders[1].anchor != east or orders[1].route.get("ribbon") != null \
			or orders[2].route.ribbon.points[-1] != south:
		printerr("Arrival and deselection must leave the other fleet's route intact.")
		quit(1)
		return
	selection.refresh(fleets, PackedInt64Array())
	if not selection.project(100.0, null, {}, visible).is_empty():
		printerr("Clearing fleet selection must remove every order.")
		quit(1)
		return
	print("AUGUSTUS_CI_FLEET_MULTISELECT_CHECK_OK")
	quit(0)
