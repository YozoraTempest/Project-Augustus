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
			ui.prepare_repeated_template("choice_row")
			await _check_list_row_hits(ui, viewport)
			_check_template_placement(ui, viewport)
		elif i == 1:
			_click(viewport, original.get_center(), 0)
			_click(viewport, moved.get_center(), 1)
			_click(viewport, extension, 0)
			ui.repeated_templates = PackedStringArray()
			await _check_list_template_batches(ui)
		else:
			_click(viewport, extension, 1)
			_click(viewport, wider.end + Vector2(3, -6), 0)
	await _check_scroll_cross_overhang(viewport)
	await _check_staged_rows(viewport)
	await _check_windowed_source(viewport)
	await _check_pooled_rows(viewport)
	await _check_stock_list_hidden_bar(viewport)
	await _check_stock_text_scroll(viewport)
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


func _check_list_template_batches(ui: Control) -> void:
	var template: Control = ui.top_level_template("choice_row")
	var button: Button = ui.view.get_control_in(template, "choose")
	var rows := []
	for i in 12:
		rows.append({"id": i})
	var fetch := func(start: int, count: int): return rows.slice(start, start + count)
	var buttons: Array[Button] = []
	var bind := func(row: Control, _item: Dictionary):
		buttons.append(ui.view.get_control_in(row, "choose"))
	for slot in ["compact", "spaced"]:
		button.text = slot
		ui.view.bind_virtual_list(slot, "choice_row", rows.size(), template.size.y, fetch, bind, rows.size())
		var list = ui.view.list_controller(slot)
		var deadline := Time.get_ticks_msec() + 2000
		while list.pool_stats().active == 0 and Time.get_ticks_msec() < deadline:
			await process_frame
		_check(buttons.size() == rows.size() and buttons.all(func(item: Button): return item.text == slot),
			"A second list must see changes made to the shared template before binding")
		buttons.clear()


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
	var lower := Button.new()
	lower.position = Vector2(10, 132)
	lower.size = Vector2(32, 32)
	template.add_child(lower)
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
	_check(scroll.size.is_equal_approx(base_size + Vector2(0, 13)),
		"Horizontal overhang must fit both the upper decoration and lower button")
	_check(is_equal_approx(panel.get_content_margin(SIDE_TOP), base_top + 7.0),
		"Horizontal overhang must add top content margin")
	_check((scroll.position + host.position).is_equal_approx(base_host_origin),
		"Horizontal overhang must keep host visual origin unchanged")
	var row := host.get_child(0) as Control
	var visual := row.get_child(0) as Control if row != null else null
	_check(visual != null and scroll.get_global_rect().grow(0.01).encloses(visual.get_global_rect()),
		"Horizontal overhang must keep negative cross-axis children inside clip rect")
	var lower_button := row.get_child(1) as Button
	lower_button.pressed.connect(func(): clicks += 1)
	_click(viewport, lower_button.get_global_rect().end - Vector2(16, 2), 1)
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
	var right := Button.new()
	right.position = Vector2(173, 8)
	right.size = Vector2(32, 32)
	right.hide()
	vtemplate.add_child(right)
	var backdrop := TextureRect.new()
	backdrop.size = Vector2(500, 40)
	backdrop.mouse_filter = Control.MOUSE_FILTER_IGNORE
	vtemplate.add_child(backdrop)
	var parked := Button.new()
	parked.position = Vector2(800, 0)
	parked.size = Vector2(40, 40)
	vtemplate.add_child(parked)
	var bind := func(bound: Control, _item: Dictionary) -> void:
		bound.get_child(1).show()
		bound.get_child(3).hide()
	var vsource: StyleBox = vertical.panel
	await process_frame
	var vbase_position := vscroll.position
	var vbase_size := vscroll.size
	var vbase_left := vsource.get_content_margin(SIDE_LEFT)
	var vbase_origin := vscroll.position + vhost.position
	var vcontroller = list_controller.new(vhost, 0, vtemplate)
	vcontroller.bind_items([{"id": 1, "_ver": 1}], "id", bind)
	vcontroller.bind_items([{"id": 1, "_ver": 1}], "id", bind)
	await process_frame
	var vpanel := vscroll.get_theme_stylebox("panel")
	_check(vpanel != vsource and is_equal_approx(vsource.get_content_margin(SIDE_LEFT), vbase_left),
		"Vertical overhang must clone the scroll panel stylebox")
	_check(vscroll.position.is_equal_approx(vbase_position + Vector2(-5, 0)),
		"Vertical overhang must extend scroll left")
	_check(vscroll.size.is_equal_approx(vbase_size + Vector2(13, 0)),
		"Only the visible button may extend the trailing clip, once")
	_check(is_equal_approx(vpanel.get_content_margin(SIDE_LEFT), vbase_left + 5.0),
		"Vertical overhang must add left content margin")
	_check((vscroll.position + vhost.position).is_equal_approx(vbase_origin),
		"Vertical overhang must keep host visual origin unchanged")
	var vrow := vhost.get_child(0) as Control
	var vvisual := vrow.get_child(0) as Control if vrow != null else null
	_check(vvisual != null and vscroll.get_global_rect().grow(0.01).encloses(vvisual.get_global_rect()),
		"Vertical overhang must keep negative cross-axis children inside clip rect")
	var right_button := vrow.get_child(1) as Button
	right_button.pressed.connect(func(): clicks += 1)
	var tip := right_button.get_global_rect().end - Vector2(2, 16)
	_click(viewport, tip, 1)
	vcontroller.dispose()
	right.position.x -= 20
	var moved = list_controller.new(vhost, 0, vtemplate)
	moved.bind_items([{"id": 1}], "id", bind)
	await process_frame
	_check(vscroll.size.is_equal_approx(vbase_size + Vector2(5, 0)),
		"Moving the declared button back inside must remove only the trailing extension")
	var moved_button := vhost.get_child(0).get_child(1) as Button
	moved_button.pressed.connect(func(): clicks += 1)
	_click(viewport, tip, 0)
	_click(viewport, tip - Vector2(20, 0), 1)
	moved.dispose()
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
	test.scroll.vertical_scroll_mode = ScrollContainer.SCROLL_MODE_AUTO
	var controller := load("res://ui/runtime/ui_list_controller.gd")
	var list = controller.new(test.host, controller.Mode.VIRTUAL, test.template)
	var first := []
	for i in 64:
		first.append({"id": i})
	var fetch := func(start, count): return first.slice(start, start + count)
	var seen := []
	var bind := func(_row, item): seen.append(item.id)
	list.bind_virtual(64, 50.0, fetch, bind, 12)
	_check(seen.is_empty() and list._bottom.custom_minimum_size.y == 3200.0, "Pending rows must reserve scroll height")
	list.bind_virtual(2, 50.0, func(_start, _count): return [{"id": 5}, {"id": 6}], bind)
	await process_frame
	await process_frame
	_check(seen == [5, 6] and list._bottom.custom_minimum_size.y == 0.0, "A new list must cancel previous batches")
	seen.clear()
	list.bind_virtual(0, 50.0, fetch, bind)
	test.scroll.hide()
	var requests := []
	var tracked := func(start, count):
		requests.append(Vector2i(start, count))
		return fetch.call(start, count)
	list.bind_virtual(64, 50.0, tracked, bind, 12)
	await process_frame
	_check(requests.is_empty() and seen.is_empty(), "A hidden list must not even request its rows")
	test.scroll.show()
	var deadline := Time.get_ticks_msec() + 2000
	while list._rows.is_empty() and Time.get_ticks_msec() < deadline:
		for entry: Dictionary in list._staged.values():
			_check(not entry.row.is_visible_in_tree(), "Prepared rows must stay hidden")
		await process_frame
	_check(seen == range(list._window.y) and list._rows.size() == seen.size() and seen.size() > 8,
		"Publish the whole visible range in one frame")
	_check(requests == [Vector2i(0, 15)], "Reopening must read the visible range once: %s" % [requests])
	var reads = root.get_node("GameSession").ui_refresh.reads
	var results := []
	var pending := func(): return null
	reads.read_source(list, test.host, func(): return pending, results.append)
	await process_frame
	test.scroll.hide()
	await process_frame
	_check(not reads.pending(list) and results.is_empty(), "Hiding must discard an unfinished native read")
	test.scroll.show()
	reads.read_source(list, test.host, func(): return 42, results.append)
	_check(results == [42], "A cached native result must be available immediately")
	var shared := []
	var delayed := func(): return 12
	var forecast := func(): return delayed
	reads.read_source(list, test.host, forecast, shared.append)
	reads.after_source(test.host, test.host, forecast, func(): shared.append(34))
	_check(shared.is_empty(), "Do not recompute a pending shared read")
	await process_frame
	await process_frame
	_check(shared == [12, 34], "The dependent view must read after the cache is populated")
	var refresh = root.get_node("GameSession").ui_refresh
	var attempts := []
	var invalid := func(): return {}
	var source := func() -> Variant:
		attempts.append(true)
		if attempts.size() == 1:
			return invalid
		return {"missions": []}
	var retry := func(_change): reads.read_source(list, test.host, source, results.append)
	var anchors: Array[Control] = [test.host]
	var watch: int = refresh.register(test.scroll, anchors, func(_c): return false, retry)
	for i in 4:
		await process_frame
	_check(attempts.size() == 2 and results == [42, {"missions": []}],
		"An expired snapshot must retry without publishing an empty window")
	refresh.remove(watch)
	list.dispose()
	test.template.free()
	test.scroll.free()


func _check_windowed_source(viewport: SubViewport) -> void:
	var test := _make_scroll_case(viewport, Vector2.ZERO, Vector2(200, 150), false, Vector2.ZERO, false)
	test.scroll.vertical_scroll_mode = ScrollContainer.SCROLL_MODE_AUTO
	test.host.add_theme_constant_override("separation", 0)
	test.template.set_meta("eu4_box", Vector2(50, 50))
	test.template.set_meta("ui_declared_layout", {"layout": {"mode": {}}})
	var controller := load("res://ui/runtime/ui_list_controller.gd")
	var list = controller.new(test.host, controller.Mode.POOLED, test.template)
	var requests := []
	var fetch := func(first: int, count: int) -> Array:
		requests.append(Vector2i(first, count))
		var rows := []
		for i in range(first, first + count):
			rows.append({"id": i, "_ver": 1})
		return rows
	var bound := []
	var bind := func(_row: Control, item: Dictionary): bound.append(item.id)
	_check(list.reserve_first_screen(test.scroll) == 3, "Prepare exactly the declared viewport")
	for frame in 6:
		await process_frame
	_check(list.pool_stats().total_created == 3 and bound.is_empty(), "Blank rows must not read game data")
	test.scroll.hide()
	list.bind_window(73, fetch, bind)
	_check(requests.is_empty(), "Do not fetch a hidden viewport")
	test.scroll.show()
	await process_frame
	await process_frame
	_check(requests == [Vector2i(0, 3)] and bound == [0, 1, 2], "Fetch and bind only the first screen")
	test.scroll.scroll_vertical = 50
	await process_frame
	_check(requests.back() == Vector2i(1, 3) and bound == [0, 1, 2, 3],
		"Keep the same versions bound when the first row scrolls out")
	list.dispose()
	test.template.free()
	test.scroll.free()


func _check_pooled_rows(viewport: SubViewport) -> void:
	var test := _make_scroll_case(viewport, Vector2.ZERO, Vector2(200, 150), false, Vector2.ZERO, false)
	# Even two rows are heavy when their authored controls are expensive to clone.
	for i in 30:
		test.template.add_child(Label.new())
	var controller := load("res://ui/runtime/ui_list_controller.gd")
	var list = controller.new(test.host, controller.Mode.POOLED, test.template)
	var seen: Array = []
	var bind := func(row: Control, item: Dictionary) -> void:
		seen.append(item.id)
		row.name = "Row%s" % item.id
	test.scroll.hide()
	list.bind_items([{"id": 1, "_ver": 1}, {"id": 2, "_ver": 1}], "id", bind)
	await process_frame
	_check(seen.is_empty(), "Hidden complex keyed rows must not bind")
	test.scroll.show()
	var latest := [{"id": 3, "_ver": 1}, {"id": 4, "_ver": 1}]
	list.bind_items(latest, "id", bind)
	_check(seen.is_empty(), "Template weight must defer a complex keyed list even with two rows")
	var deadline := Time.get_ticks_msec() + 2000
	while list.pool_stats().active == 0 and Time.get_ticks_msec() < deadline:
		for child: Control in test.host.get_children():
			_check(not child.is_visible_in_tree(), "An unfinished keyed list must not reveal partial rows")
		await process_frame
	_check(seen == [3, 4] and test.host.get_child_count() == 2
		and test.host.get_child(0).is_visible_in_tree() and test.host.get_child(1).is_visible_in_tree(),
		"Publish only the replacement keyed rows")
	list.bind_items(latest, "id", bind)
	_check(seen == [3, 4], "The same keyed versions must not bind again")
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


func _check_stock_text_scroll(viewport: SubViewport) -> void:
	var label := RichTextLabel.new()
	label.position = Vector2(40, 32)
	label.size = Vector2(160, 64)
	viewport.add_child(label)
	var builder := UiBuilder.new()
	builder.enable_stock_text_scroll(label)
	var bar := label.get_v_scroll_bar()
	label.text = "One line"
	await process_frame
	var line_height := label.get_content_height()
	_check(not bar.visible, "Fitting dialog text must not show a scrollbar")
	label.size.y = line_height - 1
	await process_frame
	label.get_content_height()
	_check(bar.visible, "Even a clipped final line must remain reachable")
	label.size.y = 64
	label.text = "Text to scroll\n".repeat(12) + "Last line"
	await process_frame
	label.get_content_height()
	_check(bar.visible, "Overflowing dialog text must scroll with the native fallback")
	var wheel := InputEventMouseButton.new()
	wheel.position = label.get_rect().get_center()
	wheel.global_position = wheel.position
	wheel.button_index = MOUSE_BUTTON_WHEEL_DOWN
	wheel.pressed = true
	viewport.push_input(wheel, true)
	await process_frame
	_check(bar.value > 0, "Wheel input over the dialog text must scroll it")
	label.text = "Fits again"
	await process_frame
	label.get_content_height()
	_check(not bar.visible and is_zero_approx(bar.value), "Short replacement text must hide and reset the scrollbar")
	label.free()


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
