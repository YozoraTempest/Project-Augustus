# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

const CARDS := {
	1: Rect2(-40, 1, 83, 33), 2: Rect2(-40, 37, 83, 33), 3: Rect2(-40, 1, 83, 35),
	5: Rect2(-73, -20, 148, 48), 7: Rect2(-40, 0, 146, 40),
}

var _failed := false
var _view: Control
var _markers: Control
var _clicked: Array[int] = []


func _initialize() -> void:
	_test.call_deferred()


func _test() -> void:
	var directory := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
	if directory.is_empty():
		_expect(false, "Set AUGUSTUS_TEST_EU4_DIR to the installed EU4 directory")
		quit(1)
		return
	var game := root.get_node("GameSession")
	var settings := root.get_node("AppSettings")
	game.game_directory = directory
	root.size = Vector2i(980, 620)
	_view = load("res://scenes/map/province_map_view.tscn").instantiate()
	root.add_child(_view)
	_view.offset_left = 16
	_view.offset_top = 12
	_view.get_node("ModeToolbar").hide()
	_view.set_process(false)
	_markers = _view.army_markers
	_markers.set_process(false)
	_view.map_sprite.texture = ImageTexture.create_from_image(Image.create_empty(1024, 768, false, Image.FORMAT_RGBA8))
	await process_frame
	_view._backend = game.session
	_view.zoom_level = 8.0
	_view.camera.position = Vector2(512, 384)
	_view.camera.force_update_scroll()
	_markers._load_counter_art(root.size)
	var art: Dictionary = _markers._art
	if not _expect(art.get("unit", {}).get("unit_panel_bg", {}).get("texture") != null
		and art.unit.unit_strength.font != null and art.unit.unitgroup_icon_1.texture != null
		and art.unit.siege_progress_bar.texture != null and not art.battle.is_empty(), "Load original card art and fonts"):
		quit(1)
		return
	_expect(art.unit.unit_panel_moral_bar.size == Vector2(14, 8)
		and art.unit.siege_progress_bar.size == Vector2(14, 8)
		and art.battle.attackar_panel_moral_bar.size == Vector2(32, 8),
		"Progress bars use GFX extents: %s" % [[art.unit.unit_panel_moral_bar.size,
			art.unit.siege_progress_bar.size, art.battle.attackar_panel_moral_bar.size]])

	var rows: Array[Dictionary] = [
		_army(1, 1, "FRA", Vector2(250, 200)),
		_army(2, 1, "ENG", Vector2(250, 200)),
		_army(3, 2, "FRA", Vector2(650, 200)),
		_army(4, 2, "FRA", Vector2(650, 200)),
		_army(5, 3, "FRA", Vector2(250, 430), {"battle_id": 1, "counter_battle_side": 0}),
		_army(6, 3, "ENG", Vector2(250, 430), {"battle_id": 1, "counter_battle_side": 1}),
		_army(7, 4, "FRA", Vector2(650, 430), {"siege_chance": 21, "siege_phase": 0.5, "siege_lead": "FRA"}),
		_army(8, 4, "ENG", Vector2(650, 430), {"siege_chance": 21, "siege_phase": 0.5, "siege_lead": "FRA"}),
	]
	_markers.show_armies(rows)
	_markers._bounds = Rect2(-2000, -2000, 4000, 4000)
	_markers._needs_refresh = false
	_markers.army_selected.connect(func(id: int) -> void: _clicked.append(id))
	settings._set_gui_scale(0.8)
	_markers._process(0.0)
	while not _markers._pending.is_empty():
		_markers._build_visible()
	if not _expect(_markers.visible_ids().size() == rows.size(), "Five visible cards represent eight armies"):
		quit(1)
		return

	for factor in [0.8, 1.4]:
		paused = true
		settings._set_gui_scale(factor)
		paused = false
		var measured := {}
		for id: int in CARDS:
			var button: Control = _markers._buttons[id]
			var screen := button.get_global_transform_with_canvas() * Rect2(Vector2.ZERO, button.size)
			measured[id] = str(screen)
			var place: Vector2 = _view.project_marker(rows[id - 1].position)
			var expected: Rect2 = CARDS[id]
			_expect(screen.position.is_equal_approx(_view.get_global_transform_with_canvas() * (place + expected.position * factor))
				and screen.size.is_equal_approx(expected.size * factor), "Card %d uses GUI scale %s around the projected anchor" % [id, factor])
			var hit := screen.end - Vector2(5, 5)
			_hover(hit)
			_expect(root.gui_get_hovered_control() == button, "Scaled far corner of card %d receives screen input" % id)
			var local := _view.get_global_transform_with_canvas().affine_inverse() * hit
			_expect((id if id != 5 else 6) in _markers.army_ids_in_rect(Rect2(local - Vector2.ONE, Vector2(2, 2))),
				"Scaled far corner of card %d works with box selection" % id)
			var outside := screen.end + Vector2(3, 2)
			_hover(outside)
			local = _view.get_global_transform_with_canvas().affine_inverse() * outside
			_expect(root.gui_get_hovered_control() != button
				and id not in _markers.army_ids_in_rect(Rect2(local, Vector2.ONE)),
				"Space outside card %d is outside its hit area" % id)
		_clicked.clear()
		var battle: Control = _markers._buttons[5]
		for x in [71, 79]:
			var point := battle.get_global_transform_with_canvas() * Vector2(x, 16)
			_hover(point)
			for down in [true, false]:
				var click := InputEventMouseButton.new()
				click.position = point
				click.button_index = MOUSE_BUTTON_LEFT
				click.pressed = down
				root.push_input(click, true)
		_expect(_clicked == [5, 6], "Clicking on each side of the scaled battle divider selects its own side")
		_test_morale_slot(_markers._buttons[1], factor)
		print("[ARMY_COUNTER_SCALE] %s %s clicks=%s" % [factor, measured, _clicked])
	_test_changed_template(game, directory, rows)
	_expect(_view.zoom_level == 8.0 and _view.camera.position == Vector2(512, 384),
		"Changing GUI scale leaves camera zoom and position alone")
	_view.zoom_level = 3.0
	_markers._process(0.0)
	_expect(_markers.visible_ids().is_empty(), "Map zoom still hides counters at the existing threshold")
	if not _failed:
		print("[ARMY_COUNTER_SCALE] PASS")
	quit(int(_failed))


func _test_morale_slot(button: Control, factor: float) -> void:
	var layers: Dictionary = button.art.unit
	var card: Rect2 = button.art.cards[0][0]
	var screen := button.get_global_transform_with_canvas()
	# Inside the gold sides of the original Unit_Panel_bg.dds, in texture pixels.
	var slot := Rect2(layers.unit_panel_bg.xf.origin - card.position + Vector2(45, 6), Vector2(7, 14))
	var expected := screen * slot
	for key in ["unit_panel_moral_bar", "unit_panel_moral_bar_yellow"]:
		var layer: Dictionary = layers[key]
		for texture: Texture2D in [layer.texture, layer.empty]:
			var ink := Rect2(texture.get_image().get_used_rect())
			var actual: Rect2 = layer.xf * ink
			actual.position -= card.position
			actual = screen * actual
			_expect(actual.is_equal_approx(expected),
				"%s at scale %s: visible pixels %s, expected %s" % [key, factor, actual, expected])


func _test_changed_template(game: Node, directory: String, rows: Array[Dictionary]) -> void:
	var loaded: Dictionary = game.assets.load_ui_document(directory, "interface/mapicons.gui")
	var variant: Dictionary = loaded.document.duplicate(true)
	var unit := _named(variant.roots, "unit_mapicon")
	unit.layout.mode.size.x = "100"
	unit.layout.mode.position.y = "5"
	var text_box := _named(unit.children, "unit_strength")
	text_box.style.text_align = "right"
	text_box.layout.mode.max_size = {"x": "70", "y": "23"}
	var morale := _named(unit.children, "unit_panel_moral_bar")
	morale.layout.mode.position.x = "85"
	morale.layout.mode.position.y = "37"
	var stack := _named(unit.children, "unitgroup_icon_2")
	stack.layout.mode.position.x = "108"
	var extension := _named(unit.children, "seige_panel_extension")
	extension.layout.mode.position.x = "99"
	var combat := _named(variant.roots, "combat_mapicon")
	var sword := _named(combat.children, "swords")
	sword.layout.mode.position.x = "67"

	var changed: Dictionary = load("res://scenes/map/army_counter.gd").compile_art(variant, root.size)
	_expect(changed.unit.unit_strength.align == HORIZONTAL_ALIGNMENT_RIGHT
		and changed.unit.unit_strength.size == Vector2(70, 23)
		and changed.unit.unit_strength.xf.origin == Vector2(-26, 14),
		"Root position and size, maxWidth, maxHeight and format reach the draw layer")
	var original_xf: Transform2D = _markers._art.unit.unit_panel_moral_bar.xf
	var changed_xf: Transform2D = changed.unit.unit_panel_moral_bar.xf
	_expect(changed_xf.origin.is_equal_approx(original_xf.origin + Vector2(0, 9))
		and is_equal_approx(changed_xf.get_rotation(), -1.5708),
		"The rotated meter starts from its own moved GUI position")
	_markers._art = changed
	for button: Control in _markers._buttons.values():
		button.art = changed
	_markers.show_armies(rows)
	_markers._process(0.)
	while not _markers._pending.is_empty(): _markers._build_visible()
	for id: int in [1, 3, 7]:
		var expected := {1: Rect2(-50, 6, 94, 33), 3: Rect2(-50, 6, 119, 35), 7: Rect2(-50, 5, 169, 40)}
		var projected: Vector2 = _view.project_marker(rows[id - 1].position)
		var button: Control = _markers._buttons[id]
		var factor: float = root.get_node("AppSettings").gui_scale
		var declared: Rect2 = expected[id]
		var screen := button.get_global_transform_with_canvas() * Rect2(Vector2.ZERO, button.size)
		_expect(screen.position.is_equal_approx(_view.get_global_transform_with_canvas() * (projected + declared.position * factor))
			and screen.size.is_equal_approx(declared.size * factor), "Mutated template repositions/resizes live card %d" % id)
		var hit := screen.end - Vector2(3, 3)
		_hover(hit)
		_expect(root.gui_get_hovered_control() == button, "Moved far corner is clickable for card %d" % id)
		var local := _view.get_global_transform_with_canvas().affine_inverse() * hit
		_expect(id in _markers.army_ids_in_rect(Rect2(local - Vector2.ONE, Vector2(2, 2))),
			"Moved far corner is in box selection for card %d" % id)
	var battle: Control = _markers._buttons[5]
	var after_old_split := battle.get_global_transform_with_canvas() * Vector2(80, 16)
	_clicked.clear()
	_hover(after_old_split)
	for down in [true, false]:
		var click := InputEventMouseButton.new()
		click.position = after_old_split
		click.button_index = MOUSE_BUTTON_LEFT
		click.pressed = down
		root.push_input(click, true)
	_expect(_clicked == [5], "Moving the sword right moves the actual click divider right")
	var battle_local := _view.get_global_transform_with_canvas().affine_inverse() * after_old_split
	_expect(_markers.army_ids_in_rect(Rect2(battle_local, Vector2.ONE)) == PackedInt64Array([5]),
		"The new battle divider also governs box selection")


func _named(nodes: Array, name_: String) -> Dictionary:
	for node: Dictionary in nodes:
		if node.name == name_: return node
	return {}


func _army(id: int, province: int, country: String, position: Vector2, extra := {}) -> Dictionary:
	return {"id": id, "province": province, "country": country, "position": position,
		"can_command": country == "FRA" or id in [2, 6], "strength": 1200, "morale_ratio": 0.75,
		"stance": "own", "composition": [], "country_name": country, "province_name": "Province",
		"name": "Army", "combat_status": ""}.merged(extra)


func _hover(point: Vector2) -> void:
	var motion := InputEventMouseMotion.new()
	motion.position = point
	motion.global_position = point
	Input.parse_input_event(motion)
	Input.flush_buffered_events()
	root.push_input(motion, true)


func _expect(condition: bool, message: String) -> bool:
	if not condition:
		_failed = true
		push_error(message)
	return condition
