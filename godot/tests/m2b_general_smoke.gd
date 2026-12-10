# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

const ARMY := "res://scenes/game/binders/eu4_army_view.gd"


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var game := root.get_node("GameSession")
	var session: AugustusSession = game.session
	var directory := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
	var error := session.load_opening(directory)
	if error.is_empty():
		error = session.start_game("FRA")
	if not error.is_empty():
		_finish(error)
		return
	session.set_debug_enabled(true)
	session.dispatch_debug_command("add_power", {"country": "FRA", "kind": "mil", "amount": 50})
	error = session.start_simulation_runtime(false)
	var army_id := 0
	for marker: Dictionary in session.get_army_markers():
		if marker.get("can_command", false):
			army_id = marker.id
			break
	if not error.is_empty() or army_id == 0:
		_finish("could not start the fixture army: " + error)
		return
	var army: Control = load(ARMY).new()
	root.add_child(army)
	root.size = Vector2i(1920, 1080)
	var main: Dictionary = game.assets.load_ui_document(directory, "interface/unitpanel_main.gui").document
	var card: Dictionary = game.assets.load_ui_document(directory, "interface/unitpanel_card.gui").document
	var sub: Dictionary = game.assets.load_ui_document(directory, "interface/unitpanel_sub.gui").document.duplicate(true)
	for child: Dictionary in sub.templates.leader_selection_panel.children:
		if child.name == "recruit_general":
			child.layout.mode.position.x += 17
	if not army._mount(directory, main, card, sub):
		_finish("army panel did not mount")
		return
	army.layout_hud(1.0)
	army.present(army_id)
	var opener: Button = army._view.get_control_in(army._card, "leader_button")
	opener.pressed.emit()
	var recruit: Button = army._view.get_control_in(army._leader_panel, "recruit_general")
	if not army._leader_panel.visible or recruit.disabled or recruit.position.x != 413:
		_finish("recruit control did not follow the authored position or quote")
		return
	var cost: int = army._leader_options.get("recruit_cost", 0)
	if cost <= 0 or recruit.tooltip_text != "招募将领 · %d 军事点数" % cost:
		_finish("recruit tooltip did not display the authoritative quote")
		return
	await process_frame
	var click := InputEventMouseButton.new()
	click.button_index = MOUSE_BUTTON_LEFT
	click.position = recruit.get_global_rect().get_center()
	click.pressed = true
	root.push_input(click)
	click = click.duplicate()
	click.pressed = false
	root.push_input(click)
	await _receipt(army)
	if army._leader_options.get("generals", []).size() != 1 or not recruit.disabled:
		_finish("click on the relocated recruit control did not spend MIL and add a general")
		return
	var rejected: Dictionary = await game.dispatch_command("recruit_general", {})
	if rejected.ok or not recruit.tooltip_text.begins_with("军事点数不足") \
			or recruit.tooltip_text != rejected.message or army._leader_options.get("recruit_code") != rejected.code:
		_finish("unaffordable quote did not use the command's localized failure")
		return
	var row: Button = army._view.get_control("leader_entry_button")
	row.pressed.emit()
	await _receipt(army)
	if not session.get_army_info(army_id).has("general_name"):
		_finish("assignment did not reach the committed army")
		return
	var clear: Button = army._view.get_control_in(army._leader_panel, "noleader_button")
	clear.pressed.emit()
	await _receipt(army)
	_finish("dismissal did not clear the army" if session.get_army_info(army_id).has("general_name") else "")


func _receipt(army: Control) -> void:
	for frame in 300:
		await process_frame
		if not army._leader_pending:
			return


func _finish(error: String) -> void:
	if error.is_empty():
		print("[M2B_GENERAL_SMOKE] PASS")
	else:
		push_error(error)
	quit(int(not error.is_empty()))
