# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

const UpgradeDialog := preload("res://scenes/game/binders/eu4_subject_upgrade_dialog.gd")

var _commands: Array = []


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var dialog := UpgradeDialog.new()
	root.add_child(dialog)
	dialog.setup({}, Vector2.ZERO, null, "")
	var rows := [
		{"id": "test_right", "name": "Test Rights", "cost": "50", "description": "Test description",
			"active": false, "allowed": true, "reason": ""},
		{"id": "test_locked", "name": "Locked Rights", "cost": "100", "description": "",
			"active": false, "allowed": false, "reason": "Unavailable"},
	]
	dialog.open("ONE", "TWO", rows, _submit)
	var runtime := dialog.get_child(0) as UiRuntime
	var agree := runtime.view.get_control("AgreeButton") as BaseButton
	var choices := dialog.find_children("*", "CheckButton", true, false).filter(
		func(button: BaseButton) -> bool: return button.is_visible_in_tree())
	if not _check(agree != null and agree.disabled and choices.size() == 2
			and not choices[0].disabled and choices[1].disabled,
			"Confirmation requires an available option"):
		return
	choices[0].pressed.emit()
	rows[0].active = true
	dialog.update_rows(rows)
	if not _check(agree.disabled and _commands.is_empty(), "A changed active state must clear selection"):
		return
	choices[0].pressed.emit()
	agree.pressed.emit()
	if not _check(_commands == [["ONE", "test_right", true]] and not agree.is_visible_in_tree(),
			"Confirm must revoke the selected upgrade exactly once"):
		return
	rows[0].active = false
	dialog.open("ONE", "TWO", rows, _submit)
	choices[0].pressed.emit()
	var escape := InputEventKey.new()
	escape.keycode = KEY_ESCAPE
	if not _check(dialog.handle_key(escape) and not agree.is_visible_in_tree() and _commands.size() == 1,
			"Escape must close without spending anything"):
		return
	dialog.open("ONE", "TWO", rows, _submit)
	choices[0].pressed.emit()
	agree.pressed.emit()
	if not _check(_commands == [["ONE", "test_right", true], ["ONE", "test_right", false]],
			"Confirm must apply an inactive upgrade"):
		return
	print("AUGUSTUS_CI_SUBJECT_UPGRADES_CHECK_OK")
	quit()


func _submit(tag: String, id: String, revoke: bool) -> Dictionary:
	_commands.append([tag, id, revoke])
	return {"ok": true}


func _check(ok: bool, message: String) -> bool:
	if not ok:
		printerr(message)
		quit(1)
	return ok
