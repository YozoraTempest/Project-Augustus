# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const Layout := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")
const ENTRY := "gov_view_modifier_entry"
const ROW := "gov_view_modifierviewitem"
const BUTTON := "modifier_view_button"
const LIST := "modifier_listbox"

var _view: UiView
var _panel: Control
var _boxes: Array[BoxContainer] = []
var _tag := ""
var _directory: String
var _back_y: float


static func slots(children: Array = []) -> Array:
	var names := ["modifiers_title", BUTTON, "modifier_view"]
	if children.is_empty():
		names.append_array(["modifiers_box_1", "modifiers_box_2", "modifiers_box_3", "modifiers_box_4"])
	for child: Dictionary in children:
		if str(child.name).begins_with("modifiers_box_"):
			names.append(child.name)
	return names


static func templates() -> Array:
	return [ENTRY, ROW]


func setup(runtime: UiRuntime, directory: String) -> void:
	_view = runtime.view
	_directory = directory
	_tag = GameSession.get_player_country()
	_panel = _view.get_control("modifier_view")
	var box := _view.get_control("modifiers_box_1") as BoxContainer
	while box != null:
		_boxes.append(box)
		box.sort_children.connect(UiListController.fit_template_overlap.bind(box, null))
		box = _view.get_control("modifiers_box_%d" % (_boxes.size() + 1)) as BoxContainer
	if _panel == null:
		return
	_panel.hide()
	var overlay := _view.get_control_in(_panel, "gov_panel_overlay")
	if overlay != null:
		overlay.mouse_filter = Control.MOUSE_FILTER_STOP
	var list := _view.get_control_in(_panel, LIST) as ScrollContainer
	if list != null:
		list.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	var back := _view.get_control_in(_panel, "back_button")
	if back != null:
		_back_y = back.position.y
	runtime.layout_resolution_changed.connect(_fit_band)
	_fit_band(runtime.layout_resolution)
	_view.bind_button_in_any(_panel, ["back_button"], close)
	if _view.has_control(BUTTON):
		_view.bind_button(BUTTON, _toggle)
		GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control(BUTTON),
			GameSession.assets.localise_eu4("COUNTRY_MODIFIERS"))


func _fit_band(resolution: Vector2) -> void:
	var band := ""
	var extension := 0.0
	for candidate: String in ["huge", "large"]:
		var marker := _view.runtime.position_marker("gov_view_scaling_%s_min_inc" % candidate)
		if resolution.y >= marker.x:
			band = candidate
			extension = marker.y
			break
	var overlay := _view.get_control_in(_panel, "gov_panel_overlay") as TextureRect
	if overlay != null and not overlay.has_meta("ui_layout_source"):
		var base: String = overlay.get_meta("eu4_sprite", "")
		var sprite := base.trim_suffix("_bg") + "_" + band + "_bg" if not band.is_empty() else base
		var art := _view.runtime.font_cache.texture_for(sprite)
		if art == null and sprite != base:
			art = _view.runtime.font_cache.texture_for(base)
		if art != null:
			overlay.texture = art
			Layout.fit_intrinsic_art(overlay, art)
	var list := _view.get_control_in(_panel, LIST)
	if list != null and not list.has_meta("ui_layout_source"):
		var box: Vector2 = list.get_meta("eu4_box")
		list.size.y = box.y + extension
	var back := _view.get_control_in(_panel, "back_button")
	if back != null and not back.has_meta("ui_layout_source"):
		back.position.y = _back_y + extension


func _toggle() -> void:
	if not close():
		UiRuntime.set_window_shown(_panel, true)
		present({})


func close() -> bool:
	if not UiRuntime.is_window_shown(_panel):
		return false
	UiRuntime.set_window_shown(_panel, false)
	return true


func present(change: Dictionary) -> void:
	if _view == null:
		return
	var tag := GameSession.get_player_country()
	if tag != _tag or change.get("reset", false):
		close()
		_tag = tag
	var expanded := UiRuntime.is_window_shown(_panel)
	var data: Dictionary = GameSession.session.get_country_modifier_overview(expanded) if not tag.is_empty() else {}
	if data.get("tag", "") != tag:
		data = {}
	if _view.has_control(BUTTON):
		_view.set_disabled(BUTTON, data.is_empty())
	_bind_icons(data.get("icons", []))
	if data.is_empty():
		close()
	elif expanded:
		_view.set_text_in_any(_panel, ["description"], data.title)
		var rows: Array = data.rows
		var fetch := func(first: int, count: int) -> Array: return rows.slice(first, first + count)
		_view.bind_window(LIST, ROW, rows.size(), fetch, _bind_row, _panel)


func _bind_icons(items: Array) -> void:
	var template := _view.runtime.top_level_template(ENTRY)
	if template == null:
		return
	var cell: Vector2 = template.get_meta("eu4_box", template.size)
	var first := 0
	for index in _boxes.size():
		var box := _boxes[index]
		var size: Vector2 = box.get_meta("eu4_box", box.size)
		var gap := int(box.get_meta("spacing", 0))
		var capacity := maxi(1, floori((size.x + gap) / maxf(1.0, cell.x + gap)))
		var remaining := ceili(float(items.size() - first) / (_boxes.size() - index))
		var end := mini(items.size(), first + maxi(capacity, remaining))
		_view.bind_keyed_list(box.get_meta("eu4_name"), ENTRY, items.slice(first, end), "id", _bind_icon)
		first = end


func _bind_icon(row: Control, item: Dictionary) -> void:
	row.custom_minimum_size = row.get_meta("eu4_box", row.size)
	_set_icon(row, "icon", item)
	GameSession.ui_tooltip_manager.set_text_tooltip(row, item.tooltip)


func _bind_row(row: Control, item: Dictionary) -> void:
	var box: Vector2 = row.get_meta("eu4_box", row.size)
	row.custom_minimum_size = Vector2(0.0, box.y if box.y > 0.0 else row.size.y)
	_view.runtime.clip_template_list_cross_axis(row)
	var label := _view.get_control_in(row, "modifier_text")
	_view.set_control_text(label, item.text)
	GameSession.ui_tooltip_manager.set_text_tooltip(label, item.tooltip)
	_set_icon(row, "modifier_icon", item)


func _set_icon(row: Control, slot: String, item: Dictionary) -> void:
	var icon := _view.get_control_in(row, slot) as TextureRect
	if icon == null:
		return
	var cache := _view.runtime.font_cache
	var key := str(item.icon)
	var art := cache.texture_for("GFX_idea_" + key)
	if art == null:
		art = cache.texture_for("GFX_modifier_" + key)
	if art == null and key.is_valid_filename():
		art = cache.texture_from_path(_directory.path_join("gfx/interface/ideas_EU4/%s.dds" % key))
	if art == null:
		art = cache.texture_for(icon.get_meta("eu4_sprite", "GFX_idea_unknown"))
	icon.texture = art
	Layout.fit_intrinsic_art(icon, art)
	GameSession.ui_tooltip_manager.set_text_tooltip(icon, item.tooltip)
