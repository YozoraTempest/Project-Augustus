# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

var _failures: Array[String] = []
var _province_script: GDScript
var _economy_script: GDScript
var _siege_script: GDScript


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var stock := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
	var changed := OS.get_environment("AUGUSTUS_TEST_EU4_LAYOUT_VARIANT")
	if stock.is_empty() or changed.is_empty():
		printerr("Run godot/tests/province_economy_layout_smoke.ps1 to prepare both layouts.")
		quit(1)
		return
	_province_script = load("res://scenes/game/binders/province_view_binder.gd")
	_economy_script = load("res://scenes/game/binders/economy_view_binder.gd")
	_siege_script = load("res://scenes/game/binders/eu4_siege_view.gd")
	root.size = Vector2i(1280, 720)
	await process_frame
	await _check(stock, false)
	await _check(changed, true)
	_check_fallback()
	for failure in _failures:
		printerr(failure)
	if _failures.is_empty():
		print("[PROVINCE_ECONOMY_LAYOUT] PASS")
	quit(int(not _failures.is_empty()))


func _check(directory: String, changed: bool) -> void:
	var tag := "modified: " if changed else "stock: "
	var province = _province_script.new()
	root.add_child(province)
	province.size = Vector2(1280, 720)
	province.setup(directory)
	_expect(province.uses_eu4_window(), tag + "provinceview.gui mounts instead of the fallback")
	if province.uses_eu4_window():
		var ui: UiRuntime = province.runtime
		var buildings: RefCounted = province._original._buildings
		var header: Control = province.view.get_control("top_section_window")
		_expect(header.position == Vector2(57 if changed else 42, -68), tag + "province header uses top_section_position_big")
		var state_list: Control = province.view.get_control("stateviews_listbox")
		ui.set_layout_resolution(Vector2(1280, 899))
		_expect(state_list.size == Vector2(458, 155), tag + "state action list uses the low resolution rule")
		ui.set_layout_resolution(Vector2(1600, 900))
		_expect(state_list.size == Vector2(458, 271 if changed else 246), tag + "state action list uses the high resolution rule")
		buildings.present({"id": 1, "name": "Test"}, {"slot_capacity": 2}, true)
		var slot: Dictionary = buildings._slots[0]
		_expect(slot.row.position == Vector2(62 if changed else 41, 47), tag + "building uses building_start")
		var meter: Control = slot.progress.get_parent()
		_expect(meter.position == Vector2(10, 19 if changed else 10) and
			slot.progress.size == (Vector2(31, 7) if changed else Vector2(46, 5)),
			tag + "construction meter uses its own position, size and sprite")
		if changed:
			_expect(slot.button.size == Vector2(51, 42), tag + "building artwork preserves the declared button size")
		var clicks := [0]
		buildings.open_requested.connect(func() -> void: clicks[0] += 1)
		await process_frame
		var slot_button: Button = slot.button
		var transform := slot_button.get_global_transform_with_canvas()
		_click(transform * Vector2(slot_button.size.x - 1, slot_button.size.y * 0.5))
		_click(transform * Vector2(slot_button.size.x + 2, slot_button.size.y * 0.5))
		_expect(clicks[0] == 1, tag + "building mouse input uses the mounted button's scaled bounds")
		root.size = Vector2i(1600, 813)
		await process_frame
		var picker: Control = buildings._picker
		_expect(picker.get_meta("eu4_name") == "select_building" and picker.position == Vector2(11 if changed else 7, 7),
			tag + "813px chooses the small picker and reads its independent position")
		buildings.show_picker()
		var small_picker := picker
		root.size.y = 814
		await process_frame
		picker = buildings._picker
		_expect(picker.get_meta("eu4_name") == "select_building_large" and picker.visible and not small_picker.visible
			and picker.is_ancestor_of(buildings._grid), tag + "814px moves the open grid into the large picker")
		ui.set_layout_resolution(Vector2(1600, 900))
		var overview: Control = province.view.get_control("buildings_window")
		var picker_position := (overview.get_global_transform().affine_inverse() * picker.get_global_transform()).origin
		_expect(picker_position.is_equal_approx(Vector2(544 if changed else 7, 7)), tag + "building picker follows the declared parent anchor after resizing")
		province._original._apply_building_visibility()
		var grid_host: Control = province.view.get_control("general_buildings_window")
		_expect(picker.is_visible_in_tree() and not grid_host.is_visible_in_tree(), tag + "opening the picker replaces the overview")
		province._original.close_building_picker()
		_expect(not picker.is_visible_in_tree() and grid_host.is_visible_in_tree(), tag + "closing the picker restores the overview")
		_expect(province._colonial != null, tag + "colonisationpanel.gui mounts")
		if province._colonial != null:
			var colony: UiRuntime = province._colonial.ui
			var art := colony.view.get_control("background") as TextureRect
			_expect(art.position == Vector2(-21 if changed else -9, -138) and art.texture != null,
				tag + "colony background preserves the declared position and uses EU4 art")
			_expect(_motion(colony.focus) == Vector2(-470 if changed else -500, 0), tag + "colony uses the declared hide endpoint")
			province._colonial._present_native_rating("aggressiveness", 3)
			var entry := colony.view.get_control("aggressiveness_box").get_child(0) as Control
			var icon := colony.view.get_control_in(entry, "aggressiveness_icon") as TextureRect
			_expect(icon != null and icon.position.x == (4 if changed else 0) and icon.texture != null,
				tag + "colony clones aggressiveness_window and uses the authored child")
	province.free()
	root.size = Vector2i(1280, 720)
	await process_frame

	var siege = _siege_script.new()
	root.add_child(siege)
	siege.setup(directory)
	_expect(siege.available, tag + "siege.gui mounts")
	if siege.available:
		siege.fit_panel(Vector2(1280, 440), 1.0)
		var art: TextureRect = siege.view.get_control("siege_attacker_bg")
		var extent := 568.0 - art.position.y
		_expect(art.position == Vector2(-6, -31 if changed else -18) and art.texture != null
			and siege.scale.is_equal_approx(Vector2.ONE * (440.0 / extent)), tag + "siege fits the rendered background bounds")
		_expect(_motion(siege.focus) == Vector2(-522 if changed else -490, 0), tag + "siege uses the declared hide endpoint")
		var requested := [0]
		siege.province_requested.connect(func() -> void: requested[0] += 1)
		UiRuntime.WINDOW_MOTION.set_immediate(siege.focus, true)
		_expect(siege.try_shortcut(KEY_K if changed else KEY_V) and requested[0] == 1,
			tag + "siege action follows the original shortcut declaration")
	siege.free()

	var economy = _economy_script.new()
	root.add_child(economy)
	economy.setup(directory, Vector2(-7, 130))
	_expect(economy.runtime.source_file == "interface/countryeconomyview.gui" and economy.motion_definition() != null,
		tag + "countryeconomyview.gui mounts instead of the fallback")
	if economy.motion_definition() != null:
		var list: Control = economy.view.get_control("incomes_listbox")
		_expect(list.size.x == (189 if changed else 180), tag + "income list keeps its declared width")
		var income := list.get_node("Items").get_child(0) as Control
		var rate: Control = economy.view.get_control_in(income, "value2")
		var amount: Control = economy.view.get_control_in(income, "value")
		_expect(rate.position.x == (120.0 if changed else 98.0) and rate.size.x == 92.0
			and amount.position.x == (195.0 if changed else 174.0) and amount.size.x == 46.0,
			tag + "economy clones EU4 budget columns without overriding their coordinates")
		_expect(_motion(economy.motion_definition()) == Vector2(-630 if changed else -600, 0), tag + "economy uses the declared hide endpoint")
		economy.runtime._bindings.unbind()
		await process_frame
		if not changed:
			_check_baked_maintenance_rails(economy, tag)
			_check_budget_text(economy, tag)
		var slider := economy.view.get_control("slider") as HSlider
		var frame := slider.get_parent() as Control
		var minus := economy.view.get_control_in(frame, "upButton") as Button
		var plus := economy.view.get_control_in(frame, "downButton") as Button
		var track := economy.view.get_control_in(frame, "TrackButton") as Button
		var thumb := economy.view.get_control_in(frame, "SliderButton") as Button
		_expect(minus != null and plus != null and minus.get_parent() == frame and
			(not changed or minus.size == Vector2(19, 12)), tag + "maintenance arrows use the declared children and hitboxes")
		_expect(track != null and thumb != null and track.visible and thumb.visible and track.get_index() < thumb.get_index() and
			_button_pixels(track).has_area() == changed and _button_pixels(thumb).has_area() and
			(not changed or track.get_rect() == Rect2(23, 3, 156, 11) and thumb.size == Vector2(21, 14)),
			tag + "maintenance thumb appears above the loaded track at the declared geometry")
		if thumb != null and track != null and minus != null and plus != null:
			economy.scale = Vector2.ONE * (0.85 if changed else 1.25)
			slider.value = 500
			var commands: Array[Dictionary] = []
			economy.runtime.bind_sheet({"ACTIONS": {"maintenance_slider": _economy_script.ACTIONS.maintenance_slider}},
				economy._context, func(kind: String, args: Dictionary) -> Dictionary:
					commands.append({"kind": kind, "ratio": args.ratio_permille})
					return {"ok": true})
			_click(minus.get_global_transform_with_canvas() * _button_pixels(minus).get_center())
			_expect(slider.value == 500 - slider.step, tag + "minus follows the scaled arrow art")
			_click(plus.get_global_transform_with_canvas() * _button_pixels(plus).get_center())
			_expect(slider.value == 500, tag + "plus follows the scaled arrow art")
			slider.set_value_no_signal(slider.min_value)
			await process_frame
			_expect(is_equal_approx(thumb.position.x, slider.position.x) and
				(not changed or is_equal_approx(thumb.position.y, 3.5) and is_equal_approx(slider.position.x, 30.0)),
				tag + "dynamic thumb retains its own position offset")
			var pixels := _button_pixels(thumb)
			var drag_start := thumb.get_global_transform_with_canvas() * Vector2(pixels.get_center().x, pixels.position.y + 1.0)
			var drag_end := drag_start + Vector2(slider.size.x * economy.scale.x * 0.6, 0)
			_mouse_button(drag_start, true)
			var motion := InputEventMouseMotion.new()
			motion.button_mask = MOUSE_BUTTON_MASK_LEFT
			motion.position = drag_end
			motion.global_position = drag_end
			motion.relative = drag_end - drag_start
			root.push_input(motion, true)
			_expect(commands.size() == 2, tag + "drag previews without sending commands")
			_mouse_button(drag_end, false)
			_expect(slider.value > 500 and slider.value <= slider.max_value and
				thumb.position.x > slider.position.x, tag + "drag follows the rendered rail and ends once")
			_expect(commands == [{"kind": "set_army_maintenance", "ratio": 490}, {"kind": "set_army_maintenance", "ratio": 500},
				{"kind": "set_army_maintenance", "ratio": int(slider.value)}], tag + "arrows and completed drag commit army maintenance")
	economy.free()


func _check_baked_maintenance_rails(economy: Control, tag: String) -> void:
	var view: UiView = economy.view
	var background := view.get_control("background") as TextureRect
	var image := background.texture.get_image()
	var rows := view.get_control("expenses_listbox").get_node("Items").get_children()
	var rail_centers := [267, 300, 333, 366, 401]
	for index in rail_centers.size():
		var row := rows[rows.size() - rail_centers.size() + index] as Control
		var frame := view.get_control_in(row, "slider_frame")
		var thumb := view.get_control_in(frame, "SliderButton") as Button
		var minus := view.get_control_in(frame, "upButton") as Button
		var plus := view.get_control_in(frame, "downButton") as Button
		var control: HSlider
		for child in frame.get_children():
			if child is HSlider:
				control = child
				break
		var to_background := background.get_global_transform().affine_inverse()
		var y: int = rail_centers[index]
		var x := roundi((to_background * frame.get_global_transform() * (frame.size * 0.5)).x)
		_expect(image.get_pixel(x, y).get_luminance() < image.get_pixel(x, y - 3).get_luminance() and
			image.get_pixel(x, y).get_luminance() < image.get_pixel(x, y + 3).get_luminance(),
			tag + "rail %d is painted on the actual background" % index)
		for arrow: Button in [minus, plus]:
			var arrow_center := to_background * arrow.get_global_transform() * _button_pixels(arrow).get_center()
			_expect(is_equal_approx(arrow_center.y, y), tag + "arrow pixels align with painted rail %d" % index)
		_expect(control.editable == (index == 3) and minus.disabled == (index != 3) and plus.disabled == (index != 3),
			tag + "only army maintenance is editable")
		for fraction in [0.0, 0.5, 1.0]:
			control.ratio = fraction
			var center := to_background * thumb.get_global_transform() * _button_pixels(thumb).get_center()
			var expected_x := lerpf(minus.get_global_position().x + minus.size.x + thumb.size.x * 0.5,
				plus.get_global_position().x - thumb.size.x * 0.5, fraction) - background.get_global_position().x
			_expect(center.is_equal_approx(Vector2(expected_x, y)),
				tag + "thumb crosses painted rail %d at %s" % [index, fraction])


func _button_pixels(button: Button) -> Rect2:
	var style := button.get_theme_stylebox("normal") as StyleBoxTexture
	var image := style.texture.get_image()
	var bounds := Rect2(image.get_used_rect())
	var ratio := button.size / Vector2(image.get_size())
	return Rect2(bounds.position * ratio, bounds.size * ratio)


func _check_budget_text(economy: Control, tag: String) -> void:
	var view: UiView = economy.view
	var background := view.get_control("background") as TextureRect
	var expenses := view.get_control("expenses_listbox").get_node("Items").get_children()
	var income := view.get_control("incomes_listbox").get_node("Items").get_children()
	economy._sync_budget({"army_maintenance": 6.25, "monthly_tax": 8.74, "total_income": 15.23, "total_expense": 11.25})
	for factor in [0.85, 1.25]:
		economy.scale = Vector2.ONE * factor
		var to_pixels := background.get_global_transform().affine_inverse()
		for index in range(5, expenses.size()):
			var row := expenses[index] as Control
			var thumb := view.get_control_in(row, "SliderButton") as Button
			var arrow := view.get_control_in(row, "upButton") as Button
			var limit := minf((to_pixels * thumb.get_global_transform() * _button_pixels(thumb)).position.y,
				(to_pixels * arrow.get_global_transform() * _button_pixels(arrow)).position.y)
			for name in ["name", "value"]:
				var ink := _bitmap_ink(view.get_control_in(row, name), to_pixels)
				_expect(ink.has_area() and (ink.end.y < limit or is_equal_approx(ink.end.y, limit)),
					tag + "maintenance %d %s clears its slider at %s" % [index, name, factor])
		for pair in [[income[10], 329, 346], [expenses[3], 209, 226]]:
			var label := view.get_control_in(pair[0], "name") as RichTextLabel
			var ink := _bitmap_ink(label, to_pixels)
			_expect(ink.has_area() and ink.position.y >= pair[1] and ink.end.y <= pair[2],
				tag + "%s fits its painted row at %s" % [label.get_parsed_text(), factor])
		var income_list := view.get_control("incomes_listbox") as ScrollContainer
		var amount := view.get_control_in(income[0], "value") as RichTextLabel
		var amount_ink := _bitmap_ink(amount, income_list.get_global_transform().affine_inverse())
		var clip: Rect2 = _economy_script.ART._budget_clip_rect(income_list)
		_expect(amount.get_parsed_text() == "8.74" and amount_ink.has_area() and amount_ink.position.x > income_list.size.x
			and clip.grow(0.001).encloses(amount_ink) and clip.size.y == income_list.size.y and income_list.clip_contents
			and income_list.draw.is_connected(_economy_script.ART._fit_budget_clip.bind(income_list)),
			tag + "income amount clears nominal list width and keeps vertical clipping at %s" % factor)
		for pair in [["window_title", 85, 124], ["incomes_total", 385, 410], ["expenses_total", 411, 434]]:
			var ink := _bitmap_ink(view.get_control(pair[0]), to_pixels)
			_expect(ink.has_area() and ink.position.y >= pair[1] and ink.end.y <= pair[2],
				tag + "%s fits its painted field at %s" % [pair[0], factor])
	economy.scale = Vector2.ONE


func _bitmap_ink(label: RichTextLabel, to_pixels: Transform2D) -> Rect2:
	var font := label.get_theme_font("normal_font") as FontFile
	var face := label.get_theme_font_size("normal_font_size")
	var cache := Vector2i(face, 0)
	var atlas := font.get_texture_image(0, cache, 0)
	var text := label.get_parsed_text()
	var width := font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, face).x
	var pen := Vector2(0.0, font.get_ascent(face))
	if label.horizontal_alignment == HORIZONTAL_ALIGNMENT_RIGHT:
		pen.x = label.size.x - width
	elif label.horizontal_alignment == HORIZONTAL_ALIGNMENT_CENTER:
		pen.x = (label.size.x - width) * 0.5
	var bounds := Rect2()
	for code in text.to_utf32_buffer().to_int32_array():
		var glyph := font.get_glyph_index(face, code, 0)
		var source := Rect2i(font.get_glyph_uv_rect(0, cache, glyph))
		if source.has_area():
			var used := Rect2(atlas.get_region(source).get_used_rect())
			if used.has_area():
				used.position += pen + font.get_glyph_offset(0, cache, glyph)
				bounds = bounds.merge(used) if bounds.has_area() else used
		pen.x += font.get_glyph_advance(0, face, glyph).x
	return to_pixels * label.get_global_transform() * bounds


func _check_fallback() -> void:
	var province = _province_script.new()
	var economy = _economy_script.new()
	root.add_child(province)
	root.add_child(economy)
	province.setup("")
	economy.setup("")
	_expect(not province.uses_eu4_window() and province.runtime.source_file == "m1.province", "missing source retains province fallback")
	_expect(economy.motion_definition() == null and economy.runtime.source_file == "m1.economy", "missing source retains economy fallback")
	province.free()
	economy.free()


func _motion(control: Control) -> Vector2:
	return control.get_meta("ui_window_motion", {}).get("offset", Vector2.ZERO)


func _click(point: Vector2) -> void:
	for pressed in [true, false]:
		_mouse_button(point, pressed)


func _mouse_button(point: Vector2, pressed: bool) -> void:
	var event := InputEventMouseButton.new()
	event.button_index = MOUSE_BUTTON_LEFT
	event.pressed = pressed
	event.position = point
	event.global_position = point
	root.push_input(event, true)


func _expect(ok: bool, label: String) -> void:
	if not ok:
		_failures.append(label)
