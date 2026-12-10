# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const WORLD := "res://tests/fixtures/m15_world"
const DIPLOMACY := preload("res://scenes/game/binders/eu4_diplomacy_page.gd")
const COURT := preload("res://scenes/game/binders/eu4_court_view.gd")
const WAR := preload("res://scenes/game/declare_war_dialog.gd")
const PEACE := preload("res://scenes/game/peace_dialog.gd")
const WAR_OVERVIEW := preload("res://scenes/game/binders/eu4_war_overview.gd")
const LAYOUT := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")

var _failures: Array[String] = []


func run(tree: SceneTree) -> Array[String]:
	var game := tree.root.get_node("GameSession")
	var session: AugustusSession = game.session
	var error := session.load_opening(ProjectSettings.globalize_path(WORLD))
	if error.is_empty():
		error = session.start_game("FRA")
	_expect(error.is_empty(), "diplomacy fixture starts: %s" % error)
	if not error.is_empty():
		return _failures
	var baseline: int = session.ui_bridge_stats().active_subscriptions
	var context: UiDataContext = game.ui_root_context.create_child("diplomacy_smoke")
	var country := context.subscribe(DIPLOMACY.COUNTRY_SLICE, "player", "immediate", {"target": "FRA"})
	var peace := context.subscribe(PEACE.PEACE_SLICE, "country:FRA", "immediate", {
		"war_id": 1, "offer": true, "summary_only": true})
	await tree.process_frame
	await tree.process_frame
	var data: Dictionary = context.resolve(DIPLOMACY.COUNTRY_SLICE, {})
	_expect(not country.is_empty() and data.get("tag") == "FRA" and data.has("diplomats_available"),
		"country scope delivers the player and the available diplomat count")
	data = context.resolve(PEACE.PEACE_SLICE, {})
	_expect(not peace.is_empty() and data.get("target") == "FRA" and data.get("war_id") == null
		and data.get("offer") == true and data.has("state_revision") and not data.has("provinces"),
		"peace refresh scope tracks the requested direction and does not project the treaty catalog")
	context.set_active(false)
	_expect(session.ui_bridge_stats().active_subscriptions == baseline, "hidden UI deactivates both subscriptions")
	context.rebind_entity(PEACE.PEACE_SLICE, "country:ENG", {"war_id": 2})
	var rebound: Dictionary = context.debug_snapshot().subscriptions.get(PEACE.PEACE_SLICE, {})
	_expect(rebound.get("id") == peace and rebound.get("scope") == "country:ENG",
		"target and war changes reuse the peace subscription")
	context.dispose()
	_expect(session.ui_bridge_stats().active_subscriptions == baseline, "closed UI releases both subscriptions")

	var commands := {
		"offer_alliance": {"target": "FRA"},
		"fabricate_claim": {"target": "FRA", "province_id": 1},
		"join_coalition": {"target": "FRA"},
		"leave_coalition": {"target": "FRA"},
		"declare_war_options": {"defender": "FRA", "cb": "no_cb", "call_allies": PackedStringArray()},
		"make_peace": {"target": "FRA", "provinces": PackedInt64Array(), "ducats_loans": 0},
		"make_peace_treaty": {"target": "FRA", "provinces": PackedInt64Array(), "ducats_loans": 1,
			"annul_alliances": PackedStringArray(["ENG"]), "return_cores": PackedStringArray(["1|ENG"])},
	}
	for command: String in commands:
		var result := session.dispatch_command(command, commands[command])
		_expect(not result.ok and result.code != "command.unknown_kind", "%s reaches its native validator" % command)
	var directory := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
	if not directory.is_empty():
		await _check_native(tree, session, directory)
	session.return_to_opening()
	if not directory.is_empty():
		await _check_foreign_actions(tree, session, directory)
	return _failures


func _check_native(tree: SceneTree, session: AugustusSession, directory: String) -> void:
	var orphans := Node.get_orphan_node_ids().size()
	var topbar := TopbarBinder.new()
	var opened: Array[bool] = [false]
	tree.root.add_child(topbar)
	topbar.setup(directory, Callable(), Callable(), func() -> void: opened[0] = true)
	var entry := topbar.view.get_control("open_diplomacy") as BaseButton
	_expect(entry != null, "native diplomat slot is a diplomacy entry")
	if entry != null:
		entry.pressed.emit()
		_expect(opened[0], "native diplomat slot triggers the diplomacy entry")
	topbar.free()

	var diplomacy := DIPLOMACY.new()
	diplomacy.hide()
	tree.root.add_child(diplomacy)
	diplomacy.setup(directory)
	_expect(diplomacy.available, "installed EU4 diplomacy mounts the native country page")
	if diplomacy.available:
		diplomacy.show()
		diplomacy.present("FRA")
		await tree.process_frame
		await tree.process_frame
		_expect(diplomacy._context.resolve(DIPLOMACY.COUNTRY_SLICE + ".tag") == "FRA",
			"native diplomacy page displays a real player subscription")
		diplomacy._on_world_committed({"reset": false, "domains": 2, "month_ticked": false,
			"date_changed": false, "countries": PackedStringArray(["FRA"])})
		_expect(diplomacy._pending_refresh == 0, "treasury-only changes do not refresh diplomacy")
		diplomacy.hide()
		_expect(not diplomacy._context.debug_snapshot().active, "native diplomacy tab hides its subscription")
	diplomacy.free()

	var peace := PEACE.new()
	peace.hide()
	tree.root.add_child(peace)
	peace.setup(directory)
	_expect(peace.available, "installed EU4 peace mounts the native peace sheet")
	if peace.available:
		_expect(not peace.open_for_country(session, "FRA").is_empty() and not peace.visible,
			"native peace sheet stays closed when no treaty can be negotiated")
	peace.free()

	var dock := Control.new()
	var overview := WAR_OVERVIEW.new()
	tree.root.add_child(dock)
	tree.root.add_child(overview)
	overview.setup(directory, session, dock)
	if overview._view != null:
		overview.layout_hud(Vector2(1280, 720), 1.0, 900)
		var force := overview._view.get_control("ourinf") as RichTextLabel
		var counter := overview._view.get_control("ticking_war_score") as TextureRect
		_expect(force.position.is_equal_approx(Vector2(110, 349)) and force.size.x == 30.0
			and force.horizontal_alignment == HORIZONTAL_ALIGNMENT_RIGHT,
			"war overview preserves the authored force column and alignment")
		_expect(counter.texture != null and counter.position.is_equal_approx(Vector2(685, 422)),
			"war overview gets its ticking score art from the declared .gfx sprite")
	else:
		_expect(false, "installed EU4 war overview mounts")
	overview.free()
	dock.free()
	_expect(Node.get_orphan_node_ids().size() == orphans, "native diplomacy and peace leave zero orphan nodes")


func _check_foreign_actions(tree: SceneTree, session: AugustusSession, directory: String) -> void:
	var world := ProjectSettings.globalize_path("res://../target/tmp/m2a-diplomacy-%d" % OS.get_process_id())
	var error := _prepare_foreign_world(world)
	var debug_was_enabled := session.is_debug_enabled()
	session.set_debug_enabled(true)
	_expect(error == OK, "four-province diplomacy fixture with a foreign subject created")
	if error == OK:
		var message := session.load_opening(world)
		if message.is_empty():
			message = session.start_game("FRA")
		if message.is_empty():
			message = session.start_simulation_runtime(tree.paused)
		_expect(message.is_empty(), "foreign diplomacy fixture starts: %s" % message)
		if message.is_empty():
			var claims: Array = session.get_country_diplomacy("ENG", true).get("claim_targets", [])
			_expect(claims.size() == 2, "the two English provinces both adjoin France")
			var previous_size := tree.root.size
			await _check_native_resize(tree, session, directory)
			var heights: Array[float] = []
			for extent: Vector2i in [Vector2i(1280, 720), Vector2i(1920, 1080)]:
				tree.root.size = extent
				await tree.process_frame
				heights.append(await _check_action_page(tree, session, directory, claims, extent.y == 1080))
			_expect(heights[0] > 0.0 and heights[1] > heights[0], "large native diplomacy layout exposes more list space")
			await _check_modified_layout(tree, directory)
			session.return_to_opening()
			await _check_war_shields(tree, session, directory, world)
			tree.root.size = previous_size
		session.return_to_opening()
	session.set_debug_enabled(debug_was_enabled)
	_remove_fixture(world)


func _check_native_resize(tree: SceneTree, session: AugustusSession, directory: String) -> void:
	var compact := Vector2i(1280, 620)
	var tall := Vector2i(1920, 1080)
	tree.root.size = compact
	await tree.process_frame
	var court := COURT.new()
	var diplomacy := DIPLOMACY.new()
	var declaration := WAR.new()
	declaration.hide()
	court.add_child(declaration)
	tree.root.add_child(court)
	court.setup(directory, diplomacy, declaration)
	_expect(court.available and diplomacy.available and declaration.available, "native country and declare war pages mount")
	if not (court.available and diplomacy.available and declaration.available):
		court.free()
		return
	court.open_page("court")
	_expect(court._ui.position.x < 0.0, "opening Court starts its native slide")
	var advisors := court._view.get_control("abilities_listbox")
	for kind: String in COURT.POWERS:
		var row := court._view.get_control("advisor_" + kind)
		_expect(advisors.is_ancestor_of(row) and row.is_ancestor_of(court._meters[kind]),
			"Court advisor and power meter retain their list and artwork parents")
	await tree.create_timer(0.35).timeout
	court.open_page("economy")
	var economy: Control = court._pages.economy
	var motion: Control = economy.motion_definition()
	court.set_shown(false)
	_expect(motion != null and motion.has_meta("ui_window_motion") and court._ui.visible and not court.is_shown(),
		"economy uses native slide-out before the country page hides")
	await tree.create_timer(0.35).timeout
	court.open_page("diplomacy", "ENG")
	var entrance: Dictionary = court._ui.get_meta(UiRuntime.WINDOW_MOTION.ACTIVE, {})
	if not entrance.is_empty():
		await (entrance.tween as Tween).finished
	var home := diplomacy.view.get_control("button_view_player_country")
	var relations := diplomacy.view.get_control("diplomatic_listbox")
	var compact_home := home.position
	var compact_relations := relations.size
	var peace := PEACE.new()
	peace.hide()
	tree.root.add_child(peace)
	peace.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	peace.setup(directory)
	await tree.process_frame
	_check_peace_bars(peace)
	var compact_peace_origin := _peace_anchor(peace)
	tree.root.size = tall
	await tree.process_frame
	_expect(home.position.x > compact_home.x and relations.size.y > compact_relations.y,
		"resizing open diplomacy applies both its authored home-button position and its longer list band")
	_expect(peace.available and compact_peace_origin.is_equal_approx(_peace_anchor(peace)),
		"peace keeps its native lower-left anchor across viewport heights")
	_check_peace_bars(peace)
	peace.free()
	tree.root.size = compact
	await tree.process_frame
	_expect(home.position.is_equal_approx(compact_home) and relations.size.is_equal_approx(compact_relations),
		"resizing diplomacy back restores its compact geometry")
	var error: String = court.open_war_sheet(session, "ENG")
	_expect(error.is_empty(), "the native declare war preview opens: %s" % error)
	if error.is_empty():
		var goals := declaration._view.get_control("war_goals")
		var background := declaration._view.get_control("Background") as TextureRect
		var compact_goals := goals.get_rect()
		var compact_art := background.texture
		_check_declaration_bar(declaration, Vector2(compact))
		for height: int in [compact.y, 780, 880, 900, 1060, tall.y]:
			tree.root.size = Vector2i(tall.x, height)
			await tree.process_frame
			var header := diplomacy.view.get_control("domesticpanel_bg_top")
			var backing := diplomacy.view.get_control("domesticpanel_bg_bottom")
			var relative := header.get_global_transform().affine_inverse() * background.global_position
			var seam := declaration._seam
			var backing_strip := seam.texture as AtlasTexture
			_expect(relative.is_equal_approx(Vector2(background.position.x - header.position.x, 0))
				and not backing.is_visible_in_tree() and declaration.get_index() > diplomacy.get_index()
				and not diplomacy.view.get_control("diploaction_list").is_visible_in_tree(),
				"declare war replaces the diplomacy body and keeps its authored horizontal inset at height %d" % height)
			_expect(seam.is_visible_in_tree() and backing_strip != null and backing_strip.atlas == backing.texture
				and is_equal_approx(seam.global_position.y, header.get_global_rect().end.y)
				and seam.get_global_rect().end.y <= declaration._view.get_control("Title").global_position.y
				and declaration.get_index() < court._view.get_control("countryview").get_index(),
				"declare war backs only the join below the header; the country tabs remain above it at height %d" % height)
			if height == 780:
				_check_subpage_map(tree, court, background, seam)
		tree.root.size = tall
		await tree.process_frame
		var source := LAYOUT.child(declaration._document.templates[WAR.SHEET], "war_goals")
		var extent := LAYOUT.point(UiBuilder.resolve_node_for_resolution(source, Vector2(tall)).layout.mode.size)
		_expect(background.texture != compact_art and goals.size.is_equal_approx(extent),
			"large declare war uses both the taller art and the exact authored goal-list extent")
		_check_declaration_bar(declaration, Vector2(tall))
		tree.root.size = compact
		await tree.process_frame
		_expect(background.texture == compact_art and goals.get_rect().is_equal_approx(compact_goals),
			"resizing declare war back restores the compact art and goal list")
		declaration._choose("no_cb", 0)
		var revision := session.get_world_revision()
		(declaration._view.get_control("AgreeButton") as Button).pressed.emit()
		_expect(declaration._confirmation.visible, "declare war with stability cost opens the stock confirmation")
		if declaration._confirmation.visible:
			await tree.process_frame
			var view: UiView = declaration._confirm_runtime.view
			var confirm := view.get_control("AgreeButton") as Button
			var bounds := Rect2(Vector2.ZERO, Vector2(declaration._confirmation.size))
			_expect(confirm.position.is_equal_approx(Vector2(274, 270))
				and bounds.encloses(confirm.get_global_rect()),
				"second confirmation keeps its authored button position and clickable area inside the modal: local %s, global %s in %s, embedded = %s" % [confirm.position, confirm.get_global_rect(), bounds, tree.root.gui_embed_subwindows])
			var cancel := view.get_control("DeclineButton")
			var p := cancel.get_global_rect().get_center()
			if declaration._confirmation.is_embedded():
				_click_at(tree.root, Vector2(declaration._confirmation.position) + p)
			else:
				_click_at(declaration._confirmation, p)
			_expect(not declaration._confirmation.visible and session.get_world_revision() == revision,
				"the stock confirmation's Cancel still dismisses without sending a declaration")
		var closed := [false]
		court.close_requested.connect(func() -> void: closed[0] = true)
		_click_at(tree.root, diplomacy.view.get_control("close_button").get_global_rect().get_center())
		_expect(closed[0], "the transparent top of the declaration leaves the diplomacy close button clickable")
		var decline := declaration._view.get_control("DeclineButton")
		tree.root.size = Vector2i(1280, 780)
		await tree.process_frame
		_click_at(tree.root, decline.get_global_rect().get_center())
		_expect(diplomacy.view.get_control("diploaction_list").is_visible_in_tree()
			and diplomacy.view.get_control("domesticpanel_bg_bottom").is_visible_in_tree(),
			"cancelling the declaration restores the diplomatic actions and full art")
		_expect(court.open_war_sheet(session, "ENG").is_empty() and court.close_war_sheet()
			and diplomacy.view.get_control("domesticpanel_bg_bottom").is_visible_in_tree(),
			"the Escape handler closes the declaration and restores diplomacy")
		_expect(court.open_war_sheet(session, "ENG").is_empty(), "declaration can reopen after Escape")
		var economy_tab := court._view.get_control("tab_economy")
		_click_at(tree.root, economy_tab.get_global_rect().get_center())
		_expect(court.active_page == "economy" and not declaration.visible, "the country tab closes the declaration")
		court.open_page("diplomacy", "ENG")
		_expect(diplomacy.view.get_control("diploaction_list").is_visible_in_tree()
			and diplomacy.view.get_control("domesticpanel_bg_bottom").is_visible_in_tree(),
			"switching back from another country tab restores standard diplomacy")
	court.free()


func _check_declaration_bar(declaration: Control, resolution: Vector2) -> void:
	for key: String in ["allies", "enemies"]:
		var list := declaration._view.get_control(key) as ScrollContainer
		var source := LAYOUT.child(declaration._document.templates[WAR.SHEET], key)
		var spec := UiBuilder.resolve_node_for_resolution(source, resolution)
		var edge := LAYOUT.shown(spec).x + LAYOUT.point(spec.layout.mode.size).x
		_expect(list.get_v_scroll_bar().get_parent() == list.get_parent()
			and is_equal_approx(list.get_v_scroll_bar().position.x, edge),
			"declare-war %s bar stays at the declared right edge despite the flags to its left: %s versus %s, parent %s, script %s, source_type %s" % [key, list.get_v_scroll_bar().position, edge, list.get_v_scroll_bar().get_parent(), list.get_script(), source.source_type])


func _check_peace_bars(peace: Control) -> void:
	if not peace.available:
		return
	for pair: Array in [["affected_allies", Vector2(-70, 0)], ["affected_enemies", Vector2(-15, 0)]]:
		var list := peace._view.get_control(pair[0]) as ScrollContainer
		var bar := list.get_v_scroll_bar()
		_expect(bar.get_parent() == list.get_parent()
			and bar.position.is_equal_approx(list.position + Vector2(list.size.x, 0) + pair[1]),
			"peace participant list %s applies the authored offset to its bar: %s versus %s, parent %s, script %s" % [pair[0], bar.position, list.position + Vector2(list.size.x, 0) + pair[1], bar.get_parent(), list.get_script()])


func _peace_anchor(peace: Control) -> Vector2:
	if not peace.available:
		return Vector2.INF
	var transform: Transform2D = peace._view.get_control(PEACE.SHEET).get_global_transform()
	return (transform.origin - Vector2(0.0, peace.size.y)) / transform.get_scale()


func _check_modified_layout(tree: SceneTree, directory: String) -> void:
	var fixture := ProjectSettings.globalize_path("res://../target/tmp/m2a-diplo-layout-%d" % OS.get_process_id())
	DirAccess.make_dir_recursive_absolute(fixture.path_join("interface"))
	var original := FileAccess.get_file_as_string(directory.path_join(PEACE.GUI))
	var old_position := "position = { x = 472 y = 4 }"
	var moved_position := "position = { x = 394 y = 36 }"
	var modified := original.replace(old_position, moved_position)
	_expect(not original.is_empty() and modified != original, "peace regression fixture changes the authored cancel location")
	if modified != original:
		DirAccess.make_dir_recursive_absolute(fixture.path_join("gfx"))
		var gfx := FileAccess.open(fixture.path_join("interface/moved_peace.gfx"), FileAccess.WRITE)
		gfx.store_line("spriteTypes = {")
		for sprite: String in ["GFX_peace_demand_bg", "GFX_peace_offer_bg", "GFX_closebutton2"]:
			var source: String = GameSession.assets.resolve_eu4_sprite(sprite).absolute_path
			var art := "gfx/" + source.get_file()
			DirAccess.copy_absolute(source, fixture.path_join(art))
			gfx.store_line('spriteType = { name = "%s" texturefile = "%s" }' % [sprite, art])
		gfx.store_line("}")
		gfx.close()
		var file := FileAccess.open(fixture.path_join(PEACE.GUI), FileAccess.WRITE)
		file.store_string(modified)
		file.close()
		var peace := PEACE.new()
		tree.root.add_child(peace)
		peace.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		peace.setup(fixture)
		var control := peace._view.get_control("cancel") as Button
		_expect(peace.available and control.position.is_equal_approx(Vector2(394, 36)),
			"changed peace .gui position moves the displayed cancel button")
		var received: Array[bool] = [false]
		peace.close_requested.connect(func() -> void: received[0] = true)
		await tree.process_frame
		var old_center := control.get_global_rect().get_center() + Vector2(78, -32) * control.get_global_transform().get_scale()
		_click_at(tree.root, old_center)
		_expect(not received[0], "peace cancel hitbox no longer activates at its old authored position")
		_click_at(tree.root, control.get_global_rect().get_center())
		_expect(received[0], "mouse input hits the cancel button at its moved position")
		peace.free()
	GameSession.assets.load_ui_document(directory, PEACE.GUI)
	_remove_fixture(fixture)


func _check_war_shields(tree: SceneTree, session: AugustusSession, directory: String, world: String) -> void:
	var error := session.load_opening(world)
	if error.is_empty():
		error = session.start_game("FRA")
	_expect(error.is_empty(), "war shield fixture starts: %s" % error)
	if not error.is_empty():
		return
	var declaration := session.dispatch_command("declare_war", {"defender": "ENG"})
	var wars := session.get_player_wars()
	_expect(declaration.ok and wars.size() == 1, "fixture has one visible war shield: %s" % declaration)
	if wars.size() != 1:
		return
	tree.root.size = Vector2i(1280, 720)
	var dock := Control.new()
	dock.mouse_filter = Control.MOUSE_FILTER_IGNORE
	tree.root.add_child(dock)
	var overview := WAR_OVERVIEW.new()
	tree.root.add_child(overview)
	overview.setup(directory, session, dock)
	overview.layout_hud(Vector2(tree.root.size), 1.0, 920)
	await tree.process_frame
	var id: int = wars[0].id
	var row: Control = overview._shields[id]
	var frame := overview._hud.view.get_control_in(row, "button_war_overview_item") as Button
	var flag := overview._hud.view.get_control_in(row, "waroverview_icon") as TextureRect
	var badge := overview._hud.view.get_control_in(row, "war_enthusiasm_icon") as TextureRect
	var score := overview._hud.view.get_control_in(row, "progress") as RichTextLabel
	var style := frame.get_theme_stylebox("normal") as StyleBoxTexture
	_expect(row.get_parent().get_meta("eu4_name", "") == WAR_OVERVIEW.SHIELD_LIST
		and row.get_parent().get_parent().get_meta("eu4_name", "") == WAR_OVERVIEW.SHIELD_WINDOW
		and row.get_global_rect().position.is_equal_approx(Vector2(660, 655)),
		"war shield sits in the right-aligned native menubar list at the closed log endpoint")
	_expect(style != null and style.texture != null and frame.size == style.texture.get_size() and frame.position == Vector2(-3, -15)
		and flag.texture != null and flag.size == flag.texture.get_size() and flag.position == Vector2(-1, -14)
		and badge.texture != null and badge.size == badge.texture.get_size() and badge.position == Vector2(40, 20)
		and score.get_parsed_text() == "0%" and score.position == Vector2(1, 42)
		and score.horizontal_alignment == HORIZONTAL_ALIGNMENT_CENTER,
		"stock shield art, frame, score and medal use their native slots")
	var old_center := frame.get_global_rect().get_center()
	overview.free()
	dock.free()

	var fixture := ProjectSettings.globalize_path("res://../target/tmp/m2a-war-dock-%d" % OS.get_process_id())
	DirAccess.make_dir_recursive_absolute(fixture.path_join("interface"))
	var original := FileAccess.get_file_as_string(directory.path_join(WAR_OVERVIEW.MENUBAR))
	var list := original.find('name = "WarOverviewButtonList"')
	var position := "position = { x = -20 y = 0 }"
	var start := original.find(position, list) if list >= 0 else -1
	_expect(start >= 0, "fixture locates the authored war shield list position")
	if start >= 0:
		var file := FileAccess.open(fixture.path_join(WAR_OVERVIEW.MENUBAR), FileAccess.WRITE)
		file.store_string(original.substr(0, start) + "position = { x = 70 y = 0 }" + original.substr(start + position.length()))
		file.close()
		DirAccess.copy_absolute(directory.path_join(WAR_OVERVIEW.OVERVIEW), fixture.path_join(WAR_OVERVIEW.OVERVIEW))
		var art: String = GameSession.assets.resolve_eu4_sprite("GFX_button_war_overview").absolute_path
		DirAccess.copy_absolute(art, fixture.path_join("war_button.dds"))
		file = FileAccess.open(fixture.path_join("interface/war_button.gfx"), FileAccess.WRITE)
		file.store_line('spriteTypes = { spriteType = { name = "GFX_button_war_overview" texturefile = "war_button.dds" } }')
		file.close()
		dock = Control.new()
		dock.mouse_filter = Control.MOUSE_FILTER_IGNORE
		tree.root.add_child(dock)
		overview = WAR_OVERVIEW.new()
		tree.root.add_child(overview)
		overview.setup(fixture, session, dock)
		overview.layout_hud(Vector2(tree.root.size), 1.0, 920)
		await tree.process_frame
		row = overview._shields[id]
		frame = overview._hud.view.get_control_in(row, "button_war_overview_item") as Button
		var moved_center := frame.get_global_rect().get_center()
		_expect(moved_center.is_equal_approx(old_center + Vector2(90, 0)),
			"edited menubar list declaration moves the displayed war button and its hit rectangle")
		_click_at(tree.root, old_center)
		_expect(not overview.visible, "war button no longer accepts clicks at its old position")
		score = overview._hud.view.get_control_in(row, "progress") as RichTextLabel
		var score_point := score.get_global_rect().position + Vector2(score.size.x, score.get_content_height()) * 0.5
		_click_at(tree.root, score_point)
		_expect(overview.visible and overview.selected_id == id, "clicking the moved war score opens the matching war overview")
		overview.free()
		dock.free()
		GameSession.assets.load_ui_document(directory, WAR_OVERVIEW.MENUBAR)
		_remove_fixture(fixture)


func _click_at(viewport: Viewport, point: Vector2) -> void:
	for down: bool in [true, false]:
		var event := InputEventMouseButton.new()
		event.button_index = MOUSE_BUTTON_LEFT
		event.pressed = down
		event.position = point
		event.global_position = point
		viewport.push_input(event, true)


func _check_action_page(tree: SceneTree, session: AugustusSession, directory: String, claims: Array, submit: bool) -> float:
	var orphans := Node.get_orphan_node_ids().size()
	var court := COURT.new()
	tree.root.add_child(court)
	var diplomacy := DIPLOMACY.new()
	court.setup(directory, diplomacy)
	court.close_requested.connect(court.set_shown.bind(false))
	court.open_page("diplomacy", "ENG")
	# 与 game._layout_hud 相同，外层使用美术原点，窗口内容随大小整体缩放。
	var factor := 1.2 if submit else 0.8
	var place := func() -> void:
		var top: float = court.art_origin.y * factor
		var scale_factor := minf(factor, minf((tree.root.size.y - top) / court.size.y,
			tree.root.size.x / (court.art_origin.x + court.size.x)))
		court.position = Vector2(court.art_origin.x * scale_factor, top)
		court.scale = Vector2.ONE * scale_factor
	court.minimum_size_changed.connect(place)
	place.call()
	await tree.create_timer(0.35).timeout
	await tree.process_frame
	_expect(court.available and court.is_shown() and diplomacy.is_visible_in_tree(), "court opens the real diplomacy subtree")
	var header := _visible_control(diplomacy, "domesticpanel_bg_top")
	var title := _visible_control(diplomacy, "window_title")
	var close := _visible_control(diplomacy, "close_button")
	_check_chrome(tree, court, header, title, close)
	var list := _visible_control(diplomacy, "diploaction_list") as ScrollContainer
	var background := _visible_control(diplomacy, "domesticpanel_bg_bottom") as TextureRect
	_expect(list != null and background != null and background.get_global_rect().encloses(list.get_global_rect()),
		"native diplomatic actions fit their layout band")
	var height := list.size.y if list != null else 0.0
	await _check_opinion_click(tree, diplomacy)
	if list != null and claims.size() == 2:
		var receipts: Array = []
		var record := func(_id: int, result: Dictionary) -> void: receipts.append(result)
		GameSession._runtime_replied.connect(record)
		var initial := session.get_world_revision()
		if _press_action(list, "DIPLOMACYACTION_CATEGORY_covert") and _press_action(list, "FABRICATECLAIMTITLE"):
			var claim_sheet := _visible_control(diplomacy, "FabricateClaimDialog")
			_expect(claim_sheet != null,
				"two available claim provinces open one native claim action")
			if claim_sheet != null:
				_check_action_chrome(tree, court, claim_sheet, header, title, close)
				var provinces := _visible_control(claim_sheet, "provincelist")
				var choices := _named_buttons(provinces, "sell_prov_button")
				var confirm := _visible_control(claim_sheet, "AgreeButton") as BaseButton
				_expect(choices.size() == 2, "native claim sheet lists both possible provinces")
				_expect(confirm != null and confirm.disabled, "claim requires an explicit province selection")
				if choices.size() == 2:
					choices[1].pressed.emit()
					_expect(choices[1].button_pressed and not choices[0].button_pressed,
						"choosing the second province selects only that row")
					_expect(session.get_world_revision() == initial and receipts.is_empty(), "choosing a claim province does not send a diplomat")
					if submit and _press_named(claim_sheet, "AgreeButton"):
						await tree.create_timer(0.25).timeout
						var remaining: Array = session.get_country_diplomacy("ENG", true).get("claim_targets", [])
						_expect(receipts.size() == 1 and receipts[0].ok and remaining.size() == 1 and remaining[0].id == claims[0].id,
							"claim confirms once for the selected second province")
					else:
						_press_named(claim_sheet, "DeclineButton")
						_expect(session.get_world_revision() == initial and receipts.is_empty(), "cancelling a claim leaves world state intact")
			diplomacy.close_action_sheet()
		receipts.clear()
		var alliance_before := session.get_world_revision()
		if _press_action(list, "DIPLOMACYACTION_CATEGORY_alliance") and _press_action(list, "ALLIANCETITLE"):
			var alliance_sheet := _visible_control(diplomacy, "DefaultDiplomacyDialog")
			var chance := _visible_control(alliance_sheet, "chance_string") as RichTextLabel
			var quote := session.get_diplomatic_quote("offer_alliance", "ENG")
			_expect(alliance_sheet != null and _visible_control(alliance_sheet, "diplo_chance_reasons") != null
				and chance != null and chance.get_parsed_text() == GameSession.assets.localisation_source("YES" if quote.accepted else "NO"),
				"opening an alliance presents the native acceptance bar")
			_check_action_chrome(tree, court, alliance_sheet, header, title, close)
			if chance != null:
				_expect(not chance.get_meta("ui_rich_segments", []).any(func(part: Dictionary) -> bool:
					return part.kind == "push_color"), "acceptance text uses its native white font, without green or red colouring")
			await tree.create_timer(0.1).timeout
			_expect(session.get_world_revision() == alliance_before and receipts.is_empty(), "opening an alliance does not submit a command")
			if submit:
				_expect(court.close_war_sheet(), "the Escape handler closes an alliance subpage")
			else:
				var cancel := _visible_control(alliance_sheet, "DeclineButton")
				_click_at(tree.root, cancel.get_global_rect().get_center())
			_expect(not diplomacy._action_sheet.visible and list.is_visible_in_tree() and background.is_visible_in_tree(),
				"closing the alliance subpage restores the diplomatic actions and full art")
		await tree.process_frame
		await _check_alliance_rows(tree, list, session, diplomacy)
		receipts.clear()
		var opinion_before: float = session.get_country_diplomacy("ENG", true).target_opinion
		if _press_action(list, "DIPLOMACYACTION_CATEGORY_relation") and _press_action(list, "INSULTTITLE"):
			var insult_sheet := _visible_control(diplomacy, "SendInsultDiplomacyDialog")
			_expect(insult_sheet != null, "insult opens its native confirmation sheet")
			_check_action_chrome(tree, court, insult_sheet, header, title, close)
			_press_named(insult_sheet, "DeclineButton")
			_expect(_visible_control(diplomacy, "SendInsultDiplomacyDialog") == null and receipts.is_empty()
				and session.get_country_diplomacy("ENG", true).target_opinion == opinion_before,
				"cancelling insult closes the sheet with no opinion effect")
			if submit and _press_action(list, "INSULTTITLE"):
				insult_sheet = _visible_control(diplomacy, "SendInsultDiplomacyDialog")
				var send := _visible_control(insult_sheet, "AgreeButton") as BaseButton
				if _press_named(insult_sheet, "AgreeButton"):
					send.pressed.emit()
					await tree.create_timer(0.25).timeout
					_expect(receipts.size() == 1 and receipts[0].ok
						and session.get_country_diplomacy("ENG", true).target_opinion == opinion_before - 50.0,
						"confirming a normal insult submits exactly once and drops opinion by 50")
		GameSession._runtime_replied.disconnect(record)
		await _check_special_rows(tree, court, diplomacy)
	if close != null:
		var alliance := _action_buttons(list, "ALLIANCETITLE")
		if alliance.size() == 1 and not alliance[0].disabled:
			alliance[0].pressed.emit()
		_click_at(tree.root, close.get_global_rect().get_center())
		await tree.create_timer(0.35).timeout
		_expect(not court.is_shown() and not court.is_visible_in_tree() and not diplomacy._action_sheet.visible,
			"the shared close button closes the country window and its subpage")
	court.free()
	await tree.process_frame
	_expect(Node.get_orphan_node_ids().size() == orphans, "native action dialogs leave zero orphan nodes")
	return height


func _check_opinion_click(tree: SceneTree, diplomacy: Control) -> void:
	var home: Control = diplomacy.view.get_control("button_view_player_country")
	_click_at(tree.root, home.get_global_rect().get_center())
	_expect(diplomacy.tag == "FRA" and diplomacy._subtab == 1,
		"mouse input at the responsive home button opens the player's opinion list")
	await tree.process_frame
	var opinions: Control = diplomacy.view.get_control("diploopinion_list")
	var buttons := _named_buttons(opinions, "button_diploaction")
	_expect(buttons.size() >= 2, "foreign fixture populates at least two virtual opinion rows")
	if buttons.size() >= 2:
		var pitch: float = buttons[1].get_parent().position.y - buttons[0].get_parent().position.y
		var row := diplomacy.runtime.top_level_template("countryactionentry") as Control
		var items := opinions.get_node("Items")
		_expect(items.has_meta("ui_list_spacing") and is_equal_approx(pitch, row.size.y + items.get_meta("ui_list_spacing", 0.0)),
			"virtual opinion rows use the list's authored spacing")
		for button: BaseButton in buttons:
			if button.get_parent().get_meta("opinion_tag") == "ENG":
				_click_at(tree.root, button.get_global_rect().get_center())
				break
	_expect(diplomacy.tag == "ENG" and diplomacy._subtab == 0,
		"mouse input on the opinion row opens the matching foreign country's actions")
	diplomacy.present("ENG")
	await tree.process_frame
	await tree.process_frame


func _check_chrome(tree: SceneTree, court: Control, header: Control, title: Control, close: Control) -> void:
	var tabs := _visible_control(court, "countryview_tabs")
	if header == null or title == null or close == null or tabs == null:
		_expect(false, "public diplomacy header, title, close and tabs remain mounted")
		return
	var root_rect := tree.root.get_visible_rect().grow(1.0)
	var head := header.get_global_rect()
	var title_rect := title.get_global_rect()
	title_rect.size.y = minf(title_rect.size.y, (title as RichTextLabel).get_content_height() * court.scale.y)
	var close_rect := close.get_global_rect()
	_expect(header.is_visible_in_tree() and title.is_visible_in_tree() and close.is_visible_in_tree()
		and root_rect.encloses(title_rect) and root_rect.encloses(close_rect) and head.grow(1.0).encloses(title_rect)
		and head.grow(1.0).encloses(close_rect), "native green title and close icon stay fully inside the viewport header")
	_expect((title as RichTextLabel).get_parsed_text() == GameSession.assets.localisation_source("HEADER_DIPLOMACY")
		and (title as RichTextLabel).get_content_height() <= title.size.y, "full diplomacy title fits its green title band")
	for tab: BaseButton in tabs.find_children("*", "BaseButton", true, false):
		if str(tab.get_meta("eu4_name", "")).begins_with("tab_"):
			_expect(tab.is_visible_in_tree() and head.grow(2.0).encloses(tab.get_global_rect())
				and tab.get_global_rect().end.y <= title_rect.position.y + 2.0,
				"%s is visible inside the common country header above its title" % tab.get_meta("eu4_name"))


func _check_action_chrome(tree: SceneTree, court: Control, sheet: Control, header: Control, title: Control, close: Control) -> void:
	if sheet == null:
		return
	_check_chrome(tree, court, header, title, close)
	var body := _visible_control(sheet, "Background")
	var agree := _visible_control(sheet, "AgreeButton") as Button
	_expect(body != null and agree != null, "action sheet retains its native body and confirm button")
	if body == null or agree == null or header == null:
		return
	var panel := body.get_global_rect()
	var bounds := tree.root.get_visible_rect().grow(1.0)
	bounds = bounds.grow_individual(maxf(0.0, -court.position.x), 0.0, 0.0, 0.0)
	var name: String = sheet.get_meta("eu4_name")
	_expect(panel.position.is_equal_approx(header.get_global_rect().position) and bounds.encloses(panel)
		and not court._pages.diplomacy.view.get_control("diploaction_list").is_visible_in_tree()
		and not court._pages.diplomacy.view.get_control("domesticpanel_bg_bottom").is_visible_in_tree(),
		"embedded action replaces the diplomacy body and its full artwork at the header")
	_check_subpage_map(tree, court, body)
	var confirm_key := "OK" if sheet.get_meta("eu4_name", "") == "FabricateClaimDialog" else "CONFIRM"
	_expect(panel.encloses(agree.get_global_rect()) and agree.text == GameSession.assets.localisation_source(confirm_key),
		"action sheet fits its localized Confirm button inside the shared frame")


func _check_subpage_map(tree: SceneTree, court: Control, art: Control, seam: Control = null) -> void:
	var counter := [0]
	var map := Button.new()
	map.size = tree.root.size
	map.pressed.connect(func() -> void: counter[0] += 1)
	tree.root.add_child(map)
	tree.root.move_child(map, court.get_index())
	var frame := art.get_global_rect()
	var below := Vector2(frame.get_center().x, frame.end.y + 2.0)
	if tree.root.get_visible_rect().has_point(below):
		_click_at(tree.root, below)
		_expect(counter[0] == 1, "map receives a click immediately below %s at %s" % [art.get_parent().get_meta("eu4_name"), below])
	counter[0] = 0
	_click_at(tree.root, frame.get_center())
	_expect(counter[0] == 0, "visible %s art shields the underlying map" % art.get_parent().get_meta("eu4_name"))
	_click_at(tree.root, frame.end - Vector2.ONE)
	_expect(counter[0] == 1, "transparent %s corner lets the map receive a click" % art.get_parent().get_meta("eu4_name"))
	if seam != null:
		_click_at(tree.root, seam.get_global_rect().get_center())
		_expect(counter[0] == 1, "the visible declare-war join still shields the map")
	map.free()


func _check_alliance_rows(tree: SceneTree, list: ScrollContainer, session: AugustusSession, diplomacy: Control) -> void:
	var quote := session.get_diplomatic_quote("offer_alliance", "ENG")
	_check_acceptance_marker(list, "ALLIANCETITLE", quote.accepted)
	# 改变真实报价，另一种接受图标也必须贴合相同的按钮纹理。
	var command := "add_opinion ENG FRA -200" if quote.accepted else "yesman on"
	var changed: Dictionary = await GameSession.exec_debug_line(command)
	_expect(changed.ok, "diplomacy fixture changes the alliance quote: %s" % changed)
	if changed.ok:
		diplomacy.present("ENG")
		await tree.process_frame
		await tree.process_frame
		var opposite := session.get_diplomatic_quote("offer_alliance", "ENG")
		_expect(opposite.accepted != quote.accepted, "real alliance quote changes between acceptance and refusal")
		_check_acceptance_marker(list, "ALLIANCETITLE", opposite.accepted)
		await GameSession.exec_debug_line("add_opinion ENG FRA 200" if quote.accepted else "yesman off")
		await tree.process_frame
	if _press_action(list, "DIPLOMACYACTION_CATEGORY_economy"):
		var loans := _action_buttons(list, "OFFERLOANTITLE")
		_expect(loans.size() == 1 and loans[0].disabled, "ordinary unavailable diplomacy remains visible and disabled")
		if loans.size() == 1 and loans[0].disabled:
			var button := loans[0]
			await tree.process_frame
			await tree.process_frame
			list.ensure_control_visible(button)
			await tree.process_frame
			await tree.process_frame
			var motion := InputEventMouseMotion.new()
			motion.position = button.get_global_rect().get_center()
			motion.global_position = motion.position
			tree.root.push_input(motion, true)
			await tree.process_frame
			var tip := GameSession.ui_tooltip_manager
			_expect(tree.root.gui_get_hovered_control() == button and tip._source == button
				and not tip.inspect().is_empty() and not tip._text.is_empty(), "mouse motion over a disabled diplomacy row displays its tooltip: %s vs %s, %s, button=%s, list=%s" % [tree.root.gui_get_hovered_control(), button, tip._source, button.get_global_rect(), list.get_global_rect()])
			var cjk := RegEx.new()
			cjk.compile("[\\x{4E00}-\\x{9FFF}]")
			_expect(cjk.search(tip._text) == null and not tip._text.contains("OFFERLOAN"), "English diplomacy tooltip contains localized text, not a Chinese fallback or localization key")
			motion.position = Vector2(tree.root.size) - Vector2(2, 2)
			tree.root.push_input(motion, true)
			await tree.process_frame
		_press_action(list, "DIPLOMACYACTION_CATEGORY_economy")


func _check_acceptance_marker(list: Control, action: String, accepted: bool) -> void:
	var buttons := _action_buttons(list, action)
	_expect(buttons.size() == 1, "%s has one acceptance row" % action)
	if buttons.size() != 1:
		return
	var button := buttons[0] as Button
	var icon := _visible_control(button.get_parent(), "ai_accept") as TextureRect
	if icon == null:
		_expect(false, "%s has visible acceptance art" % action)
		return
	var frame := GameSession.ui_font_cache.inline_icon("GFX_diplomacy_arrowupdown", 2 if accepted else 1)
	var art := button.get_theme_stylebox("normal") as StyleBoxTexture
	# 原版按钮在 (15,-2)，19px 勾叉在 (188,3)；图3/4需要右缘3px、上缘5px。
	var relative: Vector2 = button.get_global_transform().affine_inverse() * icon.get_global_rect().position
	var extent: Vector2 = icon.get_global_rect().size / button.get_global_transform().get_scale()
	_expect(frame != null and icon.texture == frame and art != null and art.texture != null
		and extent.is_equal_approx(frame.get_size() * 0.5)
		and absf(button.size.x - relative.x - extent.x - 3.0) <= 1.0
		and absf(relative.y - 5.0) <= 1.0, "native %s aligns inside the textured button" % ("green tick" if accepted else "red cross"))


func _check_special_rows(tree: SceneTree, court: Control, diplomacy: Control) -> void:
	var list := _visible_control(diplomacy, "diploaction_list")
	_expect(_action_buttons(list, "OFFERSUPPORTINDEPENDENCETITLE").is_empty(),
		"independent England does not show the Support Independence action")
	court.open_page("diplomacy", "POR")
	await tree.process_frame
	await tree.process_frame
	list = _visible_control(diplomacy, "diploaction_list")
	_expect(_action_buttons(list, "OFFERSUPPORTINDEPENDENCETITLE").size() == 1,
		"Portugal, a subject of England, exposes the special Support Independence action")
	court.open_page("diplomacy", "ENG")
	await tree.process_frame
	await tree.process_frame


func _press_action(list: Control, title: String) -> bool:
	var buttons := _action_buttons(list, title)
	_expect(buttons.size() == 1 and not buttons[0].disabled, "%s appears exactly once and is actionable" % title)
	if buttons.size() != 1 or buttons[0].disabled:
		return false
	buttons[0].pressed.emit()
	return true


func _action_buttons(list: Control, title: String) -> Array[BaseButton]:
	var caption := GameSession.assets.localisation_source(title)
	return _named_buttons(list, "button_diploaction").filter(func(button: BaseButton) -> bool: return button.text == caption)


func _named_buttons(root: Control, name: String) -> Array[BaseButton]:
	var result: Array[BaseButton] = []
	if root != null:
		for button: BaseButton in root.find_children("*", "BaseButton", true, false):
			if button.get_meta("eu4_name", "") == name and button.is_visible_in_tree():
				result.append(button)
	return result


func _visible_control(root: Control, name: String) -> Control:
	if root != null:
		for control: Control in root.find_children("*", "Control", true, false):
			if control.get_meta("eu4_name", "") == name and control.is_visible_in_tree():
				return control
	return null


func _press_named(root: Control, name: String) -> bool:
	var buttons := _named_buttons(root, name)
	_expect(buttons.size() == 1 and not buttons[0].disabled, "%s is visible and enabled" % name)
	if buttons.size() != 1 or buttons[0].disabled:
		return false
	buttons[0].pressed.emit()
	return true


func _prepare_foreign_world(world: String) -> Error:
	var error := _copy_fixture(ProjectSettings.globalize_path(WORLD), world)
	if error != OK:
		return error
	var history := world.path_join("history")
	var frontier := history.path_join("provinces/2 - Frontier.txt")
	var foreign_province := FileAccess.get_file_as_string(frontier).replace("FRA", "ENG")
	var tags := world.path_join("common/country_tags/00_m15.txt")
	var files := {tags: FileAccess.get_file_as_string(tags) + "\nENG = \"countries/Acceptance.txt\"\nPOR = \"countries/Acceptance.txt\"\n",
		frontier: foreign_province, history.path_join("provinces/3 - Coast.txt"): foreign_province,
		history.path_join("provinces/4 - Portugal.txt"): foreign_province.replace("ENG", "POR"),
		history.path_join("countries/ENG - Acceptance.txt"): "capital = 2\ntechnology_group = western\n",
		history.path_join("countries/POR - Acceptance.txt"): "capital = 4\ntechnology_group = western\n",
		world.path_join("map/default.map"): FileAccess.get_file_as_string(world.path_join("map/default.map")).replace("max_provinces = 3", "max_provinces = 5"),
		world.path_join("map/definition.csv"): FileAccess.get_file_as_string(world.path_join("map/definition.csv")) + "\n3;0;0;255;Coast;x\n4;255;255;0;Portugal;x\n"}
	DirAccess.make_dir_recursive_absolute(history.path_join("diplomacy"))
	files[history.path_join("diplomacy/00_subject.txt")] = "vassal = { first = ENG second = POR start_date = 1444.1.1 }\n"
	for path: String in files:
		var file := FileAccess.open(path, FileAccess.WRITE)
		if file == null:
			return FileAccess.get_open_error()
		file.store_string(files[path])
	# 原 8x4、24-bit BMP 的右半边为绿色；将其中两行改成蓝色，创建另一个接壤省份。
	var map := world.path_join("map/provinces.bmp")
	var pixels := FileAccess.get_file_as_bytes(map)
	for y in range(2):
		for x in range(4, 8):
			var offset := 54 + y * 24 + x * 3
			pixels[offset] = 255
			pixels[offset + 1] = 0
	# 左上角的一小块单独归葡萄牙，保留英格兰两省均接法国。
	pixels[54 + 2 * 24 + 1] = 255
	var file := FileAccess.open(map, FileAccess.WRITE)
	if file == null:
		return FileAccess.get_open_error()
	file.store_buffer(pixels)
	return OK


func _copy_fixture(source: String, destination: String) -> Error:
	var error := DirAccess.make_dir_recursive_absolute(destination)
	if error != OK:
		return error
	for file: String in DirAccess.get_files_at(source):
		error = DirAccess.copy_absolute(source.path_join(file), destination.path_join(file))
		if error != OK:
			return error
	for folder: String in DirAccess.get_directories_at(source):
		error = _copy_fixture(source.path_join(folder), destination.path_join(folder))
		if error != OK:
			return error
	return OK


func _remove_fixture(path: String) -> void:
	for file: String in DirAccess.get_files_at(path):
		DirAccess.remove_absolute(path.path_join(file))
	for folder: String in DirAccess.get_directories_at(path):
		_remove_fixture(path.path_join(folder))
	DirAccess.remove_absolute(path)


func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures.append("M2A: " + message)
