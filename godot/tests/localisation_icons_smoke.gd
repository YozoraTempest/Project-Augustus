# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

const COIN := "GFX_icon_font_gold"
const LOBBY_TOOLTIP := preload("res://scenes/country_select/lobby_tooltip.gd")
var _failures: Array[String] = []

func _initialize() -> void:
	_run.call_deferred()

func _run() -> void:
	var directory := OS.get_environment("AUGUSTUS_EU4_DIR")
	if directory.is_empty():
		directory = "D:/Steam/steamapps/common/Europa Universalis IV"
	var game = root.get_node("GameSession")
	var error: String = game.load_game(directory)
	if error.is_empty():
		error = game.start_game("ENG")
	if not error.is_empty():
		printerr(error)
		quit(1)
		return

	var economy = load("res://scenes/game/binders/economy_view_binder.gd").new()
	root.add_child(economy)
	economy.setup(directory)
	await create_timer(0.0).timeout
	var view: UiView = economy.view
	var assets: AugustusAssetBridge = game.assets
	var cache: UiFontCache = game.ui_font_cache
	var quote := view.get_control("take_loan_sum") as RichTextLabel
	_expect(quote != null and assets.localisation_source("TAKE_LOAN_SUM").contains("¤"), "原版 TAKE_LOAN_SUM 应用于经济窗口")
	if quote != null:
		var quote_segments: Array = quote.get_meta("ui_rich_segments")
		_expect(_sprites(quote) == [COIN] and "¤" not in quote.get_parsed_text()
			and quote_segments[0].kind == "push_color", "借款报价显示彩色金额和金币，不显示占位符")

	var loan_source := view.get_control("take_loan") as BaseButton
	loan_source.pressed.emit()
	await create_timer(0.0).timeout
	var rows := view.get_control("loans_listbox").get_node("Items")
	var repayment := view.get_control_in(rows.get_child(0), "loan_amount_interest") as RichTextLabel if rows.get_child_count() else null
	_expect(repayment != null and _sprites(repayment) == [COIN] and "¤" not in repayment.get_parsed_text(),
		"真实借款产生的还款明细显示一枚金币")

	var texture := cache.inline_icon(COIN)
	var path: String = str(assets.resolve_eu4_sprite(COIN).get("absolute_path", "")).replace("\\", "/")
	var coin_pixels := 0
	if texture != null:
		var pixels := texture.get_image()
		for y in pixels.get_height():
			for x in pixels.get_width():
				var pixel := pixels.get_pixel(x, y)
				if pixel.a > 0.5 and pixel.r > pixel.b + 0.15 and pixel.g > pixel.b + 0.1:
					coin_pixels += 1
	_expect(path.get_file().get_basename() == "icon_gold_font" and coin_pixels > 10, "共享图标缓存加载原版金币纹理，金色实像素=%s，路径=%s" % [coin_pixels, path])

	var probe := RichTextLabel.new()
	probe.autowrap_mode = TextServer.AUTOWRAP_OFF
	root.add_child(probe)
	var prefix := "前§Y12.5§!"
	var suffix := "后 ABC XYZ £not_an_icon£"
	UiRichText.set_source(probe, prefix + "中£adm£/£dip,§G20§!" + suffix, cache)
	var width_without_coins := probe.get_content_width()
	UiRichText.set_source(probe, prefix + "¤中£adm£/£dip,§G20§!¤" + suffix, cache)
	var segments: Array = probe.get_meta("ui_rich_segments")
	_expect(_sprites(probe) == [COIN, "GFX_text_adm", "GFX_text_dip", COIN]
		and segments[1].kind == "push_color" and segments[2].text == "12.5"
		and segments[3].kind == "pop_color"
		and probe.get_parsed_text().ends_with(suffix), "中英文、重复金币、相邻颜色和数字、其他图标以及未知标记均保留原位置")
	_expect(probe.get_content_width() >= width_without_coins + 2 * probe.get_theme_font_size("normal_font_size"),
		"两枚金币在 Godot 富文本行内占据各自的真实图片宽度")
	_expect(assets.localise_eu4("TAKE_LOAN_SUM") == assets.localisation_source("TAKE_LOAN_SUM"), "旧字符串接口仍返回原标记")

	var tooltip := LOBBY_TOOLTIP.new()
	root.add_child(tooltip)
	tooltip.setup(economy.runtime, directory)
	var confirm_text := String(assets.localisation_source("CV_TAKE_LOAN_CONFIRM_TEXT")).replace("$VAL$", "40").replace("$FEE$", "8")
	tooltip.bind_tip(loan_source, confirm_text)
	loan_source.mouse_entered.emit()
	var long_extent: Vector2 = tooltip._label.size
	_expect(tooltip.visible and _sprites(tooltip._label) == [COIN, COIN]
		and "40" in tooltip._label.get_parsed_text() and "8" in tooltip._label.get_parsed_text()
		and long_extent.x <= 364.0,
		"带两枚金币的原版长提示保持最大宽度")
	tooltip.bind_tip(loan_source, "40¤ 8¤\nNext line")
	_expect(_sprites(tooltip._label) == [COIN, COIN] and tooltip._label.get_line_count() == 2
		and tooltip._label.get_content_width() <= tooltip._label.size.x,
		"提示框按金币和最长行定宽，不增加换行")
	_expect(long_extent.y > tooltip._label.size.y, "原版长提示换行后高于两行短提示：%s > %s" % [long_extent, tooltip._label.size])

	tooltip.free()
	probe.free()
	economy.free()
	print("[LOCALISATION_ICONS] ", "PASS" if _failures.is_empty() else _failures)
	quit(0 if _failures.is_empty() else 1)

func _sprites(label: RichTextLabel) -> Array[String]:
	var result: Array[String] = []
	for segment: Dictionary in label.get_meta("ui_rich_segments", []):
		if segment.kind == "icon":
			result.append(segment.sprite)
	return result

func _expect(passed: bool, message: String) -> void:
	if not passed:
		_failures.append(message)
	print("[LOCALISATION_ICONS] ", "PASS " if passed else "FAIL ", message)
