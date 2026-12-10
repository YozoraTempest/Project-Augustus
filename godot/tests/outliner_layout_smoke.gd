# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

# 设置 AUGUSTUS_TEST_EU4_DIR 和独立的 APPDATA，通过 --headless --script res://tests/outliner_layout_smoke.gd 运行。
const OUTLINER := "res://scenes/game/binders/eu4_outliner.gd"

var _failed := false


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var directory := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
	if directory.is_empty():
		printerr("Set AUGUSTUS_TEST_EU4_DIR to the installed EU4 directory.")
		quit(2)
		return
	var session := root.get_node("GameSession")
	var loaded: Dictionary = session.assets.load_ui_document(directory, "interface/outliner.gui")
	if not loaded.ok:
		printerr("Could not load outliner.gui.")
		quit(2)
		return
	root.size = Vector2i(1920, 1080)
	await _check(loaded.document, directory, Vector2.ZERO, 0.0)
	var changed: Dictionary = loaded.document.duplicate(true)
	for child: Dictionary in changed.templates.outliner.children:
		if child.name == "outliner_list":
			child.layout.items.spacing += 3
	var army: Dictionary = changed.templates.outliner_unit_entry
	var text_delta := Vector2(7, 1)
	var button_delta := -7.0
	for child: Dictionary in army.children:
		if child.name == "entry_text":
			child.layout.mode.position.x += text_delta.x
			child.layout.mode.position.y += text_delta.y
		elif child.name == "outliner_standard":
			child.layout.mode.position.x += button_delta
	await _check(changed, directory, text_delta, button_delta)
	if not _failed:
		print("[OUTLINER_LAYOUT] PASS")
	quit(int(_failed))


func _check(document: Dictionary, directory: String, text_delta: Vector2, button_delta: float) -> void:
	var outliner: Control = load(OUTLINER).new()
	var map: Node = load("res://scenes/map/province_map_view.gd").new()
	root.add_child(outliner)
	outliner._map = map
	if not outliner._mount(document, directory):
		_expect(false, "sidebar mounts outliner.gui and its graphics")
		outliner.free()
		map.free()
		return
	outliner.layout_hud(Vector2(root.size), 1.0, 0.0)
	var entries: Array[Dictionary] = [
		{"id": 1, "target": 611, "name": "611th Army", "value": "30,000", "frame": 0},
		{"id": 2, "target": 612, "name": "612th Army", "value": "13,000", "frame": 0},
	]
	outliner._set_rows("ARMIES", entries)
	await process_frame
	await process_frame
	var ui: UiRuntime = outliner._ui
	var row: Control = outliner._groups.ARMIES.rows[1]
	var other: Control = outliner._groups.ARMIES.rows[2]
	var button := ui.find_named("outliner_standard", row) as Button
	var info: Control = ui.find_named("info_text", row)
	var title: Control = ui.find_named("entry_text", row)
	var scroll: ScrollContainer = outliner._scroll
	var declared_origin: Vector2 = scroll.global_position + Vector2(outliner._indent, 0)
	var presses := [0]
	button.pressed.disconnect(map.focus_army.bind(611))
	button.pressed.connect(func() -> void: presses[0] += 1)
	var style := button.get_theme_stylebox("normal") as StyleBoxTexture
	var banner := ui.find_named("outliner_header", outliner._groups.ARMIES.root) as TextureRect
	_expect(scroll.get_global_rect().end.x >= banner.get_global_rect().end.x,
		"the stock banner is not cut off by the list")
	var bar: VScrollBar = scroll.get_v_scroll_bar()
	_expect(bar.global_position.x == declared_origin.x + 252.0 - 16.0,
		"the stock scrollbar offset still uses the declared list width")
	var image := style.texture.get_image()
	if image.is_compressed():
		image.decompress()
	var ink := image.get_used_rect()
	_expect(info.global_position.x == declared_origin.x + 40.0 and info.position.y == 0.0
		and info.horizontal_alignment == HORIZONTAL_ALIGNMENT_LEFT,
		"strength keeps its authored left alignment and text inset")
	_expect((title.global_position - Vector2(declared_origin.x, row.global_position.y)).is_equal_approx(
		Vector2(80.0, 0.0) + text_delta) and title.size.x == 146.0
		and title.horizontal_alignment == HORIZONTAL_ALIGNMENT_RIGHT,
		"army name uses its authored right alignment, inset and modified template coordinates")
	_expect(info.get_node("BitmapLine").text == "30,000" and title.get_node("BitmapLine").text == "611th Army",
		"strength and backend name reach their respective bitmap lines")
	_expect(button.global_position.x == declared_origin.x + button_delta,
		"row button uses its authored horizontal position")
	_expect(scroll.get_global_rect().end.x >= button.global_position.x + ink.end.x,
		"list crops neither the painted right edge nor the row button")
	_expect(button.global_position.y + button.size.y + style.expand_margin_bottom == other.global_position.y,
		"the single row background extends to the next row using stock list spacing")
	# Use the last painted pixel on stock and an area to the left of the old hit box on the variant.
	var hit_x := button.global_position.x + (ink.end.x - 1.0 if button_delta == 0.0 else 2.0)
	_click(Vector2(hit_x, button.get_global_rect().get_center().y))
	_expect(presses[0] == 1, "authored artwork extent and moved row still receive the army click")
	var header := banner.get_parent_control()
	_check_join(header, button, style, 1.0)
	if text_delta == Vector2.ZERO:
		outliner.layout_hud(Vector2(root.size), 1.25, 0.0)
		await process_frame
		_check_join(header, button, style, 1.25)
	outliner.free()
	map.free()


func _check_join(header: Control, button: Button, style: StyleBoxTexture, factor: float) -> void:
	var row_rect := button.get_global_rect()
	var origin := Vector2i(Vector2(row_rect.position.x, header.global_position.y).round())
	var row_y := roundi(row_rect.position.y) - origin.y
	var composite := Image.create_empty(roundi(row_rect.size.x), row_y + 2, false, Image.FORMAT_RGBA8)
	for child: Node in header.get_children():
		if child is TextureRect:
			_blend_art(composite, child.texture, child.get_global_rect(), origin)
	row_rect.size.y += style.expand_margin_bottom * factor
	_blend_art(composite, style.texture, row_rect, origin)
	var source := style.texture.get_image()
	var body_x := source.get_width() / 2
	var gold_x := 0
	while gold_x < body_x and source.get_pixel(gold_x, 0).a < 1.0:
		gold_x += 1
	var dark := source.get_pixel(body_x, 0).a
	body_x = floori(body_x * factor)
	gold_x = floori((gold_x + 0.5) * factor)
	var body_alpha := 1.0
	var gold_alpha := 1.0
	for y in range(row_y):
		body_alpha = minf(body_alpha, composite.get_pixel(body_x, y).a)
		gold_alpha = minf(gold_alpha, composite.get_pixel(gold_x, y).a)
	_expect(body_alpha >= dark and gold_alpha == 1.0,
		"the stock artwork covers the panel and gold rail through the header join at %.2fx" % factor)
	_expect(is_equal_approx(composite.get_pixel(body_x, row_y + 1).a, dark),
		"the first row body still blends exactly once at %.2fx" % factor)


func _blend_art(target: Image, texture: Texture2D, rect: Rect2, origin: Vector2i) -> void:
	var image := texture.get_image().duplicate() as Image
	if image.is_compressed():
		image.decompress()
	var position := Vector2i(rect.position.round())
	var extent := Vector2i(rect.end.round()) - position
	image.convert(Image.FORMAT_RGBA8)
	image.resize(extent.x, extent.y, Image.INTERPOLATE_NEAREST)
	target.blend_rect(image, Rect2i(Vector2i.ZERO, extent), position - origin)


func _click(point: Vector2) -> void:
	var motion := InputEventMouseMotion.new()
	motion.position = point
	root.push_input(motion, true)
	var event := InputEventMouseButton.new()
	event.button_index = MOUSE_BUTTON_LEFT
	event.position = point
	event.pressed = true
	root.push_input(event, true)
	event.pressed = false
	root.push_input(event, true)


func _expect(condition: bool, message: String) -> void:
	if not condition:
		printerr("[OUTLINER_LAYOUT] ", message)
		_failed = true
