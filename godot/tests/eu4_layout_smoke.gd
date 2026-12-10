# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

var _failed := false

func _initialize() -> void:
	call_deferred("_check_layout")

func _check_layout() -> void:
	var runtime := UiRuntime.new()
	root.add_child(runtime)
	var document := _document()
	runtime.open_spec(document, LayoutArt.new())
	var panel := runtime.view.get_control("panel")
	var label := runtime.view.get_control("label") as RichTextLabel
	var art := runtime.view.get_control("art") as TextureRect

	runtime.fit_window(Vector2(960, 540), 0.5)
	_expect(panel.position == Vector2(20, 230), "低分辨率使用原版展开坐标")
	_expect(panel.get_meta("ui_window_motion", {}).get("offset") == Vector2(-470, 0), "低分辨率读取原版收起端点")
	_expect(label.position == Vector2(135, 14) and label.size == Vector2(40, 30), "父窗口右边缘、origo 和文本边距共同决定文字位置")
	_expect(art.size == Vector2(40, 30), "低分辨率按选中的贴图尺寸绘制")
	label.text = "绑定内容"

	runtime.fit_window(Vector2(960, 540), 0.5, Vector2(1920, 1080))
	_expect(panel.position == Vector2(20, 260), "根据实际分辨率而非逻辑宿主选中规则")
	_expect(panel.get_meta("ui_window_motion", {}).get("offset") == Vector2(-520, 0), "切换规则重读动画端点")
	_expect(label.position == Vector2(325, 14) and label.size == Vector2(50, 42), "父窗口宽度变化同步影响子控件的锚点")
	_expect(label.text == "绑定内容", "切换布局不重建控件或清空绑定")
	_expect(art.size == Vector2(40, 65), "窗口调整后在原控件上换成对应的贴图")

	runtime.set_layout_resolution(Vector2(960, 749))
	_expect(panel.position == Vector2(20, 230) and art.size == Vector2(40, 30), "嵌入页可只更新条件分辨率并恢复低分辨率规则")

	runtime.free()
	quit(int(_failed))

func _document() -> Dictionary:
	var document := UiSpec.document("test/layout", [
		UiSpec.slot_anchor("panel", {"mode": _absolute("UPPER_LEFT", Vector2.ZERO, Vector2(200, 50)),
			"extensions": [
				_field("animation_type", "decelerated"), _field("animation_time", 150),
				_object("if_resolution", [_point("show_position", 20, 230), _point("hide_position", -450, 230)]),
				_object("IF_RESOLUTION", [_point("show_position", 20, 260), _point("hide_position", -500, 260)]),
			],
			"responsive_rules": [_rule(null, 749, null), _rule(750, null, {"x": 400})]},
			[
				UiSpec.text("label", {"mode": _absolute("UPPER_RIGHT", Vector2(-20, 10), null, {"x": 50, "y": 30}),
					"extensions": [_field("origo", "UPPER_RIGHT"), _point("borderSize", 5, 4),
						_object("if_resolution", [_field("maxWidth", 60), _field("maxHeight", 42)])],
					"responsive_rules": [_rule(750, null, null)]}),
				UiSpec.icon("art", {"mode": _absolute("UPPER_LEFT", Vector2.ZERO, null),
					"extensions": [_object("if_resolution", [_field("spriteType", "small")]),
						_object("if_resolution", [_field("spriteType", "large")])],
					"responsive_rules": [_rule(null, 749, null), _rule(750, null, null)]}),
			]),
	]).duplicate(true)
	document.coordinate_space = "baseline_1080"
	document.roots[0].kind = "window"
	return document

func _absolute(anchor: String, position: Vector2, size: Variant, max_size: Dictionary = {}) -> Dictionary:
	return {"kind": "absolute", "anchor": anchor, "position": {"x": position.x, "y": position.y},
		"size": {"x": size.x, "y": size.y} if size is Vector2 else null, "max_size": max_size,
		"show_position": null, "hide_position": null, "fullscreen": false}

func _rule(minimum: Variant, maximum: Variant, size: Variant) -> Dictionary:
	return {"min_width": null, "max_width": null, "min_height": minimum, "max_height": maximum,
		"offset_override": null, "size_override": size}

func _field(key: String, value: Variant) -> Dictionary:
	return {"key": key, "value": {"type": "integer" if value is int else "atom", "value": value}}

func _object(key: String, fields: Array) -> Dictionary:
	return {"key": key, "value": {"type": "object", "value": fields}}

func _point(key: String, x: int, y: int) -> Dictionary:
	return _object(key, [_field("x", x), _field("y", y)])

func _expect(ok: bool, label: String) -> void:
	if not ok:
		_failed = true
		push_error(label)

class LayoutArt extends UiFontCache:
	func texture_for(sprite_name: String) -> Texture2D:
		return ImageTexture.create_from_image(Image.create_empty(40, 65 if sprite_name == "large" else 30, false, Image.FORMAT_RGBA8))
