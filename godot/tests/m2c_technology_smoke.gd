# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

const COURT := "res://scenes/game/binders/eu4_court_view.gd"
const TECH := "res://scenes/game/binders/eu4_technology_view.gd"

var _save := ""


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var directory := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
	if directory.is_empty():
		print("Skipping original technology page without AUGUSTUS_TEST_EU4_DIR")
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
	_save = ProjectSettings.globalize_path("user://m2c-technology-%s.json" % OS.get_process_id())
	error = session.save_game(_save)
	if not error.is_empty():
		_finish(error)
		return
	var raw := FileAccess.get_file_as_string(_save)
	var start := raw.find('"tag": "FRA"')
	var end := raw.find("\n      },", start)
	if start < 0 or end < 0:
		_finish("No French country record")
		return
	var record := raw.substr(start, end - start)
	var power := record.find('"monarch_power"')
	if power < 0:
		_finish("No monarch point pool")
		return
	var updated := record.substr(0, power) + record.substr(power).replace('"adm": 0', '"adm": 999').replace('"dip": 0', '"dip": 999').replace('"mil": 0', '"mil": 999')
	# Original level 4 costs 1140 at opening; set the date to three years early.
	var clock := raw.find('"date": "1444.11.11"')
	if clock < 0:
		_finish("No simulation date")
		return
	var file := FileAccess.open(_save, FileAccess.WRITE)
	file.store_string(raw.substr(0, clock) + '"date": "1450.11.11"' + raw.substr(clock + '"date": "1444.11.11"'.length(), start - clock - '"date": "1444.11.11"'.length()) + updated + raw.substr(end))
	file.close()
	error = session.load_saved_game(_save)
	if error.is_empty():
		error = session.start_simulation_runtime(false)
	if not error.is_empty():
		_finish(error)
		return
	root.size = Vector2i(1920, 1080)
	var court: Control = load(COURT).new()
	root.add_child(court)
	court.setup(directory)
	if not court.available:
		_finish("Missing original country tab bar")
		return
	court.set_shown(true)
	court._view.get_control("tab_technology").pressed.emit()
	if court.active_page != "technology":
		_finish("Original technology tab did not select the page")
		return
	var stock: Control = court._pages.technology
	if not stock._original:
		_finish("Original technology page did not mount")
		return
	var stock_button := stock.view.get_control_in(stock.view.get_control("adm"), "tech_research") as BaseButton
	var stock_x := stock_button.position.x
	court.hide()
	var modified: Dictionary = game.assets.load_ui_document(directory, "interface/countrytechnologyview.gui").document.duplicate(true)
	var template: Dictionary = modified.templates.countrytechnologyview_table_adm_tech
	for item: Dictionary in template.children:
		if item.name == "tech_research":
			item.layout.mode.position.x += 18
	template.children = template.children.filter(func(item: Dictionary) -> bool: return item.name != "time_value")
	var panel: Control = load(TECH).new()
	root.add_child(panel)
	panel.position = Vector2(150, 100)
	panel.setup(directory, court.art_origin, modified)
	var button := panel.view.get_control_in(panel.view.get_control("adm"), "tech_research") as BaseButton
	for frame in 600:
		await process_frame
		if panel._quotes.has("adm"):
			break
	if button == null or not is_equal_approx(button.position.x, stock_x + 18):
		_finish("The research button did not move by 18 pixels")
		return
	var quote: Dictionary = panel._quotes.get("adm", {})
	if quote.get("cost") != 780 or quote.get("available") != 999 or button.disabled:
		_finish("Unexpected committed quote: " + str(quote))
		return
	var hit := button.get_global_rect()
	_click(Vector2(hit.position.x - 8, hit.get_center().y))
	for frame in 5:
		await process_frame
	if panel._pending.has("adm") or panel._receipts.has("adm"):
		_finish("Moved button still accepted clicks to its left")
		return
	_click(hit.get_center())
	for frame in 600:
		await process_frame
		if panel._quotes.get("adm", {}).get("current_level") == 4 and panel._receipts.has("adm"):
			break
	if panel._quotes.get("adm", {}).get("current_level") != 4 or not str(panel._receipts.get("adm", "")).contains("780"):
		_finish("The moved button did not buy level 4 from the committed quote: " + str([panel._quotes, panel._receipts, hit]))
		return
	if panel._quotes.adm.available != 219 or not button.disabled:
		_finish("The committed balance or insufficient points state did not refresh")
		return
	for branch: String in ["dip", "mil"]:
		var next_button := panel.view.get_control_in(panel.view.get_control(branch), "tech_research") as BaseButton
		_click(next_button.get_global_rect().get_center())
		for frame in 600:
			await process_frame
			if panel._quotes.get(branch, {}).get("current_level") == 4 and panel._receipts.has(branch):
				break
		if panel._quotes.get(branch, {}).get("available") != 219 or not str(panel._receipts.get(branch, "")).contains("780"):
			_finish("The original %s control did not spend and commit its own pool" % branch)
			return
	error = session.save_game(_save)
	if not error.is_empty():
		_finish(error)
		return
	error = session.load_saved_game(_save)
	if not error.is_empty():
		_finish(error)
		return
	var restored := FileAccess.get_file_as_string(_save)
	start = restored.find('"tag": "FRA"')
	end = restored.find("\n      },", start)
	record = restored.substr(start, end - start)
	for branch: String in ["adm", "dip", "mil"]:
		if not record.contains('"%s_tech": 4' % branch) or not record.contains('"%s": 219' % branch):
			_finish("The Godot save did not retain technology and points for " + branch)
			return
	print("Technology tab, moved research hit region, all three receipts and v4 save/load passed")
	_finish("")


func _click(position: Vector2) -> void:
	var event := InputEventMouseButton.new()
	event.button_index = MOUSE_BUTTON_LEFT
	event.position = position
	event.pressed = true
	root.push_input(event)
	event = event.duplicate()
	event.pressed = false
	root.push_input(event)


func _finish(message: String) -> void:
	if not _save.is_empty():
		DirAccess.remove_absolute(_save)
	if not message.is_empty():
		printerr(message)
	quit(0 if message.is_empty() else 1)
