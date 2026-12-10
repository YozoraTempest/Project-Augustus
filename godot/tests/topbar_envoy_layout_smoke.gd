# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

var _failures: Array[String] = []


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var directory := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
	if directory.is_empty():
		printerr("Set AUGUSTUS_TEST_EU4_DIR to the installed EU4 directory.")
		quit(2)
		return
	root.size = Vector2i(1280, 720)
	await _check(directory, 821, "vic_18")
	# 测试副本把 icon_diplomat 的 x 改到 833，并替换最后一条字体声明。
	var variant := OS.get_environment("AUGUSTUS_TEST_EU4_LAYOUT_VARIANT")
	if not variant.is_empty():
		await _check(variant, 833, "Main_14_black")
	for failure in _failures:
		printerr("[TOPBAR_ENVOY_LAYOUT] ", failure)
	if _failures.is_empty():
		print("[TOPBAR_ENVOY_LAYOUT] PASS")
	quit(int(not _failures.is_empty()))


func _check(directory: String, portrait_x: float, font_name: String) -> void:
	var opened := [0]
	var bar: Control = load("res://scenes/game/binders/topbar_binder.gd").new()
	root.add_child(bar)
	bar.setup(directory, Callable(), Callable(), func() -> void: opened[0] += 1)
	bar.layout_hud(Vector2(root.size), 0.75)
	var session := root.get_node("GameSession")
	bar.runtime._context.apply_patch("diplomacy.country", {"diplomats_available": 2, "diplomats_total": 2})
	await process_frame
	var label := bar.view.get_control("text_diplomats") as RichTextLabel
	var portrait := bar.view.get_control("open_diplomacy") as Button
	_expect(label != null and portrait != null, "外交官数字和头像已加载")
	if label != null and portrait != null:
		var font: Font = session.ui_font_cache.font_for(font_name)
		_expect(font != null and label.get_theme_font("normal_font") == font,
			"外交官数字采用最后一条 font 声明：%s" % font_name)
		_expect(label.get_parsed_text() == "2/2" and label.get_rect() == Rect2(814, 34, 42, 32)
			and label.horizontal_alignment == HORIZONTAL_ALIGNMENT_CENTER, "外交官数字保留原版字盒和对齐")
		var style := portrait.get_theme_stylebox("normal") as StyleBoxTexture
		_expect(style != null and portrait.position == Vector2(portrait_x, 9)
			and portrait.size == style.texture.get_size(), "外交官头像跟随声明坐标和素材尺寸")
		var transform := portrait.get_global_transform_with_canvas()
		_click(transform * Vector2(-2, portrait.size.y * 0.5))
		_click(transform * Vector2(2, portrait.size.y * 0.5))
		_expect(opened[0] == 1, "外交页只在缩放后的头像边界内打开")
	bar.free()


func _click(point: Vector2) -> void:
	for pressed in [true, false]:
		var event := InputEventMouseButton.new()
		event.button_index = MOUSE_BUTTON_LEFT
		event.pressed = pressed
		event.position = point
		event.global_position = point
		root.push_input(event, true)


func _expect(ok: bool, label: String) -> void:
	if not ok:
		_failures.append(label)
