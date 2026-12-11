# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

const COURT := "res://scenes/game/binders/eu4_court_view.gd"
const IDEAS := "res://scenes/game/binders/eu4_ideas_view.gd"
const SOURCE := "interface/countryideasview.gui"
const GROUP := "influence_ideas"

var _save := ""


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var directory := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
	if directory.is_empty():
		print("Skipping original Ideas page without AUGUSTUS_TEST_EU4_DIR")
		quit()
		return
	var game := root.get_node("GameSession")
	var session: AugustusSession = game.session
	var error := session.load_opening(directory)
	if error.is_empty():
		error = session.start_game("FRA")
	_save = ProjectSettings.globalize_path("user://m2c-ideas-%d.json" % OS.get_process_id())
	if error.is_empty():
		error = session.save_game(_save)
	if not error.is_empty():
		_finish(error)
		return
	var raw := FileAccess.get_file_as_string(_save)
	var start := raw.find('"tag": "FRA"')
	var end := raw.find("\n      },", start)
	var record := raw.substr(start, end - start)
	var power := record.find('"monarch_power"')
	if start < 0 or end < 0 or power < 0:
		_finish("Missing French point pools")
		return
	var funded := record.substr(0, power).replace('"adm_tech": 3', '"adm_tech": 4') + record.substr(power).replace('"adm": 0', '"adm": 999').replace('"dip": 0', '"dip": 999')
	var file := FileAccess.open(_save, FileAccess.WRITE)
	file.store_string((raw.substr(0, start) + funded + raw.substr(end)).replace('"date": "1444.11.11"', '"date": "1466.11.11"'))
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
	court.set_shown(true)
	court._view.get_control("tab_ideas").pressed.emit()
	if court.active_page != "ideas":
		_finish("Original Ideas tab did not open")
		return
	var stock: Control = court._pages.ideas
	if not await _until(func() -> bool: return stock._data.has("slots")) or not stock._original or stock._data.slots != 0:
		_finish("Opening Ideas data/layout unavailable: " + str(stock._data))
		return
	var tech: Dictionary = await game.dispatch_command("advance_technology", {"branch": "adm", "level": 5, "quoted_cost": 604})
	if not tech.ok or not await _until(func() -> bool: return stock._data.get("slots") == 1):
		_finish("ADM 5 did not unlock the original slot: " + str(tech))
		return
	await create_timer(0.35).timeout
	var unlock := stock.view.get_control_in(stock.view.get_control("free_0"), "unlock") as BaseButton
	if unlock == null:
		_finish("Stock free slot has no unlock button")
		return
	_click(unlock.get_global_rect().get_center())
	if not stock._choosing:
		_finish("Stock free slot did not open the chooser")
		return
	var choice := stock.view.get_control_in(stock.view.get_control("pick_" + GROUP), "ideagroup_background") as BaseButton
	if choice == null:
		_finish("Stock Influence group unavailable")
		return
	# Scroll using the list so the stock row is inside the declared clip area.
	var scroll := stock.view.get_control("dip_ideaunlockgroups_listbox") as ScrollContainer
	scroll.ensure_control_visible(choice)
	await process_frame
	_click(choice.get_global_rect().get_center())
	if not await _until(func() -> bool: return stock._receipt.get("ok", false) and stock._data.get("used") == 1):
		_finish("Stock choice did not commit: " + str([stock._receipt, choice.get_global_rect(), scroll.get_global_rect(), scroll.scroll_vertical]))
		return
	var selected: Dictionary = stock._data.selected[0]
	var first: String = selected.ideas[0].id
	var stock_item: Control = stock.view.get_control("group_" + GROUP + "_" + first)
	var stock_buy := stock.view.get_control_in(stock_item, "idea_button") as BaseButton
	if stock_buy == null:
		_finish("Stock purchase control missing")
		return
	var previous_y := stock_buy.position.y
	var previous_extent := stock_buy.get_global_rect().size
	court.hide()

	var modified: Dictionary = game.assets.load_ui_document(directory, SOURCE).document.duplicate(true)
	var template: Dictionary = modified.templates.countryideaview_ideaitem
	for item: Dictionary in template.children:
		if item.name == "idea_button":
			item.layout.mode.position.y += 18
	template.children = template.children.filter(func(item: Dictionary) -> bool: return item.name != "idea_icon_can_unlock")
	var panel: Control = load(IDEAS).new()
	root.add_child(panel)
	panel.setup(directory, court.art_origin, modified)
	if not await _until(func() -> bool: return panel._data.get("used") == 1):
		_finish("Modified Ideas panel did not receive selected group")
		return
	var buy_item: Control = panel.view.get_control("group_" + GROUP + "_" + first)
	var purchase := panel.view.get_control_in(buy_item, "idea_button") as BaseButton
	if purchase == null or not is_equal_approx(purchase.position.y, previous_y + 18) or not purchase.get_global_rect().size.is_equal_approx(previous_extent):
		_finish("Mod position did not propagate to the purchase control")
		return
	if panel.view.get_control_in(buy_item, "idea_icon_can_unlock") != null:
		_finish("Optional control was not removed")
		return
	var hit := purchase.get_global_rect()
	_click(Vector2(hit.get_center().x, hit.position.y - 8))
	await process_frame
	if panel._pending or not panel._receipt.is_empty():
		_finish("Moved button accepted a click at its old position")
		return
	_click(hit.get_center())
	if not await _until(func() -> bool: return panel._receipt.get("ok", false) and panel._data.selected[0].purchased == 1):
		_finish("Moved button did not commit: " + str([panel._receipt, hit]))
		return
	var receipt: Dictionary = panel._receipt.outcome
	if receipt.paid != 400 or receipt.idea != first or receipt.branch != "dip" or panel._data.selected[0].available != 599:
		_finish("Incorrect receipt or same-category balance: " + str(receipt))
		return
	var second: String = selected.ideas[1].id
	var button := panel.view.get_control_in(panel.view.get_control("group_" + GROUP + "_" + second), "idea_button") as BaseButton
	_click(button.get_global_rect().get_center())
	if not await _until(func() -> bool: return panel._data.selected[0].purchased == 2):
		_finish("Second purchase did not commit")
		return
	var third: String = selected.ideas[2].id
	button = panel.view.get_control_in(panel.view.get_control("group_" + GROUP + "_" + third), "idea_button") as BaseButton
	if not button.disabled or panel._data.selected[0].available != 199 or panel._data.unlocked != 0:
		_finish("Insufficient points or national progress not reflected")
		return
	print("Stock Ideas tab, stock chooser, moved purchase hit region, optional control, DIP receipts and point limits passed")
	_finish("")


func _until(predicate: Callable) -> bool:
	for frame in 900:
		await process_frame
		if predicate.call():
			return true
	return false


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
