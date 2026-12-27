# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested
signal province_requested(province_id: int)

const UiValue := preload("res://ui/runtime/ui_value.gd")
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
	var disk := Rect2(Vector2.ZERO, Vector2.ONE)

	func set_slices(values: Array) -> void:
		if slices == values:
			return
		slices = values
		queue_redraw()

	func _draw() -> void:
		if slices.is_empty():
			return
		var radii := disk.size * size * 0.5
		if radii.x <= 0.0 or radii.y <= 0.0:
			return
		var center := disk.position * size + radii
		var total := 0.0
		for item: Dictionary in slices:
			total += maxf(float(item.get("share", 0.0)), 0.0)
		if total <= 0.0:
			return
		var angle := -PI * 0.5
		for item: Dictionary in slices:
			var share := maxf(float(item.get("share", 0.0)), 0.0)
			if share <= 0.0:
				continue
			var sweep := TAU * share / total
			var steps := maxi(4, ceili(sweep / (TAU / 72.0)) + 1)
			var points := PackedVector2Array([center])
			for step in steps:
				var current := angle + sweep * float(step) / float(steps - 1)
				points.append(center + Vector2(cos(current), sin(current)) * radii)
			draw_colored_polygon(points, item.get("color", Color(0.35, 0.35, 0.35)))
			angle += sweep


var _runtime: UiRuntime
var _view: UiView
var _window: Control
var _original := false
var _directory := ""
var _data: Dictionary = {}
var _data_version: Dictionary = {}
var _presented: Dictionary = {}
var _pending := false
var _modal_overlay: ColorRect
var _modal_panel: PanelContainer
var _modal_title: Label
var _modal_entries: VBoxContainer
var _modal_visible := false
var _privileges_overlay: Control
var _privileges_window: Control
var _privileges_estate := ""
var _privileges_document: Dictionary = {}
var _privileges_pages: Dictionary = {}
var _privileges_epoch := -1
var _privileges_position := Vector2.INF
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
		_fit_art(_runtime.layout_resolution)
		_runtime.layout_resolution_changed.connect(_fit_art)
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
		var items := list.get_node("Items") as VBoxContainer
		items.sort_children.connect(func() -> void: UiBuilder.STOCK_LIST.fit_row_extent(items))
		var proxy := _runtime.top_level_template("estate_gridbox_proxy")
		var grid := view.get_control_in(proxy, "estate_items_gridbox") as GridContainer
		if grid != null:
			if grid.has_meta("ui_declared_layout"):
				var origins: Dictionary = list.get_meta("ui_position_markers", {}).duplicate()
				origins["estate_items_gridbox"] = grid.get_meta("ui_declared_layout")
				list.set_meta("ui_position_markers", origins)
				list.set_meta("ui_list_row_origin_marker", "estate_items_gridbox")
			var slot: Vector2 = grid.get_meta("ui_grid_slot_size", Vector2.ZERO)
			if slot.y > 0.0:
				items.set_meta("ui_list_cell_extent", slot.y)
	return true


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
		# 半透明阴影不能当饼面；扇形画在原版圆面的高光与边框下方。
		_pie.disk = _opaque_bounds(pie_slot.texture, Vector2.ONE, 0.5)
		_pie.show_behind_parent = true
		pie_slot.add_child(_pie)
		_pie.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		_pie.resized.connect(_pie.queue_redraw)
	elif pie_control != null:
		_pie = PieChart.new()
		_pie.name = "EstatePieSlices"
		_pie.mouse_filter = Control.MOUSE_FILTER_IGNORE
		var sprite := str(pie_control.get_meta("eu4_sprite", ""))
		var info: Dictionary = GameSession.assets.resolve_eu4_sprite(sprite)
		pie_control.add_child(_pie)
		var radius: Variant = info.get("size")
		if radius is float and radius > 0.0:
			_pie.size = Vector2.ONE * float(radius) * 2.0
			_pie.position = Vector2(-float(radius), 0.0)
		else:
			_pie.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		_pie.resized.connect(_pie.queue_redraw)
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


func _fit_art(resolution: Vector2) -> void:
	if not _original:
		return
	_presented.clear()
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
		var overhang: Vector2 = list.get_meta("ui_scroll_cross_overhang", Vector2.ZERO)
		list.size = Vector2(list_box.x, list_box.y + extension) - overhang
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
		_data = {}
		_data_version = {}
		_presented.clear()
		_close_modal()
		if _privileges_epoch >= 0:
			_invalidate_privileges()
	if not GameSession.is_started():
		return
	var version := GameSession.session.get_ui_read_version()
	var data := _read_panel(version)
	if data.is_empty():
		if _privileges_window != null:
			_load_privileges(_privileges_estate, data, version)
		return
	if _original:
		_present_original(_data)
		_prepare_privileges()
		if _privileges_window != null and UiRuntime.is_window_shown(_privileges_window):
			_load_privileges(_privileges_estate, _data, version)
	else:
		_present_fallback(_data)


func _read_panel(version: Dictionary) -> Dictionary:
	if _data_version == version:
		return _data
	var data: Dictionary = GameSession.session.get_estates_panel("")
	if data.is_empty() or data.get("loading", false):
		return {}
	_data = data
	_data_version = version
	return data


func _present_original(data: Dictionary) -> void:
	# 日期变化会替换特权读取器。保留最新读取器，主面板只在显示内容或按钮可用性改变时重绑。
	var display := data.duplicate()
	display.erase("read_privileges")
	display.pending = _pending
	if display == _presented: return
	_presented = display
	_present_crown_land(data)
	_present_interactions(data)
	_present_agenda(data)
	var list := _view.get_control("estates_listbox") as ScrollContainer
	if list != null:
		var fit := UiBuilder.STOCK_LIST.fit_row_extent.bind(list.get_node("Items"))
		_view.bind_keyed_list("estates_listbox", ESTATE_ITEM, _list(data.get("estates")),
			"estate_id", _bind_estate, null, fit)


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
			elif slot == 0 and display.is_empty():
				desc.show()
				_view.set_control_text(desc, _loc("CROWN_LAND_NO_EFFECT"))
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
	var art := _apply_button_art(button, str(item.get("icon", "")))
	if art != null:
		Layout.fit_intrinsic_art(button, art)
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
	var loyalty := _view.get_control_in(row, "loyalty")
	if loyalty != null:
		_view.set_control_text(loyalty, str(item.get("loyalty_short_rich", "")))
	var influence := _view.get_control_in(row, "influence")
	if influence != null:
		_view.set_control_text(influence, str(item.get("influence_short_rich", "")))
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
				if texture == null and _original:
					var file := "gfx/interface/ideas_EU4/%s.dds" % modifiers[slot].key
					texture = _runtime.font_cache.texture_from_path(_directory.path_join(file))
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
		# 这组特权以窗口模板自身的宽度紧接排列。
		var cells := privileges_list.get_node("Items") as BoxContainer
		if not cells.vertical and cells.get_theme_constant("separation") != 0:
			cells.add_theme_constant_override("separation", 0)
		var slots := _list(item.get("granted_privileges")).duplicate()
		for slot: Dictionary in _list(item.get("privilege_slots")):
			if not bool(slot.get("granted", false)):
				slots.append(slot)
				break
		_view.bind_keyed_list("privileges_list", PRIVILEGE_ITEM, slots, "id", _bind_privilege_slot, row)


func _bind_privilege_slot(row: Control, item: Dictionary) -> void:
	if row == null:
		return
	var box: Vector2 = row.get_meta("eu4_box", row.size)
	row.custom_minimum_size = Vector2(box.x if box.x > 0.0 else row.size.x, box.y if box.y > 0.0 else row.size.y)
	var granted := bool(item.get("granted", false))
	var locked := granted and not bool(item.get("can_revoke", false))
	var grey := GameSession.ui_feedback.disabled_material() if locked else null
	var button := _view.get_control_in(row, "privilege_button") as BaseButton
	var frame := _view.get_control_in(row, "privilege_frame_button") as BaseButton
	if frame != null:
		frame.mouse_filter = Control.MOUSE_FILTER_IGNORE if granted else Control.MOUSE_FILTER_STOP
		frame.disabled = locked or _pending
		frame.material = grey
	if button != null:
		button.visible = granted
		button.material = grey
		if granted:
			_apply_button_art(button, str(item.get("icon_sprite", "")))
	var target := button if granted else frame
	if target == null:
		return
	var estate_id := str(item.get("estate_id", ""))
	var handler := _confirm_privilege.bind(estate_id, item, false) if granted else _open_privileges.bind(estate_id)
	_bind_press(target, handler)
	target.disabled = locked or _pending
	target.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if not target.disabled else Control.CURSOR_ARROW
	var tip := str(item.get("tooltip", ""))
	var details := str(item.get("desc", ""))
	GameSession.ui_tooltip_manager.set_text_tooltip(target, tip, details)
	GameSession.ui_tooltip_manager.set_text_tooltip(row, tip, details)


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


func _confirm_privilege(estate_id: String, item: Dictionary, grant: bool) -> void:
	var privilege_id := str(item.get("id", ""))
	if _pending or estate_id.is_empty() or privilege_id.is_empty() or not GameSession.is_started() \
			or not item.get("can_select" if grant else "can_revoke", false):
		return
	var epoch: int = GameSession.session.get_ui_read_version().epoch
	var title := str(item.get("confirm_title", item.get("name", privilege_id)))
	var body := str(item.get("confirm_body", item.get("name", privilege_id)))
	var kind := "grant_estate_privilege" if grant else "revoke_estate_privilege"
	var confirm := func() -> void:
		if not GameSession.is_started() or int(GameSession.session.get_ui_read_version().epoch) != epoch:
			return
		_close_modal()
		_dispatch(kind, {"estate_id": estate_id, "privilege_id": privilege_id}, "")
	if StockDialog.open(self, title, body, confirm) != null:
		return
	var dialog := ConfirmationDialog.new()
	dialog.title = title
	dialog.dialog_text = body
	dialog.confirmed.connect(confirm)
	dialog.visibility_changed.connect(func() -> void:
		if not dialog.visible:
			dialog.queue_free())
	add_child(dialog)
	dialog.popup_centered()


func _dispatch(kind: String, args: Dictionary, interaction_id: String) -> void:
	if _pending:
		return
	_pending = true
	var epoch: int = GameSession.session.get_ui_read_version().epoch
	_refresh({})
	await GameSession.dispatch_command(kind, args)
	if not GameSession.is_started() or int(GameSession.session.get_ui_read_version().epoch) != epoch:
		return
	_pending = false
	_refresh({})
	if interaction_id == "summon_the_diet":
		var pending: Array = _list(_data.get("pending_diet_offers"))
		if not pending.is_empty():
			_open_diet_modal(pending)


func _texture_for(sprite: String) -> Texture2D:
	if sprite.is_empty() or _runtime == null:
		return null
	return _runtime.font_cache.texture_for(sprite)


func _apply_button_art(button: BaseButton, sprite: String) -> Texture2D:
	var texture := _texture_for(sprite)
	if texture == null:
		return null
	var style := _runtime.font_cache.frame_style(texture, 1, 0)
	for state in ["normal", "hover", "pressed", "disabled", "focus"]:
		button.add_theme_stylebox_override(state, style)
	button.flat = false
	return texture


func _opaque_bounds(texture: Texture2D, extent: Vector2, minimum_alpha := 0.16) -> Rect2:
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
			if image.get_pixel(x, y).a > minimum_alpha:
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
	_modal_title.add_theme_color_override("font_color", UiSpec.THEME_TOKENS["text.heading"].color)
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
	_privileges_document = loaded.document.duplicate()
	_privileges_document.roots = UiBuilder.direct_markers(loaded.document.roots).values() + [window]
	_privileges_document.coordinate_space = "baseline_1080"
	var host: Node = get_tree().current_scene
	if host == null:
		host = get_tree().root
	_privileges_overlay = Control.new()
	_privileges_overlay.name = "EstatePrivilegesOverlay"
	_privileges_overlay.mouse_filter = Control.MOUSE_FILTER_STOP
	_privileges_overlay.visible = false
	host.add_child(_privileges_overlay)
	_privileges_overlay.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_privileges_pages[""] = _make_privileges_page()
	get_viewport().size_changed.connect(_fit_privileges)


func _make_privileges_page() -> Dictionary:
	var ui := UiRuntime.new()
	ui.responsive = true
	ui.repeated_templates = PackedStringArray([PRIVILEGE_ENTRY])
	ui.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_privileges_overlay.add_child(ui)
	ui.open_spec(_privileges_document, GameSession.ui_font_cache)
	ui.show_window(PRIVILEGES_WINDOW)
	var window := ui.focus
	window.mouse_filter = Control.MOUSE_FILTER_STOP
	ui.view.bind_button("close_button", _close_privileges)
	UiRuntime.set_window_shown(window, false)
	var list := ui.view.get_control("privileges_listbox") as ScrollContainer
	if list != null:
		var top_needed := 0.0
		var template := ui.top_level_template(PRIVILEGE_ENTRY)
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
	var header := ui.view.get_control("header_label")
	var drag_surface := ui.view.get_control("copts_bg")
	if header != null:
		Drag.attach(window, header)
	elif drag_surface != null:
		Drag.attach(window, drag_surface)
	_fit_privileges_page(ui)
	return {"ui": ui}


func _fit_privileges() -> void:
	_privileges_position = Vector2.INF
	for page: Dictionary in _privileges_pages.values():
		_fit_privileges_page(page.ui)


func _fit_privileges_page(ui: UiRuntime) -> void:
	var screen := get_viewport_rect().size
	if screen.x <= 0.0 or screen.y <= 0.0:
		return
	var extent := ui.focus.size.max(Vector2.ONE)
	var factor := minf(AppSettings.gui_scale, minf(screen.x / extent.x, screen.y / extent.y))
	ui.fit_window(screen, factor)


## 只预备下一次打开会用到的一屏空控件。已有阶层页独立保留滚动位置和数据。
func _prepare_privileges() -> void:
	if _privileges_overlay == null or not is_visible_in_tree():
		return
	if not _privileges_pages.has(""):
		if _privileges_pages.size() >= _list(_data.get("estates")).size():
			return
		GameSession.ui_refresh.reads.prepare(_privileges_overlay, self, 1, _reserve_next_page)
		return
	var count: int = _privileges_pages[""].ui.view.reserve_keyed_list(self, "privileges_listbox", PRIVILEGE_ENTRY, "id")
	if count > 0:
		var icons := PackedStringArray(["GFX_estate_loyalty_L", "GFX_estate_influence_L"])
		for estate: Dictionary in _list(_data.get("estates")):
			var sprites: PackedStringArray = estate.get("privilege_icons", PackedStringArray())
			icons.append_array(sprites.slice(0, count))
		_runtime.font_cache.prepare_icons(GameSession.ui_refresh.reads, self, icons)


func _reserve_next_page() -> void:
	if _privileges_pages.size() < _list(_data.get("estates")).size() and not _privileges_pages.has(""):
		_privileges_pages[""] = _make_privileges_page()
		_prepare_privileges()


func _open_privileges(estate_id: String) -> void:
	if _pending or estate_id.is_empty() or not GameSession.is_started():
		return
	if _privileges_overlay == null:
		_open_privilege_modal(estate_id)
		return
	var version := GameSession.session.get_ui_read_version()
	if _privileges_epoch != int(version.epoch):
		if _privileges_epoch >= 0:
			_invalidate_privileges()
		_privileges_epoch = int(version.epoch)
	if _privileges_estate != estate_id:
		_close_privileges()
	if not _privileges_pages.has(estate_id):
		var idle: Dictionary = _privileges_pages.get("", {})
		_privileges_pages.erase("")
		_privileges_pages[estate_id] = _make_privileges_page() if idle.is_empty() else idle
		_prepare_privileges.call_deferred()
	_privileges_estate = estate_id
	var page: Dictionary = _privileges_pages[estate_id]
	var ui: UiRuntime = page.ui
	_privileges_window = ui.focus
	if _privileges_position.is_finite():
		_privileges_window.position = _privileges_position
	if page.get("version") != version:
		_load_privileges(estate_id, _read_panel(version), version)
	_privileges_overlay.show()
	_privileges_overlay.move_to_front()
	UiRuntime.set_window_shown(_privileges_window, true)


func _load_privileges(estate_id: String, data: Dictionary, version: Dictionary) -> void:
	var page: Dictionary = _privileges_pages[estate_id]
	var estate: Dictionary = {}
	for item: Dictionary in _list(data.get("estates")):
		if str(item.get("estate_id", "")) == estate_id:
			estate = item
			break
	var ui: UiRuntime = page.ui
	var view := ui.view
	var read: Callable = data.get("read_privileges", Callable())
	var disabled := _pending or not read.is_valid()
	if page.get("version") == version and page.disabled == disabled:
		return
	page.version = version if read.is_valid() else null
	page.disabled = disabled
	var name := str(estate.get("name", page.get("estate_name", "")))
	page.estate_name = name
	var source := []
	page.source = source
	var title := tr("AUG_ESTATES_PRIVILEGES")
	var subtitle := _template(
		"PRIVILEGE_PICKER_SUB_TITLE",
		[["$ESTATE|Y$", UiValue.highlight(name)]],
	)
	view.set_text("header_label", title)
	if view.has_control("label"):
		view.set_text("label", subtitle)
	var icons: PackedStringArray = estate.get("privilege_icons", PackedStringArray())
	var fetch := func(first: int, count: int) -> Array:
		if count <= 0:
			return []
		source.assign(_list(read.call(estate_id, first, count)))
		var rows := []
		for privilege: Dictionary in source:
			var row := privilege.duplicate()
			row.estate_id = estate_id
			row.selectable = bool(privilege.get("can_select", false)) and not disabled
			row._ver = [row.selectable, privilege]
			rows.append(row)
		return rows
	var binder := func(row: Control, item: Dictionary) -> void: _bind_privilege_entry(row, item, view)
	view.bind_window("privileges_listbox", PRIVILEGE_ENTRY, icons.size(), fetch, binder)


func _bind_privilege_entry(row: Control, item: Dictionary, view: UiView) -> void:
	if row == null:
		return
	if not row.get_parent() is Container:
		var box: Vector2 = row.get_meta("eu4_box", row.size)
		var height := box.y if box.y > 0.0 else row.size.y
		row.custom_minimum_size = Vector2(row.custom_minimum_size.x, height)
	var title := view.get_control_in(row, "title")
	var modifiers := view.get_control_in(row, "modifiers")
	var effects := view.get_control_in(row, "effects")
	view.set_control_text(title, UiValue.highlight(str(item.get("name", item.get("id", "")))))
	view.set_control_text(modifiers, str(item.get("modifiers_text", "")))
	view.set_control_text(effects, str(item.get("effects_text", "")))
	view.set_control_text(view.get_control_in(row, "cooldown"), str(item.cooldown_text) if item.get("cooldown_text") else "")
	for text_control: Control in [modifiers, effects]:
		if text_control is RichTextLabel:
			(text_control as RichTextLabel).add_theme_constant_override("line_separation", 0)
			(text_control as RichTextLabel).clip_contents = true
			UiRichText.fit_summary(text_control, view.runtime.font_cache)
		elif text_control is Label:
			(text_control as Label).add_theme_constant_override("line_spacing", 0)
	for entry: Array in [
		["loyalty", "loyalty_badge"],
		["influence", "influence_badge"],
		["landshare", "land_share_badge"],
		["max_absolutism", "max_absolutism_badge"],
	]:
		var label := view.get_control_in(row, entry[0])
		if label != null:
			view.set_control_text(label, str(item.get(entry[1], "")))
	for entry: Array in [["loyalty_icon", "GFX_estate_loyalty_L"], ["influence_icon", "GFX_estate_influence_L"]]:
		var badge := view.get_control_in(row, entry[0]) as TextureRect
		if badge != null:
			var badge_texture := _texture_for(entry[1])
			if badge_texture != null:
				badge.texture = badge_texture
	var button := view.get_control_in(row, "privilege_button") as BaseButton
	var frame := view.get_control_in(row, "privilege_frame_button") as BaseButton
	var available := bool(item.get("selectable", false))
	var grey := GameSession.ui_feedback.disabled_material() if not available else null
	if frame != null:
		frame.mouse_filter = Control.MOUSE_FILTER_IGNORE
		frame.focus_mode = Control.FOCUS_NONE
		frame.disabled = not available
		frame.material = grey
	if button != null:
		var sprite := str(item.get("icon_sprite", ""))
		if _apply_button_art(button, sprite) == null:
			_apply_button_art(button, str(button.get_meta("eu4_sprite", "")))
		button.disabled = not available
		button.material = grey
		button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if available else Control.CURSOR_ARROW
		_bind_press(button, _pick_privilege.bind(str(item.estate_id), str(item.get("id", ""))))
	var tip := str(item.get("tooltip", ""))
	for control: Control in [row, button, title, effects]:
		if control != null:
			GameSession.ui_tooltip_manager.set_text_tooltip(control, tip, str(item.get("effects_text", "")))
	if modifiers != null:
		GameSession.ui_tooltip_manager.set_text_tooltip(modifiers, tip, str(item.get("modifiers_text", "")))


func _pick_privilege(estate_id: String, privilege_id: String) -> void:
	if _pending or estate_id != _privileges_estate or not GameSession.is_started() \
			or not UiRuntime.is_window_shown(_privileges_window):
		return
	var version := GameSession.session.get_ui_read_version()
	if int(version.epoch) != _privileges_epoch:
		_invalidate_privileges()
		return
	var page: Dictionary = _privileges_pages[estate_id]
	if page.get("version") != version:
		_load_privileges(estate_id, _read_panel(version), version)
	if page.disabled:
		return
	for privilege: Dictionary in page.get("source", []):
		if str(privilege.get("id", "")) == privilege_id and privilege.get("can_select", false):
			_confirm_privilege(estate_id, privilege, true)
			return


func _close_privileges() -> void:
	if _privileges_overlay != null:
		_privileges_overlay.hide()
	if _privileges_window != null:
		UiRuntime.set_window_shown(_privileges_window, false)
		_privileges_position = _privileges_window.position
	_privileges_estate = ""
	_privileges_window = null


func _invalidate_privileges() -> void:
	GameSession.ui_refresh.reads.cancel(_privileges_overlay)
	_close_privileges()
	var pages: Array[Node] = []
	for page: Dictionary in _privileges_pages.values():
		pages.append(page.ui)
	UiListController.retire_rows(pages, true)
	_privileges_pages.clear()
	_privileges_epoch = -1
	_privileges_position = Vector2.INF


func _open_privilege_modal(estate_id: String) -> void:
	var data: Dictionary = GameSession.session.get_estates_panel(estate_id)
	var estate: Dictionary = {}
	for item: Dictionary in _list(data.get("estates")):
		if str(item.get("estate_id", "")) == estate_id:
			estate = item
			break
	var entries: Array = []
	for privilege: Dictionary in _list(estate.get("available_privileges")):
		var granted := str(privilege.get("error_code", "")) == "estate.privilege_already_granted"
		var label := str(privilege.get("name", privilege.get("id", "")))
		var callback := _confirm_privilege.bind(estate_id, privilege, true)
		if granted:
			label = "%s (%s)" % [label, tr("AUG_ESTATES_PRIVILEGES")]
		entries.append({
			"text": label,
			"tooltip": str(privilege.get("tooltip", "")),
			"enabled": bool(privilege.get("can_select", false)),
			"callback": callback,
		})
	for slot: Dictionary in _list(estate.get("granted_privileges")):
		entries.append({
			"text": "%s: %s" % [tr("AUG_ESTATES_PRIVILEGES"), str(slot.get("name", ""))],
			"tooltip": str(slot.get("tooltip", "")),
			"enabled": bool(slot.get("can_revoke", false)),
			"callback": _confirm_privilege.bind(estate_id, slot, false),
		})
	_show_modal(str(estate.get("name", estate_id)), entries)


func _present_fallback(data: Dictionary) -> void:
	var crown := _template("CROWNLAND", []) + ": " + str(data.get("crown_land_text", ""))
	var effects := str(data.get("crown_land_modifier_lines", ""))
	_view.set_text("fallback_crown", crown + "\n" + (_loc("CROWN_LAND_NO_EFFECT") if effects.is_empty() else effects))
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
	if not is_visible_in_tree():
		_close_all()


func close_picker() -> bool:
	if _privileges_window != null:
		_close_privileges()
	elif _modal_visible:
		_close_modal()
	else:
		return false
	return true


func _close_all() -> void:
	_close_modal()
	_close_privileges()


func _exit_tree() -> void:
	if is_instance_valid(_privileges_overlay):
		_privileges_overlay.queue_free()
	if is_instance_valid(_modal_overlay):
		_modal_overlay.queue_free()
	_privileges_overlay = null
	_privileges_window = null
	_privileges_pages.clear()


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
