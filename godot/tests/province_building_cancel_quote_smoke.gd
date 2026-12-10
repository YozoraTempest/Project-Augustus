# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

var _failures: Array[String] = []
var _commands: Array[Dictionary] = []


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var directory := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
	var session := root.get_node("GameSession")
	session.game_directory = directory
	root.gui_embed_subwindows = true
	root.size = Vector2i(1600, 900)
	var province: Control = load("res://scenes/game/binders/province_view_binder.gd").new()
	root.add_child(province)
	province.setup(directory)
	if not province.uses_eu4_window():
		printerr("[BUILD_CANCEL_QUOTE] could not mount provinceview.gui")
		quit(1)
		return
	var window: RefCounted = province._original
	var menu: RefCounted = window._buildings
	menu._dispatch = _dispatch
	menu.refresh_requested.disconnect(window._refresh_construction)
	menu.construction_failed.disconnect(window.construction_failed.emit)
	var sample := {"id": 5, "name": "Filibe"}
	var project := {"id": "fort_15th", "order_id": 1, "name": "Castle",
		"completes_on": "1447.4.11", "refund_permille": 1000, "refund": "200"}
	var data := {"slot_capacity": 2, "project": project}
	menu.present(sample, data, true)
	menu._confirm_cancel()
	_expect(_body(menu).contains("100.0%") and _body(menu).contains("200"), "first dialog quotes 100% and 200")

	project.refund_permille = 500
	project.refund = "100"
	menu.present(sample, data, true)
	_agree(menu)
	await process_frame
	await process_frame
	_expect(_commands.size() == 1 and _commands[0].get("refund_permille") == 1000 and _commands[0].get("refund") == "200",
		"first command protects the original quote even after a refresh")
	_expect(_body(menu).contains("50.0%") and _body(menu).contains("100"), "a lower quote needs a second confirmation")
	_agree(menu)
	await process_frame
	await process_frame
	_expect(_commands.size() == 2 and _commands[1] == {"province_id": 5, "building": "fort_15th", "order_id": 1, "refund_permille": 500, "refund": "100"},
		"second click accepts only the new quote for the same order")
	_expect(menu._confirmation == null, "accepted retry does not reopen the dialog")
	province.free()
	await process_frame
	for failure in _failures:
		printerr("[BUILD_CANCEL_QUOTE] ", failure)
	if _failures.is_empty():
		print("[BUILD_CANCEL_QUOTE] PASS")
	quit(int(not _failures.is_empty()))


func _dispatch(_kind: String, args: Dictionary) -> Dictionary:
	_commands.append(args)
	await process_frame
	if _commands.size() == 1:
		return {"ok": false, "code": "construction.refund_changed", "message": "Refund changed"}
	return {"ok": true}


func _body(menu: RefCounted) -> String:
	if menu._confirmation == null: return ""
	return menu._confirmation.get_child(0).view.get_control("Description").get_parsed_text()


func _agree(menu: RefCounted) -> void:
	if menu._confirmation != null:
		menu._confirmation.get_child(0).view.get_control("AgreeButton").pressed.emit()


func _expect(condition: bool, message: String) -> void:
	if not condition: _failures.append(message)
