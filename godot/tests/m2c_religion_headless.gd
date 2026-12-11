# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

const ID := 180
const SOURCE := "interface/provinceview.gui"
const BINDER := "res://scenes/game/binders/province_view_binder.gd"

var _save := ""


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var directory := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
	if directory.is_empty():
		var fallback: Control = load(BINDER).new()
		root.add_child(fallback)
		fallback.setup("")
		_finish("" if fallback.view.get_control("conversion_button") is BaseButton else "No fallback conversion control")
		return
	var game := root.get_node("GameSession")
	var session: AugustusSession = game.session
	var error := session.load_opening(directory)
	if error.is_empty(): error = session.start_game("FRA")
	_save = ProjectSettings.globalize_path("user://m2c-religion-%d.json" % OS.get_process_id())
	if error.is_empty(): error = session.save_game(_save)
	if not error.is_empty():
		_finish(error)
		return
	var raw := FileAccess.get_file_as_string(_save)
	var country := raw.find('"tag": "FRA"')
	var province := raw.find('"180": {', raw.find('"provinces": {'))
	var cash := raw.find('"treasury": ', country) + len('"treasury": ')
	var cash_end := raw.find(",", cash)
	var religion := raw.find('"religion": "catholic"', province)
	if country < 0 or province < 0 or cash < len('"treasury": ') or cash_end < 0 or religion < 0:
		_finish("Missing French treasury or Poitou religion")
		return
	raw = raw.substr(0, religion) + '"religion": "protestant"' + raw.substr(religion + len('"religion": "catholic"'))
	raw = raw.substr(0, cash) + '"2500"' + raw.substr(cash_end)
	var file := FileAccess.open(_save, FileAccess.WRITE)
	file.store_string(raw)
	file.close()
	error = session.load_saved_game(_save)
	if error.is_empty(): error = session.start_simulation_runtime(false)
	if not error.is_empty():
		_finish(error)
		return

	root.size = Vector2i(1920, 1080)
	var top: Control = load("res://scenes/game/binders/topbar_binder.gd").new()
	root.add_child(top)
	top.setup(directory)
	var stock := _panel(directory, {}, session)
	if not await _until(func() -> bool: return stock._context.resolve("province.politics.can_start_conversion", false)):
		_finish("Stock province did not receive a valid quote: " + str([stock._context.resolve("province.politics"), game.get_player_country(), session.get_province_info(ID).get("religion")]))
		return
	var original := stock.view.get_control("religion_button") as BaseButton
	if original == null:
		_finish("Stock religion control missing")
		return
	var original_position := original.position
	stock.queue_free()
	await process_frame
	var document: Dictionary = game.assets.load_ui_document(directory, SOURCE).document.duplicate(true)
	for window: Dictionary in document.roots:
		if window.name != "provinceview": continue
		for slot: Dictionary in window.children:
			if slot.name != "province_window": continue
			for control: Dictionary in slot.children:
				if control.name == "religion_button":
					control.layout.mode.position.y += 32
			slot.children = slot.children.filter(func(control: Dictionary) -> bool: return control.name != "bad_religion_icon")
	var modified := _panel(directory, document, session)
	if not await _until(func() -> bool: return modified._context.resolve("province.politics.can_start_conversion", false)):
		_finish("Modified province did not receive a valid quote")
		return
	await create_timer(0.35).timeout
	var button := modified.view.get_control("religion_button") as BaseButton
	if button == null or not is_equal_approx(button.position.y, original_position.y + 32) or modified.view.has_control("bad_religion_icon"):
		_finish("Moved slot or optional control did not follow the declaration")
		return
	var hit := button.get_global_rect()
	_click(button.get_global_transform() * Vector2(button.size.x / 2, button.size.y / 2 - 32))
	await process_frame
	if modified._context.resolve("province.politics.can_cancel_conversion", false):
		_finish("Old click position still assigned a missionary")
		return
	_click(hit.get_center())
	if not await _until(func() -> bool: return modified._context.resolve("province.politics.can_cancel_conversion", false)):
		_finish("Moved click did not assign a missionary")
		return
	var counter: Control = top.view.get_control("text_missionaries")
	if counter == null or not await _until(func() -> bool: return counter.tooltip_text.contains("0 / 1")):
		_finish("Original topbar did not reflect missionary occupancy")
		return
	_click(hit.get_center())
	if not await _until(func() -> bool: return modified._context.resolve("province.politics.can_start_conversion", false)):
		_finish("Second click did not recall the missionary")
		return
	_finish("")


func _panel(directory: String, document: Dictionary, session: AugustusSession) -> Control:
	var binder: Control = load(BINDER).new()
	root.add_child(binder)
	binder.size = Vector2(root.size)
	binder.setup(directory, document)
	binder.set_panel_open(true)
	binder.show_info(session.get_province_info(ID))
	return binder


func _click(position: Vector2) -> void:
	var event := InputEventMouseButton.new()
	event.button_index = MOUSE_BUTTON_LEFT
	event.position = position
	event.pressed = true
	root.push_input(event)
	event = event.duplicate()
	event.pressed = false
	root.push_input(event)


func _until(predicate: Callable) -> bool:
	for _frame in 300:
		await process_frame
		if predicate.call(): return true
	return false


func _finish(error: String) -> void:
	if not _save.is_empty(): DirAccess.remove_absolute(_save)
	if error.is_empty(): print("[M2C_RELIGION] PASS")
	else: printerr("[M2C_RELIGION] ", error)
	quit(int(not error.is_empty()))
