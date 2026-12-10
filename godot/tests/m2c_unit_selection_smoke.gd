# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

const COURT := "res://scenes/game/binders/eu4_court_view.gd"
const MILITARY := "res://scenes/game/binders/eu4_military_view.gd"
const SOURCE := "interface/countrymilitaryview.gui"

var _save := ""


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var directory := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
	if directory.is_empty():
		print("Skipping original unit selection without AUGUSTUS_TEST_EU4_DIR")
		quit()
		return
	var game := root.get_node("GameSession")
	var session: AugustusSession = game.session
	var error := session.load_opening(directory)
	if error.is_empty():
		error = session.start_game("FRA")
	if not error.is_empty():
		_finish(error)
		return
	var entry: Dictionary = session.get_land_unit_selection().kinds
	if not entry.artillery.candidates.is_empty():
		_finish("France already has an artillery model before research")
		return
	_save = ProjectSettings.globalize_path("user://m2c-units-%d.json" % OS.get_process_id())
	# Buy through each real level. Only the date and available points are set in the save.
	error = _fund_mil(session)
	if not error.is_empty():
		_finish(error)
		return
	root.size = Vector2i(1920, 1080)
	var court: Control = load(COURT).new()
	root.add_child(court)
	court.setup(directory)
	court.set_shown(true)
	court.open_page("technology")
	await create_timer(0.35).timeout
	var technology_page: Control = court._pages.technology
	var research := technology_page.view.get_control_in(
		technology_page.view.get_control("mil"), "tech_research") as BaseButton
	for level in range(4, 8):
		if level > 4:
			error = _fund_mil(session)
			if not error.is_empty():
				_finish(error)
				return
		for frame in 600:
			await process_frame
			var quote: Dictionary = technology_page._quotes.get("mil", {})
			if quote.get("next_level") == level and not research.disabled:
				break
		if research == null or research.disabled:
			_finish("No original MIL %d purchase button: %s" % [level, technology_page._quotes])
			return
		_click(research.get_global_rect().get_center())
		for frame in 600:
			await process_frame
			if session.get_land_unit_selection().level == level and not technology_page._pending.has("mil"):
				break
		if session.get_land_unit_selection().level != level:
			_finish("MIL %d was not purchased through the original button" % level)
			return
	_click(court._view.get_control("tab_military").get_global_rect().get_center())
	await process_frame
	if court.active_page != "military" or not court._pages.military._original:
		_finish("Original military tab did not open")
		return
	var stock: Control = court._pages.military
	_click(stock._button("artillery").get_global_rect().get_center())
	await process_frame
	var stock_choice := _choice(stock)
	if stock_choice == null:
		_finish("Original artillery button did not show an available alternative")
		return
	var stock_x := stock_choice.position.x
	court.hide()
	var source: Dictionary = game.assets.load_ui_document(directory, SOURCE).document.duplicate(true)
	var row: Dictionary = source.templates.domesticpanel_unit_selection_entry
	for item: Dictionary in row.children:
		if item.name == "unit_selection_button":
			item.layout.mode.position.x += 18
	row.children = row.children.filter(func(item: Dictionary) -> bool: return item.name != "level_required")
	var panel: Control = load(MILITARY).new()
	root.add_child(panel)
	panel.setup(directory, court.art_origin, source)
	_click(panel._button("artillery").get_global_rect().get_center())
	await process_frame
	var choice := _choice(panel)
	if choice == null or not is_equal_approx(choice.position.x, stock_x + 18):
		_finish("The candidate did not move 18 pixels with its declaration")
		return
	var target := str(choice.get_meta("unit_model"))
	var hit := choice.get_global_rect()
	_click(Vector2(hit.position.x - 8, hit.get_center().y))
	await process_frame
	if panel._pending or not panel._receipt.is_empty():
		_finish("The old hit region still submits a selection")
		return
	_click(hit.get_center())
	for frame in 600:
		await process_frame
		if not panel._receipt.is_empty():
			break
	if panel._receipt.is_empty() or session.get_land_unit_selection().kinds.artillery.selected != target:
		_finish("The moved button did not commit the selected artillery")
		return
	var province := 0
	for marker: Dictionary in session.get_army_markers():
		if marker.can_command:
			province = marker.province
			break
	var order: Dictionary = await game.dispatch_command("start_recruitment", {
		"province_id": province, "kind": "artillery"})
	if not order.ok or session.get_recruitment_info(province).orders[0].unit != target:
		_finish("The committed recruitment did not use the selected artillery: " + str(order))
		return
	error = session.save_game(_save)
	if error.is_empty():
		error = session.load_saved_game(_save)
	if error.is_empty() and session.get_land_unit_selection().kinds.artillery.selected != target:
		error = "Reload lost the artillery selection"
	if error.is_empty():
		print("Original MIL 7 purchase, military tab, moved selection hit region and v4 reload passed")
	_finish(error)


func _fund_mil(session: AugustusSession) -> String:
	var error := session.save_game(_save)
	if not error.is_empty():
		return error
	var raw := FileAccess.get_file_as_string(_save).replace('"date": "1444.11.11"', '"date": "1492.1.1"')
	var start := raw.find('"tag": "FRA"')
	var end := raw.find("\n      },", start)
	if start < 0 or end < 0:
		return "No French country record"
	var record := raw.substr(start, end - start)
	var regex := RegEx.create_from_string('"mil": [0-9]+')
	var power := record.find('"monarch_power"')
	if power < 0:
		return "No monarch points"
	var updated := record.substr(0, power) + regex.sub(record.substr(power), '"mil": 999', false)
	var treasury := RegEx.create_from_string('"treasury": "[^"]+"')
	updated = treasury.sub(updated, '"treasury": "1000"', false)
	var file := FileAccess.open(_save, FileAccess.WRITE)
	file.store_string(raw.substr(0, start) + updated + raw.substr(end))
	file.close()
	error = session.load_saved_game(_save)
	if error.is_empty():
		error = session.start_simulation_runtime(false)
	return error


func _choice(panel: Control) -> BaseButton:
	for button: BaseButton in panel._picker.find_children("*", "BaseButton", true, false):
		if button.has_meta("unit_model") and not button.disabled:
			return button
	return null


func _click(position: Vector2) -> void:
	var event := InputEventMouseButton.new()
	event.button_index = MOUSE_BUTTON_LEFT
	event.position = position
	event.pressed = true
	root.push_input(event)
	event = event.duplicate()
	event.pressed = false
	root.push_input(event)


func _finish(error: String) -> void:
	if not _save.is_empty():
		DirAccess.remove_absolute(_save)
	if not error.is_empty():
		printerr(error)
	quit(0 if error.is_empty() else 1)
