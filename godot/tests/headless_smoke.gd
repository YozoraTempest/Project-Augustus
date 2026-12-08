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
	await _check_binder_fallbacks()
	await _check_economy_binder()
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
	_expect(not is_instance_valid(row_a), "keyed refresh frees removed rows")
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
	_expect(host.get_child_count() == 1 and host.get_child(0) == old_first and not is_instance_valid(old_second), "loan refresh removes only the repaid row")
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


func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures.append(message)
