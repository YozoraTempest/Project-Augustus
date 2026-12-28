# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

var received: Array[String] = []
var closed_count := 0


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var runtime: Control = load("res://ui/runtime/ui_runtime.gd").new()
	root.add_child(runtime)
	runtime.open_spec(UiSpec.document("rival_picker_check", []))
	var picker: Control = load("res://scenes/game/binders/eu4_rival_picker.gd").new()
	root.add_child(picker)
	picker.call("setup", runtime)
	picker.connect("closed", func() -> void: closed_count += 1)
	var rows := [
		{"tag": "ONE", "name": "First test country", "opinion": 15, "army": "10%", "navy": "0%", "can_select": true},
		{"tag": "TWO", "name": "Second test country", "opinion": -15, "army": "0%", "navy": "5%", "can_select": false, "reason": "Already selected"},
	]
	var receive := func(tag: String) -> void: received.append(tag)
	picker.call("open", "", {"loading": true, "rows": rows}, receive)
	if not _check(_button_starting_with(picker, rows[0].name) == null and picker.call("is_open"),
			"A pending quote must leave the picker open without actionable candidates"):
		return
	picker.call("refresh", {"rows": rows})
	var first := _button_starting_with(picker, rows[0].name)
	var second := _button_starting_with(picker, rows[1].name)
	if not _check(first != null and second != null and not first.disabled and second.disabled,
			"The picker must show eligible and disabled candidates together"):
		return
	first.pressed.emit()
	if not _check(received == ["ONE"] and not picker.call("is_open") and closed_count == 1, "Selecting must close and return the country tag"):
		return
	picker.call("open", "", {"rows": rows, "current": "ONE", "can_remove": false}, receive)
	var remove := _button_starting_with(picker, picker.call("_text", "REMOVE_RIVAL"))
	if not _check(remove != null and remove.disabled, "A locked slot must disable removal"):
		return
	var escape := InputEventKey.new()
	escape.keycode = KEY_ESCAPE
	escape.pressed = true
	if not _check(picker.call("handle_key", escape) and not picker.call("is_open") and received == ["ONE"] and closed_count == 2,
			"Escape must close without choosing"):
		return
	picker.call("open", "", {"rows": rows, "current": "ONE", "can_remove": true}, receive)
	remove.pressed.emit()
	if not _check(received == ["ONE", ""] and not picker.call("is_open") and closed_count == 3, "Removal must return an empty country tag"):
		return
	picker.call("open", "", {"rows": rows}, receive)
	var back := _button_starting_with(picker, picker.call("_text", "BACK"))
	if not _check(back != null, "Missing Back action"):
		return
	back.pressed.emit()
	picker.call("close")
	if not _check(closed_count == 4 and not picker.call("is_open") and received == ["ONE", ""],
			"Back must restore the diplomacy panel once, without committing a selection"):
		return
	print("AUGUSTUS_CI_RIVAL_PICKER_CHECK_OK")
	quit()


func _button_starting_with(parent: Control, text: String) -> Button:
	for button: Button in parent.find_children("*", "Button", true, false):
		if button.is_visible_in_tree() and button.text.begins_with(text):
			return button
	return null


func _check(ok: bool, message: String) -> bool:
	if not ok:
		printerr(message)
		quit(1)
	return ok
