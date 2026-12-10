# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const FIXTURE := "res://tests/fixtures/m15_world"
const TOOLS := preload("res://tests/m2a_diplomacy_smoke.gd")
const SHIPYARD := preload("res://scenes/game/binders/eu4_shipyard.gd")
const FLEET_VIEW := preload("res://scenes/game/binders/eu4_fleet_view.gd")


func run(tree: SceneTree) -> Array[String]:
	var directory := ProjectSettings.globalize_path("res://../target/tmp/m2b-naval-%d" % OS.get_process_id())
	var tools := TOOLS.new()
	var error := tools._copy_fixture(ProjectSettings.globalize_path(FIXTURE), directory)
	if error == OK: error = _prepare(directory)
	var failures: Array[String] = []
	if error == OK:
		var game := tree.root.get_node("GameSession")
		var original_size := tree.root.size
		tree.root.size = Vector2i(1920, 1080)
		await tree.process_frame
		failures = await _check(tree, game, directory)
		game.session.return_to_opening()
		if failures.is_empty():
			var failure := await _transport_order(tree, game, directory)
			if not failure.is_empty(): failures.append(failure)
		game.session.return_to_opening()
		tree.root.size = original_size
	else:
		failures.append("Naval content could not be created: %s" % error)
	tools._remove_fixture(directory)
	return failures


func _prepare(directory: String) -> Error:
	var assets := AugustusAssetBridge.new()
	var paths := {
		"map/definition.csv": "\n3;0;0;255;Channel;x\n4;255;255;0;Ocean;x\n5;255;0;255;East bank;x\n",
		"map/default.map": "\nsea_starts = { 3 4 }\nadjacencies = \"adjacencies.csv\"\n",
		"map/adjacencies.csv": "From;To;Type;Through;start_x;start_y;stop_x;stop_y;Comment\n1;5;sea;3;-1;-1;-1;-1;Channel strait\n",
		"common/country_tags/00_m15.txt": '\nENG = "countries/Acceptance.txt"\n',
		"history/countries/ENG - Acceptance.txt": "capital = 5\ntechnology_group = western\n",
		"history/provinces/5 - East bank.txt": "owner = ENG\ncontroller = ENG\nbase_tax = 3\nbase_production = 3\nbase_manpower = 3\ntrade_goods = grain\n",
		"common/technologies/dip.txt": "\ntechnology = { year = 1444 enable = fixture_heavy }\n",
		"common/defines.lua": "\nLIGHT_SHIP_COST = 6,\nLIGHT_SHIP_TIME = 4,\nLIGHT_SHIP_MAINT_FACTOR = 0.1,\nTRANSPORT_COST = 8,\nTRANSPORT_TIME = 4,\nTRANSPORT_MAINT_FACTOR = 0.1,\nHEAVY_SHIP_COST = 10,\nHEAVY_SHIP_TIME = 5,\nHEAVY_SHIP_MAINT_FACTOR = 0.1,\nMAX_SAILORS = 10,\nMIN_MONTHLY_SAILORS = 5,\nSAILOR_MAINTAINANCE = 0.02,\nNAVAL_TECH_MAINTENANCE_IMPACT = 0.02,\nGALLEY_BONUS_INLAND_SEA = 1.0,\n",
	}
	for path: String in paths:
		var name := directory.path_join(path)
		var text: String = assets.read_content_text(directory, path) + str(paths[path])
		if path.ends_with("default.map"): text = text.replace("max_provinces = 3", "max_provinces = 6")
		if path.ends_with("dip.txt"): text = text.replace("year = 1444 }", "year = 1444 enable = fixture_light enable = fixture_transport }")
		if path.ends_with("defines.lua"): text = text.replace("STARTING_ARMY_SIZE = 0", "STARTING_ARMY_SIZE = 1")
		var handle := FileAccess.open(name, FileAccess.WRITE)
		if handle == null: return FileAccess.get_open_error()
		handle.store_string(text)
	var static_files := DirAccess.get_files_at(directory.path_join("common/static_modifiers"))
	if static_files.is_empty(): return ERR_FILE_NOT_FOUND
	var modifiers := directory.path_join("common/static_modifiers").path_join(static_files[0])
	var original := assets.read_content_text(directory, "common/static_modifiers".path_join(static_files[0])).replace("land_forcelimit = 0.1", "land_forcelimit = 0.1 local_sailors = 60")
	var handle := FileAccess.open(modifiers, FileAccess.WRITE)
	if handle == null: return FileAccess.get_open_error()
	handle.store_string(original)
	handle.close()
	for kind: String in ["light", "heavy", "transport"]:
		var path := directory.path_join("common/units/fixture_%s.txt" % kind)
		handle = FileAccess.open(path, FileAccess.WRITE)
		if handle == null: return FileAccess.get_open_error()
		handle.store_string("type = %s\nsail_speed = 4\nsailors = 50\nhull_size = 10\nbase_cannons = 10\n" % (kind if kind == "transport" else kind + "_ship"))
		handle.close()
	# Strip order is ocean → channel → port → inland on the map.
	var map := directory.path_join("map/provinces.bmp")
	var pixels := FileAccess.get_file_as_bytes(map)
	var colors := [Color.YELLOW, Color.BLUE, Color.RED, Color(0, 1, 0)]
	for y in range(4):
		for x in range(8):
			var color: Color = Color.MAGENTA if y == 0 and x >= 6 else colors[y]
			var offset := 54 + y * 24 + x * 3
			pixels[offset] = color.b8
			pixels[offset + 1] = color.g8
			pixels[offset + 2] = color.r8
	var bitmap := FileAccess.open(map, FileAccess.WRITE)
	if bitmap == null: return FileAccess.get_open_error()
	bitmap.store_buffer(pixels)
	return OK


func _check(tree: SceneTree, game: Node, directory: String) -> Array[String]:
	var error: String = game.load_game(directory)
	if error.is_empty(): error = game.start_game("FRA")
	if not error.is_empty(): return ["Naval opening failed: " + error]
	var session: AugustusSession = game.session
	session.set_debug_enabled(true)
	session.exec_console_line("cash 200 FRA")
	await tree.process_frame
	var inland: Dictionary = await game.dispatch_command("build_ship", {"province_id": 2, "kind": "light"})
	var locked: Dictionary = await game.dispatch_command("build_ship", {"province_id": 1, "kind": "heavy"})
	if inland.code != "naval.not_port" or locked.code != "naval.technology":
		return ["Naval command rejections differed: %s %s" % [inland, locked]]
	var crew := session.get_sailors()

	var port: Control = SHIPYARD.new()
	tree.root.add_child(port)
	var original := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
	var failures: Array[String] = []
	var layout := {}
	var host := Control.new()
	tree.root.add_child(host)
	host.position = Vector2(80, 120)
	host.size = Vector2(800, 570)
	if not original.is_empty():
		var loaded: Dictionary = game.assets.load_ui_document(original, "interface/provinceview.gui")
		if loaded.ok:
			layout = loaded.document.duplicate(true)
	var button: BaseButton
	if layout.is_empty():
		port.setup("", null)
		port.present(1)
		button = port._rows[0]
		button.pressed.emit()
	else:
		var stock: Control = SHIPYARD.new()
		tree.root.add_child(stock)
		if not stock._mount_document(original, layout, host):
			failures.append("Stock shipyard did not mount")
		else:
			var original_button: BaseButton = stock._ui.find_named("build_unit_banner", stock._rows[0])
			var original_rect := original_button.get_global_rect()
			stock.free()
			for spec: Dictionary in layout.roots:
				if spec.name == "build_unit": spec.layout.mode.position.x += 71
			if not port._mount_document(original, layout, host):
				failures.append("Modified shipyard did not mount")
			else:
				port.present(1)
				button = port._ui.find_named("build_unit_banner", port._rows[0])
				await tree.process_frame
				var moved := button.get_global_rect()
				if not moved.position.is_equal_approx(original_rect.position + Vector2(71, 0)):
					failures.append("Shipyard hit region did not follow its declaration")
				_click(tree.root, Vector2(original_rect.position.x + 4, moved.get_center().y))
				await tree.process_frame
				if not session.get_shipyard(1).queue.is_empty(): failures.append("Click outside moved ship template issued a command")
				_click(tree.root, Vector2(moved.position.x + 220, moved.position.y + 10))
	if button == null or button.disabled:
		failures.append("Shipyard failed to present an affordable offer: " + str(session.get_shipyard(1)))
	for frame in 240:
		if not session.get_shipyard(1).queue.is_empty(): break
		await tree.process_frame
	var queue: Array = session.get_shipyard(1).queue
	if queue.size() != 1 or session.get_sailors().available != crew.available - 50:
		failures.append("Shipyard click did not commit one order and charge sailors: %s" % [queue])
	port.free()
	host.free()
	if not failures.is_empty(): return failures

	session.advance_days(4, PackedStringArray())
	var fleets := session.get_fleets()
	if fleets.size() != 1 or fleets[0].province != 1 or fleets[0].counts[0] != 1:
		return ["Ship completion did not create a light fleet at the port"]
	var fleet := int(fleets[0].id)
	var rejected: Dictionary = await game.dispatch_command("move_fleet", {"fleet_id": fleet, "destination": 2})
	if rejected.code != "naval.no_route":
		return ["Fleet commands disagreed with water navigation: %s" % [rejected]]
	var map_result := await _map_order(tree, game, original, fleet)
	if not map_result.is_empty(): return [map_result]
	session.advance_days(4, PackedStringArray())
	var at_sea: Array = session.get_fleets()
	if at_sea.size() != 1 or at_sea[0].province != 4 or at_sea[0].has("next"):
		return ["Fleet did not arrive at the sea zone: %s" % [at_sea]]
	var display: Control = FLEET_VIEW.new()
	tree.root.add_child(display)
	display.setup(original)
	display.present(fleet, {fleet: at_sea[0]})
	if not display.visible: failures.append("Selected fleet did not open its details")
	display.free()
	var back: Dictionary = await game.dispatch_command("move_fleet", {"fleet_id": fleet, "destination": 1})
	session.advance_days(4, PackedStringArray())
	if not back.ok or session.get_fleets()[0].province != 1:
		failures.append("Fleet could not return to port")
	var strait_failure := await _blockade_order(tree, game)
	if not strait_failure.is_empty(): failures.append(strait_failure)
	return failures


func _blockade_order(tree: SceneTree, game: Node) -> String:
	var session: AugustusSession = game.session
	session.exec_console_line("tag ENG")
	session.exec_console_line("cash 200 ENG")
	var order: Dictionary = await game.dispatch_command("build_ship", {"province_id": 5, "kind": "light"})
	if not order.ok: return "Enemy ship order failed: %s" % [order]
	session.advance_days(4, PackedStringArray())
	var enemy: int = session.get_fleets()[0].id
	order = await game.dispatch_command("move_fleet", {"fleet_id": enemy, "destination": 3})
	if not order.ok: return "Enemy ship could not reach the channel: %s" % [order]
	session.advance_days(4, PackedStringArray())
	session.exec_console_line("tag FRA")
	session.exec_console_line("war FRA ENG")
	await tree.process_frame
	var map := (load("res://scenes/map/province_map_view.tscn") as PackedScene).instantiate() as ProvinceMapView
	tree.root.add_child(map)
	map.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	map.show_map(session, game.renderer)
	map.enable_fleet_markers()
	await tree.process_frame
	var army := 0
	for marker: Dictionary in session.get_army_markers():
		if marker.can_command:
			army = marker.id
			break
	if army == 0 or map.fleet_markers._strait_blockades.size() != 1:
		var rows: Array = map.fleet_markers._strait_blockades
		map.free()
		return "Expected one blockade painted at the channel, got %s (army %s)" % [rows, army]
	var messages: Array[String] = []
	var failed := func(message: String) -> void: messages.append(message)
	game.army_move_failed.connect(failed)
	map.movement_requested.connect(game.move_armies)
	map._set_army_selection(PackedInt64Array([army]))
	map.request_move_at(Vector2i(session.get_province_position(5)))
	for frame in 240:
		if not messages.is_empty(): break
		await tree.process_frame
	game.army_move_failed.disconnect(failed)
	if messages.is_empty() or not messages[0].contains("海峡"):
		map.free()
		return "Map order did not report the Core blockade rejection: %s" % [messages]
	session.exec_console_line("peace FRA ENG")
	map.refresh_fleets()
	var ended: bool = map.fleet_markers._strait_blockades.is_empty()
	map.free()
	return "" if ended else "The blockade remained on the map after peace"


func _map_order(tree: SceneTree, game: Node, original: String, fleet: int) -> String:
	var map := (load("res://scenes/map/province_map_view.tscn") as PackedScene).instantiate() as ProvinceMapView
	tree.root.add_child(map)
	map.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	map.show_map(game.session, game.renderer)
	# Test the authored marker with the same synthetic naval world as the fallback.
	var fixture_root: String = game.game_directory
	if not original.is_empty(): game.game_directory = original
	map.enable_fleet_markers()
	game.game_directory = fixture_root
	await tree.process_frame
	var anchor := Vector2i(1, 0)
	if not map.fleet_markers._markers.has(anchor):
		map.free()
		return "Port fleet missing its map marker"
	var marker: Control = map.fleet_markers._markers[anchor]
	var hit := marker.get_meta("hit") as BaseButton
	_click(tree.root, hit.get_global_rect().get_center())
	if map.selected_fleet != fleet or map.selected_army != 0:
		var rect := hit.get_global_rect()
		var hovered := tree.root.gui_get_hovered_control()
		var details := "Map marker did not select only the fleet at %s (hovered %s)" % [rect, hovered]
		map.free()
		return details
	var receipts: Array[Dictionary] = []
	map.fleet_movement_requested.connect(func(id: int, destination: int) -> void:
		var result: Dictionary = await game.dispatch_command("move_fleet", {"fleet_id": id, "destination": destination})
		receipts.append(result))
	map.request_move_at(Vector2i(game.session.get_province_position(4)))
	for frame in 240:
		if not receipts.is_empty(): break
		await tree.process_frame
	map.free()
	return "" if receipts.size() == 1 and receipts[0].ok else "Map destination did not commit a fleet order: %s" % [receipts]


func _click(window: Window, point: Vector2) -> void:
	var click := InputEventMouseButton.new()
	click.button_index = MOUSE_BUTTON_LEFT
	click.position = point
	click.pressed = true
	window.push_input(click)
	click = click.duplicate()
	click.pressed = false
	window.push_input(click)


func _transport_order(tree: SceneTree, game: Node, directory: String) -> String:
	var error: String = game.load_game(directory)
	if error.is_empty(): error = game.start_game("FRA")
	if not error.is_empty(): return error
	var session: AugustusSession = game.session
	session.set_debug_enabled(true)
	session.exec_console_line("cash 200 FRA")
	var army := 0
	for marker: Dictionary in session.get_army_markers():
		if marker.can_command and session.get_army_info(marker.id).province == 1:
			army = marker.id
			break
	if army == 0: return "Transport fixture has no army at the friendly port"
	var order: Dictionary = await game.dispatch_command("build_ship", {"province_id": 1, "kind": "light"})
	if not order.ok: return "Could not build the non-transport: %s" % [order]
	var needed: int = session.get_army_info(army).regiments.size()
	for index in needed:
		order = await game.dispatch_command("build_ship", {"province_id": 1, "kind": "transport"})
		if not order.ok: return "Could not build the transport: %s" % [order]
	session.advance_days(4 * (needed + 1), PackedStringArray())
	var fleet: int = session.get_fleets()[0].id
	order = await game.dispatch_command("embark_army", {"army_id": army, "fleet_id": fleet})
	if order.get("code") != "naval.transport_capacity": return "Overload was not rejected: %s" % [order]
	for row: Dictionary in session.get_fleets():
		if row.id != fleet:
			order = await game.dispatch_command("merge_fleets", {"fleet_id": fleet, "other": row.id})
			if not order.ok: return "Could not merge transports: %s" % [order]

	var scene := (load("res://scenes/game/game.tscn") as PackedScene).instantiate() as Control
	tree.root.add_child(scene)
	error = await _sail_and_land(tree, game, scene, army, fleet, needed, directory)
	scene.free()
	return error


func _sail_and_land(tree: SceneTree, game: Node, scene: Control, army: int, fleet: int, needed: int, directory: String) -> String:
	var session: AugustusSession = game.session
	var view: ProvinceMapView = scene.map_view
	view.refresh_fleets()
	view.select_fleet(fleet)
	var panel: Control = scene._fleet_view
	var original := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
	if original.is_empty():
		panel._embark_button.pressed.emit()
	else:
		var stock: Control = load("res://scenes/game/binders/eu4_army_view.gd").new()
		tree.root.add_child(stock)
		stock.fleet_requested.connect(scene._select_transport)
		var error := await _click_stock_embark(tree, game, stock, original, army)
		stock.free()
		if not error.is_empty(): return error
	for frame in 240:
		if session.get_army_info(army).is_empty(): break
		await tree.process_frame
	if not session.get_army_info(army).is_empty() or session.get_fleets()[0].loaded != needed:
		return "The Godot embark button did not load the army"
	view.request_move_at(Vector2i(session.get_province_position(3)))
	for frame in 240:
		if session.get_fleets()[0].has("next"): break
		await tree.process_frame
	if not session.get_fleets()[0].has("next"): return "The map did not order the transport voyage"
	var save_path := directory.path_join("transport.augustus")
	var error: String = await game.save_game(save_path)
	if error.is_empty(): error = game.load_saved_game(save_path)
	if not error.is_empty() or session.get_fleets()[0].loaded != needed or not session.get_fleets()[0].has("next"):
		return "Could not restore the loaded voyage: " + error
	session.advance_days(4, PackedStringArray())
	if session.get_fleets()[0].province != 3: return "The restored transport missed its destination"
	var order: Dictionary = await game.dispatch_command("land_army", {"army_id": army, "fleet_id": fleet, "destination": 2})
	if order.get("code") != "naval.illegal_landing": return "Illegal destination was not rejected: %s" % [order]
	session.exec_console_line("war FRA ENG")
	await tree.process_frame
	if not original.is_empty():
		panel.free()
		panel = FLEET_VIEW.new()
		scene.add_child(panel)
		scene._fleet_view = panel
		panel.setup(original)
		if panel._ui == null: return "Original fleet panel did not mount"
	view.refresh_fleets()
	view.select_fleet(fleet)
	if original.is_empty():
		panel._land_button.pressed.emit()
	else:
		for frame in 15: await tree.process_frame
		_click(tree.root, panel._land_button.get_global_rect().get_center())
		if panel.landing_army(fleet) != army: return "Original fleet button did not select the landed army"
	view.request_move_at(Vector2i(session.get_province_position(5)))
	for frame in 240:
		if not session.get_army_info(army).is_empty(): break
		await tree.process_frame
	var landed := session.get_army_info(army)
	if landed.get("province") != 5 or not landed.get("in_battle", false) or session.get_fleets()[0].loaded != 0:
		return "The map did not land the army into the island battle: %s" % [landed]
	return ""


func _click_stock_embark(tree: SceneTree, game: Node, stock: Control, directory: String, army: int) -> String:
	var main: Dictionary = game.assets.load_ui_document(directory, "interface/unitpanel_main.gui").document
	var card: Dictionary = game.assets.load_ui_document(directory, "interface/unitpanel_card.gui").document.duplicate(true)
	var sub: Dictionary = game.assets.load_ui_document(directory, "interface/unitpanel_sub.gui").document
	var source: Dictionary = stock._spec_child(stock._spec_child(card.templates.unitpanel, "actual"), "attach_to_transport_button")
	source.layout.mode.position.y += 28
	if not stock._mount(directory, main, card, sub): return "Could not open the original army card"
	stock.layout_hud(1.0)
	stock.present(army)
	for frame in 15: await tree.process_frame
	var button := stock._view.get_control_in(stock._card, "attach_to_transport_button") as BaseButton
	if button == null or button.disabled or not is_equal_approx(button.position.y, float(source.layout.mode.position.y)):
		return "Embark button did not follow its authored layout or offer"
	var rect := button.get_global_rect()
	_click(tree.root, rect.get_center() - Vector2(0, 28 * button.get_global_transform().get_scale().y))
	await tree.process_frame
	if game.session.get_army_info(army).is_empty(): return "Old embark coordinates still issued a command"
	_click(tree.root, rect.get_center())
	for frame in 240:
		if game.session.get_army_info(army).is_empty(): return ""
		await tree.process_frame
	return "Hit region of the moved original embark button did not issue its command"
