# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

var viewport: SubViewport


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() != 2:
		printerr("Expected: <EU4 directory> <country with cavalry>")
		quit(2)
		return
	var game := root.get_node("GameSession")
	var error: String = game.load_game(args[0])
	if error.is_empty():
		error = game.start_game(args[1])
	if error.is_empty():
		game.ui_font_cache.use_directory(args[0])
		var loaded: Dictionary = game.assets.load_ui_document(args[0], "interface/countrymilitaryview.gui")
		if loaded.ok:
			viewport = SubViewport.new()
			viewport.size = Vector2i(1920, 1080)
			root.add_child(viewport)
			var panel: Control = load("res://scenes/game/binders/eu4_military_view.gd").new()
			viewport.add_child(panel)
			error = await _check(panel, args[0], loaded.document.duplicate(true))
			viewport.queue_free()
			await process_frame
		else:
			error = "Military declaration unavailable"
	if game.is_started():
		game.clear_game()
	if not error.is_empty():
		printerr(error)
		quit(1)
		return
	print("AUGUSTUS_CI_MILITARY_PICKER_CHECK_OK")
	quit()


func _check(panel: Control, directory: String, document: Dictionary) -> String:
	const SHIFT := 12.0
	var moved := 0.0
	for slot: Dictionary in document.templates.countrymilitaryview.children:
		if slot.name == "cavalry_type_button":
			slot.layout.mode.position.x += SHIFT
			moved = slot.layout.mode.position.x
			break
	var origin: Dictionary = document.templates.domesticpanel_unit_select.layout.mode.position
	panel.setup(directory, Vector2(origin.x, origin.y), document)
	await process_frame
	var view: RefCounted = panel.view
	var cavalry := view.get_control("cavalry_type_button") as Button
	var picker: Control = view.get_control("domesticpanel_unit_select")
	var title := view.get_control("window_title") as RichTextLabel
	var bar: Control = view.get_control("army_professionalism")
	var badge: Control = view.get_control("army_professionalism_icon")
	var check: Control = view.get_control("automatic_full_maintenance_checkbox")
	var label: Control = view.get_control("automatic_full_maintenance_label")
	if cavalry == null or cavalry.disabled or not is_equal_approx(cavalry.position.x, moved):
		return "Cavalry must be available at the changed declaration"
	if title == null or not title.is_visible_in_tree() or bar == null or not bar.is_visible_in_tree():
		return "The overview must show the military heading above professionalism"
	if bar.get_global_rect().get_center().y <= title.get_global_rect().end.y:
		return "The professionalism bar overlaps the military title"
	var meter: TextureProgressBar = panel._progress
	var initial_progress := meter.value
	for rank: Dictionary in panel._rules.markers:
		var level := float(rank.level)
		var marker: TextureRect
		for child in bar.get_children():
			if child is TextureRect and child.texture == panel._ui.font_cache.texture_for(rank.sprite):
				marker = child
				break
		if marker == null:
			return "Missing professionalism marker " + str(rank.name)
		if level > 0:
			meter.value = level * 0.99
			if marker.material == null:
				return "Professionalism marker lit before its threshold"
		meter.value = level
		if marker.material != null:
			return "Professionalism marker stayed grey at its threshold"
	meter.value = initial_progress
	var badge_rect := badge.get_global_rect()
	var initial := [check.get_global_rect(), label.get_global_rect()]
	var hit := cavalry.get_global_rect()
	_click(Vector2(hit.position.x - SHIFT / 2.0, hit.get_center().y))
	if picker.visible:
		return "Cavalry still responds at its old left edge"
	_click(Vector2(hit.end.x - SHIFT / 2.0, hit.get_center().y))
	await process_frame
	if not picker.is_visible_in_tree() or not title.is_visible_in_tree() \
			or title.get_parsed_text().is_empty():
		return "Unit selection must keep the military heading"
	if not badge.is_visible_in_tree() or badge.get_global_rect() != badge_rect:
		return "The picker overlay must leave the professionalism badge in place"
	if initial != [check.get_global_rect(), label.get_global_rect()]:
		return "Maintenance controls moved on opening unit selection"
	_click(view.get_control_in(picker, "back_button").get_global_rect().get_center())
	await process_frame
	if picker.visible or not title.visible or not bar.is_visible_in_tree() \
			or initial != [check.get_global_rect(), label.get_global_rect()]:
		return "Back did not restore the overview in place"
	panel.hide()
	panel.show()
	await process_frame
	if not title.is_visible_in_tree() or not bar.is_visible_in_tree():
		return "Reopening the military overview changed the header"
	panel.hide()
	var page: Dictionary = document.templates.countrymilitaryview
	page.children = page.children.filter(func(slot: Dictionary) -> bool:
		return slot.name != "army_professionalism")
	var plain: Control = panel.get_script().new()
	viewport.add_child(plain)
	plain.setup(directory, Vector2(origin.x, origin.y), document)
	await process_frame
	var plain_title := plain.view.get_control("window_title") as RichTextLabel
	if plain.view.get_control("army_professionalism") != null or plain_title == null \
			or not plain_title.is_visible_in_tree() or plain_title.get_parsed_text().is_empty():
		return "An overview without professionalism must retain the military heading"
	return ""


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
