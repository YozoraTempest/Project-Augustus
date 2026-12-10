# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

const RECRUITMENT := "res://scenes/game/binders/eu4_recruitment_view.gd"
const ARMY := "res://scenes/game/binders/eu4_army_view.gd"
const SIEGE := "res://scenes/game/binders/eu4_siege_view.gd"

var _save := ""


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var directory := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
	var game := root.get_node("GameSession")
	var session: AugustusSession = game.session
	var error := session.load_opening(directory)
	if error.is_empty():
		error = session.start_game("FRA")
	if not error.is_empty():
		_finish(error)
		return
	var province := 0
	for marker: Dictionary in session.get_army_markers():
		if marker.can_command:
			province = marker.province
			break
	if province == 0:
		_finish("Missing French army province")
		return
	var original := _artillery_offer(session, province)
	if original.is_empty() or original.can_recruit:
		_finish("1444 artillery should be quoted but locked: " + str(original))
		return

	# Preset one country without implementing research or modifying the original install.
	_save = "user://m2b-artillery-%s.json" % OS.get_process_id()
	var path := ProjectSettings.globalize_path(_save)
	error = session.save_game(path)
	if not error.is_empty():
		_finish(error)
		return
	# Edit just this record. A whole-file GDScript JSON round trip would round
	# large integer fields such as the saved random streams.
	var raw := FileAccess.get_file_as_string(path)
	var start := raw.find('"tag": "FRA"')
	var end := raw.find("\n      },", start)
	if start < 0 or end < 0:
		_finish("French country record not found in save")
		return
	var record := raw.substr(start, end - start)
	var updated := record.replace('"treasury": "0"', '"treasury": "1000"')
	updated = updated.replace('"level": 3,', '"level": 7,')
	updated = updated.replace('"artillery_unit": ""', '"artillery_unit": "houfnice"')
	updated = updated.replace('"artillery": null', '"artillery": {"offensive_fire": 1, "defensive_fire": 0, "offensive_shock": 0, "defensive_shock": 0, "offensive_morale": 0, "defensive_morale": 1, "maneuver": 2, "fire_damage": "1", "shock_damage": "0.05"}')
	var file := FileAccess.open(path, FileAccess.WRITE)
	file.store_string(raw.substr(0, start) + updated + raw.substr(end))
	file.close()
	error = session.load_saved_game(path)
	if not error.is_empty():
		_finish(error)
		return
	session.set_debug_enabled(true)
	error = session.start_simulation_runtime(false)
	if not error.is_empty():
		_finish(error)
		return
	var quote := _artillery_offer(session, province)
	if quote.is_empty() or not quote.can_recruit:
		_finish("Preset country should be able to afford artillery: " + str(quote))
		return

	root.size = Vector2i(1920, 1080)
	var panel: Control = load(RECRUITMENT).new()
	root.add_child(panel)
	var source: Dictionary = game.assets.load_ui_document(directory, "interface/provinceview.gui").document.duplicate(true)
	for spec: Dictionary in source.roots:
		if spec.name == "build_unit":
			spec.layout.mode.position.x += 17
	var host := Control.new()
	host.position = Vector2(60, 60)
	host.size = Vector2(480, 500)
	root.add_child(host)
	if not panel._mount(directory, source, host):
		_finish("Recruitment panel did not mount")
		return
	panel.present(province)
	var row: Control = panel._offers.artillery
	var button: Button = panel._ui.find_named("build_unit_banner", row)
	if button.disabled or row.position.x + row.get_parent().position.x != 17:
		_finish("Artillery button did not follow the declaration or live quote")
		return
	await process_frame
	var hit := button.get_global_rect()
	_click(Vector2(hit.position.x - 8, hit.get_center().y))
	await process_frame
	if not session.get_recruitment_info(province).orders.is_empty():
		_finish("The artillery button still responds outside its moved bounds")
		return
	_click(hit.get_center())
	var queued := false
	for frame in 600:
		await process_frame
		for order: Dictionary in session.get_recruitment_info(province).orders:
			queued = queued or order.kind_id == "artillery"
		if queued and not panel._orders.is_empty():
			break
	if not queued or panel._orders.is_empty():
		_finish("The moved control did not submit an artillery order and refresh the queue: " + panel._failure.text)
		return
	session.advance_days(quote.days, PackedStringArray())
	for marker: Dictionary in session.get_army_markers():
		if marker.can_command and marker.province == province:
			var regiments: Array = session.get_army_info(marker.id).regiments
			for index in regiments.size():
				var regiment: Dictionary = regiments[index]
				if regiment.kind_id == "artillery":
					_check_panels(game, directory, marker.id, index, regiment.strength)
					return
	_finish("Completed artillery did not appear in the army")


func _check_panels(game: Node, directory: String, army_id: int, index: int, strength: int) -> void:
	var army: Control = load(ARMY).new()
	root.add_child(army)
	if not army.setup(directory):
		_finish("Army panel did not mount")
		return
	army.present(army_id)
	var row: Control = army._rows.get_child(index).get_child(0)
	if not row.tooltip_text.contains(game.assets.localise_eu4("houfnice")):
		_finish("Completed artillery did not render its regiment type")
		return

	var stock: Control = load(SIEGE).new()
	root.add_child(stock)
	stock.setup(directory)
	if not stock.available:
		_finish("Stock siege panel did not mount")
		return
	var original: Control = stock.view.get_control("modifier_art_value")
	var original_x := original.position.x
	stock.free()
	var source: Dictionary = game.assets.load_ui_document(directory, "interface/siege.gui").document.duplicate(true)
	var spec: Dictionary = source.templates.siege
	for child: Dictionary in spec.children:
		if child.name == "modifier_art_value":
			child.layout.mode.position.x += 12
	spec.children = spec.children.filter(func(child: Dictionary) -> bool: return child.name != "modifier_art_icon")
	var siege: Control = load(SIEGE).new()
	root.add_child(siege)
	siege._mount(directory, source)
	if not siege.available:
		_finish("Siege panel did not mount")
		return
	siege.present({
		"name": "Test fort", "siege_besieger": "FRA", "siege_besieger_name": "France",
		"fort_mothballed": false, "fort_level": 2, "garrison": 1000, "garrison_cap": 1000,
		"siege_total": 30, "siege_days": 1, "siege_breaches": 0, "siege_status": 0, "siege_roll": null,
		"siege_panel": {
			"armies": PackedInt64Array([army_id]), "defender": "ENG", "defender_name": "England",
			"illustration": "siege_default", "enough_men": true, "required_regiments": 6,
			"infantry": 6000, "cavalry": 0, "artillery": strength, "artillery_bonus": 1,
			"chance": 0, "phase": 0.0, "result_key": "",
		},
	})
	var bonus: Control = siege.view.get_control("modifier_art_value")
	if bonus == null or bonus.get_meta("_ui_view_text", [null])[0] != "+1" or bonus.position.x != original_x + 12.0:
		_finish("Siege artillery bonus did not use the moved declaration")
		return
	_finish("")


func _click(position: Vector2) -> void:
	var click := InputEventMouseButton.new()
	click.button_index = MOUSE_BUTTON_LEFT
	click.position = position
	click.pressed = true
	root.push_input(click)
	click = click.duplicate()
	click.pressed = false
	root.push_input(click)


func _artillery_offer(session: AugustusSession, province: int) -> Dictionary:
	for offer: Dictionary in session.get_recruitment_info(province).get("offers", []):
		if offer.kind_id == "artillery":
			return offer
	return {}


func _finish(error: String) -> void:
	if not _save.is_empty():
		DirAccess.remove_absolute(ProjectSettings.globalize_path(_save))
	if error.is_empty():
		print("[M2B_ARTILLERY_SMOKE] PASS")
	else:
		push_error(error)
	quit(int(not error.is_empty()))
