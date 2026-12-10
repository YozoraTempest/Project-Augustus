# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

const GREEN := "unit_panel_moral_bar"
const YELLOW := "unit_panel_moral_bar_yellow"
const COUNTER := "res://scenes/map/army_counter.gd"
const ARMY_VIEW := "res://scenes/game/binders/eu4_army_view.gd"

var _failed := false


func _initialize() -> void:
	_test.call_deferred()


func _test() -> void:
	var directory := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
	if not _expect(not directory.is_empty(), "Set AUGUSTUS_TEST_EU4_DIR to the installed EU4 directory"):
		quit(1)
		return
	var game := root.get_node("GameSession")
	game.game_directory = directory
	root.size = Vector2i(1920, 1080)
	var panel: Control = load(ARMY_VIEW).new()
	root.add_child(panel)
	var main: Dictionary = _document(game, directory, "unitpanel_main")
	var card: Dictionary = _document(game, directory, "unitpanel_card")
	var sub: Dictionary = _document(game, directory, "unitpanel_sub")
	var actual := _named(card.templates.unitpanel.children, "actual")
	var yellow := _named(actual.children, "unit_morale_yellow")
	yellow.layout.mode.position.x += 13
	if not _expect(panel._mount(directory, main, card, sub), "Mount the authored army card"):
		quit(1)
		return
	var counter_script: GDScript = load(COUNTER)
	var map_spec: Dictionary = _document(game, directory, "mapicons")
	var map_card := _named(map_spec.roots, "unit_mapicon")
	var yellow_map := _named(map_card.children, YELLOW)
	yellow_map.layout.mode.position.x += 13
	var counter: BaseButton = counter_script.new()
	root.add_child(counter)
	var art: Dictionary = counter_script.compile_art(map_spec, root.size)
	counter.setup(art)
	var bars: Array[TextureProgressBar] = panel._morale
	_expect(bars[1].get_parent().position - bars[0].get_parent().position == Vector2(13, 0)
		and art.unit[YELLOW].xf.origin - art.unit[GREEN].xf.origin == Vector2(13, 0),
		"The yellow controls independently follow their authored positions")
	_expect(bars[0].texture_progress != null and bars[1].texture_progress != null
		and bars[0].texture_progress != bars[1].texture_progress
		and art.unit[GREEN].texture != art.unit[YELLOW].texture, "Both panels use the original distinct fill textures")
	var army := {"id": 1, "country": "FRA", "province": 1, "stance": "own", "can_command": true,
		"strength": 1000, "name": "First Army", "country_name": "France", "province_name": "Paris",
		"composition": [], "combat_status": "", "morale_tooltip": "Morale"}
	var rows: Array[Dictionary] = [army]
	for state: Array in [
		["low maintained cap", 510, 510, true],
		["raised but still reduced", 510, 1505, true],
		["recovered to partial cap", 1505, 1505, true],
		["just raised to full", 510, 2500, false],
		["recovering at full", 1505, 2500, false],
		["recovered to full cap", 2500, 2500, false],
	]:
		var ratio := float(state[1]) / float(state[2])
		var is_yellow: bool = state[3]
		army.morale_ratio = ratio
		army.morale_reduced_maintenance = is_yellow
		counter.sync(rows, [])
		panel._paint_card(panel._card, army, bars)
		_expect(counter.get("morale_yellow") == is_yellow and is_equal_approx(counter.get("morale"), ratio),
			"Map counter reflects " + str(state[0]))
		_expect(bars[1].visible == is_yellow and bars[0].visible != is_yellow
			and is_equal_approx(bars[int(is_yellow)].value, ratio)
			and bars[int(is_yellow)].tooltip_text == army.morale_tooltip, "Army panel reflects " + str(state[0]))
	panel.free()
	counter.free()
	if not _failed:
		print("[ARMY_MORALE_BAR] PASS")
	quit(int(_failed))


func _document(game: Node, directory: String, name_: String) -> Dictionary:
	return game.assets.load_ui_document(directory, "interface/" + name_ + ".gui").document.duplicate(true)


func _named(nodes: Array, name_: String) -> Dictionary:
	for node: Dictionary in nodes:
		if node.name == name_:
			return node
	return {}


func _expect(condition: bool, message: String) -> bool:
	if not condition:
		_failed = true
		push_error(message)
	return condition
