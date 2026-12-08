# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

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
	_check_dispatch_contract()
	_check_runtime_cache()
	_expect(await _check_declarative_runtime() == true, "declarative runtime assertions ran to completion")
	await _check_native_ui()
	await _check_virtual_ui()
	_check_data_context()
	_check_binding_sheet()
	await _check_tooltips()
	await _check_reactive_session()
	await _check_binder_fallbacks()
	await _check_economy_binder()
	_expect(await preload("res://tests/debug_attached_smoke.gd").run(self, _expect) == true, "attached debug assertions ran to completion")
	if _failures.is_empty():
		print("[HEADLESS_SMOKE] PASS")
		quit(0)
		return
	print("[HEADLESS_SMOKE] FAIL (%d)" % _failures.size())
	for failure in _failures:
		print("[HEADLESS_SMOKE] %s" % failure)
	quit(1)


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
		"economy_view_binder": "EconomyViewBinder",
		"speed_controls_binder": "TopbarBinder/SpeedControlsBinder",
		"province_view_binder": "InfoPanel/Tabs/省份/Content/ProvinceViewBinder",
		"province_info_panel": "InfoPanel",
		"military_overview": "MilitaryOverview",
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
		"economy_view_binder": ["setup", "toggle"],
		"speed_controls_binder": ["setup"],
		"province_view_binder": ["setup", "show_info"],
		"province_info_panel": ["setup_ui", "show_info"],
		"military_overview": ["refresh"],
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
	var from_autoload: Dictionary = game_session.dispatch_command("move_army")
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


func _check_binder_fallbacks() -> void:
	var packed := load("res://scenes/game/game.tscn") as PackedScene
	if packed == null:
		return
	var game := packed.instantiate()
	if game == null:
		return
	root.add_child(game)
	var topbar := game.get_node_or_null("TopbarBinder")
	var speed := game.get_node_or_null("TopbarBinder/SpeedControlsBinder")
	var province := game.get_node_or_null("InfoPanel/Tabs/省份/Content/ProvinceViewBinder")
	_expect(topbar != null, "topbar binder node is available")
	_expect(speed != null, "speed controls binder node is available")
	_expect(province != null, "province binder node is available")
	if topbar != null and topbar.has_method("setup"):
		topbar.setup("")
		_expect(topbar.get_child_count() > 0, "topbar binder creates fallback without EU4 directory")
	if speed != null and speed.has_method("setup"):
		speed.setup(null, null)
		_expect(speed.get_child_count() > 0, "speed controls binder creates fallback without EU4 directory")
	if province != null and province.has_method("setup"):
		province.setup("")
		province.show_info({})
		_expect(province.get_child_count() > 0, "province binder creates fallback without EU4 directory")
	game.free()
	await process_frame


func _check_economy_binder() -> void:
	var economy_script: GDScript = load("res://scenes/game/binders/economy_view_binder.gd")
	var binder: Variant = economy_script.new()
	root.add_child(binder)
	binder.setup("")
	_expect(binder.runtime == null and binder.view.has_control("maintenance_slider"), "economy opens its interactive native UI without an EU4 directory")
	var loans := binder.view.get_control("loans_list") as ScrollContainer
	var host := loans.get_node("Items")
	var first := {"id": 1, "principal": "20.000", "interest_rate_text": "4%", "due_date": "1449.11.11", "can_repay": true}
	var second := {"id": 2, "principal": "30.000", "interest_rate_text": "4%", "due_date": "1450.11.11", "can_repay": false}
	binder._render({"loans": [first, second], "army_maintenance_permille": 750})
	var old_first := host.get_child(0) as Control
	var old_second := host.get_child(1) as Control
	var repay := binder.view.get_control_in(old_first, "repay") as Button
	_expect(not repay.disabled and repay.pressed.get_connections().size() == 1, "new loan row binds its repayment action")
	first.can_repay = false
	binder._render({"loans": [second, first], "army_maintenance_permille": 720})
	_expect(host.get_child(0) == old_second and host.get_child(1) == old_first and repay.disabled, "loan rows follow their keys and refresh action eligibility")
	_expect(repay.pressed.get_connections().size() == 1, "loan refresh does not duplicate callbacks")
	var slider := binder.view.get_control("maintenance_slider") as Range
	_expect(is_equal_approx(slider.value, 720.0), "loan refresh also displays the maintenance ratio from Rust")
	binder._render({"loans": [first]})
	await process_frame
	_expect(host.get_child_count() == 1 and host.get_child(0) == old_first and old_second.get_parent() == null, "loan refresh removes only the repaid row")
	var third := first.duplicate()
	third.id = 3
	binder._render({"loans": [first, third]})
	var reused_button := binder.view.get_control_in(old_second, "repay") as Button
	_expect(host.get_child(1) == old_second and reused_button.pressed.get_connections().size() == 1,
		"reused loan rows retain exactly the new repayment callback")
	binder.free()
	var original_directory := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
	if not original_directory.is_empty():
		var original: Variant = economy_script.new()
		root.add_child(original)
		original.setup(original_directory)
		_expect(original.runtime != null, "original EU4 economy window binds directly")
		if original.runtime != null:
			original._render({"loans": [first], "army_maintenance_permille": 620})
			var original_view: UiView = original.view
			var original_slider := original_view.get_control("slider") as HSlider
			_expect(original_slider != null and is_equal_approx(original_slider.value, 620.0), "original EU4 army slider stays horizontal and displays the snapshot")
			var loan_row := original_view.get_control("loans_list").get_node("Items").get_child(0) as Control
			_expect(original_view.get_control_in(loan_row, "pay_button") is BaseButton, "original EU4 loan template exposes its repayment button")
		original.free()
	var mod_binder: Variant = economy_script.new()
	root.add_child(mod_binder)
	mod_binder.setup(ProjectSettings.globalize_path("res://tests/fixtures/economy_missing_control"))
	_expect(mod_binder.runtime == null and mod_binder.view.get_control("loans_list") is ScrollContainer, "economy switches to the complete native UI when the Mod omits the repayment button")
	_expect(mod_binder.view.diagnostics.missing_controls().count("pay_button") == 1, "the missing Mod control is recorded once")
	mod_binder.free()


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
	var icon := {"kind": "icon", "sprite": "GFX_augustus_coin", "frame": 1, "height_px": 20}
	var segments: Array = bridge.compile_rich_text("[url=hack]")
	segments.append(icon)
	segments.append({"kind": "concept", "target_id": "finance", "label": "Budget"})
	view.set_rich_text("rich", segments)
	var frame := cache.inline_icon("GFX_augustus_coin")
	_expect(frame != null and frame == cache.inline_icon("GFX_augustus_coin"), "inline sprite lookups reuse the same AtlasTexture including one-frame sprites")
	_expect(rich.get_parsed_text().contains("Budget") and rich.mouse_filter == Control.MOUSE_FILTER_PASS
		and rich.get_meta("ui_concepts") == PackedStringArray(["finance"]), "concept links expose the hover channel with readable labels")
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


func _check_virtual_ui() -> void:
	var orphan_count := Node.get_orphan_node_ids().size()
	var runtime := UiRuntime.new()
	root.add_child(runtime)
	var document := UiSpec.document("native://ledger", [UiSpec.list("ledger", {"min_size": Vector2(300, 560)}),
		UiSpec.text("plain", {"text": "[url=hack]"})],
		{"line": UiSpec.button("line", {"text": "row"})})
	_expect(runtime.open_spec(document), "virtual list mounts from the native specification")
	runtime.fit_window(Vector2(300, 560), 1.0)
	var view := runtime.view
	var plain := view.get_control("plain") as RichTextLabel
	_expect(plain.get_parsed_text() == "[url=hack]" and plain.text == "[lb]url=hack]",
		"without the asset bridge RichTextLabel uses the escaped plain-text path")
	plain.hide()
	var scroll := view.get_control("ledger") as ScrollContainer
	var requests: Array[Vector2i] = []
	var swap_first_visible := [false]
	var fetch := func(start: int, count: int) -> Array:
		requests.append(Vector2i(start, count))
		var items: Array = []
		for index in range(start, start + count):
			var id := index
			if swap_first_visible[0] and index in [3980, 3981]:
				id = 7961 - index
			items.append({"id": id, "_ver": 0})
		return items
	var bind := func(row: Control, item: Dictionary, index: int) -> void:
		(row as Button).text = "%d:%d" % [index, item.id]
	view.bind_virtual_list("ledger", "line", 4000, 28.0, fetch, bind)
	await process_frame
	await process_frame
	var controller := view.list_controller("ledger")
	var host := scroll.get_node("Items") as VBoxContainer
	_expect(controller.pool_stats().active <= 35 and host.get_child_count() == controller.pool_stats().active + 2,
		"4000-row list mounts only its window plus two spacer controls")
	_expect(host.get_child(0).name == "TopSpacer" and host.get_child(-1).name == "BottomSpacer", "virtual spacers surround the rendered rows")
	for index in [2000, 3980]:
		scroll.scroll_vertical = index * 28
		await process_frame
		_expect(controller.first_visible_index() == index and requests.back().x == index - 3, "virtual scrolling to %d fetches from the correct overscan boundary" % index)
		_expect((host.get_child(4) as Button).text == "%d:%d" % [index, index], "virtual scrolling to %d rebinds the first visible row" % index)
		_expect(controller.pool_stats().active <= 35 and controller.pool_stats().total_created <= 35,
			"virtual scrolling to %d stays within the physical row budget" % index)
	var old_first_visible := host.get_child(4) as Button
	swap_first_visible[0] = true
	view.bind_virtual_list("ledger", "line", 4000, 28.0, fetch, bind)
	_expect(host.get_child(5) == old_first_visible and old_first_visible.text == "3981:3980",
		"reordered virtual data preserves the keyed row and rebinds its changed index")
	_expect(controller.pool_stats().reused > 0, "virtual list reuses rows across disjoint windows")
	runtime.free()
	_expect(Node.get_orphan_node_ids().size() == orphan_count, "destroying the virtual list frees its pool and templates")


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
		return {"id": id, "title": [{"kind": "plain", "text": id}],
			"subtitle": [{"kind": "plain", "text": amount}], "lockable": id != "short",
			"subscribe_scope": "country:AAA" if id == "finance.treasury" else null,
			"blocks": [{"kind": "paragraph", "segments": [{"kind": "concept", "label": "Loan", "target_id": "concept:loan"}]},
				{"kind": "divider"}, {"kind": "breakdown_table", "title": "Budget", "rows": [
					{"source_label": "Tax", "delta_text": "+3", "polarity": "positive"},
					{"source_label": "Interest", "delta_text": "-1", "polarity": "negative"}]},
				{"kind": "action_hint", "segments": [{"kind": "plain", "text": "Check the ledger"}]}]}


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
	runtime.free()
	_expect(Node.get_orphan_node_ids().size() == orphan_count, "reactive runtime frees its pooled rows and controls")


func _check_tooltips() -> void:
	var orphan_count := Node.get_orphan_node_ids().size()
	var backend := ReactiveBackend.new()
	var context := UiDataContext.new(backend)
	var manager := UiTooltipManager.new(backend, context)
	root.add_child(manager)
	manager.set_process(false)
	var source := Control.new()
	source.set_meta("eu4_name", "tip")
	source.position = Vector2(35, 35)
	source.size = Vector2(60, 60)
	root.add_child(source)
	var view := UiView.new(source, null, null, manager)
	view.set_tooltip_ref("tip", "finance.treasury", {"scope": "country:AAA"})
	var pointer := Vector2(42, 42)
	source.mouse_entered.emit()
	manager.step_clock_ms(219, pointer)
	_expect(manager.stack_depth() == 0 and backend.tooltip_requests == 0, "hover does not resolve the document before 220 ms")
	manager.step_clock_ms(1, pointer)
	_expect(manager.stack_depth() == 1 and not manager.is_top_locked() and manager.layer == 100, "220 ms opens an unlocked tooltip above the view")
	var layer := manager.stack_snapshot()[0]
	_expect(layer.tooltip_id == "finance.treasury" and layer.depth == 0 and layer.rect is Rect2, "stack inspection includes identity, depth, state and rectangle")
	layer.locked = true
	_expect(not manager.is_top_locked(), "stack snapshots leave real lock state unchanged")
	manager.step_clock_ms(599, pointer)
	_expect(not manager.is_top_locked(), "lock waits 600 ms after opening")
	manager.step_clock_ms(1, pointer)
	_expect(manager.is_top_locked() and backend.subscriptions.size() == 1, "auto-lock starts one lightweight live subscription")
	var sub_id: String = backend.subscriptions.keys()[0]
	var requests := backend.tooltip_requests
	backend.amount = "6.00"
	context.route_patches({sub_id: {"treasury": "6.00"}})
	_expect(backend.tooltip_requests == requests + 1 and manager.is_top_locked(), "a live patch refreshes the locked document without reopening it")
	context.route_patches({sub_id: {"treasury": "6.00"}})
	_expect(backend.tooltip_requests == requests + 1, "unchanged tooltip fields do not requery its document")
	await process_frame
	var parent_card: Control = manager.get_child(0)
	var anchor := (manager.stack_snapshot()[0].rect as Rect2).position + Vector2(20, 20)
	var concept := _find_tooltip_concept(parent_card)
	_expect(concept != null, "tooltip paragraphs contain rich concept links")
	if concept != null:
		concept.meta_hover_started.emit({"tooltip_id": "concept:loan"})
		manager.step_clock_ms(220, anchor)
	_expect(manager.stack_depth() == 2 and manager.stack_snapshot()[1].tooltip_id == "concept:loan",
		"a locked card opens its nested concept from the rich-text hover signal")
	_expect(manager.lock_top(), "manual lock works before the automatic delay")
	manager.begin_hover(source, "concept.loan", {}, 2)
	manager.step_clock_ms(220, anchor)
	_expect(manager.stack_depth() == 2, "the same concept under its alternate ID cannot recur")
	manager.begin_hover(source, "third", {}, 2)
	manager.step_clock_ms(220, pointer)
	manager.lock_top()
	manager.begin_hover(source, "fourth", {}, 3)
	manager.step_clock_ms(220, pointer)
	manager.lock_top()
	manager.begin_hover(source, "fifth", {}, 4)
	manager.step_clock_ms(220, pointer)
	_expect(manager.stack_depth() == 4 and manager.stack_snapshot()[3].depth == 3, "the tooltip stack is capped at four cards")
	var retired_card := manager.get_child(manager.get_child_count() - 1) as Control
	var retired_concept := _find_tooltip_concept(retired_card)
	manager.step_clock_ms(179, Vector2(-100, -100))
	_expect(manager.stack_depth() == 4, "leaving the source and card keeps the stack during grace")
	manager.step_clock_ms(1, Vector2(-100, -100))
	_expect(manager.stack_depth() == 3, "180 ms outside closes only the highest layer")
	var active_layers := manager.stack_snapshot()
	requests = backend.tooltip_requests
	var stale_meta := {"tooltip_id": "stale"}
	retired_concept.meta_clicked.emit(stale_meta)
	_expect(manager.stack_snapshot() == active_layers and backend.tooltip_requests == requests,
		"a late click from a pooled card cannot replace active tooltips")
	# Simulate a refresh callback arriving after the card has returned to the pool.
	manager.call("_refresh", {}, retired_card)
	_expect(manager.stack_snapshot() == active_layers and backend.tooltip_requests == requests,
		"a late refresh from a pooled card leaves the active stack and backend alone")
	manager.begin_hover(source, "replacement", {}, 3)
	retired_concept.meta_hover_started.emit(stale_meta)
	manager.step_clock_ms(220, pointer)
	_expect(manager.stack_depth() == 4 and manager.stack_snapshot()[3].tooltip_id == "replacement",
		"a late hover from a pooled card cannot cancel a valid pending tooltip")
	manager.lock_top()
	manager.step_clock_ms(180, Vector2(-100, -100))
	manager.step_clock_ms(180, Vector2(-100, -100))
	_expect(manager.stack_depth() == 2, "each additional layer has its own grace interval")
	manager.step_clock_ms(360, Vector2(-100, -100))
	_expect(manager.stack_snapshot().is_empty() and backend.subscriptions.is_empty(), "closing all layers releases the live subscription")
	var bounds := UiTooltipManager.FALLBACK_VIEWPORT
	for corner: Vector2 in [Vector2(20, 20), Vector2(bounds.x - 20, 20),
			Vector2(20, bounds.y - 20), bounds - Vector2(20, 20)]:
		source.position = corner - Vector2(5, 5)
		source.size = Vector2(12, 12)
		manager.begin_hover(source, "short", {})
		manager.step_clock_ms(220, corner)
		var rect: Rect2 = manager.stack_snapshot()[0].rect
		var correct_side := (rect.end.x < corner.x if corner.x > bounds.x / 2 else rect.position.x > corner.x)
		correct_side = correct_side and (rect.end.y < corner.y if corner.y > bounds.y / 2 else rect.position.y > corner.y)
		_expect(Rect2(Vector2.ZERO, bounds).encloses(rect) and correct_side, "tooltip flips safely for corner %s" % corner)
		_expect(not manager.lock_top(), "short documents stay unlocked")
		manager.close_all()
	source.position = Vector2(35, 35)
	source.size = Vector2(60, 60)
	source.mouse_entered.emit()
	manager.step_clock_ms(220, pointer)
	var middle := InputEventMouseButton.new()
	middle.button_index = MOUSE_BUTTON_MIDDLE
	middle.pressed = true
	source.gui_input.emit(middle)
	_expect(manager.is_top_locked(), "UiView forwards the middle mouse button from its source")
	view.set_tooltip_ref("tip", "")
	_expect(manager.stack_depth() == 0 and backend.subscriptions.is_empty(), "clearing a tooltip reference closes its active card")
	manager.free()
	source.free()
	context.dispose()
	_expect(Node.get_orphan_node_ids().size() == orphan_count, "disposing the manager frees all pooled tooltip cards")


func _find_tooltip_concept(card: Control) -> RichTextLabel:
	for label: RichTextLabel in card.find_children("*", "RichTextLabel", true, false):
		if "concept:loan" in label.get_meta("ui_concepts"):
			return label
	return null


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
	var doc := backend.get_tooltip("concept:loan", {})
	_expect(not doc.is_empty() and doc.id == "concept:loan" and not doc.title.is_empty(), "the real bridge returns typed tooltip segments without a loaded scenario")


func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures.append(message)
