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
	await _check_declarative_runtime()
	await _check_binder_fallbacks()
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


func _check_declarative_runtime() -> void:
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

	view.set_text("text_manpower", "100")
	view.set_visible("text_manpower", true)
	view.set_disabled("play_button", false)
	view.set_sprite_frame("icon_gold", 2)
	view.bind_button("play_button", func() -> void: pass)
	view.bind_checkbox("checkbox", func(_pressed: bool) -> void: pass)
	view.bind_list("bookmarks_list", "bookmark_entry", [{"name": "1444"}], func(_row: Control, _item: Dictionary) -> void: pass)
	view.root = fixture
	view.bind_list("bookmarks_list", "external_entry", [{"name": "1453"}], func(row: Control, _item: Dictionary) -> void:
		_expect(row is Button and row.text == detached_template.text, "UiView binds list rows from runtime templates")
	)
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


func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures.append(message)
