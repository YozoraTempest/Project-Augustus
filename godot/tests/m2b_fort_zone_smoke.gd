# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const FIXTURE := "res://tests/fixtures/m15_world"
const FIXTURE_TOOLS := preload("res://tests/m2a_diplomacy_smoke.gd")


func run(tree: SceneTree) -> Array[String]:
	var directory := ProjectSettings.globalize_path("res://../target/tmp/m2b-fort-zone-%d" % OS.get_process_id())
	var tools := FIXTURE_TOOLS.new()
	var error := tools._copy_fixture(ProjectSettings.globalize_path(FIXTURE), directory)
	if error == OK:
		error = _prepare(directory)
	var failures: Array[String] = []
	if error == OK:
		var game := tree.root.get_node("GameSession")
		failures = await _check(game, directory)
		game.session.return_to_opening()
	else:
		failures.append("Fort map content could not be created: %s" % error)
	tools._remove_fixture(directory)
	return failures


func _prepare(directory: String) -> Error:
	var assets := AugustusAssetBridge.new()
	var tags := "common/country_tags/00_m15.txt"
	var frontier := "history/provinces/2 - Frontier.txt"
	var foreign := assets.read_content_text(directory, frontier).replace("FRA", "ENG")
	var definitions := "map/definition.csv"
	var default_map := "map/default.map"
	var defines := "common/defines.lua"
	DirAccess.make_dir_recursive_absolute(directory.path_join("common/buildings"))
	var files := {
		tags: assets.read_content_text(directory, tags) + '\nENG = "countries/Acceptance.txt"\n',
		frontier: foreign,
		"history/provinces/3 - Fort.txt": foreign + "\nfort_15th = yes\n",
		"history/provinces/4 - Interior.txt": foreign,
		"history/countries/ENG - Acceptance.txt": "capital = 4\ntechnology_group = western\n",
		"common/buildings/fort.txt": "fort_15th = { cost = 200 time = 30 modifier = { fort_level = 2 } }",
		definitions: assets.read_content_text(directory, definitions) + "\n3;0;0;255;Fort;x\n4;255;255;0;Interior;x\n",
		default_map: assets.read_content_text(directory, default_map).replace("max_provinces = 3", "max_provinces = 5"),
		defines: assets.read_content_text(directory, defines).replace("STARTING_ARMY_SIZE = 0", "STARTING_ARMY_SIZE = 1"),
	}
	for path: String in files:
		var file := FileAccess.open(directory.path_join(path), FileAccess.WRITE)
		if file == null:
			return FileAccess.get_open_error()
		file.store_string(files[path])
	# Four horizontal strips form a corridor without the map's east/west wrap.
	var map := directory.path_join("map/provinces.bmp")
	var pixels := FileAccess.get_file_as_bytes(map)
	var colors := [Color.RED, Color(0, 1, 0), Color.BLUE, Color.YELLOW]
	for y in range(4):
		for x in range(8):
			var color: Color = colors[y]
			var offset := 54 + y * 24 + x * 3
			pixels[offset] = color.b8
			pixels[offset + 1] = color.g8
			pixels[offset + 2] = color.r8
	var bitmap := FileAccess.open(map, FileAccess.WRITE)
	if bitmap == null:
		return FileAccess.get_open_error()
	bitmap.store_buffer(pixels)
	return OK


func _check(game: Node, directory: String) -> Array[String]:
	var error: String = game.load_game(directory)
	if error.is_empty():
		error = game.start_game("FRA")
	if not error.is_empty():
		return ["Fort map could not start: " + error]
	var session: AugustusSession = game.session
	var war: Dictionary = await game.dispatch_command("declare_war", {"defender": "ENG"})
	if not war.ok:
		return ["Fort map could not declare war: " + str(war)]
	var army := 0
	for marker: Dictionary in session.get_army_markers():
		if marker.can_command:
			army = marker.id
			break
	if army == 0:
		return ["Fort map has no player army"]
	var messages: Array[String] = []
	var on_failure := func(message: String) -> void: messages.append(message)
	game.army_move_failed.connect(on_failure)
	var selection := PackedInt64Array([army])
	var rejected: Dictionary = await game.dispatch_command("move_army", {"army_id": army, "destination": 4})
	await game.move_armies(selection, 4)
	var blocked: Dictionary = session.get_army_order(army)
	await game.move_armies(selection, 3)
	game.army_move_failed.disconnect(on_failure)
	var accepted: Dictionary = session.get_army_order(army)
	var failures: Array[String] = []
	if rejected.code != "movement.fort_zone" or messages != [rejected.message] or blocked.movement != null:
		failures.append("Fort map route rejection and notice must match the typed command: %s %s" % [rejected, messages])
	var route: Variant = accepted.get("movement")
	if route == null or route.destination != 3 or route.route.size() != 2 or accepted.attack_legs[-1] != 1:
		failures.append("Fort map must project the two-leg attack route from the committed order: %s" % accepted)
	return failures
