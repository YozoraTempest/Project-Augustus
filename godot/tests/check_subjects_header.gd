# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() != 1:
		printerr("Expected: <EU4 directory>")
		quit(2)
		return
	var game := root.get_node("GameSession")
	var loaded: Dictionary = game.assets.load_ui_document(args[0], "interface/countrysubjectsview.gui")
	if not loaded.ok:
		printerr(loaded.error)
		quit(1)
		return
	var document: Dictionary = loaded.document.duplicate(true)
	var viewport := SubViewport.new()
	viewport.size = Vector2i(1920, 1080)
	root.add_child(viewport)
	var error := await _check(viewport, args[0], document, false)
	if error.is_empty():
		for slot: Dictionary in document.templates.countrysubjectview.children:
			if slot.name == "subjectspanel_bg_bottom":
				slot.layout.mode.position.y += 150
		error = await _check(viewport, args[0], document, true)
	viewport.free()
	if not error.is_empty():
		printerr(error)
		quit(1)
		return
	print("AUGUSTUS_CI_SUBJECTS_HEADER_CHECK_OK")
	quit()


func _check(viewport: SubViewport, directory: String, document: Dictionary, split: bool) -> String:
	var page: Control = load("res://scenes/game/binders/eu4_subjects_view.gd").new()
	viewport.add_child(page)
	page.setup(directory, Vector2.ZERO, document)
	await process_frame
	var header := page.view.get_control("subjectspanel_bg_top") as TextureRect
	var body := page.view.get_control("subjectspanel_bg_bottom") as TextureRect
	var error := ""
	if header == null or body == null or not body.is_visible_in_tree() or header.visible != split:
		error = "Only a split panel should show the separate header (split=%s)" % split
	else:
		var motion := InputEventMouseMotion.new()
		motion.position = header.get_global_rect().get_center()
		viewport.push_input(motion, true)
		if viewport.gui_get_hovered_control() != (header if split else body):
			error = "The visible header must stop pointer input before it reaches the map"
	page.free()
	return error
