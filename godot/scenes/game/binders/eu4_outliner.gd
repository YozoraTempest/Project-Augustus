# SPDX-License-Identifier: GPL-3.0-only
extends Control

const Tooltip := preload("res://scenes/country_select/lobby_tooltip.gd")
const SOURCE := "interface/outliner.gui"
const HEADER := "outliner_header_entry"
const OPTIONS := "outliner_configuration"
const OPTION_ROW := "outliner_configuration_entry"
# 本地安装的侧栏分类键；配置用本地化标题排序，和游戏列表一致。
const OPTION_KEYS := [
	"PROVINCES", "SIEGES", "ENEMY_SIEGES", "COMBATS", "ARMY_RECRUITMENTS",
	"NAVY_RECRUITMENTS", "COLONISTS_ENROUTE", "BUILDING_CONSTRUCTIONS",
	"MISSIONARY_CONSTRUCTIONS", "CULTURE_CONSTRUCTIONS", "CORE_CONSTRUCTIONS",
	"DIPLOMACY_CONSTRUCTIONS", "MERCHANT_CONSTRUCTIONS", "NAVAL_COMBAT", "ARMIES",
	"NAVIES", "COLONIES", "FE_PLAYERS", "ANNEXINTEGRATETITLE", "REBEL_FACTIONS",
	"SUBJECTS_REBEL_FACTIONS", "DISABLED_ALERTS", "ESTATES_TITLE", "centralize_state",
	"GREAT_PROJECT_OUTLINER",
]
const CATEGORIES := {
	"ARMIES": "outliner_unit_entry",
	"SIEGES": "outliner_siege_entry",
	"COMBATS": "outliner_combat_entry",
	"ARMY_RECRUITMENTS": "outliner_buildarmy_entry",
}

class BitmapLine extends Control:
	var font: Font
	var face: int
	var baseline: float
	var line := TextLine.new()
	var left_inset := 0.0:
		set(value):
			left_inset = value
			_fit_width()
	var text := "":
		set(value):
			if text == value:
				return
			text = value
			_shape()

	func _shape() -> void:
		line.clear()
		if not text.is_empty():
			var start := 0
			var bitmap := font.has_char(text.unicode_at(0))
			for i in range(1, text.length()):
				var supported := font.has_char(text.unicode_at(i))
				if supported != bitmap:
					_add_run(text.substr(start, i - start), bitmap)
					start = i
					bitmap = supported
			_add_run(text.substr(start), bitmap)
		_fit_width()

	func _add_run(run: String, has_bitmap: bool) -> void:
		# 回退字形仍走同一基线，用原字体的上伸高度作字号，保留一整行字形。
		line.add_string(run, font if has_bitmap else ThemeDB.fallback_font, face if has_bitmap else roundi(baseline))

	func _fit_width() -> void:
		line.set_width(maxf(size.x - left_inset, 0.0))
		queue_redraw()

	func line_origin() -> Vector2:
		return Vector2(left_inset, baseline - line.get_line_ascent())

	func _draw() -> void:
		line.draw(get_canvas_item(), line_origin())


var _map: ProvinceMapView
var _ui: UiRuntime
var _tooltip: Tooltip
var _panel_clip: Control
var _panel: Control
var _options: Control
var _options_origin: Vector2
var _scroll: ScrollContainer
var _items: VBoxContainer
var _top: TextureRect
var _bottom: TextureRect
var _backdrop: TextureRect
var _toggle: Button
var _groups := {}
var _indent := 0.0
var _width := 0.0
var _list_top := 0.0
var _available_height := INF
var _refresh_pending := false
var _last_update: Array = []


func setup(directory: String, map: ProvinceMapView) -> void:
	_map = map
	var loaded := GameSession.assets.load_ui_document(directory, SOURCE)
	if not loaded.ok or not _mount(loaded.document, directory):
		hide()
		return
	GameSession.world_committed.connect(func(change: Dictionary) -> void:
		if change.reset: _last_update.clear()
		if change.date_changed or change.domains != 0: _queue_refresh())
	_queue_refresh()


# 高度用控件本地坐标，缩放和靠右位置由对局 HUD 管理。
func set_available_height(pixels: float) -> void:
	var available := maxf(0.0, pixels)
	if not is_equal_approx(_available_height, available):
		_available_height = available
		_layout_panel()


func toggle_panel() -> void:
	var opened := not UiRuntime.is_window_shown(_panel_clip)
	if opened:
		show()
		_queue_refresh()
	else:
		close_options()
	UiRuntime.set_window_shown(_panel_clip, opened, _panel, func() -> void:
		if not opened: hide())


func close_options() -> bool:
	if _options == null or not _options.visible:
		return false
	_options.hide()
	return true


func _notification(what: int) -> void:
	if what == NOTIFICATION_TRANSFORM_CHANGED and _options != null and _options.visible:
		_layout_options()


func _mount(source: Dictionary, directory: String) -> bool:
	if not source.templates.has("outliner") or not source.templates.has(HEADER):
		return false
	var panel: Dictionary = source.templates.outliner.duplicate(true)
	var header: Dictionary = source.templates[HEADER]
	_indent = -float(header.children[0].layout.mode.position.x)
	_width = float(panel.layout.mode.size.x) + _indent
	var source_origin: Dictionary = panel.layout.mode.show_position
	panel.layout.mode.anchor = "UPPER_LEFT"
	var roots: Array = [panel]
	if source.templates.has(OPTIONS):
		var settings: Dictionary = source.templates[OPTIONS].duplicate(true)
		var anchor: Dictionary = settings.layout.mode.position
		_options_origin = Vector2(_width + float(anchor.x), float(anchor.y) - float(source_origin.y))
		settings.layout.mode.anchor = "UPPER_LEFT"
		settings.layout.mode.show_position = {"x": _options_origin.x, "y": _options_origin.y}
		roots.append(settings)
	for spec: Dictionary in source.roots:
		if spec.name == "outliner_bottom":
			roots.append(spec)
			break
	var document := source.duplicate()
	document.roots = roots
	document.coordinate_space = "baseline_1080"
	GameSession.ui_font_cache.use_directory(directory)
	_ui = UiRuntime.new()
	add_child(_ui)
	_ui.open_spec(document, GameSession.ui_font_cache)
	_tooltip = Tooltip.new()
	add_child(_tooltip)
	_tooltip.setup(_ui, directory)

	_scroll = _ui.find_named("outliner_list") as ScrollContainer
	_top = _ui.find_named("outliner_top") as TextureRect
	_bottom = _ui.find_named("outliner_bottom") as TextureRect
	_toggle = _ui.find_named("button_outliner_options") as Button
	var background := _ui.font_cache.texture_for("GFX_outliner_standard")
	if _scroll == null or _top == null or _bottom == null or _toggle == null or background == null:
		return false
	if _top.texture == null or _bottom.texture == null:
		return false
	mouse_filter = MOUSE_FILTER_IGNORE
	_panel_clip = Control.new()
	_panel_clip.mouse_filter = MOUSE_FILTER_IGNORE
	_panel_clip.clip_contents = true
	_ui.add_child(_panel_clip)
	_panel = _ui.find_named("outliner")
	_panel.reparent(_panel_clip, false)
	_panel.position = Vector2(_indent, 0)
	_bottom.reparent(_panel_clip, false)
	_list_top = _scroll.position.y
	_scroll.position.x = -_indent
	_scroll.size.x = _width
	# 基准坐标渲染默认关闭裁剪，滚动区只显示当前可用高度里的行。
	_scroll.clip_contents = true
	_scroll.follow_focus = true
	_items = _scroll.get_node("Items") as VBoxContainer
	_backdrop = TextureRect.new()
	_backdrop.texture = background
	_backdrop.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	_backdrop.mouse_filter = MOUSE_FILTER_IGNORE
	_scroll.get_parent().add_child(_backdrop)
	_scroll.get_parent().move_child(_backdrop, _scroll.get_index())
	_backdrop.position.y = _list_top
	_bottom.position.x = _indent
	for category: String in CATEGORIES:
		_create_group(category)
	_toggle.flat = false
	_toggle.pressed.connect(_toggle_options)
	_toggle.tooltip_text = GameSession.assets.localise_eu4("BUTTON_OUTLINER_OPTIONS")
	_mount_options()
	_items.minimum_size_changed.connect(_layout_panel)
	_layout_panel()
	return true


func _mount_options() -> void:
	_options = _ui.find_named(OPTIONS)
	if _options == null:
		_toggle.disabled = true
		return
	_options.hide()
	_options.mouse_filter = MOUSE_FILTER_STOP
	_ui.move_child(_options, -1)
	var back := _ui.find_named("Background", _options) as Button
	var style := back.get_theme_stylebox("normal").duplicate() as StyleBoxTexture
	# opaque_blue 使用 eu3dialog.gfx 中定义的 32 px 九宫格边角。
	for side in [SIDE_LEFT, SIDE_TOP, SIDE_RIGHT, SIDE_BOTTOM]:
		style.set_texture_margin(side, 32)
	style.axis_stretch_horizontal = StyleBoxTexture.AXIS_STRETCH_MODE_TILE
	style.axis_stretch_vertical = StyleBoxTexture.AXIS_STRETCH_MODE_TILE
	back.add_theme_stylebox_override("normal", style)
	back.mouse_filter = MOUSE_FILTER_IGNORE
	back.focus_mode = FOCUS_NONE
	back.size = _options.size
	var list := _ui.find_named("outliner_configuration_list", _options) as ScrollContainer
	list.clip_contents = true
	list.follow_focus = true
	var list_items := list.get_node("Items") as VBoxContainer
	var entries: Array[Dictionary] = []
	for key: String in OPTION_KEYS:
		entries.append({"key": key, "title": GameSession.assets.localise_eu4(key)})
	entries.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
		return a.title.naturalnocasecmp_to(b.title) < 0)
	for item: Dictionary in entries:
		var row := _ui.instance_template(OPTION_ROW, list_items)
		row.custom_minimum_size.y = row.size.y
		var checkbox := _ui.find_named("outliner_checkbox", row) as Button
		var indent := -checkbox.position.x
		if row.get_index() == 0:
			# 列表的裁剪区从原版复选框起，保留勾选框的负偏移。
			list.position.x -= indent
			list.size.x = _options.size.x - list.position.x
		checkbox.position.x += indent
		var title := _bitmap_label(row, "outliner_list_text", 0.0)
		title.position.x += indent
		title.size.x = list.size.x - title.position.x - list.get_v_scroll_bar().get_combined_minimum_size().x
		title.text = item.title
		_skin_checkbox(checkbox)
		checkbox.set_meta("outliner_category", item.key)
		checkbox.tooltip_text = item.title
		checkbox.set_pressed_no_signal(true)
		checkbox.toggled.connect(_set_category_enabled.bind(item.key))
	var close := _ui.find_named("close_button", _options) as Button
	close.pressed.connect(close_options)
	set_notify_transform(true)
	get_viewport().size_changed.connect(_layout_options)


func _skin_checkbox(checkbox: Button) -> void:
	var sheet: Texture2D = checkbox.get_meta("eu4_sprite_sheet")
	var clear := _ui.font_cache.frame_style(sheet, 2, 0)
	var checked := _ui.font_cache.frame_style(sheet, 2, 1)
	for state in ["normal", "hover"]:
		checkbox.add_theme_stylebox_override(state, clear)
	for state in ["pressed", "hover_pressed"]:
		checkbox.add_theme_stylebox_override(state, checked)
	checkbox.remove_theme_stylebox_override("focus")


func _set_category_enabled(enabled: bool, category: String) -> void:
	if _groups.has(category):
		_groups[category].enabled = enabled
		_update_group_visibility(category)


func _toggle_options() -> void:
	if not close_options():
		_options.show()
		_layout_options()


func _layout_options() -> void:
	if not _options.visible:
		return
	var inverse := get_global_transform_with_canvas().affine_inverse()
	var viewport := get_viewport_rect()
	var start := inverse * viewport.position
	var end := inverse * viewport.end
	var available := (end - start) / _options.size
	_options.scale = Vector2.ONE * minf(1.0, minf(available.x, available.y))
	_options.position = _options_origin.clamp(start, end - _options.size * _options.scale)


func _list_box() -> VBoxContainer:
	var box := VBoxContainer.new()
	box.mouse_filter = MOUSE_FILTER_IGNORE
	box.add_theme_constant_override("separation", _items.get_theme_constant("separation"))
	return box


func _create_group(category: String) -> void:
	var group := _list_box()
	_items.add_child(group)
	var header := _ui.instance_template(HEADER, group)
	header.custom_minimum_size.y = header.size.y
	_shift_children(header)
	var title := _bitmap_label(header, "entry_text", 4.0)
	title.text = GameSession.assets.localise_eu4(category)
	var rows := _list_box()
	group.add_child(rows)
	_groups[category] = {"root": group, "title": title, "host": rows, "rows": {}, "enabled": true}


func _shift_children(row: Control) -> void:
	for item: Control in row.get_children():
		item.position.x += _indent


func _bitmap_label(row: Control, slot: String, inset: float) -> BitmapLine:
	var original := _ui.find_named(slot, row) as RichTextLabel
	var label := BitmapLine.new()
	label.set_meta("eu4_name", slot)
	label.mouse_filter = MOUSE_FILTER_IGNORE
	label.font = original.get_theme_font("normal_font")
	label.face = original.get_theme_font_size("normal_font_size")
	label.baseline = label.font.get_ascent(label.face)
	label.line.set_horizontal_alignment(original.horizontal_alignment)
	label.line.set_text_overrun_behavior(TextServer.OVERRUN_TRIM_ELLIPSIS)
	label.position = original.position + Vector2(inset, 0)
	label.size = Vector2(original.size.x - inset * 2, row.size.y)
	row.remove_child(original)
	original.queue_free()
	row.add_child(label)
	label.resized.connect(label._fit_width)
	label._fit_width()
	return label


func _layout_panel() -> void:
	if _backdrop == null:
		return
	var footer_height := _bottom.texture.get_height()
	var list_height := minf(_items.get_combined_minimum_size().y,
		maxf(0.0, _available_height - _list_top - footer_height))
	var top_end := maxf(_top.position.y + _top.size.y, _toggle.position.y + _toggle.size.y)
	var height := top_end
	# 空列表仍参与布局，重新勾选分类时才能收到其最小高度变化。
	_scroll.visible = _available_height > _list_top + footer_height
	_backdrop.visible = list_height > 0.0
	_bottom.visible = _available_height >= _list_top + footer_height
	if _bottom.visible:
		height = _list_top + list_height + footer_height
	_scroll.size.y = list_height
	_backdrop.size = Vector2(_width - _indent, list_height)
	_bottom.position.y = _list_top + list_height
	custom_minimum_size = Vector2(_width, minf(height, _available_height))
	size = custom_minimum_size
	_panel_clip.size = size


func _queue_refresh() -> void:
	if not _refresh_pending and is_visible_in_tree():
		_refresh_pending = true
		_refresh.call_deferred()


func _refresh() -> void:
	_refresh_pending = false
	if not is_visible_in_tree():
		return
	var backend := GameSession.backend
	var player := GameSession.get_player_country()
	var key := [player, GameSession.get_clock_state().get("date", ""), backend.get_world_revision()]
	if _last_update == key:
		return
	_last_update = key
	var armies: Array[Dictionary] = []
	var sieges: Array[Dictionary] = []
	var combats: Array[Dictionary] = []
	var recruitments: Array[Dictionary] = []
	if not player.is_empty() and GameSession.is_started():
		var info := backend.get_player_outliner()
		for army: Dictionary in info.armies:
			armies.append({"id": army.id, "value": _group_digits(army.strength), "name": army.name,
				"tip": army.province_name, "target": army.id, "frame": int(army.moving)})
		for battle: Dictionary in info.combats:
			combats.append({"id": battle.province, "name": battle.province_name, "target": battle.province})
		for siege: Dictionary in info.sieges:
			sieges.append({"id": siege.province, "value": "%d/%d" % [siege.days, siege.phase_days],
				"name": siege.province_name, "target": siege.province})
		for project: Dictionary in info.recruitments:
			var remaining := str(project.days_remaining)
			var days := _loc("OUTLINER_NUM_DAYS").replace("$NUM$", remaining)
			var unit := _loc("LEDGER_" + str(project.kind_id).to_upper())
			var status := _loc("OL_BUILD_ARMY").replace("$TYPE$", unit).replace("$PROV$", str(project.province_name))
			recruitments.append({"id": project.id, "value": remaining, "name": project.province_name,
				"tip": "%s\n%s" % [status, days], "target": project.province, "frame": 2 if project.kind_id == "cavalry" else 1})
	_set_rows("ARMIES", armies)
	_set_rows("SIEGES", sieges)
	_set_rows("COMBATS", combats)
	_set_rows("ARMY_RECRUITMENTS", recruitments)


func _set_rows(category: String, entries: Array[Dictionary]) -> void:
	var group: Dictionary = _groups[category]
	var rows: Dictionary = group.rows
	var kept := {}
	for entry: Dictionary in entries:
		var id: int = entry.id
		var row: Control = rows.get(id)
		if row == null:
			row = _create_row(category, group.host, entry.target)
			rows[id] = row
		if row.get_index() != kept.size():
			group.host.move_child(row, kept.size())
		kept[id] = true
		if row.get_meta("outliner_values", {}) == entry:
			continue
		row.set_meta("outliner_values", entry)
		var info := _ui.find_named("info_text", row) as BitmapLine
		var title := _ui.find_named("entry_text", row) as BitmapLine
		info.text = entry.get("value", "")
		title.left_inset = maxf(0.0, info.position.x + info.line.get_line_width() - title.position.x)
		title.text = entry.name
		var button := _ui.find_named("outliner_standard", row) as Button
		_tooltip.bind_tip(button, "%s\n%s" % [entry.name, entry.tip] if entry.has("tip") else entry.name)
		var icon := _ui.find_named("action" if category == "ARMIES" else "unit_type", row) as TextureRect
		if icon != null:
			icon.visible = entry.frame != 0
			if category == "ARMY_RECRUITMENTS":
				icon.texture = _ui.font_cache.inline_icon("GFX_unit_types_strip", entry.frame)
	for id: int in rows.keys():
		if not kept.has(id):
			group.host.remove_child(rows[id])
			rows[id].queue_free()
			rows.erase(id)
	_update_group_visibility(category)


func _update_group_visibility(category: String) -> void:
	var group: Dictionary = _groups[category]
	var has_country := category == "ARMIES" and not GameSession.get_player_country().is_empty()
	group.root.visible = group.enabled and (not group.rows.is_empty() or has_country)


func _create_row(category: String, host: VBoxContainer, target: int) -> Control:
	var row := _ui.instance_template(CATEGORIES[category], host)
	row.custom_minimum_size.y = row.size.y
	row.clip_contents = true
	_shift_children(row)
	_bitmap_label(row, "info_text", 4.0)
	_bitmap_label(row, "entry_text", 4.0)
	var button := _ui.find_named("outliner_standard", row) as Button
	button.flat = false
	button.remove_theme_stylebox_override("focus")
	if category == "ARMIES":
		button.pressed.connect(_map.focus_army.bind(target))
	else:
		button.pressed.connect(_map.focus_province.bind(target))
	button.mouse_entered.connect(func() -> void: button.self_modulate = Color(1.35, 1.35, 1.35))
	button.mouse_exited.connect(func() -> void: button.self_modulate = Color.WHITE)
	return row


func _group_digits(value: int) -> String:
	var digits := str(value)
	for index in range(digits.length() - 3, 0, -3):
		digits = digits.insert(index, ",")
	return digits


static func _loc(key: String) -> String:
	return GameSession.assets.localisation_source(key)
