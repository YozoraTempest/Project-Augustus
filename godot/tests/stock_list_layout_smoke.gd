# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

var _failed := false
var _clicks := 0
var _assets := AugustusAssetBridge.new()
var _builder := UiBuilder.new()


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var stock := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
	var variant := OS.get_environment("AUGUSTUS_TEST_EU4_LAYOUT_VARIANT")
	if stock.is_empty() or variant.is_empty():
		push_error("Set AUGUSTUS_TEST_EU4_DIR and AUGUSTUS_TEST_EU4_LAYOUT_VARIANT")
		quit(1)
		return
	root.size = Vector2i(1280, 800)
	_builder.baseline_layout = true
	_builder.assets = UiFontCache.new(_assets)
	_builder.assets.use_directory(stock)
	await _spacing(stock, 2.5, Vector2.ZERO)
	await _spacing(variant, 5.25, Vector2(9, 7))
	await _left_bar(stock, Vector2(-3, 10))
	await _left_bar(variant, Vector2(7, 23))
	await _horizontal(stock)
	var native := _builder.build_node(UiSpec.list("native", {"gap": 3}), _mount()) as ScrollContainer
	_expect(native.get_node("Items") is VBoxContainer and native.get_v_scroll_bar().get_parent() == native,
		"Native lists keep their standard VBox and internal scrollbar")
	if not _failed:
		print("[STOCK_LIST_LAYOUT] PASS")
	quit(int(_failed))


func _list(directory: String, file: String, key: String) -> ScrollContainer:
	var loaded := _assets.load_ui_document(directory, "interface/" + file + ".gui")
	if not _expect(loaded.ok, "Load " + file + ": " + str(loaded.error)):
		return null
	var matches := _builder.build_named(loaded.document, key, _mount())
	if not _expect(matches.size() == 1, "Find " + key):
		return null
	var list := matches[0] as ScrollContainer
	list.position = Vector2(175, 40)
	return list


func _mount() -> Control:
	var parent := Control.new()
	parent.mouse_filter = Control.MOUSE_FILTER_IGNORE
	parent.size = root.size
	root.add_child(parent)
	return parent


func _add_rows(items: Container, extent: Vector2, count: int) -> void:
	for index in count:
		var row := Button.new()
		row.custom_minimum_size = extent
		row.pressed.connect(func() -> void: _clicks += 1)
		items.add_child(row)


func _spacing(directory: String, spacing: float, border: Vector2) -> void:
	var list := _list(directory, "countrycourtview", "abilities_listbox")
	if list == null:
		return
	var items := list.get_node("Items") as VBoxContainer
	_add_rows(items, Vector2(30, 35), 18)
	await _settle()
	_expect(items.get_meta("ui_list_spacing", 0.0) == spacing and items.position == border,
		"Vertical items keep the declared float spacing and border origin")
	var row := items.get_child(3) as Button
	_expect(is_equal_approx(row.position.y, 3.0 * (35.0 + spacing))
		and is_equal_approx(items.size.y, 18 * 35.0 + 17 * spacing), "Float spacing accumulates in row positions and scroll extent")
	var before := _clicks
	_click(row.get_global_rect().get_center())
	_expect(_clicks == before + 1, "Modified item spacing and border move its click target")
	var clipped := items.get_child(16) as Button
	_click(clipped.get_global_rect().get_center())
	_expect(_clicks == before + 1, "Item outside the list viewport does not receive clicks")
	list.get_parent().free()
	await _settle()


func _left_bar(directory: String, offset: Vector2) -> void:
	var list := _list(directory, "unitpanel_main", "unitlist")
	if list == null:
		return
	var items := list.get_node("Items") as VBoxContainer
	_add_rows(items, Vector2(30, 35), 18)
	await _settle()
	var bar := list.get_v_scroll_bar()
	_expect(bar.visible and bar.get_node_or_null("ListThumb") != null, "Stock slider connects the declared rail, thumb and arrows")
	_expect(bar.position == list.position + offset - Vector2(bar.size.x, 0) and items.position == Vector2.ZERO,
		"LEFT offset moves the scrollbar, not the items")
	var arrow: Texture2D = bar.get_theme_icon("increment")
	_click(bar.get_global_rect().end - Vector2(bar.size.x / 2.0, arrow.get_height() / 2.0))
	await _settle()
	_expect(list.scroll_vertical > 0 and items.position.y < 0, "External scrollbar arrow clicks still scroll the list")
	list.hide()
	_expect(not bar.visible, "External scrollbar hides with the list")
	list.get_parent().free()
	await _settle()


func _horizontal(directory: String) -> void:
	var list := _list(directory, "ages_view", "abilities")
	if list == null:
		return
	var items := list.get_node("Items") as HBoxContainer
	_add_rows(items, Vector2(100, 35), 12)
	await _settle()
	var bar := list.get_h_scroll_bar()
	_expect(bar.visible and not list.get_v_scroll_bar().visible, "Horizontal list scrolls on X only")
	var row := items.get_child(1) as Button
	var before := _clicks
	_click(Vector2(row.get_global_rect().get_center().x, list.position.y + 30))
	_expect(_clicks == before + 1, "Horizontal list items receive clicks")
	_click(bar.get_global_rect().end - Vector2(10, bar.size.y / 2.0))
	await _settle()
	_expect(list.scroll_horizontal > 0 and items.position.x < 0, "Horizontal scrollbar moves and clips the items on X")
	list.get_parent().free()
	await _settle()


func _settle() -> void:
	await process_frame
	await process_frame


func _click(point: Vector2) -> void:
	var motion := InputEventMouseMotion.new()
	motion.position = point
	root.push_input(motion, true)
	for down in [true, false]:
		var event := InputEventMouseButton.new()
		event.button_index = MOUSE_BUTTON_LEFT
		event.position = point
		event.pressed = down
		root.push_input(event, true)


func _expect(ok: bool, label: String) -> bool:
	if not ok:
		_failed = true
		push_error(label)
	return ok
