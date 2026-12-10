# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

const OVERVIEW := "res://scenes/game/binders/eu4_war_overview.gd"
const FIXTURE := "res://tests/m2a_diplomacy_smoke.gd"
var _failures: Array[String] = []


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var directory := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
	if directory.is_empty():
		printerr("Set AUGUSTUS_TEST_EU4_DIR to the installed EU4 directory.")
		quit(2)
		return
	var game := root.get_node("GameSession")
	var session: AugustusSession = game.session
	var fixture: RefCounted = load(FIXTURE).new()
	var world := ProjectSettings.globalize_path("res://../target/tmp/war-overview-world-%d" % OS.get_process_id())
	var error := error_string(fixture._prepare_foreign_world(world))
	if error == "OK":
		error = session.load_opening(world)
	if error.is_empty():
		error = session.start_game("FRA")
	_expect(error.is_empty(), "war overview fixture starts: " + error)
	var declaration := session.dispatch_command("declare_war", {"defender": "ENG"})
	var wars: Array = session.get_player_wars()
	_expect(declaration.ok and wars.size() == 1, "fixture supplies one active war")
	if not _failures.is_empty():
		for failure in _failures:
			printerr(failure)
		fixture._remove_fixture(world)
		quit(1)
		return
	var dock := Control.new()
	root.add_child(dock)
	var overview: Control = load(OVERVIEW).new()
	root.add_child(overview)
	overview.setup(directory, session, dock)
	var war: Dictionary = wars[0]
	var second := war.duplicate()
	second.id = war.id + 1
	second.score_milli = -16000
	overview._reconcile_shields([war, second])
	var view: UiView = overview._view
	var layout_variant := OS.has_environment("AUGUSTUS_TEST_EU4_WAR_LAYOUT_VARIANT")
	for factor: float in [1.0, 1.3]:
		root.size = Vector2i(1920, 1080)
		root.get_node("AppSettings").gui_scale = factor
		overview.layout_hud(Vector2(root.size), factor, 1600.0)
		var shield: Control = overview._shields[war.id]
		var score := overview._hud.view.get_control_in(shield, "progress") as RichTextLabel
		var frame := overview._hud.view.get_control_in(shield, "button_war_overview_item") as Button
		var color := str((score.get_theme_font("normal_font").get_meta("eu4_text_colors") as Dictionary).Y)
		_expect(score.get_parsed_text() == "0%" and score.get_theme_color("default_color") == Color(color),
			"neutral HUD score uses the loaded vic_18 yellow")
		_expect(is_equal_approx(score.get_global_rect().get_center().x, frame.get_global_rect().get_center().x),
			"HUD score centers on the ribbon")
		var other: Control = overview._shields[second.id]
		var loss := overview._hud.view.get_control_in(other, "progress") as RichTextLabel
		var loss_frame := overview._hud.view.get_control_in(other, "button_war_overview_item") as Button
		var red := str((loss.get_theme_font("normal_font").get_meta("eu4_text_colors") as Dictionary).R)
		_expect(loss.get_parsed_text() == "-16%" and loss.get_theme_color("default_color") == Color(red)
				and is_equal_approx(loss.get_global_rect().get_center().x, loss_frame.get_global_rect().get_center().x),
			"both HUD shields center the score and preserve separate neutral and loss colors")
		_click(score.get_global_rect().position + Vector2(score.get_global_rect().size.x * 0.5, 8.0 * factor))
		_expect(overview.selected_id == war.id and overview.visible, "HUD ribbon clicks select the correct war")
		var data: Dictionary = session.get_war_overview(war.id)
		data.our_forces = {"infantry": 30000, "cavalry": 0, "heavy_ships": 2, "light_ships": 17,
			"galleys": 0, "transports": 9, "known_battle_losses": 6834}
		data.enemy_forces = {"infantry": 48000, "cavalry": 3100, "heavy_ships": 0, "light_ships": 8,
			"galleys": 11, "transports": 0, "known_battle_losses": 0}
		data.battles = [
			{"on": "1444.11.19", "kind": "land", "name": "The Battle of the Long Province Name",
				"loser": "ENG", "losses": 6834, "won": true, "score_milli": 4500},
			{"on": "1444.11.21", "kind": "naval", "name": "Bay", "loser": "FRA", "losses": 0, "won": false, "score_milli": -7500},
		]
		data.score_milli = 100000
		overview._present(data)
		await process_frame
		_expect(overview._overview.scale.is_equal_approx(Vector2.ONE * factor), "overview uses the supplied GUI scale")
		for pair: Array in [["ourinf", "30k"], ["enemyinf", "48k"], ["ourcav", "0"],
				["enemytroops_lost", "0"], ["ourart", ""], ["oursmall", "17"], ["enemytrans", "0"]]:
			var label := view.get_control(pair[0]) as RichTextLabel
			_expect(label.get_parsed_text() == pair[1] and label.get_line_count() <= 1,
				"one-line force value at %s: %s (%s)" % [pair[0], label.get_parsed_text(), factor])
		var font := view.get_control("ourinf") as RichTextLabel
		_expect(font.position == Vector2(117 if layout_variant else 110, 349)
				and font.horizontal_alignment == HORIZONTAL_ALIGNMENT_RIGHT,
			"the loaded troop declaration owns the text geometry")
		_expect((view.get_control("ourtrans_icon") as TextureRect).tooltip_text.ends_with("17"),
			"the stock light-ship picture describes its visible light-ship number")
		var row := (view.get_control("battles").get_node("Items") as Container).get_child(0) as Control
		var name := view.get_control_in(row, "BattleName") as RichTextLabel
		_expect(name.get_line_count() == 1 and name.tooltip_text.contains("Long Province Name"),
			"long battle names stay in one row with the full location on hover")
		_check_score(overview, data, factor)
		var close_button := view.get_control("close") as Button
		var close_point := close_button.get_global_rect().get_center()
		if layout_variant:
			_expect(close_button.position.x == 462.0, "edited stock declaration moves the close button")
			_click(close_point - Vector2(150.0 * factor, 0.0))
			_expect(overview.visible, "the moved close button no longer receives clicks at its old position")
		_click(close_point)
		_expect(not overview.visible and overview.selected_id == 0, "stock close button accepts the scaled pointer hit")
	overview.free()
	dock.free()
	session.return_to_opening()
	fixture._remove_fixture(world)
	if _failures.is_empty():
		print("[WAR_OVERVIEW_LAYOUT] PASS")
	else:
		for failure in _failures:
			printerr("[WAR_OVERVIEW_LAYOUT] " + failure)
	quit(int(not _failures.is_empty()))


func _check_score(overview: Control, data: Dictionary, factor: float) -> void:
	var view: UiView = overview._view
	var mark := view.get_control("waroverview_icon") as TextureRect
	var value := view.get_control("waroverview_value") as RichTextLabel
	var bg := view.get_control("waroverview_bg") as Button
	# 在原版 DDS 上测得的深蓝字窗、尖头轴线和进度条描边。
	var plate := Rect2(11, 8, 31, 11)
	for case: Array in [[-100000, "-100%", 152.5], [0, "0%", 386.0], [100000, "100%", 619.5]]:
		data.score_milli = case[0]
		overview._present(data)
		var tip_axis := bg.get_global_transform().affine_inverse() * mark.get_global_transform() * plate.get_center()
		_expect(tip_axis.is_equal_approx(Vector2(case[2], 437)), "%sx score pointer %s reaches the painted rail at %s" % [factor, case[1], tip_axis])
		var ink := _score_ink(value, mark.get_global_transform().affine_inverse())
		_expect(value.get_parsed_text() == case[1] and value.get_line_count() == 1 and plate.grow(-0.49).encloses(ink)
			and ink.get_center().distance_to(plate.get_center()) < 0.6,
			"%sx score ink %s fits and centers inside the gold frame: %s" % [factor, case[1], ink])


func _score_ink(label: RichTextLabel, to_pixels: Transform2D) -> Rect2:
	var font := label.get_theme_font("normal_font") as FontFile
	var face := label.get_theme_font_size("normal_font_size")
	var cache := Vector2i(face, 0)
	var atlas := font.get_texture_image(0, cache, 0)
	var text := label.get_parsed_text()
	var width := font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, face).x
	var pen := Vector2((label.size.x - width) * 0.5, font.get_ascent(face))
	var bounds := Rect2()
	for character: int in text.length():
		var glyph := font.get_glyph_index(face, text.unicode_at(character), 0)
		var region := Rect2i(font.get_glyph_uv_rect(0, cache, glyph))
		var used := Rect2(atlas.get_region(region).get_used_rect())
		if used.has_area():
			used.position += pen + font.get_glyph_offset(0, cache, glyph)
			bounds = bounds.merge(used) if bounds.has_area() else used
		pen.x += font.get_glyph_advance(0, face, glyph).x
	return to_pixels * label.get_global_transform() * bounds


func _click(point: Vector2) -> void:
	for down: bool in [true, false]:
		var event := InputEventMouseButton.new()
		event.button_index = MOUSE_BUTTON_LEFT
		event.pressed = down
		event.position = point
		event.global_position = point
		root.push_input(event, true)


func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures.append(message)
