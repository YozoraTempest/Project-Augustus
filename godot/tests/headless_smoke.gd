# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

signal release_command_reply

const CORE_SCENES := [
	"res://scenes/launcher/opening_load.tscn",
	"res://scenes/launcher/launcher.tscn",
	"res://scenes/main_menu/main_menu.tscn",
	"res://scenes/country_select/country_select.tscn",
	"res://scenes/game/game.tscn",
]
const AUXILIARY_SCENES := {
	"settings_dialog": "res://scenes/settings/settings_dialog.tscn",
}

var _failures: Array[String] = []

func _init() -> void:
	call_deferred("_run")


func _run() -> void:
	_check_core_scenes()
	_check_game_contract()
	await _check_dispatch_contract()
	_check_runtime_cache()
	_expect(await _check_declarative_runtime() == true, "declarative runtime assertions ran to completion")
	await _check_native_ui()
	_check_data_context()
	_check_binding_sheet()
	await _check_tooltips()
	await _check_reactive_session()
	_expect(await preload("res://tests/debug_attached_smoke.gd").run(self, _expect) == true, "attached debug assertions ran to completion")
	_failures.append_array(await load("res://tests/m15_acceptance_smoke.gd").new().run(self))
	_failures.append_array(await load("res://tests/m2a_diplomacy_smoke.gd").new().run(self))
	_failures.append_array(await load("res://tests/m2b_fort_zone_smoke.gd").new().run(self))
	_check_reorganization_rows()
	await _check_text_scroll_fit()
	await _check_settings_apply()
	if _failures.is_empty():
		print("[HEADLESS_SMOKE] PASS")
		quit(0)
		return
	print("[HEADLESS_SMOKE] FAIL (%d)" % _failures.size())
	for failure in _failures:
		print("[HEADLESS_SMOKE] %s" % failure)
	quit(1)


func _check_text_scroll_fit() -> void:
	var label := RichTextLabel.new()
	label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	root.add_child(label)
	UiScrollbar.watch_text_viewport(label)
	var sample := "A sentence that fits at the full width."
	var face := label.get_theme_font_size("normal_font_size")
	var font := label.get_theme_font("normal_font")
	var fit_width := ceilf(font.get_string_size(sample, HORIZONTAL_ALIGNMENT_LEFT, -1, face).x) + 1.0
	var bar := label.get_v_scroll_bar()
	label.text = sample
	label.size = Vector2(fit_width - bar.get_combined_minimum_size().x, ceilf(font.get_height(face)))
	await process_frame
	_expect(bar.is_visible_in_tree(), "a narrow text viewport wraps and scrolls")
	label.size.x = fit_width
	await process_frame
	_expect(not bar.is_visible_in_tree() and label.get_line_count() == 1,
		"an open text scrollbar gives back its width when the text fits without it")
	label.text = sample + "\n" + sample
	await process_frame
	_expect(bar.is_visible_in_tree(), "replacing text with overflowing text restores the scrollbar")
	label.text = sample
	await process_frame
	_expect(not bar.is_visible_in_tree(), "replacing overflowing text with fitting text hides the scrollbar")
	label.free()


func _check_settings_apply() -> void:
	var settings := root.get_node("AppSettings")
	var game := root.get_node("GameSession")
	var config_path: String = settings.config_path
	var scratch := ProjectSettings.globalize_path("res://").path_join("../target/tmp").simplify_path()
	var path := scratch.path_join("settings-apply-%d.cfg" % OS.get_process_id())
	_expect(DirAccess.make_dir_recursive_absolute(scratch) == OK, "settings smoke can create its scratch directory")
	settings.config_path = path
	# The stock layout is exercised separately with installed EU4 assets.
	game.game_directory = ProjectSettings.globalize_path("res://tests/fixtures/m15_world")
	var dialog: Node = load(AUXILIARY_SCENES.settings_dialog).instantiate()
	root.add_child(dialog)
	paused = false
	dialog.popup_centered()
	_expect(paused and dialog._gui == null, "native settings open and pause the game")
	dialog._vsync.button_pressed = false
	dialog._draft_gui_scale = 1.2
	dialog._apply()
	await process_frame
	var config := ConfigFile.new()
	_expect(not is_instance_valid(dialog) and not paused and config.load(path) == OK
		and not config.get_value("display", "vsync", true) and is_equal_approx(config.get_value("display", "gui_scale", 0.0), 1.2),
		"applying native settings saves the draft, closes the dialog and restores pause")
	DirAccess.remove_absolute(path)
	settings.config_path = config_path


func _check_reorganization_rows() -> void:
	var directory := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
	if directory.is_empty():
		return
	var game := root.get_node("GameSession")
	game.ui_font_cache.use_directory(directory)
	var draft: Variant = load("res://scenes/game/binders/eu4_army_reorganization.gd").new()
	root.add_child(draft)
	var ready: bool = draft.setup(directory)
	_expect(ready, "native reorganization opens")
	if ready:
		var first := {"name": "First", "unit": null, "kind": "Infantry", "kind_id": "infantry", "strength": 1000}
		var second := {"name": "Second", "unit": null, "kind": "Cavalry", "kind_id": "cavalry", "strength": 500}
		draft.begin({"name": "First Army", "regiments": [first, second]})
		var row: Control = draft._rows[0][0]
		var old_second: Control = draft._rows[0][1]
		draft.dismiss()
		draft.begin({"name": "Second Army", "regiments": [second]})
		_expect(draft._rows[0][0] == row and row.is_visible_in_tree() and row.tooltip_text.begins_with("Second\n"),
			"new army reuses regiment rows and replaces their contents")
		_expect(not old_second.get_parent().visible and draft.summaries[0].count == 1,
			"shorter army hides surplus regiment slots")
		var transfer := draft._ui.view.get_control_in(row, "transferbutton") as Button
		transfer.pressed.emit()
		_expect(draft.summaries[1].count == 1 and draft.summaries[0].count == 0,
			"reused row transfers a regiment exactly once")
	draft.free()


func _check_core_scenes() -> void:
	for scene_path in CORE_SCENES:
		var packed := load(scene_path) as PackedScene
		_expect(packed != null, "%s loads" % scene_path)
		if packed == null:
			continue
		var instance := packed.instantiate()
		_expect(instance != null, "%s instantiates" % scene_path)
		if instance == null:
			continue
		_expect(instance.get_script() != null, "%s root script mounted" % scene_path)
		instance.free()
	for scene_name: String in AUXILIARY_SCENES:
		var packed := load(AUXILIARY_SCENES[scene_name]) as PackedScene
		_expect(packed != null, "%s loads" % scene_name)
		if packed == null:
			continue
		var instance := packed.instantiate()
		_expect(instance != null, "%s instantiates" % scene_name)
		if instance != null:
			_expect(instance.get_script() != null, "%s root script mounted" % scene_name)
			instance.free()


func _check_game_contract() -> void:
	var packed := load("res://scenes/game/game.tscn") as PackedScene
	if packed == null:
		return
	var game := packed.instantiate()
	if game == null:
		return
	var required_nodes := {
		"topbar_binder": "TopbarBinder",
		"country_window": "CourtView",
		"speed_controls_binder": "TopbarBinder/SpeedControlsBinder",
		"province_view_binder": "ProvinceViewBinder",
		"recruitment": "RecruitmentView",
		"army": "ArmyView",
		"save_dialog": "SaveDialog",
		"declare_war_dialog": "DeclareWarDialog",
		"peace_dialog": "PeaceDialog",
		"army_disband_dialog": "DisbandArmyDialog",
	}
	for label: String in required_nodes:
		var node := game.get_node_or_null(required_nodes[label])
		_expect(node != null, "game.tscn has %s" % label)
	var required_methods := {
		"topbar_binder": ["setup"],
		"country_window": ["setup", "open_page", "is_shown"],
		"speed_controls_binder": ["setup"],
		"province_view_binder": ["setup", "show_info"],
		"recruitment": ["setup", "present"],
		"army": ["setup", "present"],
		"save_dialog": ["open_for_saving", "open_for_loading"],
		"declare_war_dialog": ["open_for_country"],
		"peace_dialog": ["open_for_country"],
		"army_disband_dialog": ["open_for_army"],
	}
	for label: String in required_methods:
		var node := game.get_node_or_null(required_nodes[label])
		if node == null:
			continue
		for method_name: String in required_methods[label]:
			_expect(node.has_method(method_name), "%s exposes %s" % [label, method_name])
	game.free()


func _check_dispatch_contract() -> void:
	var game_session := root.get_node("GameSession")
	var expected := {"ok": false, "code": "session.not_started", "message": "请先开始游戏", "outcome": {}}
	var from_autoload: Dictionary = await game_session.dispatch_command("move_army")
	var from_bridge: Dictionary = game_session.session.dispatch_command("move_army", {})
	_expect(from_autoload == expected, "GameSession dispatch reports the typed not-started result")
	_expect(from_bridge == expected, "AugustusSession dispatch reports the same result contract")
	_expect(game_session.ui_font_cache.backend == game_session.assets, "GameSession owns a cache for its asset bridge")


func _check_runtime_cache() -> void:
	var game_session := root.get_node("GameSession")
	var directory := ProjectSettings.globalize_path("res://ui/eu4/shell")
	var topbar := UiRuntime.new()
	var province := UiRuntime.new()
	var isolated := UiRuntime.new()
	var independent_bridge := AugustusAssetBridge.new()
	root.add_child(topbar)
	root.add_child(province)
	root.add_child(isolated)
	_expect(topbar.open(directory, "interface/topbar.gui", game_session.assets), "legacy open builds a window using the session assets")
	_expect(province.open(directory, "interface/province.gui", game_session.assets, game_session.ui_font_cache), "open accepts the explicit session cache")
	_expect(topbar.font_cache == game_session.ui_font_cache and province.font_cache == topbar.font_cache, "both versions of open share the cache")
	_expect(isolated.open(directory, "interface/topbar.gui", independent_bridge, game_session.ui_font_cache), "open supports an independent asset bridge")
	_expect(isolated.font_cache != game_session.ui_font_cache and isolated.font_cache.backend == independent_bridge, "open does not reuse another asset bridge's cache")
	topbar.free()
	province.free()
	isolated.free()


func _check_declarative_runtime() -> bool:
	var runtime := UiRuntime.new()
	root.add_child(runtime)
	var fixture := Control.new()
	fixture.name = "Fixture"
	runtime.add_child(fixture)
	var text_manpower := Label.new()
	text_manpower.set_meta("eu4_name", "text_manpower")
	fixture.add_child(text_manpower)
	var play_button := Button.new()
	play_button.set_meta("eu4_name", "play_button")
	fixture.add_child(play_button)
	var checkbox := CheckButton.new()
	checkbox.set_meta("eu4_name", "checkbox")
	fixture.add_child(checkbox)
	var list := ScrollContainer.new()
	list.set_meta("eu4_name", "bookmarks_list")
	var item_host := VBoxContainer.new()
	item_host.name = "Items"
	list.add_child(item_host)
	var template := Button.new()
	template.set_meta("eu4_name", "bookmark_entry")
	template.text = "Inline template"
	item_host.add_child(template)
	fixture.add_child(list)
	var overlap := VBoxContainer.new()
	overlap.set_meta("eu4_name", "overlap_host")
	fixture.add_child(overlap)
	var sprite := TextureRect.new()
	sprite.set_meta("eu4_name", "icon_gold")
	var image := Image.create(16, 8, false, Image.FORMAT_RGBA8)
	image.fill(Color.WHITE)
	sprite.set_meta("eu4_sprite_sheet", ImageTexture.create_from_image(image))
	sprite.set_meta("eu4_sprite_frames", 2)
	fixture.add_child(sprite)
	var detached_template := Button.new()
	detached_template.text = "Top-level template"
	detached_template.set_meta("eu4_name", "external_entry")
	runtime.add_child(detached_template)
	detached_template.hide()
	runtime.fit_window(Vector2(960, 540), 0.5)
	_expect(runtime.size.is_equal_approx(Vector2(1920, 1080)), "UiRuntime fit_window uses scaled layout coordinates")
	var cloned := runtime.instance_template("external_entry", fixture) as Button
	_expect(cloned != null and cloned.visible and cloned.text == detached_template.text, "UiRuntime instantiates a top-level template")
	var diagnostics := UiDiagnostics.new()
	runtime.diagnostics = diagnostics
	runtime.view = UiView.new(runtime, diagnostics)
	var view := runtime.view

	view.set_text_any(["manpower_missing", "text_manpower"], "100", Color.GREEN)
	_expect(text_manpower.text == "100", "UiView resolves text aliases in order")
	# Reapplying the same data must leave the control untouched.
	text_manpower.text = "unchanged by the binder"
	text_manpower.add_theme_color_override("font_color", Color.BLUE)
	view.set_text("text_manpower", "100", Color.GREEN)
	_expect(text_manpower.text == "unchanged by the binder" and text_manpower.get_theme_color("font_color") == Color.BLUE, "UiView skips unchanged text and color writes")
	view.set_text("text_manpower", "100", Color.RED)
	_expect(text_manpower.text == "100" and text_manpower.get_theme_color("font_color") == Color.RED, "UiView applies a changed color with the same text")
	view.set_tooltip_any(["gold_missing", "icon_gold"], "Gold")
	_expect(sprite.tooltip_text == "Gold", "UiView supports tooltip aliases")
	view.set_sprite_frame_any(["gold_missing", "icon_gold"], 2)
	var frame := sprite.texture as AtlasTexture
	view.set_sprite_frame("icon_gold", 2)
	_expect(frame != null and sprite.texture == frame, "UiView skips an unchanged sprite frame")
	view.set_sprite_frame("icon_gold", 1)
	view.set_sprite_frame("icon_gold", 2)
	_expect(sprite.texture == frame, "UiView reuses a previously assigned AtlasTexture")
	var other_runtime := UiRuntime.new()
	other_runtime.font_cache = runtime.font_cache
	var other_sprite := sprite.duplicate(0) as TextureRect
	other_sprite.remove_meta("_ui_view_frame")
	other_runtime.add_child(other_sprite)
	var other_view := UiView.new(other_runtime)
	other_view.set_sprite_frame("icon_gold", 2)
	_expect(other_sprite.texture == frame, "windows using the same asset cache share AtlasTextures")
	other_runtime.free()
	view.set_visible("text_manpower", true)
	view.set_disabled("play_button", false)
	var callback := func() -> void: pass
	view.bind_button_any(["play_missing", "play_button"], callback)
	view.bind_button("play_button", callback)
	_expect(play_button.pressed.get_connections().size() == 1, "UiView connects the same button callback only once")
	var added := Label.new()
	added.set_meta("eu4_name", "new_slot")
	fixture.add_child(added)
	_expect(view.get_control("new_slot") == added, "UiView indexes a new descendant")
	fixture.remove_child(added)
	_expect(view.get_control("new_slot") == null, "UiView forgets a detached descendant")
	added.free()
	var duplicate := text_manpower.duplicate() as Control
	fixture.add_child(duplicate)
	_expect(view.get_control("text_manpower") == text_manpower, "duplicate names initially resolve to the first control")
	fixture.move_child(duplicate, 0)
	_expect(view.get_control("text_manpower") == duplicate, "reordering duplicates preserves scene-order lookup")
	duplicate.free()
	view.bind_checkbox("checkbox", func(_pressed: bool) -> void: pass)
	var bind_row := func(row: Control, item: Dictionary, is_new: bool) -> void:
		_expect(row is Button, "UiView clones the inline Button template")
		_expect(is_new == (item.get("new", false) == true), "UiView reports new and retained rows")
		(row as Button).text = item.id
	view.bind_keyed_list("bookmarks_list", "bookmark_entry", [{"id": "A", "new": true}, {"id": "B", "new": true}], "id", bind_row)
	var row_a := item_host.get_child(0)
	var row_b := item_host.get_child(1)
	await process_frame
	view.bind_keyed_list("bookmarks_list", "bookmark_entry", [{"id": "B"}, {"id": "A"}], "id", bind_row)
	_expect(item_host.get_child(0) == row_b and item_host.get_child(1) == row_a, "keyed rows keep their instances when reordered")
	await process_frame
	view.bind_keyed_list("bookmarks_list", "bookmark_entry", [{"id": "B"}, {"id": "C", "new": true}], "id", bind_row)
	_expect(is_instance_valid(template) and template.get_parent() == null, "the inline template survives three list refreshes")
	_expect(item_host.get_child(0) == row_b and (item_host.get_child(1) as Button).text == "C", "keyed refresh keeps retained rows and inserts cloned rows")
	await process_frame
	_expect(item_host.get_child(1) == row_a and view.list_controller("bookmarks_list").pool_stats().reused == 1, "a removed key supplies the new row through the pool")
	var legacy := func(row: Control, _item: Dictionary) -> void:
		_expect(row is Button and (row as Button).text == "Inline template", "legacy bind_list still clones the inline template")
	view.bind_list("bookmarks_list", "bookmark_entry", [{}], legacy)
	await process_frame
	view.bind_list("bookmarks_list", "bookmark_entry", [{}], legacy)
	runtime.show_window("external_entry")
	_expect(view.get_control("text_manpower") == null, "changing the focused window invalidates the UiView index")
	view.root = fixture
	var bind_external := func(row: Control, item: Dictionary) -> void:
		_expect(row is Button and row.text == detached_template.text, "UiView binds list rows from runtime templates")
		(row as Button).text = item.id
	view.bind_keyed_list("bookmarks_list", "external_entry", [{"id": "1453"}], "id", bind_external)
	var external_row := item_host.get_child(0)
	view.bind_keyed_list("bookmarks_list", "external_entry", [{"id": "1492"}, {"id": "1453"}], "id", func(row: Control, item: Dictionary) -> void:
		if item.id == "1492":
			bind_external.call(row, item)
	)
	_expect(item_host.get_child(1) == external_row and detached_template.get_parent() == runtime, "keyed lists retain top-level rows without capturing template copies")
	view.bind_overlapping("overlap_host", [{"id": 1}], func(_row: Control, _item: Dictionary) -> void: pass)
	view.set_text("text_gold", "—")
	view.set_text("text_gold", "—")
	view.set_visible("text_merchants", false)
	view.set_disabled("play_missing", true)
	view.set_sprite_frame("sprite_missing", 1)
	view.bind_button("button_missing", func() -> void: pass)
	view.bind_checkbox("checkbox_missing", func(_pressed: bool) -> void: pass)
	view.bind_list("list_missing", "entry", [], func(_row: Control, _item: Dictionary) -> void: pass)
	view.bind_overlapping("overlap_missing", [], func(_row: Control, _item: Dictionary) -> void: pass)
	var expected_missing := PackedStringArray([
		"button_missing",
		"checkbox_missing",
		"list_missing",
		"overlap_missing",
		"play_missing",
		"sprite_missing",
		"text_gold",
		"text_merchants",
	])
	expected_missing.sort()
	_expect(view.diagnostics.missing_controls() == expected_missing, "UiDiagnostics deduplicates missing control names")
	_expect(view.diagnostics.skipped_bindings().is_empty(), "UiView fixture bindings have no skipped controls")
	runtime.register_dynamic_overlay("provinceview", "smoke_overlay", func() -> Dictionary: return {})
	_expect(runtime.dynamic_overlays().has("smoke_overlay"), "dynamic overlay registers")
	runtime.unregister_dynamic_overlay("smoke_overlay")
	_expect(not runtime.dynamic_overlays().has("smoke_overlay"), "dynamic overlay unregisters")
	runtime.queue_free()
	await process_frame
	_expect(not is_instance_valid(template), "freeing UiRuntime releases its detached list template while the view is retained")
	return true


func _check_native_ui() -> void:
	var orphan_count := Node.get_orphan_node_ids().size()
	var runtime := UiRuntime.new()
	root.add_child(runtime)
	var bridge := AugustusAssetBridge.new()
	var cache := UiFontCache.new(bridge)
	var directory := ProjectSettings.globalize_path("res://ui/eu4/shell")
	_expect(runtime.open(directory, "interface/topbar.gui", bridge, cache), "native IR opens the EU4 shell topbar")
	var title := runtime.view.get_control("topbar_title") as RichTextLabel
	_expect(title != null and title.horizontal_alignment == HORIZONTAL_ALIGNMENT_RIGHT, "EU4 IR keeps the title alignment")
	_expect(runtime.top_level_template("augustus_topbar") == runtime.view.get_control("augustus_topbar"), "the IR index shares the mounted top-level template")
	_expect(runtime.open(directory, "interface/./province.gui", bridge, cache), "native IR opens the EU4 shell province through a normalized path")
	_expect(runtime.view.get_control("province_heading") is RichTextLabel and runtime.view.get_control("topbar_title") == null,
		"reopening mounts one document with its own tree")
	var absolute := {"kind": "absolute", "anchor": "UPPER_LEFT", "position": {"x": 10, "y": 20, "properties": []},
		"show_position": null, "hide_position": null, "size": {"x": 30, "y": 40, "properties": []},
		"max_size": {}, "fullscreen": false}
	var rule := {"min_width": 800.0, "max_width": null, "min_height": null, "max_height": null,
		"offset_override": {"x": 35}, "size_override": {"y": 60}}
	var spec := UiSpec.document("native://smoke", [
		UiSpec.panel("card", {"theme_token": "panel.card", "padding": [8, 12, 8, 12]}, [
			UiSpec.row("header", {"justify": "space_between"}, [
				UiSpec.text("rich", {"text": "[url=hack]", "theme_token": "text.heading"}),
				UiSpec.slot_anchor("extension", {"min_size": Vector2(16, 16), "slots": ["injected"]}),
			]),
			UiSpec.slider("rate", {"min": 5.0, "max": 15.0, "step": 0.5, "value": 7.5}),
			UiSpec.progress_bar("progress", {"max": 200.0, "value": 90.0}),
			UiSpec.grid("tiles", {"columns": 2, "slot_size": Vector2(70, 28), "h_gap": 6.0, "max_rows": 2}),
			UiSpec.list("rows", {"item_template": UiSpec.button("inline", {"text": "Template"})}),
		]),
		UiSpec.slot_anchor("responsive", {"mode": absolute, "responsive_rules": [rule]}),
	], {"tile": UiSpec.row("tile", {"gap": 3.0}, [UiSpec.text("caption", {"text": "tile"})])})
	_expect(spec.coordinate_space == "flow_layout" and spec.roots.is_typed() and spec.roots.is_read_only(), "UiSpec emits the typed native document shape")
	_expect(runtime.open_spec(spec, cache), "UiRuntime mounts UiSpec with a shared asset cache")
	var view := runtime.view
	var bind_grid_row := func(row: Control, item: Dictionary) -> void: row.tooltip_text = item.id
	view.bind_grid("tiles", "tile", [{"id": "A"}, {"id": "B"}, {"id": "C"}], "id", bind_grid_row)
	var grid := view.get_control("tiles") as GridContainer
	var old_b := grid.get_child(1) as Control
	view.bind_grid("tiles", "tile", [{"id": "B"}, {"id": "D"}], "id", bind_grid_row)
	var grid_stats := view.list_controller("tiles").pool_stats()
	_expect(grid.columns == 2 and grid.get_theme_constant("h_separation") == 6 and old_b.custom_minimum_size == Vector2(70, 28),
		"grid renders its declared columns, slot size and horizontal gap")
	_expect(grid.get_child(0) == old_b and grid_stats.active == 2 and grid_stats.reused == 1, "grid reorder preserves retained rows and reuses removed rows")
	var writes := [0]
	var binder := func(row: Control, item: Dictionary) -> void:
		writes[0] += 1
		(row as Button).text = item.id
	view.bind_keyed_list("rows", "inline", [{"id": "A", "_ver": 1}, {"id": "B", "_ver": 1}], "id", binder)
	view.bind_keyed_list("rows", "inline", [{"id": "B", "_ver": 1}, {"id": "A", "_ver": 1}], "id", binder)
	_expect(writes[0] == 2, "reorder skips row binder writes for equal fingerprints")
	view.bind_keyed_list("rows", "inline", [{"id": "B", "_ver": 2}], "id", binder)
	_expect(writes[0] == 3 and view.list_controller("rows").pool_stats().pooled == 1, "changed fingerprints perform one write and a detached row enters the pool")
	var overlap := HBoxContainer.new()
	overlap.set_meta("eu4_name", "stack")
	overlap.add_theme_constant_override("separation", -8)
	runtime.add_child(overlap)
	view.bind_overlapping("stack", [{"id": "A"}, {"id": "B"}], func(row: Control, _item: Dictionary) -> void:
		row.custom_minimum_size = Vector2(32, 32))
	var first_icon := overlap.get_child(0) as TextureRect
	var second_icon := overlap.get_child(1) as TextureRect
	first_icon.mouse_entered.emit()
	_expect(first_icon.z_index > second_icon.z_index and overlap.get_theme_constant("separation") < 0, "overlap keeps negative spacing and raises the hovered icon")
	first_icon.mouse_exited.emit()
	_expect(first_icon.z_index == second_icon.z_index, "leaving an overlapping icon restores its drawing order")
	view.bind_overlapping("stack", [{"id": "B"}, {"id": "C"}], Callable())
	_expect(overlap.get_child(0) == second_icon and overlap.get_child(1) == first_icon, "overlap shares keyed retention and the row pool")
	var rate := view.get_control("rate") as HSlider
	var progress := view.get_control("progress") as ProgressBar
	_expect(rate.min_value == 5.0 and rate.max_value == 15.0 and rate.step == 0.5 and rate.value == 7.5, "slider reads the native range fields")
	_expect(progress.value == 90.0 and progress.max_value == 200.0, "progress bar reads the native range fields")
	var rich := view.get_control("rich") as RichTextLabel
	_expect(rich.get_parsed_text() == "[url=hack]" and UiRichText.escape_bbcode("[url=hack]") == "[lb]url=hack]",
		"BBCode-like text is shown literally")
	_expect(rich.get_theme_font_size("normal_font_size") == 22 and view.get_control("card").get_theme_stylebox("panel") is StyleBoxFlat,
		"built-in heading and panel theme tokens style the native controls")
	var mark := bridge.localisation_source("TOPBAR_TITLE")
	view.set_rich_text("rich", mark + "\n" + bridge.localisation_source("PROVINCE_HEADING"))
	var painted: Array = rich.get_meta("ui_rich_segments")
	_expect(rich.get_parsed_text() == "国家概况\n省份" and painted[0].kind == "push_color" and painted[-1].kind == "pop_color",
		"composed localised lines render their colors without printing formatting tags")
	var icon := {"kind": "icon", "sprite": "GFX_augustus_coin", "frame": 1, "height_px": 20}
	var segments: Array = bridge.compile_rich_text("[url=hack]")
	segments.append(icon)
	segments.append({"kind": "concept", "target_id": "finance", "label": "Budget"})
	view.set_rich_text("rich", segments)
	var frame := cache.inline_icon("GFX_augustus_coin")
	_expect(frame != null and frame == cache.inline_icon("GFX_augustus_coin"), "inline sprite lookups reuse the same AtlasTexture including one-frame sprites")
	_expect(rich.get_parsed_text().contains("Budget") and rich.mouse_filter == Control.MOUSE_FILTER_IGNORE, "concept markup is inert readable text")
	view.set_rich_text("rich", [icon])
	await process_frame
	_expect(rich.get_content_width() > 0, "add_image lays out the inline sprite without surrounding text")
	view.set_tooltip_ref("rich", "finance", {"country": "FRA"})
	var slots := view.inspect_slots()
	_expect(slots.injected.name == "extension" and slots.rich.tooltip_ref.scope_args.country == "FRA", "slot inspection includes explicit names and tooltip arguments")
	slots.rich.tooltip_ref.scope_args.country = "ENG"
	var tree := runtime.inspect_tree_snapshot()
	_expect(tree.source_file == "native://smoke" and tree.slots.rich.tooltip_ref.scope_args.country == "FRA" and tree.tree.children.size() == 3,
		"tree inspection reports the mounted controls without exposing mutable metadata")
	var responsive := view.get_control("responsive")
	runtime.fit_window(Vector2(900, 600), 1.0)
	_expect(responsive.position == Vector2(35, 20) and responsive.size == Vector2(30, 60), "fit_window applies matching per-axis IR overrides")
	runtime.fit_window(Vector2(700, 600), 1.0)
	_expect(responsive.position == Vector2(10, 20) and responsive.size == Vector2(30, 40), "fit_window restores the original geometry outside the rule")
	await process_frame
	var header := view.get_control("header")
	_expect(is_equal_approx(header.position.x, 12.0) and view.get_control("extension").position.x > rich.position.x,
		"flex lays out padded children along the row (header x=%s)" % header.position.x)
	runtime.free()
	_expect(Node.get_orphan_node_ids().size() == orphan_count, "runtime frees detached templates and pooled rows")


class ReactiveBackend extends RefCounted:
	var subscriptions: Dictionary = {}
	var tooltip_requests := 0
	var amount := "5.00"

	func subscribe_slice(id: String, scope: String, slice: String, policy: String, query: Dictionary) -> bool:
		subscriptions[id] = {"scope": scope, "slice": slice, "policy": policy, "query": query, "active": true}
		return true

	func rebind_subscription(id: String, scope: String, query: Dictionary) -> bool:
		subscriptions[id].scope = scope
		subscriptions[id].query = query
		return true

	func set_subscription_active(id: String, active: bool) -> void:
		subscriptions[id].active = active

	func unsubscribe_slice(id: String) -> void:
		subscriptions.erase(id)

	func get_tooltip(id: String, _args: Dictionary) -> Dictionary:
		tooltip_requests += 1
		return {"text": "%s: %s" % [id, amount], "subscribe_scope": "country:AAA" if id == "finance.treasury" else null}


func _check_data_context() -> void:
	var backend := ReactiveBackend.new()
	var context := UiDataContext.new(backend)
	var province := context.create_child("selection")
	var row := province.create_child("row")
	var seen: Array = []
	var watcher := row.watch("province.core.name", func(value: Variant) -> void: seen.append(value))
	context.apply_patch("clock", {"paused": true})
	_expect(row.resolve("clock.paused") == true, "data context resolves across multiple parents")
	_expect(row.resolve("unknown.path", "fallback") == "fallback", "missing fields use the requested default")
	var id := province.subscribe("province.core", "province:1", "throttled", {"start": 3})
	_expect(not id.is_empty() and backend.subscriptions[id].query.start == 3, "context passes the policy and query to its backend")
	context.route_patches({id: {"name": "Paris", "data": {"value": 7}}, "unmatched": {"name": "other"}})
	_expect(seen == ["Paris"] and row.resolve("province.core.data.value") == 7, "patch routing resolves dotted slices and nested fields")
	seen.clear()
	_expect(province.apply_patch("province.core", {"name": "Paris", "data": {"value": 7}}) == 0 and seen.is_empty(),
		"equal repeated fields, including dictionaries, trigger zero callbacks")
	province.rebind_entity("province.core", "province:2")
	_expect(backend.subscriptions.size() == 1 and backend.subscriptions[id].scope == "province:2", "rebind retains the existing subscription")
	_expect(province.apply_patch("province.core", {"name": "London"}) == 1 and seen == ["London"], "rebind keeps existing child watchers live")
	row.apply_patch("province.core", {"name": "Local"})
	seen.clear()
	province.apply_patch("province.core", {"name": "Rome"})
	_expect(row.resolve("province.core.name") == "Local" and seen.is_empty(), "local values shadow inherited notifications")
	var snapshot := province.debug_snapshot()
	snapshot.values["province.core"].data.value = 99
	_expect(province.resolve("province.core.data.value") == 7 and snapshot.scope == "selection", "context inspection is a detached copy")
	row.unwatch(watcher)
	row.apply_patch("province.core", {"name": "Row"})
	_expect(seen.is_empty(), "unwatch detaches the named watcher")
	var row_id := row.subscribe("finances", "country:AAA")
	province.set_active(false)
	_expect(not backend.subscriptions[id].active and not backend.subscriptions[row_id].active,
		"inactivity propagates through registered child scopes")
	row.set_active(false)
	province.set_active(true)
	_expect(backend.subscriptions[id].active and not backend.subscriptions[row_id].active, "a locally hidden child stays asleep")
	context.dispose()
	_expect(backend.subscriptions.is_empty() and not row.debug_snapshot().active, "disposing a parent recursively unsubscribes")


func _check_binding_sheet() -> void:
	var orphan_count := Node.get_orphan_node_ids().size()
	var backend := ReactiveBackend.new()
	var context := UiDataContext.new(backend)
	var runtime := UiRuntime.new()
	root.add_child(runtime)
	var nodes: Array[Dictionary] = []
	for name: String in ["not", "eq", "ne", "gt", "lt", "in", "money", "signed", "percent", "ratio", "integer", "raw", "bad", "predicate", "styled", "predicate_mapping", "truth_mapping"]:
		nodes.append(UiSpec.text(name))
	nodes.append_array([UiSpec.text("rich", {"rich_text": true}), UiSpec.button("buy"),
		UiSpec.checkbox("flag"), UiSpec.icon("sprite"),
		UiSpec.slider("scale", {"extensions": [{"key": "step", "value": 0.0}]}),
		UiSpec.slider("maintenance", {"extensions": [{"key": "max", "value": 1000}, {"key": "step", "value": 0.0}]}),
		UiSpec.slider("rounded", {"extensions": [{"key": "step", "value": 0.0}]}),
		UiSpec.grid("grid", {"columns": 2}), UiSpec.list("list")])
	_expect(runtime.open_spec(UiSpec.document("native://reactive", nodes)), "reactive bindings mount on the existing UI runtime")
	var sprite := runtime.view.get_control("sprite") as TextureRect
	var atlas := ImageTexture.create_from_image(Image.create_empty(16, 8, false, Image.FORMAT_RGBA8))
	sprite.set_meta("eu4_sprite_sheet", atlas)
	sprite.set_meta("eu4_sprite_frames", 2)
	context.apply_patch("data", {"value": "-2.25", "fraction": 0.125, "current": 2, "total": 8, "enabled": true,
		"rows": [{"id": 1}, {"id": 2}], "tag": "AAA", "key": 4})
	var calls: Array = []
	var feedback := UiFeedbackBus.new()
	var observed: Array = []
	var consumer := feedback.register_consumer("buy", func(code: String, message: String) -> void: observed.append([code, message]))
	feedback.feedback_emitted.connect(func(channel: String, code: String, _message: String) -> void: observed.append([channel, code]))
	feedback.register_consumer("", func(code: String, _message: String) -> void: observed.append(code))
	var dispatch := func(command: String, args: Dictionary) -> Dictionary:
		calls.append([command, args])
		return {"ok": command != "buy", "code": "cannot_buy", "message": "Unavailable"}
	var sheet := {"BINDINGS": {
		"not": {"visible": {"not": "data.enabled"}},
		"eq": {"visible": {"path": "data.tag", "predicate": "eq", "operand": "AAA"}},
		"ne": {"visible": {"path": "data.tag", "predicate": "ne", "operand": "BBB"}},
		"gt": {"visible": {"path": "data.current", "predicate": "gt", "operand": 1}},
		"lt": {"visible": {"path": "data.current", "predicate": "lt", "operand_path": "data.total"}},
		"in": {"visible": {"path": "data.tag", "predicate": "in", "operand": ["AAA", "BBB"]}},
		"money": {"text": {"path": "data.value", "fmt": "money"}},
		"signed": {"text": {"path": "data.current", "fmt": "signed_money"}},
		"percent": {"text": {"path": "data.fraction", "fmt": "percent_1"}},
		"ratio": {"text": {"fmt": "ratio", "args": ["data.current", "data.total"]}},
		"integer": {"text": {"path": "data.value", "fmt": "int"}},
		"raw": {"text": "data.tag"},
		"bad": {"text": {"path": "data.value", "fmt": "unlisted"}},
		"predicate": {"visible": {"path": "data.enabled", "predicate": "unlisted"}},
		"missing": {"text": "data.tag"},
		"sprite": {"sprite_frame": {"frame_if": "data.enabled", "true": 2, "false": 1}},
		"styled": {"color_token": {"if_true": "data.enabled", "true": "positive", "false": "debt"}},
		"predicate_mapping": {"color_token": {"path": "data.value", "predicate": "lt", "operand": 0,
			"true": "debt", "false": "positive"}},
		"truth_mapping": {"text": {"path": "data.enabled", "if_true": "Enabled", "if_false": "Disabled"}},
		"buy_alias": {"aliases": ["old_buy", "buy"], "button_text": "data.tag", "tooltip_ref": {"id": "concept:loan"}},
		"scale": {"range_value": "data.fraction"}, "list": {"list_items": "data.rows"}, "grid": {"grid_items": "data.rows"},
		"rich": {"rich_text": {"value": [{"kind": "plain", "text": "Rich [literal]"}]}},
	}, "ACTIONS": {
		"buy_alias": {"aliases": ["buy"], "trigger": "click", "command": "buy",
			"args": {"country": "@data.tag", "mode": "loan", "id": {"path": "data.key"}},
			"disabled": {"not": "data.enabled"}, "feedback_channel": "buy"},
		"flag": {"on_toggle": {"command": "toggle", "arg_key": "enabled"}},
		"scale": {"on_commit": {"command": "set_scale", "arg_key": "ratio"}},
		"maintenance": {"on_commit": {"command": "set_army_maintenance", "arg_key": "ratio_permille", "arg_type": "int"}},
		"rounded": {"on_commit": {"command": "set_rounded", "arg_key": "value"}},
	}}
	var handle := runtime.bind_sheet(sheet, context, dispatch, feedback)
	var view := runtime.view
	var predicates := {"not": false, "eq": true, "ne": true, "gt": true, "lt": true, "in": true}
	for name: String in predicates:
		_expect(view.get_control(name).visible == predicates[name], "binding evaluates the %s predicate" % name)
	var formats := {"money": "-2.25", "signed": "+2.00", "percent": "12.5%", "ratio": "2 / 8", "integer": "-2", "raw": "AAA"}
	for name: String in formats:
		_expect((view.get_control(name) as RichTextLabel).get_parsed_text() == formats[name], "binding applies the %s formatter" % name)
	_expect(runtime.missing_controls() == PackedStringArray(["missing"]) and runtime.skipped_bindings().size() == 2,
		"missing controls and unlisted transforms only record diagnostics")
	_expect((sprite.texture as AtlasTexture).region == Rect2(8, 0, 8, 8), "sprite_frame selects the one-based atlas frame")
	_expect(view.get_control("styled").self_modulate == UiSpec.THEME_TOKENS.positive.color, "color tokens use the native theme catalog")
	var mapped_color := view.get_control("predicate_mapping")
	var mapped_text := view.get_control("truth_mapping") as RichTextLabel
	_expect(mapped_color.self_modulate == UiSpec.THEME_TOKENS.debt.color,
		"explicit predicates keep their path and operand when true/false map to color tokens")
	_expect(mapped_text.get_parsed_text() == "Enabled", "a path selects if_true without a predicate")
	_expect(view.inspect_slots().buy.tooltip_ref.tooltip_id == "concept:loan", "sheet sets lazy tooltip reference metadata")
	_expect((view.get_control("rich") as RichTextLabel).get_parsed_text() == "Rich [literal]", "rich binding consumes structured segments as literal text")
	_expect(view.list_controller("list").pool_stats().active == 2 and view.list_controller("grid").pool_stats().active == 2,
		"list and grid targets share the keyed row controller")
	var buy := view.get_control("buy") as Button
	var flag := view.get_control("flag") as BaseButton
	var slider := view.get_control("scale") as Slider
	_expect(buy.text == "AAA" and not buy.disabled and is_equal_approx(slider.value, 0.125), "button and range bindings apply before actions dispatch")
	flag.toggled.emit(true)
	slider.drag_ended.emit(false)
	slider.drag_started.emit()
	slider.value = 0.25
	_expect(calls.size() == 1, "dragging a range updates its value without dispatching until commit")
	slider.drag_ended.emit(true)
	slider.value = 0.5
	_expect(calls == [["toggle", {"enabled": true}], ["set_scale", {"ratio": 0.25}], ["set_scale", {"ratio": 0.5}]] and observed.is_empty(),
		"toggle and commit carry signal values, and a successful result emits no feedback")
	var maintenance := view.get_control("maintenance") as Slider
	maintenance.drag_started.emit()
	maintenance.value = 749.6
	maintenance.drag_ended.emit(true)
	var maintenance_value: Variant = calls.back()[1].ratio_permille
	_expect(calls.back()[0] == "set_army_maintenance" and typeof(maintenance_value) == TYPE_INT and maintenance_value == 750,
		"an int action commits maintenance as rounded permille in the Rust command's INT type")
	var rounded := view.get_control("rounded") as Slider
	rounded.rounded = true
	rounded.value = 4.6
	var rounded_value: Variant = calls.back()[1].value
	_expect(calls.back()[0] == "set_rounded" and typeof(rounded_value) == TYPE_INT and rounded_value == 5,
		"a rounded slider emits an INT payload for changes outside a drag")
	context.apply_patch("data", {"tag": "BBB", "key": 12, "total": 1, "value": "1.50"})
	_expect(mapped_color.self_modulate == UiSpec.THEME_TOKENS.positive.color,
		"the mapped predicate selects the false branch when the amount turns positive")
	buy.pressed.emit()
	_expect(calls.back() == ["buy", {"country": "BBB", "mode": "loan", "id": 12}] and buy.text == "BBB",
		"click resolves dynamic paths at dispatch time and preserves static arguments")
	_expect(not view.get_control("eq").visible and not view.get_control("ne").visible and not view.get_control("lt").visible,
		"predicate bindings refresh when either operand changes")
	_expect(observed == [["cannot_buy", "Unavailable"], ["buy", "cannot_buy"]], "command failure reaches the named consumer and public signal")
	feedback.unregister_consumer("buy", consumer)
	feedback.report_command_result("buy", {"ok": false, "code": "fallback"})
	_expect(observed.slice(-2) == ["fallback", ["buy", "fallback"]], "unregistered channels use the default consumer")
	context.apply_patch("data", {"enabled": false})
	_expect(buy.disabled and view.get_control("not").visible, "disabled and visible bindings respond to changes")
	_expect(mapped_text.get_parsed_text() == "Disabled", "a path selects if_false when its value becomes false")
	_expect((sprite.texture as AtlasTexture).region.position.x == 0.0, "frame_if switches the existing atlas-backed control")
	handle.unbind()
	var count := calls.size()
	buy.pressed.emit()
	context.apply_patch("data", {"tag": "CCC"})
	_expect(calls.size() == count and buy.text == "BBB", "unbinding disconnects actions and field watchers")
	runtime.bind_sheet(sheet, context, dispatch, feedback)
	runtime.bind_sheet(sheet, context, dispatch, feedback)
	buy.pressed.emit()
	_expect(calls.size() == count + 1 and buy.text == "CCC", "replacing a live sheet connects each action once")
	# A successful repayment can recycle its row before the duplicate command is rejected.
	var delayed := func(_command: String, _args: Dictionary) -> Dictionary:
		await release_command_reply
		return {"ok": false, "code": "loan_missing", "message": "Loan already repaid"}
	var pending := runtime.bind_sheet(sheet, context, delayed, feedback)
	observed.clear()
	buy.pressed.emit()
	pending.unbind()
	release_command_reply.emit()
	_expect(observed == ["loan_missing", ["buy", "loan_missing"]],
		"an unbound row still delivers its pending rejection once to the original feedback channel")
	runtime.free()
	_expect(Node.get_orphan_node_ids().size() == orphan_count, "reactive runtime frees its pooled rows and controls")


func _check_tooltips() -> void:
	var orphan_count := Node.get_orphan_node_ids().size()
	var original_size := root.size
	root.size = Vector2i(800, 600)
	var backend := ReactiveBackend.new()
	var context := UiDataContext.new(backend)
	var manager := UiTooltipManager.new(backend, context)
	root.add_child(manager)
	var source := Control.new()
	source.set_meta("eu4_name", "tip")
	source.position = Vector2(35, 35)
	source.size = Vector2(60, 60)
	root.add_child(source)
	var pointer := Vector2(42, 42)
	var motion := InputEventMouseMotion.new()
	motion.position = pointer
	manager._input(motion)
	var view := UiView.new(source, null, null, manager)
	view.set_tooltip_ref("tip", "finance.treasury", {"scope": "country:AAA"})
	source.mouse_entered.emit()
	var tip := manager.inspect()
	_expect(tip.get("tooltip_id") == "finance.treasury" and backend.tooltip_requests == 1,
		"hover opens the sole tooltip immediately")
	var sub_id: String = backend.subscriptions.keys()[0]
	backend.amount = "6.00"
	context.route_patches({sub_id: {"treasury": "6.00"}})
	_expect(backend.tooltip_requests == 2 and manager._label.get_parsed_text().contains("6.00"),
		"the open tooltip displays live values")
	await create_timer(0.8).timeout
	_expect(manager.get_child_count() == 1 and manager._card.get_child_count() == 1
		and manager._label.mouse_filter == Control.MOUSE_FILTER_IGNORE
		and manager.inspect().rect.position == pointer + Vector2(21, 24),
		"long hover keeps one pointer-transparent card and its lower-right offset")
	source.mouse_exited.emit()
	_expect(manager.inspect().is_empty() and backend.subscriptions.is_empty(), "leaving closes the tooltip immediately")
	var bounds := root.get_visible_rect()
	for point: Vector2 in [Vector2(80, 580), Vector2(780, 40), Vector2(780, 580)]:
		var rect := UiTooltipManager.placement_rect(bounds, point, Vector2(250, 80), {}, true)
		_expect(bounds.encloses(rect) and not rect.has_point(point), "tooltip stays inside the window and clear of the cursor at %s" % point)
	manager.free()
	source.free()
	context.dispose()
	root.size = original_size
	_expect(Node.get_orphan_node_ids().size() == orphan_count, "manager disposal frees the tooltip")


func _check_reactive_session() -> void:
	var game := root.get_node("GameSession")
	var backend: AugustusSession = game.session
	var context: UiDataContext = game.ui_root_context.create_child("clock_panel")
	var runtime := UiRuntime.new()
	root.add_child(runtime)
	runtime.attach_context(context)
	var active_before: int = backend.ui_bridge_stats().active_subscriptions
	var inactive_before: int = backend.ui_bridge_stats().inactive_subscriptions
	var id := context.subscribe("clock", "root")
	_expect(not id.is_empty() and backend.ui_bridge_stats().active_subscriptions == active_before + 1,
		"runtime attaches a real AugustusSession clock subscription")
	await process_frame
	await process_frame
	var clock: Dictionary = context.resolve("clock", {})
	_expect(clock.has("speed") and clock.has("date"), "GameSession pumps the Rust patch batch into the owning scope")
	runtime.hide()
	context.apply_patch("clock", {"speed": -1})
	var changes: Array = []
	context.watch("clock.speed", func(value: Variant) -> void: changes.append(value))
	_expect(backend.ui_bridge_stats().inactive_subscriptions == inactive_before + 1 and not context.debug_snapshot().active,
		"hiding UiRuntime puts the real FFI subscription to sleep")
	var projections: int = backend.ui_bridge_stats().total_projections
	var original_speed: int = clock.speed
	var revision := backend.get_world_revision()
	backend.return_to_opening()
	_expect(backend.get_world_revision() > revision, "the real bridge advances revision on scenario reset")
	await process_frame
	await process_frame
	_expect(backend.ui_bridge_stats().total_projections == projections and changes.is_empty(), "hidden subscribers project zero slices after a world revision change")
	runtime.show()
	await process_frame
	await process_frame
	_expect(changes == [original_speed] and context.resolve("clock.speed") == original_speed, "the next frame resynchronizes a woken subscription")
	_expect(backend.ui_bridge_stats().total_projections == projections + 1, "waking projects the clock once and then stays idle")
	root.remove_child(runtime)
	_expect(backend.ui_bridge_stats().active_subscriptions == active_before and context.debug_snapshot().subscriptions.is_empty(),
		"tree exit unsubscribes immediately even when the runtime is retained")
	runtime.free()
	_expect(backend.get_tooltip("concept:loan", {}).is_empty(), "the bridge no longer exposes nested concepts")


func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures.append(message)
