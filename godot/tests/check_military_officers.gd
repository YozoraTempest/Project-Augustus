# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

var game: Node
var viewport: SubViewport


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() != 2:
		printerr("Expected: <EU4 directory> <country with enough military power for a general>")
		quit(2)
		return
	game = root.get_node("GameSession")
	var error: String = game.load_game(args[0])
	if error.is_empty():
		error = game.start_game(args[1])
	if error.is_empty():
		game.ui_font_cache.use_directory(args[0])
		viewport = SubViewport.new()
		viewport.size = Vector2i(1920, 1080)
		root.add_child(viewport)
		var panel: Control = load("res://scenes/game/binders/eu4_military_view.gd").new()
		viewport.add_child(panel)
		error = await _check(panel, args[0])
		viewport.queue_free()
		await process_frame
	if game.is_started():
		game.clear_game()
	if not error.is_empty():
		printerr(error)
		quit(1)
		return
	print("AUGUSTUS_CI_MILITARY_OFFICERS_CHECK_OK")
	quit()


func _check(panel: Control, directory: String) -> String:
	var loaded: Dictionary = game.assets.load_ui_document(directory, "interface/countrymilitaryview.gui")
	if not loaded.ok:
		return "Missing military GUI"
	var document: Dictionary = loaded.document.duplicate(true)
	var moved := 0.0
	for slot: Dictionary in document.templates.leader_list_entry.children:
		if slot.name == "leader_dismiss":
			slot.layout.mode.position.x -= 8
			moved = slot.layout.mode.position.x
			break
	var origin: Dictionary = document.templates.domesticpanel_unit_select.layout.mode.position
	panel.setup(directory, Vector2(origin.x, origin.y), document)
	await process_frame
	await process_frame
	var view: RefCounted = panel.view
	var before: Dictionary = game.session.get_military_officers()
	if before.get("country") != game.get_player_country():
		return "Officer roster is not for the active seat"
	for branch: String in ["army", "navy"]:
		var label := view.get_control(branch + "_label") as RichTextLabel
		var count := "%d/%d" % [before[branch], before[branch + "_free"]]
		if label == null or not label.get_parsed_text().contains(count):
			return "Incorrect officer count: " + branch
	var recruit := view.get_control("button_recruit_general") as BaseButton
	if recruit == null or recruit.disabled or not before.actions.general.enabled:
		return "Choose a country that can recruit a general"
	_click(recruit.get_global_rect().get_center())
	if not await _wait_count(before.army + 1):
		return "Recruitment did not add a general"
	var after: Dictionary = game.session.get_military_officers()
	var leader: Dictionary = after.leaders.back()
	var list := view.get_control("leaderlist") as ScrollContainer
	list.scroll_vertical = int(list.get_v_scroll_bar().max_value)
	await process_frame
	var row := list.get_node("Items").get_child(-1) as Control
	var dismiss := view.get_control_in(row, "leader_dismiss") as BaseButton
	var detach := view.get_control_in(row, "leader_detach") as BaseButton
	var label := view.get_control_in(row, "leader_name") as RichTextLabel
	if label == null or label.get_parsed_text() != leader.name or not detach.disabled or dismiss.disabled:
		return "New general must be named, unassigned, and dismissible"
	if not is_equal_approx(dismiss.position.x, moved):
		return "Dismiss did not follow the modified row declaration"
	var hit := dismiss.get_global_rect()
	_click(Vector2(hit.position.x + 4, hit.get_center().y))
	if not await _wait_count(before.army):
		return "Dismiss did not respond at its new left edge"
	var final_state: Dictionary = game.session.get_military_officers()
	if final_state.leaders != before.leaders:
		return "Dismissal changed an existing commission"
	return ""


func _wait_count(expected: int) -> bool:
	var deadline := Time.get_ticks_msec() + 10000
	while Time.get_ticks_msec() < deadline:
		await process_frame
		if game.session.get_military_officers().get("army") == expected:
			await process_frame
			await process_frame
			return true
	return false


func _click(point: Vector2) -> void:
	var motion := InputEventMouseMotion.new()
	motion.position = point
	motion.global_position = point
	viewport.push_input(motion, true)
	for down in [true, false]:
		var click := InputEventMouseButton.new()
		click.position = point
		click.global_position = point
		click.button_index = MOUSE_BUTTON_LEFT
		click.pressed = down
		viewport.push_input(click, true)
