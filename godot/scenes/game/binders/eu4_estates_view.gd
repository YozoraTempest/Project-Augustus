# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested
signal province_requested(province_id: int)

const SOURCE := "interface/countryestatesview.gui"
const PRIVILEGES_SOURCE := "interface/estate_privileges.gui"
const ROOT := "countryestatesview"
const ESTATE_ITEM := "estate_item"
const SHARE_ITEM := "estate_dev_share_item"
const INTERACTION_ITEM := "crown_land_interaction_item"
const PRIVILEGE_ITEM := "estate_privilege_item"
const PRIVILEGE_ENTRY := "estate_privilege_entry"
const PRIVILEGES_WINDOW := "estate_privileges_window"
const DIRTY := AugustusSession.DIRTY_ESTATES | AugustusSession.DIRTY_MODIFIERS
const Layout := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")
const Drag := preload("res://ui/runtime/ui_window_drag.gd")
const StockDialog := preload("res://scenes/save/stock_dialog.gd")
const FALLBACK_ACTIONS := [
	["sale_of_titles", "fallback_sale_of_titles", "sale_of_titles"],
	["summon_the_diet", "fallback_summon_the_diet", "summon_the_diet"],
	["seize_land", "fallback_seize_land", "seize_land"],
]


class PieChart extends Control:
	var slices: Array = []

	func set_slices(values: Array) -> void:
		slices = values
		queue_redraw()

	func _draw() -> void:
		if slices.is_empty():
			return
		var extent := size
		var radius := minf(extent.x, extent.y) * 0.5 - 4.0
		if radius <= 1.0:
			return
		var center := extent * 0.5
		draw_circle(center, radius, Color(0.11, 0.09, 0.07, 1.0))
		var total := 0.0
		for item: Dictionary in slices:
			total += maxf(float(item.get("share", 0.0)), 0.0)
		if total <= 0.0:
			return
		var angle := -PI * 0.5
		var ring := Color(0.14, 0.10, 0.07, 0.9)
		for item: Dictionary in slices:
			var share := maxf(float(item.get("share", 0.0)), 0.0)
			if share <= 0.0:
				continue
			var sweep := TAU * share / total
			var steps := maxi(4, ceili(sweep / (TAU / 72.0)) + 1)
			var points := PackedVector2Array([center])
			for step in steps:
				var current := angle + sweep * float(step) / float(steps - 1)
				points.append(center + Vector2(cos(current), sin(current)) * radius)
			draw_colored_polygon(points, item.get("color", Color(0.35, 0.35, 0.35)))
			angle += sweep
		draw_arc(center, radius, 0.0, TAU, 72, ring, 2.0, true)


var _runtime: UiRuntime
var _view: UiView
var _window: Control
var _original := false
var _directory := ""
var _data: Dictionary = {}
var _pending := false
var _modal_overlay: ColorRect
var _modal_panel: PanelContainer
var _modal_title: Label
var _modal_entries: VBoxContainer
var _modal_visible := false
var _privileges_overlay: Control
var _privileges_ui: UiRuntime
var _privileges_window: Control
var _privileges_estate := ""
var _pie: PieChart
var _fallback_buttons: Dictionary = {}
var _marker_cache: Dictionary = {}
var _modifier_icon_cache: Dictionary = {}


func setup(directory: String, origin: Vector2 = Vector2.ZERO) -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	_directory = directory
	_runtime = UiRuntime.new()
	add_child(_runtime)
	if not directory.is_empty():
		var loaded := GameSession.assets.load_ui_document(directory, SOURCE)
		if loaded.ok and not loaded.document.is_empty():
			_original = _mount_original(loaded.document, origin)
	if not _original:
		_mount_fallback()
	_view = _runtime.view
	if _original:
		_install_original()
		_fit_art()
		get_viewport().size_changed.connect(_fit_art)
	else:
		_install_fallback()
	_build_modal()
	if _original:
		_build_privileges_overlay()
	close_requested.connect(_close_all)
	visibility_changed.connect(_on_visibility_changed)
	GameSession.ui_refresh.register(self, [self, _view.root], _matches_commit, _refresh)


func motion_definition() -> Control:
	return _runtime.focus if _original else null


func _mount_original(source: Dictionary, origin: Vector2) -> bool:
	if not source.get("templates", {}).has_all([ROOT, ESTATE_ITEM, SHARE_ITEM, INTERACTION_ITEM, PRIVILEGE_ITEM]):
		return false
	var window: Dictionary = source.templates[ROOT].duplicate(true)
	var markers := UiBuilder.direct_markers(source.roots)
	_marker_cache = markers
	Layout.shift(window, -origin)
	var document: Dictionary = source.duplicate()
	document.roots = markers.values() + [window]
	GameSession.ui_font_cache.use_directory(_directory)
	document.templates = _estate_templates(source.templates)
	document.coordinate_space = "baseline_1080"
	_runtime.open_spec(document, GameSession.ui_font_cache)
	_runtime.show_window(ROOT)
	var view := _runtime.view
	var background := view.get_control("background") as TextureRect
	if background == null or background.texture == null:
		return false
	_window = _runtime.focus
	background.mouse_filter = Control.MOUSE_FILTER_STOP
	_window.mouse_filter = Control.MOUSE_FILTER_STOP
	var list := view.get_control("estates_listbox") as ScrollContainer
	if list != null:
		list.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	return true


func _estate_templates(source: Dictionary) -> Dictionary:
	# 原版卡片占用高度由背景图实际底边决定；把行模板外框收到背景底边，避免列表步距多留约 60px 空隙。
	var templates: Dictionary = source.duplicate(true)
	var item: Dictionary = templates.get(ESTATE_ITEM, {})
	var entry := Layout.child(item, "estate_entry")
	if item.is_empty() or entry.is_empty():
		return templates
	var sprite := str(entry.get("style", {}).get("sprite", ""))
	var texture := GameSession.ui_font_cache.texture_for(sprite) if not sprite.is_empty() else null
	if texture == null:
		return templates
	var scale_value := float(entry.get("style", {}).get("scale", 1.0)) if entry.get("style", {}).get("scale") != null else 1.0
	var art_bottom := Layout.shown(entry).y + float(texture.get_height()) * maxf(scale_value, 0.0)
	var mode: Dictionary = item.get("layout", {}).get("mode", {})
	var declared: Variant = mode.get("size")
	if not declared is Dictionary or art_bottom <= 0.0:
		return templates
	declared["y"] = art_bottom
	mode["size"] = declared
	return templates


func _install_original() -> void:
	_view.bind_button("close_button", close_requested.emit)
	_view.set_tooltip("close_button", _loc("CLOSE"))
	_configure_agenda_layout()
	var pie_control := _view.get_control("dev_share_pie_chart")
	var pie_slot := _view.get_control("dev_share_pie_chart_overlays") as TextureRect
	if pie_slot != null and pie_slot.texture != null:
		_pie = PieChart.new()
		_pie.name = "EstatePieSlices"
		_pie.mouse_filter = Control.MOUSE_FILTER_IGNORE
		var bounds := _opaque_bounds(pie_slot.texture, pie_slot.size)
		pie_slot.add_child(_pie)
		_pie.position = bounds.position
		_pie.size = bounds.size
		_pie.queue_redraw()
	elif pie_control != null:
		_pie = PieChart.new()
		_pie.name = "EstatePieSlices"
		_pie.mouse_filter = Control.MOUSE_FILTER_IGNORE
		var info: Dictionary = GameSession.assets.resolve_eu4_sprite("GFX_ledger_piechart_default")
		var extent := float(info.get("size", 0.0))
		pie_control.add_child(_pie)
		if extent > 0.0:
			_pie.size = Vector2(extent, extent)
		else:
			_pie.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		pie_control.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_view.bind_button("agenda_state", _on_agenda_pressed)


func _configure_agenda_layout() -> void:
	var background := _view.get_control("background") as TextureRect
	if background == null:
		return
	var right_edge := background.get_rect().end.x - 32.0
	for name: String in ["agenda_title", "agenda_effects"]:
		var control := _view.get_control(name)
		if control == null:
			continue
		_enable_autowrap(control)
		var width := minf(control.size.x, maxf(right_edge - control.position.x, 64.0))
		if name == "agenda_effects":
			width = maxf(right_edge - control.position.x, 64.0)
		control.size = Vector2(width, control.size.y)
		control.custom_minimum_size = Vector2(width, 0.0)
		control.clip_contents = true
	var state_button := _view.get_control("agenda_state") as BaseButton
	if state_button is Button:
		(state_button as Button).clip_text = true


func _enable_autowrap(control: Control) -> void:
	if control is RichTextLabel:
		var text := control as RichTextLabel
		text.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
		text.clip_contents = true
	elif control is Label:
		var label := control as Label
		label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
		label.clip_text = true


func _fit_art() -> void:
	if not _original:
		return
	var resolution := get_viewport_rect().size
	var background := _view.get_control("background") as TextureRect
	if background == null:
		return
	var base := str(background.get_meta("eu4_sprite", "GFX_country_estates_view_bg"))
	var art: Texture2D = null
	for band: String in ["huge", "large"]:
		var marker: Dictionary = _marker_cache.get("countryestatesview_scaling_" + band + "_min_inc", {})
		if not marker.is_empty() and resolution.y >= UiBuilder.marker_position(marker, resolution).x:
			art = _runtime.font_cache.texture_for(base + "_" + band)
			if art != null:
				break
	if art == null:
		art = _runtime.font_cache.texture_for(base)
	if art != null and art != background.texture:
		background.texture = art
		Layout.fit_intrinsic_art(background, art)
	var list := _view.get_control("estates_listbox") as ScrollContainer
	if list != null:
		var extension := 0.0
		for band: String in ["huge", "large"]:
			var marker: Dictionary = _marker_cache.get("countryestatesview_scaling_" + band + "_min_inc", {})
			if not marker.is_empty() and resolution.y >= UiBuilder.marker_position(marker, resolution).x:
				extension = UiBuilder.marker_position(marker, resolution).y
				break
		var list_box: Vector2 = list.get_meta("eu4_box", list.size)
		list.size = Vector2(list_box.x, list_box.y + extension)
	size = (_runtime.focus.position + background.get_rect().end).max(background.size)


func _mount_fallback() -> void:
	var title := UiSpec.text("window_title", {"text": _loc("ESTATES_TITLE")})
	var crown := UiSpec.text("fallback_crown")
	var agenda := UiSpec.text("fallback_agenda")
	var actions: Array = []
	for entry: Array in FALLBACK_ACTIONS:
		actions.append(UiSpec.button(entry[1], {"text": _loc(entry[2])}))
	var estate_template := UiSpec.button("fallback_estate_row", {"text": ""})
	var document := UiSpec.document("estates_fallback", [
		UiSpec.panel("estates_fallback", {"gap": 6, "padding": [14, 14, 14, 14], "theme_token": "panel.card"}, [
			title,
			crown,
			agenda,
			UiSpec.row("fallback_actions", {"gap": 6}, actions),
			UiSpec.list("fallback_estates", {"min_size": Vector2(560, 240), "item_template": estate_template}),
			UiSpec.button("close_button", {"text": _loc("CLOSE")}),
		]),
	], {"fallback_estate_row": estate_template})
	_runtime.open_spec(document, GameSession.ui_font_cache)
	_view = _runtime.view
	var panel := _view.get_control("estates_fallback")
	if panel != null:
		panel.set_anchors_and_offsets_preset(Control.PRESET_CENTER, Control.PRESET_MODE_MINSIZE)
		panel.grow_horizontal = Control.GROW_DIRECTION_BOTH
		panel.grow_vertical = Control.GROW_DIRECTION_BOTH
		panel.mouse_filter = Control.MOUSE_FILTER_STOP
	size = _view.root.get_combined_minimum_size()
	custom_minimum_size = size


func _install_fallback() -> void:
	_view.bind_button("close_button", close_requested.emit)
	for entry: Array in FALLBACK_ACTIONS:
		var button_name: String = entry[1]
		var interaction_id: String = entry[0]
		_view.bind_button(button_name, _trigger_interaction.bind(interaction_id))
		_fallback_buttons[interaction_id] = _view.get_control(button_name)


func _matches_commit(change: Dictionary) -> bool:
	return change.get("reset", false) or (int(change.get("domains", 0)) & DIRTY) != 0


func _refresh(change: Dictionary) -> void:
	if change.get("reset", false):
		_pending = false
	if not GameSession.is_started():
		return
	var data: Variant = GameSession.session.get_estates_overview()
	if not data is Dictionary or data.is_empty():
		return
	if bool(data.get("loading", false)):
		return
	_data = data
	if _original:
		_present_original(_data)
		if _privileges_window != null and UiRuntime.is_window_shown(_privileges_window):
			_load_privileges(_privileges_estate)
	else:
		_present_fallback(_data)


func _present_original(data: Dictionary) -> void:
	_present_crown_land(data)
	_present_interactions(data)
	_present_agenda(data)
	if _view.has_control("estates_listbox"):
		_view.bind_keyed_list("estates_listbox", ESTATE_ITEM, _list(data.get("estates")), "estate_id", _bind_estate)


func _present_crown_land(data: Dictionary) -> void:
	var crown_milli := int(data.get("crown_land_milli", 0))
	var estates: Array = _list(data.get("estates"))
	var grid_items: Array = [{
		"id": "crown_land",
		"name": _loc("CROWNLAND"),
		"share_milli": crown_milli,
		"icon_sprite": "GFX_crownland",
		"icon_frame": 0,
		"tooltip": str(data.get("crown_land_tooltip", "")),
	}]
	for item: Dictionary in estates:
		grid_items.append({
			"id": str(item.get("estate_id", "")),
			"name": str(item.get("name", "")),
			"share_milli": int(item.get("land_share_milli", 0)),
			"icon_sprite": "GFX_estates_icons_colour-stroke",
			"icon_frame": int(item.get("icon_index", 0)),
			"tooltip": str(item.get("tooltip", "")),
		})
	if _view.has_control("estates_dev_share_gridbox"):
		_view.bind_grid("estates_dev_share_gridbox", SHARE_ITEM, grid_items, "id", _bind_share_item)
	if _pie != null:
		var slices: Array = [{
			"share": float(crown_milli),
			"color": Color("#b9a576"),
		}]
		for item: Dictionary in estates:
			slices.append({
				"share": float(item.get("land_share_milli", 0)),
				"color": Color(str(item.get("color_hex", "#808080"))),
			})
		_pie.set_slices(slices)
	var display: Array = _list(data.get("crown_land_modifier_display"))
	# 换用的修正图标原生分辨率与透明边各不相同，按声明槽距收进图框并居中，避免小图标远离数值或上下两行相叠。
	var slot_pitch := 18.0
	var first_icon := _view.get_control("crown_land_modifier_icon_1")
	var second_icon := _view.get_control("crown_land_modifier_icon_2")
	if first_icon != null and second_icon != null:
		var measured := absf(second_icon.position.y - first_icon.position.y)
		if measured > 0.0:
			slot_pitch = measured
	for slot in 4:
		var index := slot + 1
		var icon := _view.get_control("crown_land_modifier_icon_%d" % index) as TextureRect
		var desc := _view.get_control("crown_land_modifier_desc_%d" % index)
		var shown := slot < display.size()
		if icon != null:
			var texture: Texture2D = null
			if shown:
				texture = _texture_for(str(display[slot].get("icon", "")))
			icon.visible = texture != null
			icon.texture = _modifier_icon_art(texture, icon.size, maxf(roundf(slot_pitch) - 2.0, 1.0)) if texture != null else null
			if shown:
				GameSession.ui_tooltip_manager.set_text_tooltip(icon, str(display[slot].get("text", "")))
		if desc != null:
			desc.visible = shown
			if shown:
				_view.set_control_text(desc, str(display[slot].get("short_text", "")))
				GameSession.ui_tooltip_manager.set_text_tooltip(desc, str(display[slot].get("text", "")))
	if _view.has_control("crown_land_modifier_icon_1"):
		var crown_tip := str(data.get("crown_land_tooltip", ""))
		for slot in 4:
			var desc := _view.get_control("crown_land_modifier_desc_%d" % (slot + 1))
			if desc != null and desc.visible:
				GameSession.ui_tooltip_manager.set_text_tooltip(desc, crown_tip)


func _modifier_icon_art(texture: Texture2D, box: Vector2, height: float) -> Texture2D:
	if texture == null or box.x <= 0.0 or box.y <= 0.0:
		return texture
	var inner := roundi(clampf(height, 1.0, box.y))
	var key := [texture.get_instance_id(), int(box.x), int(box.y), inner]
	if _modifier_icon_cache.has(key):
		return _modifier_icon_cache[key]
	var bounds := _opaque_bounds(texture, Vector2(texture.get_width(), texture.get_height()))
	if bounds.size.x < 1.0 or bounds.size.y < 1.0:
		return texture
	var image := texture.get_image()
	if image == null or image.is_empty():
		return texture
	if image.is_compressed():
		image.decompress()
	var region := Rect2i(
		roundi(bounds.position.x),
		roundi(bounds.position.y),
		maxi(roundi(bounds.size.x), 1),
		maxi(roundi(bounds.size.y), 1),
	)
	var trimmed := image.get_region(region)
	var box_size := Vector2i(int(box.x), int(box.y))
	var source := Vector2(region.size)
	var factor := minf(float(box_size.x) / source.x, float(inner) / source.y)
	var target := Vector2i(
		clampi(roundi(source.x * factor), 1, box_size.x),
		clampi(roundi(source.y * factor), 1, box_size.y),
	)
	trimmed.resize(target.x, target.y, Image.INTERPOLATE_BILINEAR)
	trimmed.convert(Image.FORMAT_RGBA8)
	var canvas := Image.create(box_size.x, box_size.y, false, Image.FORMAT_RGBA8)
	canvas.fill(Color(0.0, 0.0, 0.0, 0.0))
	var offset := Vector2i((box_size.x - target.x) / 2, (box_size.y - target.y) / 2)
	canvas.blit_rect(trimmed, Rect2i(Vector2i.ZERO, target), offset)
	var art := ImageTexture.create_from_image(canvas)
	_modifier_icon_cache[key] = art
	return art


func _present_interactions(data: Dictionary) -> void:
	if _view.has_control("crown_land_interactions"):
		_view.bind_grid("crown_land_interactions", INTERACTION_ITEM, _list(data.get("interactions")), "id", _bind_interaction)


func _present_agenda(data: Dictionary) -> void:
	var active: Variant = data.get("active_agenda")
	var pending: Array = _list(data.get("pending_diet_offers"))
	var explanation := str(data.get("agenda_explanation", ""))
	var active_dict: Dictionary = active if active is Dictionary else {}
	var icon := _view.get_control("agenda_icon") as TextureRect
	var icon_index := 0
	if not active_dict.is_empty():
		icon_index = int(active_dict.get("icon_index", 0))
	elif not pending.is_empty():
		icon_index = int(pending[0].get("icon_index", 0))
	if icon != null:
		icon.visible = icon_index > 0
		if icon_index > 0:
			_view.set_control_frame(icon, icon_index)
	var effects := _view.get_control("agenda_effects")
	var state_button := _view.get_control("agenda_state") as BaseButton
	var title := ""
	var tip := explanation
	if not active_dict.is_empty():
		title = str(active_dict.get("name", ""))
		tip = str(active_dict.get("tooltip", ""))
		var state_text := str(active_dict.get("state_text", ""))
		if not state_text.is_empty():
			tip = state_text + ("\n" + tip if not tip.is_empty() else "")
	elif not pending.is_empty():
		title = tr("AUG_ESTATES_PENDING_AGENDAS").format({"count": pending.size()})
		tip = "\n".join(PackedStringArray([explanation, "\n".join(pending.map(func(item: Dictionary) -> String: return str(item.get("name", ""))))]))
	else:
		title = ""
	if effects != null:
		_view.set_control_text(effects, title)
		GameSession.ui_tooltip_manager.set_text_tooltip(effects, tip)
	if icon != null:
		GameSession.ui_tooltip_manager.set_text_tooltip(icon, tip)
	if state_button != null:
		state_button.disabled = _pending or (pending.is_empty() and active_dict.is_empty())
		state_button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if not state_button.disabled else Control.CURSOR_ARROW
		GameSession.ui_tooltip_manager.set_text_tooltip(state_button, tip)


func _bind_share_item(row: Control, item: Dictionary) -> void:
	if row == null:
		return
	var box: Vector2 = row.get_meta("eu4_box", row.size)
	row.custom_minimum_size = Vector2(box.x if box.x > 0.0 else row.size.x, box.y if box.y > 0.0 else row.size.y)
	var icon := _view.get_control_in(row, "estate_icon") as TextureRect
	if icon != null:
		var sprite := str(item.get("icon_sprite", ""))
		var frame := int(item.get("icon_frame", 0))
		if frame > 0 and str(icon.get_meta("eu4_sprite", "")) == sprite:
			_view.set_control_frame(icon, frame)
		else:
			var texture := _texture_for(sprite)
			if texture != null:
				icon.texture = texture
				Layout.fit_intrinsic_art(icon, texture)
	_view.set_text_in_any(row, ["dev_share_text"], "%.0f%%" % (float(item.get("share_milli", 0)) / 1000.0))
	var tip := str(item.get("tooltip", ""))
	for control: Variant in [row, icon, _view.get_control_in(row, "dev_share_text")]:
		if control != null:
			GameSession.ui_tooltip_manager.set_text_tooltip(control, tip)


func _bind_interaction(row: Control, item: Dictionary) -> void:
	if row == null:
		return
	var box: Vector2 = row.get_meta("eu4_box", row.size)
	row.custom_minimum_size = Vector2(box.x if box.x > 0.0 else row.size.x, box.y if box.y > 0.0 else row.size.y)
	var button := _view.get_control_in(row, "interaction_button") as BaseButton
	if button == null:
		return
	_apply_button_art(button, str(item.get("icon", "")))
	var available := bool(item.get("can_trigger", false)) and not _pending
	button.disabled = not available
	button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if available else Control.CURSOR_ARROW
	_bind_press(button, _trigger_interaction.bind(str(item.get("id", ""))))
	GameSession.ui_tooltip_manager.set_text_tooltip(button, str(item.get("tooltip", "")))
	GameSession.ui_tooltip_manager.set_text_tooltip(row, str(item.get("tooltip", "")))


func _bind_estate(row: Control, item: Dictionary) -> void:
	if row == null:
		return
	var box: Vector2 = row.get_meta("eu4_box", row.size)
	row.custom_minimum_size = Vector2(box.x if box.x > 0.0 else row.size.x, box.y if box.y > 0.0 else row.size.y)
	_view.runtime.clip_template_list_cross_axis(row)
	var estate_id := str(item.get("estate_id", ""))
	_view.set_text_in_any(row, ["name"], str(item.get("name", estate_id)))
	var icon := _view.get_control_in(row, "icon") as TextureRect
	if icon != null:
		var index := int(item.get("icon_index", 0))
		if index > 0:
			_view.set_control_frame(icon, index)
	var scrollbar := _view.get_control_in(row, "privileges_scrollbar")
	if scrollbar != null:
		scrollbar.visible = false
	var loyalty_color := Color(str(item.get("loyalty_color", "#ffffff")))
	var loyalty := _view.get_control_in(row, "loyalty")
	if loyalty != null:
		_view.set_control_text(loyalty, str(item.get("loyalty_short", item.get("loyalty_text", ""))), loyalty_color)
	var influence := _view.get_control_in(row, "influence")
	if influence != null:
		_view.set_control_text(influence, str(item.get("influence_short", item.get("influence_text", ""))))
	var loyalty_tip := str(item.get("loyalty_tooltip", ""))
	for slot: Variant in [icon, _view.get_control_in(row, "name"), _view.get_control_in(row, "loyalty_icon"), loyalty]:
		if slot != null:
			GameSession.ui_tooltip_manager.set_text_tooltip(slot, str(item.get("tooltip", "")) if slot == icon or slot == _view.get_control_in(row, "name") else loyalty_tip)
	var influence_tip := str(item.get("influence_tooltip", ""))
	for slot: Variant in [_view.get_control_in(row, "influence_icon"), influence]:
		if slot != null:
			GameSession.ui_tooltip_manager.set_text_tooltip(slot, influence_tip)
	var modifiers: Array = _list(item.get("active_modifiers"))
	for slot in 3:
		var index := slot + 1
		var icon_control := _view.get_control_in(row, "modifier_icon_%d" % index) as TextureRect
		var desc := _view.get_control_in(row, "modifier_desc_%d" % index)
		var shown := slot < modifiers.size()
		if icon_control != null:
			var texture: Texture2D = null
			if shown:
				texture = _texture_for(str(modifiers[slot].get("icon", "")))
			icon_control.visible = texture != null
			icon_control.texture = texture
		if desc != null:
			desc.visible = shown
			if shown:
				_view.set_control_text(desc, str(modifiers[slot].get("short_text", "")))
				var full := str(modifiers[slot].get("text", ""))
				GameSession.ui_tooltip_manager.set_text_tooltip(desc, full)
				if icon_control != null:
					GameSession.ui_tooltip_manager.set_text_tooltip(icon_control, full)
	var count := _view.get_control_in(row, "privileges_count")
	if count != null:
		_view.set_control_text(count, str(item.get("privileges_count_text", "")))
		GameSession.ui_tooltip_manager.set_text_tooltip(count, str(item.get("privileges_count_tooltip", "")))
	var privileges_list := _view.get_control_in(row, "privileges_list") as ScrollContainer
	if privileges_list != null:
		privileges_list.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_SHOW_NEVER
		privileges_list.vertical_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
		_view.bind_keyed_list("privileges_list", PRIVILEGE_ITEM, _list(item.get("privilege_slots")), "slot", _bind_privilege_slot, row)


func _bind_privilege_slot(row: Control, item: Dictionary) -> void:
	if row == null:
		return
	var box: Vector2 = row.get_meta("eu4_box", row.size)
	row.custom_minimum_size = Vector2(box.x if box.x > 0.0 else row.size.x, box.y if box.y > 0.0 else row.size.y)
	var granted := bool(item.get("granted", false))
	var sprite := str(item.get("icon_sprite", "GFX_privilege_add"))
	var button := _view.get_control_in(row, "privilege_button") as BaseButton
	var frame := _view.get_control_in(row, "privilege_frame_button") as BaseButton
	if frame != null:
		frame.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if button == null:
		return
	var plus := button.find_child("SlotPlus", true, false) as Label
	if plus == null:
		plus = Label.new()
		plus.name = "SlotPlus"
		plus.text = "+"
		plus.mouse_filter = Control.MOUSE_FILTER_IGNORE
		plus.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		plus.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
		plus.add_theme_font_size_override("font_size", 30)
		plus.add_theme_color_override("font_color", Color("6fbf73"))
		button.add_child(plus)
		plus.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	plus.visible = not granted
	if granted:
		_apply_button_art(button, sprite)
	else:
		for state in ["normal", "hover", "pressed", "disabled", "focus"]:
			button.add_theme_stylebox_override(state, StyleBoxEmpty.new())
		button.flat = true
	var estate_id := str(item.get("estate_id", ""))
	if granted:
		var handler := _revoke_confirm.bind(estate_id, item)
		_bind_press(button, handler)
		button.disabled = _pending
	else:
		var handler := _open_privileges.bind(estate_id)
		_bind_press(button, handler)
		button.disabled = _pending
	button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if not button.disabled else Control.CURSOR_ARROW
	var tip := str(item.get("tooltip", ""))
	GameSession.ui_tooltip_manager.set_text_tooltip(button, tip)
	GameSession.ui_tooltip_manager.set_text_tooltip(row, tip)


func _bind_press(button: BaseButton, handler: Callable) -> void:
	if button == null:
		return
	var key := "estates_press_handler"
	if button.has_meta(key):
		var previous: Callable = button.get_meta(key)
		if previous.is_valid() and button.pressed.is_connected(previous):
			button.pressed.disconnect(previous)
	if not button.pressed.is_connected(handler):
		button.pressed.connect(handler)
	button.set_meta(key, handler)


func _trigger_interaction(interaction_id: String) -> void:
	if _pending or interaction_id.is_empty():
		return
	await _dispatch("trigger_crown_land_interaction", {"interaction_id": interaction_id}, interaction_id)


func _on_agenda_pressed() -> void:
	if _pending:
		return
	var active: Variant = _data.get("active_agenda")
	var pending: Array = _list(_data.get("pending_diet_offers"))
	if not pending.is_empty():
		_open_diet_modal(pending)
		return
	if active is Dictionary and active.get("target_province") != null:
		province_requested.emit(int(active.target_province))


func _open_diet_modal(offers: Array) -> void:
	var entries: Array = []
	for offer: Dictionary in offers:
		var label := "%s — %s" % [str(offer.get("estate_name", "")), str(offer.get("name", ""))]
		entries.append({
			"text": label,
			"tooltip": str(offer.get("tooltip", "")),
			"enabled": true,
			"callback": _select_agenda.bind(str(offer.get("estate_id", "")), str(offer.get("agenda_id", ""))),
		})
	_show_modal(tr("AUG_ESTATES_DIET_AGENDA"), entries)


func _select_agenda(estate_id: String, agenda_id: String) -> void:
	_close_modal()
	if _pending or estate_id.is_empty() or agenda_id.is_empty():
		return
	await _dispatch("select_estate_agenda", {"estate_id": estate_id, "agenda_id": agenda_id}, "")


func _revoke_confirm(estate_id: String, item: Dictionary) -> void:
	if _pending:
		return
	if not bool(item.get("can_revoke", false)):
		_show_notice(str(item.get("name", "")), str(item.get("error_text", item.get("tooltip", ""))))
		return
	var title := str(item.get("name", ""))
	var body := str(item.get("tooltip", ""))
	var confirm := _revoke_privilege.bind(estate_id, str(item.get("id", "")))
	if StockDialog.open(self, title, body, confirm) == null:
		confirm.call()


func _revoke_privilege(estate_id: String, privilege_id: String) -> void:
	if _pending or estate_id.is_empty() or privilege_id.is_empty():
		return
	await _dispatch("revoke_estate_privilege", {"estate_id": estate_id, "privilege_id": privilege_id}, "")


func _grant_privilege(estate_id: String, privilege_id: String) -> void:
	if _pending or estate_id.is_empty() or privilege_id.is_empty():
		return
	await _dispatch("grant_estate_privilege", {"estate_id": estate_id, "privilege_id": privilege_id}, "")


func _dispatch(kind: String, args: Dictionary, interaction_id: String) -> void:
	if _pending:
		return
	_pending = true
	_refresh({})
	var result: Dictionary = await GameSession.dispatch_command(kind, args)
	_pending = false
	if not bool(result.get("ok", false)):
		_show_notice(_loc("ESTATES_TITLE"), str(result.get("message", "")))
	_refresh({})
	if interaction_id == "summon_the_diet":
		var pending: Array = _list(_data.get("pending_diet_offers"))
		if not pending.is_empty():
			_open_diet_modal(pending)


func _show_notice(title: String, message: String) -> void:
	if message.is_empty():
		return
	StockDialog.open_notice(self, title, message)


func _texture_for(sprite: String) -> Texture2D:
	if sprite.is_empty() or _runtime == null:
		return null
	return _runtime.font_cache.texture_for(sprite)


func _apply_button_art(button: BaseButton, sprite: String, frame := 1) -> void:
	var texture := _runtime.font_cache.inline_icon(sprite, frame) if frame > 1 else _texture_for(sprite)
	if texture == null:
		return
	var style := StyleBoxTexture.new()
	style.texture = texture
	for state in ["normal", "hover", "pressed", "disabled", "focus"]:
		button.add_theme_stylebox_override(state, style)
	button.flat = false


func _opaque_bounds(texture: Texture2D, extent: Vector2) -> Rect2:
	if texture == null:
		return Rect2(Vector2.ZERO, extent)
	var image := texture.get_image()
	if image == null or image.is_empty():
		return Rect2(Vector2.ZERO, extent)
	if image.is_compressed():
		image.decompress()
	var width := image.get_width()
	var height := image.get_height()
	var min_x := width
	var min_y := height
	var max_x := -1
	var max_y := -1
	for y in height:
		for x in width:
			if image.get_pixel(x, y).a > 0.16:
				min_x = mini(min_x, x)
				min_y = mini(min_y, y)
				max_x = maxi(max_x, x)
				max_y = maxi(max_y, y)
	if max_x < min_x or max_y < min_y:
		return Rect2(Vector2.ZERO, extent)
	var scale := extent / Vector2(float(width), float(height))
	return Rect2(
		Vector2(min_x, min_y) * scale,
		Vector2(max_x - min_x + 1, max_y - min_y + 1) * scale,
	)


func _build_modal() -> void:
	_modal_overlay = ColorRect.new()
	_modal_overlay.name = "EstateModalOverlay"
	_modal_overlay.color = Color(0.0, 0.0, 0.0, 0.56)
	_modal_overlay.mouse_filter = Control.MOUSE_FILTER_STOP
	_modal_overlay.visible = false
	var host: Node = get_tree().current_scene if is_inside_tree() else null
	if host == null:
		host = self
	host.add_child(_modal_overlay)
	_modal_overlay.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_modal_panel = PanelContainer.new()
	_modal_panel.mouse_filter = Control.MOUSE_FILTER_STOP
	_modal_panel.custom_minimum_size = Vector2(600.0, 0.0)
	var style := StyleBoxFlat.new()
	style.bg_color = Color(0.105, 0.125, 0.15, 0.98)
	style.border_color = Color("9a8252")
	style.set_border_width_all(2)
	style.set_corner_radius_all(4)
	style.set_content_margin_all(22)
	style.shadow_color = Color(0.0, 0.0, 0.0, 0.45)
	style.shadow_size = 8
	_modal_panel.add_theme_stylebox_override("panel", style)
	_modal_overlay.add_child(_modal_panel)
	_modal_panel.set_anchors_and_offsets_preset(Control.PRESET_CENTER, Control.PRESET_MODE_MINSIZE)
	_modal_panel.grow_horizontal = Control.GROW_DIRECTION_BOTH
	_modal_panel.grow_vertical = Control.GROW_DIRECTION_BOTH
	var body := VBoxContainer.new()
	body.add_theme_constant_override("separation", 12)
	_modal_panel.add_child(body)
	_modal_title = Label.new()
	_modal_title.add_theme_font_size_override("font_size", 22)
	_modal_title.add_theme_color_override("font_color", Color("f4e7c8"))
	_modal_title.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	body.add_child(_modal_title)
	_modal_entries = VBoxContainer.new()
	_modal_entries.add_theme_constant_override("separation", 6)
	_modal_entries.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	body.add_child(_modal_entries)
	var footer := HBoxContainer.new()
	footer.alignment = BoxContainer.ALIGNMENT_CENTER
	body.add_child(footer)
	var close := Button.new()
	close.text = _loc("CLOSE")
	close.custom_minimum_size = Vector2(140, 36)
	close.add_theme_font_size_override("font_size", 18)
	close.add_theme_color_override("font_color", Color("e8ddc4"))
	close.add_theme_color_override("font_hover_color", Color("fff4d8"))
	close.add_theme_stylebox_override("normal", _modal_button_style(Color("252c35"), Color("4b5663")))
	close.add_theme_stylebox_override("hover", _modal_button_style(Color("343e4a"), Color("8f7a4f")))
	close.add_theme_stylebox_override("pressed", _modal_button_style(Color("1e252d"), Color("8f7a4f")))
	close.pressed.connect(_close_modal)
	footer.add_child(close)


func _modal_button_style(background: Color, border: Color) -> StyleBoxFlat:
	var style := StyleBoxFlat.new()
	style.bg_color = background
	style.border_color = border
	style.set_border_width_all(1)
	style.set_corner_radius_all(3)
	style.set_content_margin_all(8)
	style.content_margin_left = 16
	style.content_margin_right = 16
	return style


func _show_modal(title: String, entries: Array) -> void:
	if _modal_overlay == null:
		return
	var old_rows: Array[Node] = []
	old_rows.assign(_modal_entries.get_children())
	UiListController.retire_rows(old_rows)
	_modal_title.text = title
	for slot: Dictionary in entries:
		var button := Button.new()
		button.text = str(slot.get("text", ""))
		button.disabled = not bool(slot.get("enabled", true))
		button.custom_minimum_size = Vector2(540, 42)
		button.add_theme_font_size_override("font_size", 18)
		button.add_theme_color_override("font_color", Color("e8ddc4"))
		button.add_theme_color_override("font_hover_color", Color("fff4d8"))
		button.add_theme_color_override("font_disabled_color", Color("8a8578"))
		button.add_theme_stylebox_override("normal", _modal_button_style(Color("252c35"), Color("4b5663")))
		button.add_theme_stylebox_override("hover", _modal_button_style(Color("343e4a"), Color("8f7a4f")))
		button.add_theme_stylebox_override("pressed", _modal_button_style(Color("1e252d"), Color("8f7a4f")))
		button.add_theme_stylebox_override("disabled", _modal_button_style(Color("1c2228"), Color("3a424c")))
		button.clip_text = false
		button.tooltip_text = str(slot.get("tooltip", ""))
		var callback: Callable = slot.get("callback", Callable())
		if callback.is_valid():
			button.pressed.connect(callback)
		_modal_entries.add_child(button)
	_modal_overlay.visible = true
	_modal_overlay.move_to_front()
	_modal_visible = true
	_modal_panel.reset_size()


func _close_modal() -> void:
	if _modal_overlay != null:
		_modal_overlay.visible = false
	_modal_visible = false


func _build_privileges_overlay() -> void:
	if _directory.is_empty():
		return
	var loaded := GameSession.assets.load_ui_document(_directory, PRIVILEGES_SOURCE)
	if not loaded.ok or not loaded.document.templates.has_all([PRIVILEGES_WINDOW, PRIVILEGE_ENTRY]):
		return
	var window: Dictionary = loaded.document.templates[PRIVILEGES_WINDOW].duplicate(true)
	var document: Dictionary = loaded.document.duplicate()
	document.roots = UiBuilder.direct_markers(loaded.document.roots).values() + [window]
	document.coordinate_space = "baseline_1080"
	document.templates = loaded.document.templates
	var host: Node = get_tree().current_scene
	if host == null:
		host = get_tree().root
	_privileges_overlay = Control.new()
	_privileges_overlay.name = "EstatePrivilegesOverlay"
	_privileges_overlay.mouse_filter = Control.MOUSE_FILTER_STOP
	_privileges_overlay.visible = false
	host.add_child(_privileges_overlay)
	_privileges_overlay.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_privileges_ui = UiRuntime.new()
	_privileges_ui.responsive = true
	_privileges_ui.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_privileges_overlay.add_child(_privileges_ui)
	_privileges_ui.open_spec(document, GameSession.ui_font_cache)
	_privileges_ui.show_window(PRIVILEGES_WINDOW)
	_privileges_window = _privileges_ui.focus
	_privileges_window.mouse_filter = Control.MOUSE_FILTER_STOP
	_privileges_ui.view.bind_button("close_button", _close_privileges)
	UiRuntime.set_window_shown(_privileges_window, false)
	var list := _privileges_ui.view.get_control("privileges_listbox") as ScrollContainer
	if list != null:
		var top_needed := 0.0
		var template := _privileges_ui.top_level_template(PRIVILEGE_ENTRY)
		if template != null:
			top_needed = template.position.y
			for child in template.get_children():
				if child is Control:
					top_needed = minf(top_needed, template.position.y + (child as Control).position.y)
		var panel := list.get_theme_stylebox("panel")
		if panel != null and top_needed < 0.0:
			var copy := panel.duplicate() as StyleBox
			copy.set_content_margin(SIDE_TOP, maxf(copy.get_content_margin(SIDE_TOP), -top_needed + 4.0))
			list.add_theme_stylebox_override("panel", copy)
	var header := _privileges_ui.view.get_control("header_label")
	var drag_surface := _privileges_ui.view.get_control("copts_bg")
	if header != null:
		Drag.attach(_privileges_window, header)
	elif drag_surface != null:
		Drag.attach(_privileges_window, drag_surface)
	_fit_privileges()
	get_viewport().size_changed.connect(_fit_privileges)


func _fit_privileges() -> void:
	if _privileges_ui == null or not is_instance_valid(_privileges_window):
		return
	var screen := get_viewport_rect().size
	if screen.x <= 0.0 or screen.y <= 0.0:
		return
	var extent := _privileges_window.size.max(Vector2.ONE)
	var factor := minf(AppSettings.gui_scale, minf(screen.x / extent.x, screen.y / extent.y))
	_privileges_ui.fit_window(screen, factor)


func _open_privileges(estate_id: String) -> void:
	if _pending:
		return
	if _privileges_ui == null or _privileges_window == null:
		_open_privilege_modal(estate_id)
		return
	_privileges_estate = estate_id
	_load_privileges(estate_id)
	_privileges_overlay.show()
	_privileges_overlay.move_to_front()
	UiRuntime.set_window_shown(_privileges_window, true)


func _load_privileges(estate_id: String) -> void:
	if _privileges_ui == null or _view == null:
		return
	var estate: Dictionary = {}
	for item: Dictionary in _list(_data.get("estates")):
		if str(item.get("estate_id", "")) == estate_id:
			estate = item
			break
	var view := _privileges_ui.view
	var title := tr("AUG_ESTATES_PRIVILEGES")
	var subtitle := _template(
		"PRIVILEGE_PICKER_SUB_TITLE",
		[["$ESTATE|Y$", str(estate.get("name", ""))]],
	)
	view.set_text("header_label", title)
	if view.has_control("label"):
		view.set_text("label", subtitle)
	var privileges: Array = _list(estate.get("available_privileges"))
	view.bind_keyed_list("privileges_listbox", PRIVILEGE_ENTRY, privileges, "id", _bind_privilege_entry)


func _bind_privilege_entry(row: Control, item: Dictionary) -> void:
	if row == null:
		return
	var view := _privileges_ui.view
	var list := view.get_control("privileges_listbox") as ScrollContainer
	var host := list.find_child("Items", true, false) if list != null else null
	var wrapper := row.get_parent() as Control
	if list != null and wrapper != null and (host == null or wrapper != host):
		var box: Vector2 = row.get_meta("eu4_box", row.size)
		var height := box.y if box.y > 0.0 else row.size.y
		row.custom_minimum_size = Vector2(row.custom_minimum_size.x, height)
	var estate_id := _privileges_estate
	view.set_text_in_any(row, ["title"], str(item.get("name", item.get("id", ""))))
	view.set_text_in_any(row, ["modifiers"], str(item.get("modifiers_text", "")))
	view.set_text_in_any(row, ["effects"], str(item.get("effects_text", "")))
	view.set_text_in_any(row, ["cooldown"], str(item.get("cooldown_text", "")))
	for field: String in ["modifiers", "effects"]:
		var text_control := view.get_control_in(row, field)
		if text_control is RichTextLabel:
			(text_control as RichTextLabel).add_theme_constant_override("line_separation", 0)
			(text_control as RichTextLabel).clip_contents = false
		elif text_control is Label:
			(text_control as Label).add_theme_constant_override("line_spacing", 0)
	for entry: Array in [
		["loyalty_entry", "loyalty", "loyalty_text", "loyalty_milli"],
		["influence_entry", "influence", "influence_text", "influence_milli"],
		["landshare_entry", "landshare", "land_share_text", "land_share_milli"],
		["max_absolutism_entry", "max_absolutism", "max_absolutism_text", "max_absolutism"],
	]:
		var container := view.get_control_in(row, entry[0])
		var label := view.get_control_in(row, entry[1])
		var value := int(item.get(entry[3], 0))
		if container != null:
			container.visible = value != 0
		if label != null:
			view.set_control_text(label, str(item.get(entry[2], "")))
	for entry: Array in [["loyalty_icon", "GFX_estate_loyalty_L"], ["influence_icon", "GFX_estate_influence_L"]]:
		var badge := view.get_control_in(row, entry[0]) as TextureRect
		if badge != null:
			var badge_texture := _texture_for(entry[1])
			if badge_texture != null:
				badge.texture = badge_texture
	var button := view.get_control_in(row, "privilege_button") as BaseButton
	var frame := view.get_control_in(row, "privilege_frame_button") as BaseButton
	if frame != null:
		frame.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if button != null:
		var texture := _texture_for(str(item.get("icon_sprite", "")))
		if texture != null:
			var style := StyleBoxTexture.new()
			style.texture = texture
			for state in ["normal", "hover", "pressed", "disabled", "focus"]:
				button.add_theme_stylebox_override(state, style)
			button.flat = false
		var available := bool(item.get("can_select", false)) and not _pending
		button.disabled = not available
		button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if available else Control.CURSOR_ARROW
		_bind_press(button, _grant_privilege.bind(estate_id, str(item.get("id", ""))))
	var tip := str(item.get("tooltip", ""))
	for control: Variant in [row, button, view.get_control_in(row, "title"), view.get_control_in(row, "modifiers"), view.get_control_in(row, "effects")]:
		if control != null:
			GameSession.ui_tooltip_manager.set_text_tooltip(control, tip)


func _close_privileges() -> void:
	if _privileges_overlay != null:
		_privileges_overlay.hide()
	if _privileges_window != null:
		UiRuntime.set_window_shown(_privileges_window, false)
	_privileges_estate = ""


func _open_privilege_modal(estate_id: String) -> void:
	var estate: Dictionary = {}
	for item: Dictionary in _list(_data.get("estates")):
		if str(item.get("estate_id", "")) == estate_id:
			estate = item
			break
	var entries: Array = []
	for privilege: Dictionary in _list(estate.get("available_privileges")):
		var granted := str(privilege.get("error_code", "")) == "estate.privilege_already_granted"
		var label := str(privilege.get("name", privilege.get("id", "")))
		var callback := _grant_privilege.bind(estate_id, str(privilege.get("id", "")))
		if granted:
			label = "%s (%s)" % [label, tr("AUG_ESTATES_PRIVILEGES")]
		entries.append({
			"text": label,
			"tooltip": str(privilege.get("tooltip", "")),
			"enabled": bool(privilege.get("can_select", false)),
			"callback": callback,
		})
	for slot: Dictionary in _list(estate.get("privilege_slots")):
		if bool(slot.get("granted", false)):
			entries.append({
				"text": "%s: %s" % [tr("AUG_ESTATES_PRIVILEGES"), str(slot.get("name", ""))],
				"tooltip": str(slot.get("tooltip", "")),
				"enabled": bool(slot.get("can_revoke", false)),
				"callback": _revoke_privilege.bind(estate_id, str(slot.get("id", ""))),
			})
	_show_modal(str(estate.get("name", estate_id)), entries)


func _present_fallback(data: Dictionary) -> void:
	var crown := _template("CROWNLAND", []) + ": " + str(data.get("crown_land_text", ""))
	_view.set_text("fallback_crown", crown + "\n" + str(data.get("crown_land_modifier_lines", "")))
	var active: Variant = data.get("active_agenda")
	var pending: Array = _list(data.get("pending_diet_offers"))
	var agenda_text := ""
	if active is Dictionary:
		agenda_text = "%s — %s" % [str(active.get("estate_name", "")), str(active.get("name", ""))]
	elif not pending.is_empty():
		agenda_text = "%s (%d)" % [tr("AUG_ESTATES_DIET_AGENDA"), pending.size()]
	_view.set_text("fallback_agenda", "%s: %s" % [_loc("ESTATES_AGENDA_TITLE"), agenda_text])
	for interaction: Dictionary in _list(data.get("interactions")):
		var key := str(interaction.get("id", ""))
		var button: BaseButton = _fallback_buttons.get(key)
		if button == null:
			continue
		button.disabled = not bool(interaction.get("can_trigger", false)) or _pending
		button.tooltip_text = str(interaction.get("tooltip", ""))
	if _view.has_control("fallback_estates"):
		_view.bind_keyed_list("fallback_estates", "fallback_estate_row", _list(data.get("estates")), "estate_id", _bind_fallback_estate)


func _bind_fallback_estate(row: Control, item: Dictionary) -> void:
	if row == null or not row is BaseButton:
		return
	var button := row as Button
	button.text = "%s   %s / %s   %s" % [
		str(item.get("name", item.get("estate_id", ""))),
		str(item.get("loyalty_short", "")),
		str(item.get("influence_short", "")),
		str(item.get("privileges_count_text", "")),
	]
	button.tooltip_text = str(item.get("tooltip", ""))
	_bind_press(button, _open_privilege_modal.bind(str(item.get("estate_id", ""))))


func _on_visibility_changed() -> void:
	if visible:
		return
	_close_modal()
	_close_privileges()


func _close_all() -> void:
	_close_modal()
	_close_privileges()


func _exit_tree() -> void:
	if is_instance_valid(_privileges_overlay):
		_privileges_overlay.queue_free()
	if is_instance_valid(_modal_overlay):
		_modal_overlay.queue_free()
	_privileges_overlay = null
	_privileges_ui = null
	_privileges_window = null


static func _list(value: Variant) -> Array:
	return value if value is Array else []


func _loc(key: String) -> String:
	return GameSession.assets.localise_eu4(key)


func _template(key: String, fields: Array) -> String:
	var text := str(GameSession.assets.localisation_source(key))
	if text.is_empty():
		text = key
	for field: Array in fields:
		text = text.replace(field[0], field[1])
	return text
