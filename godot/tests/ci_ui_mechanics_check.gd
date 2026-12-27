# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

const SOURCE := "interface/matchmaking.gui"
const SCALE := 0.75
const SCREEN := Vector2i(1440, 810)
const DEFAULT_INK := Color("123456")

var clicks := 0
var failed := false


func _initialize() -> void:
	call_deferred("_run")


func _run() -> void:
	var paths := OS.get_cmdline_user_args()
	var viewport := SubViewport.new()
	viewport.size = SCREEN
	root.add_child(viewport)
	# Load after autoload registration so UiRuntime can resolve GameSession.
	var ui: Control = load("res://ui/runtime/ui_runtime.gd").new()
	ui.responsive = true
	ui.repeated_templates = PackedStringArray(["choice_row"])
	viewport.add_child(ui)
	var assets := AugustusAssetBridge.new()
	var shared_cache := UiFontCache.new(assets)
	var loaded := assets.load_ui_document(paths[0], SOURCE)
	_check(loaded.ok and loaded.document.coordinate_space == "baseline_1080", "Wrong coordinate space")
	var original := _expected(40, 32)
	var moved := _expected(240, 32)
	var wider := _expected(240, 64)
	var extension := moved.end + Vector2(12, -6)
	for i in paths.size():
		var expected: Rect2 = [original, moved, wider][i]
		if not ui.open(paths[i], SOURCE, assets, shared_cache, "dialog"):
			_check(false, "Cannot open " + SOURCE)
			break
		ui.fit_window(SCREEN, SCALE)
		await process_frame
		var button := ui.find_named("action") as Button
		if button == null:
			_check(false, "Missing action button")
			break
		_check(button.get_global_rect().is_equal_approx(expected),
				"Expected %s, got %s" % [expected, button.get_global_rect()])
		var normal := button.get_theme_stylebox("normal") as StyleBoxTexture
		_check(not button.flat, "Flat button")
		_check(normal != null and normal.texture != null and normal.texture.get_size() == expected.size / SCALE,
				"Missing or wrong normal texture")
		button.pressed.connect(func(): clicks += 1)
		if i == 0:
			_check_fonts(ui.view)
			_click(viewport, original.get_center(), 1)
			await _check_list_row_hits(ui, viewport)
			_check_template_placement(ui, viewport)
		elif i == 1:
			_click(viewport, original.get_center(), 0)
			_click(viewport, moved.get_center(), 1)
			_click(viewport, extension, 0)
		else:
			_click(viewport, extension, 1)
			_click(viewport, wider.end + Vector2(3, -6), 0)
	await _check_scroll_cross_overhang(viewport)
	await _check_staged_rows(viewport)
	await _check_stock_list_hidden_bar(viewport)
	_check_covert_treaties(viewport)
	_check_map_modes(viewport)
	viewport.free()
	await process_frame
	if not failed:
		print("AUGUSTUS_CI_UI_MECHANICS_CHECK_OK")
	quit(1 if failed else 0)


func _check_list_row_hits(ui: Control, viewport: SubViewport) -> void:
	for slot in ["compact", "spaced"]:
		var first: Control = ui.view.mount_template("choice_row", slot)
		var second: Control = ui.view.mount_template("choice_row", slot)
		await process_frame
		var button: Button = ui.view.get_control_in(first, "choose")
		_check(ui.top_level_template("choice_row").has_meta("ui_row_scene"), "Choice rows should share one compiled scene")
		var other: Button = ui.view.get_control_in(second, "choose")
		var original_text := other.text
		button.text = "Changed"
		_check(other.text == original_text, "A row update must not edit a sibling")
		button.text = original_text
		button.pressed.connect(func(): clicks += 1)
		var area := button.get_global_rect()
		var gap := second.get_global_rect().position.y - area.end.y
		_check(is_equal_approx(gap, 0.0 if slot == "compact" else 4.0 * SCALE),
				"Unexpected row gap in %s: %s" % [slot, gap])
		_click(viewport, area.get_center() + Vector2.DOWN * area.size.y * 0.25, 1)
		var next_button: Button = ui.view.get_control_in(second, "choose")
		_click(viewport, next_button.get_global_rect().get_center(), 0)


func _check_template_placement(ui: Control, viewport: SubViewport) -> void:
	var dialog: Control = ui.find_named("dialog")
	var button: Control = ui.find_named("action")
	var slot_a: Control = ui.find_named("slot_a")
	var slot_b: Control = ui.find_named("slot_b")
	_check(not ui.view.move_template(button, "slot_b") and button.get_parent() == dialog,
			"move_template must reject static children")
	_check(not ui.place_template(button, slot_b) and button.get_parent() == dialog,
			"place_template must reject static children")
	button.get_parent().remove_child(button)
	_check(not ui.place_template(button, slot_b) and button.get_parent() == null,
			"place_template must reject detached static children")
	if button.get_parent() == null:
		dialog.add_child(button)

	var item: Control = ui.view.mount_template("ci_template_item", "slot_a")
	_check(is_instance_valid(item) and item.get_parent() == slot_a, "Template must mount in slot_a")
	_check(ui.view.move_template(item, "slot_b") and item.get_parent() == slot_b,
			"Template must move to slot_b")

	var dock_slot := Control.new()
	viewport.add_child(dock_slot)
	_check(ui.place_template(dialog, dock_slot, ui) and ui.is_ancestor_of(dialog),
			"Root window must dock in place")
	dock_slot.free()


func _check_scroll_cross_overhang(viewport: SubViewport) -> void:
	# 延迟加载运行时脚本，避免在自动加载注册前求值全局类依赖。
	var list_controller := load("res://ui/runtime/ui_list_controller.gd")
	var horizontal := _make_scroll_case(viewport, Vector2(40, 120), Vector2(300, 160), true,
		Vector2(16, -7))
	var scroll: ScrollContainer = horizontal.scroll
	var host: BoxContainer = horizontal.host
	var template: Control = horizontal.template
	var source_panel: StyleBox = horizontal.panel
	await process_frame
	var base_position := scroll.position
	var base_size := scroll.size
	var base_top := source_panel.get_content_margin(SIDE_TOP)
	var base_left := source_panel.get_content_margin(SIDE_LEFT)
	var base_host_origin := scroll.position + host.position
	var controller = list_controller.new(host, 0, template)
	controller.bind_items([{"id": 1}], "id", Callable())
	await process_frame
	var panel := scroll.get_theme_stylebox("panel")
	_check(panel != source_panel, "Horizontal overhang must clone the scroll panel stylebox")
	_check(is_equal_approx(source_panel.get_content_margin(SIDE_TOP), base_top),
		"Horizontal overhang mutated the shared scroll panel stylebox")
	_check(scroll.position.is_equal_approx(base_position + Vector2(0, -7)),
		"Horizontal overhang must extend scroll upward")
	_check(scroll.size.is_equal_approx(base_size + Vector2(0, 7)),
		"Horizontal overhang must grow scroll height")
	_check(is_equal_approx(panel.get_content_margin(SIDE_TOP), base_top + 7.0),
		"Horizontal overhang must add top content margin")
	_check((scroll.position + host.position).is_equal_approx(base_host_origin),
		"Horizontal overhang must keep host visual origin unchanged")
	var row := host.get_child(0) as Control
	var visual := row.get_child(0) as Control if row != null else null
	_check(visual != null and scroll.get_global_rect().grow(0.01).encloses(visual.get_global_rect()),
		"Horizontal overhang must keep negative cross-axis children inside clip rect")
	var first_position := scroll.position
	var first_size := scroll.size
	var first_top := panel.get_content_margin(SIDE_TOP)
	controller.dispose()
	var repeated = list_controller.new(host, 0, template)
	repeated.bind_items([{"id": 2}], "id", Callable())
	await process_frame
	_check(scroll.position.is_equal_approx(first_position)
		and scroll.size.is_equal_approx(first_size)
		and is_equal_approx(scroll.get_theme_stylebox("panel").get_content_margin(SIDE_TOP), first_top),
		"Repeated horizontal overhang binding must be idempotent")
	repeated.dispose()
	var neutral := Control.new()
	neutral.custom_minimum_size = Vector2(50, 50)
	var neutral_child := Control.new()
	neutral_child.position = Vector2(4, 3)
	neutral_child.size = Vector2(40, 40)
	neutral.add_child(neutral_child)
	var restored = list_controller.new(host, 0, neutral)
	restored.bind_items([{"id": 3}], "id", Callable())
	await process_frame
	_check(scroll.position.is_equal_approx(base_position)
		and scroll.size.is_equal_approx(base_size)
		and is_equal_approx(panel.get_content_margin(SIDE_TOP), base_top)
		and is_equal_approx(panel.get_content_margin(SIDE_LEFT), base_left),
		"Removing horizontal overhang must restore scroll geometry and margins")
	restored.dispose()
	neutral.free()
	template.free()
	scroll.free()
	await process_frame

	var vertical := _make_scroll_case(viewport, Vector2(380, 120), Vector2(200, 260), false,
		Vector2(-5, 8))
	var vscroll: ScrollContainer = vertical.scroll
	var vhost: BoxContainer = vertical.host
	var vtemplate: Control = vertical.template
	var vsource: StyleBox = vertical.panel
	await process_frame
	var vbase_position := vscroll.position
	var vbase_size := vscroll.size
	var vbase_left := vsource.get_content_margin(SIDE_LEFT)
	var vbase_origin := vscroll.position + vhost.position
	var vcontroller = list_controller.new(vhost, 0, vtemplate)
	vcontroller.bind_items([{"id": 1}], "id", Callable())
	await process_frame
	var vpanel := vscroll.get_theme_stylebox("panel")
	_check(vpanel != vsource and is_equal_approx(vsource.get_content_margin(SIDE_LEFT), vbase_left),
		"Vertical overhang must clone the scroll panel stylebox")
	_check(vscroll.position.is_equal_approx(vbase_position + Vector2(-5, 0)),
		"Vertical overhang must extend scroll left")
	_check(vscroll.size.is_equal_approx(vbase_size + Vector2(5, 0)),
		"Vertical overhang must grow scroll width")
	_check(is_equal_approx(vpanel.get_content_margin(SIDE_LEFT), vbase_left + 5.0),
		"Vertical overhang must add left content margin")
	_check((vscroll.position + vhost.position).is_equal_approx(vbase_origin),
		"Vertical overhang must keep host visual origin unchanged")
	var vrow := vhost.get_child(0) as Control
	var vvisual := vrow.get_child(0) as Control if vrow != null else null
	_check(vvisual != null and vscroll.get_global_rect().grow(0.01).encloses(vvisual.get_global_rect()),
		"Vertical overhang must keep negative cross-axis children inside clip rect")
	vcontroller.dispose()
	vtemplate.free()
	vscroll.free()
	await process_frame

	var default_case := _make_scroll_case(viewport, Vector2(40, 320), Vector2(300, 160), true,
		Vector2(16, -7), false)
	var dscroll: ScrollContainer = default_case.scroll
	var dhost: BoxContainer = default_case.host
	var dtemplate: Control = default_case.template
	var dsource: StyleBox = default_case.panel
	await process_frame
	_check(is_equal_approx(dsource.get_content_margin(SIDE_TOP), -1.0)
		and is_equal_approx(dsource.get_margin(SIDE_TOP), 0.0),
		"Default StyleBoxEmpty fixture must expose unset content margin and zero effective margin")
	var dbase_position := dscroll.position
	var dbase_size := dscroll.size
	var dbase_origin := dscroll.position + dhost.position
	var dcontroller = list_controller.new(dhost, 0, dtemplate)
	dcontroller.bind_items([{"id": 1}], "id", Callable())
	await process_frame
	var dpanel := dscroll.get_theme_stylebox("panel")
	_check(dpanel != dsource, "Default StyleBoxEmpty overhang must clone the scroll panel stylebox")
	_check(is_equal_approx(dpanel.get_margin(SIDE_TOP), 7.0),
		"Default StyleBoxEmpty overhang must use effective top margin (7.0)")
	_check(dscroll.position.is_equal_approx(dbase_position + Vector2(0, -7))
		and dscroll.size.is_equal_approx(dbase_size + Vector2(0, 7)),
		"Default StyleBoxEmpty overhang must extend scroll by the full overhang")
	_check((dscroll.position + dhost.position).is_equal_approx(dbase_origin),
		"Default StyleBoxEmpty overhang must keep host visual origin unchanged")
	var drow := dhost.get_child(0) as Control
	var dvisual: Control = null
	if drow != null:
		dvisual = drow.get_child(0) as Control
	_check(dvisual != null and dscroll.get_global_rect().grow(0.01).encloses(dvisual.get_global_rect()),
		"Default StyleBoxEmpty overhang must keep negative cross-axis children inside clip rect")
	dcontroller.dispose()
	dtemplate.free()
	dscroll.free()
	await process_frame


func _make_scroll_case(viewport: SubViewport, origin: Vector2, extent: Vector2, horizontal: bool,
		overhang: Vector2, with_margins := true) -> Dictionary:
	var scroll := ScrollContainer.new()
	scroll.position = origin
	scroll.size = extent
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	scroll.vertical_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	var panel := StyleBoxEmpty.new()
	if with_margins:
		panel.set_content_margin(SIDE_TOP, 2.0)
		panel.set_content_margin(SIDE_LEFT, 3.0)
		panel.set_content_margin(SIDE_BOTTOM, 1.0)
		panel.set_content_margin(SIDE_RIGHT, 4.0)
	scroll.add_theme_stylebox_override("panel", panel)
	viewport.add_child(scroll)
	var host: BoxContainer = HBoxContainer.new() if horizontal else VBoxContainer.new()
	host.name = "Items"
	scroll.add_child(host)
	var template := Control.new()
	template.custom_minimum_size = Vector2(50, 50)
	template.size = Vector2(50, 50)
	var child := Control.new()
	child.position = overhang
	child.size = Vector2(40, 40)
	template.add_child(child)
	return {"scroll": scroll, "host": host, "template": template, "panel": panel}


func _check_staged_rows(viewport: SubViewport) -> void:
	var test := _make_scroll_case(viewport, Vector2.ZERO, Vector2(200, 150), false, Vector2.ZERO, false)
	var controller := load("res://ui/runtime/ui_list_controller.gd")
	var list = controller.new(test.host, controller.Mode.VIRTUAL, test.template)
	test.scroll.set_meta("ui_mount_budget_usec", 1)
	var first := [{"id": 1}, {"id": 2}, {"id": 3}, {"id": 4}]
	var seen := []
	var bind := func(_row, item): seen.append(item.id)
	list.bind_virtual(4, 50.0, func(start, count): return first.slice(start, start + count), bind)
	_check(seen == [1] and list._bottom.custom_minimum_size.y == 150.0, "Pending rows must reserve scroll height")
	list.bind_virtual(2, 50.0, func(_start, _count): return [{"id": 5}, {"id": 6}], bind)
	await process_frame
	await process_frame
	_check(seen == [1, 5, 6] and list._bottom.custom_minimum_size.y == 0.0, "A new list must cancel previous batches")
	list.dispose()
	test.template.free()
	test.scroll.free()


func _check_stock_list_hidden_bar(viewport: SubViewport) -> void:
	var stock_script := load("res://ui/runtime/ui_stock_list.gd")
	var hidden := _make_stock_case(viewport, stock_script, ScrollContainer.SCROLL_MODE_SHOW_NEVER)
	await process_frame
	await process_frame
	var hidden_bar: VScrollBar = hidden.get_v_scroll_bar()
	_check(hidden_bar.get_parent() == viewport,
		"Stock list scrollbar must be mounted externally")
	_check(not hidden_bar.visible,
		"Hidden scrollbar mode must keep the externally mounted bar hidden")
	hidden_bar.show()
	hidden.item_rect_changed.emit()
	await process_frame
	await process_frame
	_check(not hidden_bar.visible,
		"Hidden scrollbar mode must keep the bar hidden after a layout update")
	hidden.free()
	await process_frame
	var auto := _make_stock_case(viewport, stock_script, ScrollContainer.SCROLL_MODE_AUTO)
	await process_frame
	await process_frame
	var auto_bar: VScrollBar = auto.get_v_scroll_bar()
	_check(auto_bar.visible, "Auto scrollbar mode must show an overflowing bar")
	auto.free()
	await process_frame


func _make_stock_case(viewport: SubViewport, stock_script: Script, mode: int) -> ScrollContainer:
	var scroll: ScrollContainer = stock_script.new()
	scroll.position = Vector2(40, 320)
	scroll.size = Vector2(120, 80)
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	scroll.vertical_scroll_mode = mode
	viewport.add_child(scroll)
	var content := VBoxContainer.new()
	content.name = "Items"
	scroll.add_child(content)
	for index in 8:
		var item := Control.new()
		item.custom_minimum_size = Vector2(40, 30)
		content.add_child(item)
	return scroll


func _expected(x: int, width: int) -> Rect2:
	# CENTER anchors the dialog's CENTER origo. The child uses its top left.
	var corner := Vector2(SCREEN) / 2 - Vector2(400, 200) * SCALE / 2
	return Rect2(corner + Vector2(x, 64) * SCALE, Vector2(width, 16) * SCALE)


func _click(viewport: SubViewport, point: Vector2, count: int) -> void:
	clicks = 0
	for down in [true, false]:
		var event := InputEventMouseButton.new()
		event.position = point
		event.global_position = point
		event.button_index = MOUSE_BUTTON_LEFT
		event.pressed = down
		viewport.push_input(event, true)
	_check(clicks == count, "At %s expected %d clicks, got %d" % [point, count, clicks])


func _check_fonts(view: RefCounted) -> void:
	for name in ["caption", "entry", "heading"]:
		var control: Control = view.get_control(name)
		if not (control is LineEdit if name == "entry" else control is RichTextLabel):
			_check(false, "Missing text control " + name)
			continue
		var key := "font_color" if control is LineEdit else "default_color"
		var ink: Color = UiSpec.THEME_TOKENS["text.heading"].color if name == "heading" else DEFAULT_INK
		var face := control.get_theme_font("font" if control is LineEdit else "normal_font")
		_check(face is FontFile and face.has_char(73), name + " bitmap glyph")
		view.set_text(name, "I")
		_check(control.get_theme_color(key) == ink, name + " default")
		view.set_text(name, "I", Color.RED)
		_check(control.get_theme_color(key) == Color.RED, name + " override")
		view.set_text(name, "I")
		_check(control.get_theme_color(key) == ink, name + " restore")


func _check(ok: bool, message: String) -> void:
	if not ok:
		failed = true
		printerr(message)


func _check_covert_treaties(viewport: SubViewport) -> void:
	var ui: Control = load("res://ui/runtime/ui_runtime.gd").new()
	viewport.add_child(ui)
	var binder: RefCounted = load("res://scenes/game/binders/covert_peace.gd").new()
	var noop: Callable = func() -> void: pass
	var adjust: Callable = func(_value: Variant) -> void: pass
	binder.fallback(ui, noop, noop, adjust, adjust, noop)
	var term: Dictionary = {"id": "po_enforce_rebel_demands", "faction": 17}
	binder.rows.append({"term": term, "key": "rebel", "title": binder.title(term), "active": false,
		"selectable": true, "cost_milli": 25000})
	binder.quote = {"can_send": false, "cost_milli": 25000}
	binder.render_fallback(ui.view, {"target_name": "ABC", "score_milli": 12000}, {"ducats_loans": 0}, noop)
	var buttons: Array[Node] = ui.view.get_control("options").find_children("*", "Button", true, false)
	var found := false
	for node: Node in buttons:
		var button: Button = node as Button
		if not button.has_meta("covert_term"):
			continue
		found = true
		_check(not button.disabled and "25.00" in button.text and "#17" in button.text, "Wrong rebel treaty row")
		button.pressed.emit()
		_check(binder.selected == [term], "Treaty button did not retain the uprising")
	_check(found and ui.view.get_control("send").disabled, "Missing treaty controls or allowed an unaffordable offer")
	ui.free()


func _check_map_modes(viewport: SubViewport) -> void:
	var catalog: Script = load("res://scenes/game/binders/eu4_minimap_category_modes.gd")
	var expected: PackedStringArray = PackedStringArray(["economical", "religion", "diplomatic", "culture", "local_autonomy", "supplylimit"])
	var game: Node = root.get_node("GameSession")
	var renderer: AugustusMapRenderer = game.renderer
	_check(catalog.matches_renderer(expected) and catalog.matches_renderer(renderer.thematic_keys()), "Thematic keys differ")
	_check(catalog.SLOTS.size() == 10 and catalog.SLOTS[3] == "economical" and catalog.SLOTS[9] == "supplylimit", "Wrong minimap slots")
	_check(catalog.entry("diplomatic").domains & AugustusSession.DIRTY_IDENTITY != 0, "Map lost identity bit")
	var directory: String = ProjectSettings.globalize_path("res://../tests/fixtures/mini_eu4").simplify_path()
	var error: String = game.load_game(directory)
	if error.is_empty():
		error = game.start_game("FRA")
	if not error.is_empty():
		_check(false, error)
		return
	var map: Control = load("res://scenes/map/province_map_view.tscn").instantiate()
	viewport.add_child(map)
	map.show_map(game.session, renderer)
	for key: String in expected:
		var item: Dictionary = catalog.entry(key)
		_check(item.slot > 0 and item.domains != 0 and not item.legend.is_empty(), "Missing metadata for " + key)
		map.change_surface(key)
		_check(map.surface_mode == MapMode.Surface.THEMATIC and map.active_key == key, "Wrong map surface for " + key)
		var material: ShaderMaterial = map._flat_material()
		var palette: Texture2D = material.get_shader_parameter("institution_palette")
		_check(palette != null and palette.get_width() == 256, "Missing province palette for " + key)
		map._theme_change({"domains": item.domains & ~AugustusSession.DIRTY_IDENTITY, "provinces": PackedInt64Array([1])})
		_check(material.get_shader_parameter("institution_palette") == palette, "Palette replaced for " + key)
		if key == "local_autonomy":
			_check(not renderer.thematic_hover(1).is_empty() and renderer.thematic_hover(4).is_empty(), "Foreign autonomy exposed")
		if key == "economical":
			_check("19" in renderer.thematic_hover(1), "Missing development total")
		map.set_macrobuilder_overlay(PackedInt64Array([1, 1]))
		_check(not material.get_shader_parameter("thematic_active"), "Theme over macro")
		map.set_peace_map_active(true)
		map.set_macrobuilder_overlay(PackedInt64Array())
		_check(not material.get_shader_parameter("institutions_active"), "Theme over peace")
		map.set_peace_map_active(false)
		_check(map.active_key == key and material.get_shader_parameter("thematic_active"), "Overlay lost " + key)
		map.change_surface("trade")
		map.change_surface("trade")
		_check(map.active_key == key, "Trade lost " + key)
		map.change_surface("institutions")
		map.restore_surface()
		_check(map.active_key == key, "Institutions lost " + key)
	map.free()
	game.clear_game()
