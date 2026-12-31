# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var yard = load("res://scenes/game/binders/eu4_shipyard.gd").new()
	var band := Control.new()
	yard.add_child(band)
	root.add_child(yard)
	var offers := {"offers": [{"kind": "heavy"}, {"kind": "light", "flagship_cost": "0"}]}
	var ok: bool = yard._has_flagship_quote(offers, "light") and not yard._has_flagship_quote(offers, "heavy")
	for id in [41, 0, 57]:
		yard._order_hint(band, {"id": id, "flagship": id != 0, "progress": 10})
		ok = ok and band.get_meta("flagship_order") == id and band.gui_input.get_connections().size() == 1
	yard.free()
	if not ok:
		printerr("Shipyard offer or recycled order binding mismatch")
	quit(0 if ok else 1)
