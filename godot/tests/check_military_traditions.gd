# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

var game: Node
var viewport: SubViewport


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() != 2:
		printerr("Expected: <EU4 directory> <country with distinct army and navy traditions>")
		quit(2)
		return
	game = root.get_node("GameSession")
	var error: String = game.load_game(args[0])
	if error.is_empty():
		error = game.start_game(args[1])
	if error.is_empty():
		viewport = SubViewport.new()
		viewport.size = Vector2i(1920, 1080)
		root.add_child(viewport)
		error = await _exercise(args[0])
		viewport.queue_free()
		await process_frame
	if game.is_started():
		game.clear_game()
	if not error.is_empty():
		printerr(error)
		quit(1)
		return
	print("AUGUSTUS_CI_MILITARY_TRADITIONS_CHECK_OK")
	quit()


func _exercise(directory: String) -> String:
	game.ui_font_cache.use_directory(directory)
	var loaded: Dictionary = game.assets.load_ui_document(directory, "interface/countrymilitaryview.gui")
	if not loaded.ok:
		return "Military declaration unavailable"
	var document: Dictionary = loaded.document.duplicate(true)
	var position: Dictionary = {}
	for slot: Dictionary in document.templates.countrymilitaryview.children:
		if slot.name == "army_tradition_value":
			position = slot.layout.mode.position
			position.x += 9
			break
	var panel: Control = load("res://scenes/game/binders/eu4_military_view.gd").new()
	panel.hide()
	viewport.add_child(panel)
	panel.setup(directory, Vector2.ZERO, document)
	var army := panel.view.get_control("army_tradition_value") as RichTextLabel
	var navy := panel.view.get_control("navy_tradition_value") as RichTextLabel
	if position.is_empty() or army == null or navy == null or not is_equal_approx(army.position.x, position.x):
		return "The army balance did not follow the changed declaration"
	panel.show()
	await process_frame
	await process_frame
	var reply: Dictionary = game.session.get_commerce_view('{"kind":"traditions"}')
	if reply.is_empty() or reply.summary.army_micro == reply.summary.navy_micro:
		return "Choose a country with distinct starting balances, e.g. TIM"
	if not _matches(army, reply.summary.army_micro) or not _matches(navy, reply.summary.navy_micro):
		return "Opening balances disagree with the controlling seat"
	var start: String = game.get_clock_state().date
	game.set_game_speed(5)
	if game.get_clock_state().paused:
		game.toggle_pause()
	var deadline := Time.get_ticks_msec() + 60000
	while Time.get_ticks_msec() < deadline:
		await process_frame
		var date: String = game.get_clock_state().date
		if date.get_slice(".", 1) != start.get_slice(".", 1):
			break
	await process_frame
	reply = game.session.get_commerce_view('{"kind":"traditions"}')
	for branch: String in ["army", "navy"]:
		var label := army if branch == "army" else navy
		var month: Variant = reply.summary.get(branch + "_month")
		if not month is Dictionary or not _matches(label, reply.summary[branch + "_micro"]):
			return "Missing monthly update: " + branch
		var motion := InputEventMouseMotion.new()
		motion.position = label.get_global_rect().get_center()
		motion.global_position = motion.position
		viewport.push_input(motion, true)
		if viewport.gui_get_hovered_control() != label:
			return "Hover missed the tradition value: " + branch
		var visible := ""
		for line: RichTextLabel in game.ui_tooltip_manager.find_children("*", "RichTextLabel", true, false):
			if line.is_visible_in_tree():
				visible += line.get_parsed_text()
		if not visible.contains(month.on) or visible.contains("$VAL"):
			return "Hover did not show the current monthly settlement: " + branch
	panel.hide()
	game.clear_game()
	panel.show()
	await process_frame
	await process_frame
	if army.get_parsed_text().is_valid_float() or navy.get_parsed_text().is_valid_float():
		return "Private balances survived the end of the session"
	return ""


func _matches(label: RichTextLabel, micro: int) -> bool:
	return label.get_parsed_text() == "%.1f" % (float(micro) / 1_000_000.0)
