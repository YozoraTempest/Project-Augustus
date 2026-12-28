# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

var failed := false


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() != 1:
		printerr("Expected: <EU4 directory>")
		quit(2)
		return
	var builder := UiBuilder.new()
	builder.assets = UiFontCache.new(AugustusAssetBridge.new())
	builder.assets.use_directory(args[0])
	var host := Control.new()
	host.size = Vector2(200, 96)
	root.add_child(host)
	var spec := UiSpec.list("choices")
	await _check_list(builder.build_node(spec, host) as ScrollContainer)
	var declared := spec.duplicate()
	declared.source_type = "listBoxType"
	declared.extensions = [_bar_field("standardlistbox_slider")]
	await _check_list(builder.build_node(declared, host) as ScrollContainer)
	var panel := UiBuilder.stock_scroll(builder.assets)
	host.add_child(panel)
	panel.size = host.size
	var wide := Control.new()
	wide.custom_minimum_size = Vector2(panel.size.x * 2, 1)
	panel.add_child(wide)
	await process_frame
	await process_frame
	var horizontal := panel.get_h_scroll_bar()
	_check(horizontal.visible and horizontal.has_theme_icon_override("increment") and not panel.get_v_scroll_bar().visible,
		"Wide native panel must show only a stock horizontal bar")
	panel.free()
	var label := builder.build_node(UiSpec.text("details", {
		"extensions": [_bar_field("standardtext_slider")],
	}), host) as RichTextLabel
	label.text = "Long text\n".repeat(20)
	await process_frame
	label.get_content_height()
	var bar := label.get_v_scroll_bar()
	_check(bar.visible and bar.has_theme_icon_override("increment"), "Missing declared text scrollbar")
	label.text = "Short"
	await process_frame
	label.get_content_height()
	_check(not bar.visible, "Fitting text retained its scrollbar")
	host.free()
	await process_frame
	if not failed:
		print("AUGUSTUS_CI_STOCK_OVERFLOW_CHECK_OK")
	quit(1 if failed else 0)


func _bar_field(value: String) -> Dictionary:
	return {"key": "scrollbarType", "value": {"type": "string", "value": value}}


func _check_list(scroll: ScrollContainer) -> void:
	var content := Control.new()
	scroll.get_node("Items").add_child(content)
	var bar := scroll.get_v_scroll_bar()
	await process_frame
	await process_frame
	_check(not bar.visible, "Empty list showed a scrollbar")
	content.custom_minimum_size.y = scroll.size.y * 3
	await process_frame
	await process_frame
	_check(bar.visible and bar.has_theme_icon_override("increment"), "Expanded list lacks a stock scrollbar")
	scroll.scroll_vertical = int(bar.max_value)
	await process_frame
	_check(scroll.scroll_vertical > 0 and is_equal_approx(bar.value + bar.page, bar.max_value),
		"Expanded list cannot reach its last row")
	content.custom_minimum_size.y = 1
	await process_frame
	await process_frame
	_check(not bar.visible and scroll.scroll_vertical == 0, "Shrinking list left a stale range")
	scroll.free()


func _check(ok: bool, message: String) -> void:
	if not ok:
		failed = true
		printerr(message)
