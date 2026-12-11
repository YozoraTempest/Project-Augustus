# SPDX-License-Identifier: GPL-3.0-only
extends Control

const Tooltip := preload("res://scenes/country_select/lobby_tooltip.gd")
const StockList := preload("res://ui/runtime/ui_stock_list.gd")
const SOURCE := "interface/outliner.gui"
const HEADER := "outliner_header_entry"
const OPTIONS := "outliner_configuration"
const OPTION_ROW := "outliner_configuration_entry"
# EU4 1.37.5 在列表达到高度上限时，把底边压入列表 6 像素。
const CAPPED_FOOTER_OVERLAP := 6.0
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


var dock_from_right := 0.0
var dock_from_top := 0.0
var _map: ProvinceMapView
var _ui: UiRuntime
var _tooltip: Tooltip
var _panel: Control
var _options: Control
var _scroll: ScrollContainer
var _items: VBoxContainer
var _top: TextureRect
var _bottom: TextureRect
var _toggle: Button
var _groups := {}
var _indent := 0.0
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


func layout_hud(view_size: Vector2, factor: float, bottom_clearance: float) -> void:
	if _panel == null or not _ui.visible:
		return
	_ui.fit_window(view_size, factor)
	dock_from_top = _panel.offset_top
	dock_from_right = -_panel.offset_left
	_available_height = maxf(0.0, view_size.y / factor - dock_from_top - bottom_clearance)
	_layout_panel()


func toggle_panel() -> void:
	var opened := not UiRuntime.is_window_shown(_panel)
	if not opened:
		close_options()
	UiRuntime.set_window_shown(_panel, opened)
	if opened:
		_queue_refresh()


func close_options() -> bool:
	if _options == null or not _options.visible:
		return false
	UiRuntime.set_window_shown(_options, false)
	return true


func _mount(source: Dictionary, directory: String) -> bool:
	if not source.templates.has("outliner") or not source.templates.has(HEADER):
		return false
	var panel_spec: Dictionary = source.templates.outliner.duplicate()
	var roots: Array = [panel_spec]
	if source.templates.has(OPTIONS):
		roots.append(source.templates[OPTIONS])
	for spec: Dictionary in source.roots:
		if spec.name == "outliner_bottom":
			# 原版将独立的底边模板挂到 outliner，再随列表定位。
			panel_spec.children = panel_spec.children + [spec]
			break
	var document := source.duplicate()
	document.roots = roots
	document.coordinate_space = "baseline_1080"
	GameSession.ui_font_cache.use_directory(directory)
	_ui = UiRuntime.new()
	_ui.responsive = true
	add_child(_ui)
	_ui.open_spec(document, GameSession.ui_font_cache)
	_tooltip = Tooltip.new()
	add_child(_tooltip)
	_tooltip.setup(_ui, directory)

	_scroll = _ui.find_named("outliner_list") as ScrollContainer
	_top = _ui.find_named("outliner_top") as TextureRect
	_bottom = _ui.find_named("outliner_bottom") as TextureRect
	_toggle = _ui.find_named("button_outliner_options") as Button
	if _scroll == null or _top == null or _bottom == null or _toggle == null:
		return false
	if _top.texture == null or _bottom.texture == null:
		return false
	mouse_filter = MOUSE_FILTER_IGNORE
	_panel = _ui.find_named("outliner")
	dock_from_right = -_panel.offset_left
	dock_from_top = _panel.offset_top
	_scroll.clip_contents = true
	_scroll.follow_focus = true
	_items = _scroll.get_node("Items") as VBoxContainer
	_prepare_list_art()
	for category: String in CATEGORIES:
		_create_group(category)
	_toggle.flat = false
	_toggle.pressed.connect(_toggle_options)
	_toggle.tooltip_text = GameSession.assets.localise_eu4("BUTTON_OUTLINER_OPTIONS")
	_mount_options()
	_items.minimum_size_changed.connect(_layout_panel)
	_layout_panel()
	return true


func _prepare_list_art() -> void:
	var banner := _ui.find_named("outliner_header", _ui.top_level_template(HEADER)) as TextureRect
	var span := _painted_span(banner, banner.texture)
	var spacing := _items.get_theme_constant("separation")
	for category: String in CATEGORIES:
		var template := _ui.top_level_template(CATEGORIES[category])
		var button := _ui.find_named("outliner_standard", template) as Button
		var style := button.get_theme_stylebox("normal") as StyleBoxTexture
		if style == null:
			continue
		var art := _painted_span(button, style.texture)
		span = Vector2(minf(span.x, art.x), maxf(span.y, art.y))
		# 用行底图填到下一行，保留声明的行距和按钮原有点击区。
		style.expand_margin_bottom = maxf(0.0, template.size.y + spacing - button.get_rect().end.y)
	# 展开裁剪区以显示伸出的像素，条目和滚动条仍以原版列表边缘定位。
	_indent = maxf(0.0, -span.x)
	var overflow := maxf(0.0, span.y - _scroll.size.x)
	_scroll.offset_left -= _indent
	_scroll.offset_right += overflow
	var stock := _scroll as StockList
	if stock != null:
		stock.bar_offset.x += _indent if stock.bar_left else -overflow


static func _painted_span(control: Control, texture: Texture2D) -> Vector2:
	if texture == null:
		return Vector2.ZERO
	var image := texture.get_image()
	if image.is_compressed():
		image.decompress()
	var ink := image.get_used_rect()
	return Vector2.ONE * control.position.x + Vector2(ink.position.x, ink.end.x) * (control.size.x / image.get_width())


func _mount_options() -> void:
	_options = _ui.find_named(OPTIONS)
	if _options == null:
		_toggle.disabled = true
		return
	_options.hide()
	_options.mouse_filter = MOUSE_FILTER_STOP
	_ui.move_child(_options, -1)
	var back := _ui.find_named("Background", _options) as Button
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
			list.offset_left -= indent
		checkbox.position.x += indent
		var title := _bitmap_label(row, "outliner_list_text")
		title.get_parent_control().position.x += indent
		title.text = item.title
		_skin_checkbox(checkbox)
		checkbox.set_meta("outliner_category", item.key)
		checkbox.tooltip_text = item.title
		checkbox.set_pressed_no_signal(true)
		checkbox.toggled.connect(_set_category_enabled.bind(item.key))
	var close := _ui.find_named("close_button", _options) as Button
	close.pressed.connect(close_options)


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
	UiRuntime.set_window_shown(_options, not UiRuntime.is_window_shown(_options))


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
	var template := _ui.top_level_template(CATEGORIES[category])
	var button := _ui.find_named("outliner_standard", template) as Button
	var style := button.get_theme_stylebox("normal") as StyleBoxTexture
	if style != null:
		# 标题下沿透出的地方沿用行底图，只铺到下一条目，金边和底色都不叠画。
		var backing := TextureRect.new()
		backing.texture = style.texture
		backing.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		backing.mouse_filter = MOUSE_FILTER_IGNORE
		header.add_child(backing)
		header.move_child(backing, 0)
		backing.anchor_bottom = 1.0
		backing.offset_left = button.position.x
		backing.offset_right = button.get_rect().end.x
		backing.offset_bottom = group.get_theme_constant("separation")
	_shift_children(header)
	var title := _bitmap_label(header, "entry_text")
	title.text = GameSession.assets.localise_eu4(category)
	var rows := _list_box()
	group.add_child(rows)
	_groups[category] = {"root": group, "title": title, "host": rows, "rows": {}, "enabled": true}


func _shift_children(row: Control) -> void:
	for item: Control in row.get_children():
		item.position.x += _indent


func _bitmap_label(row: Control, slot: String) -> BitmapLine:
	var original := _ui.find_named(slot, row) as RichTextLabel
	var label := BitmapLine.new()
	label.name = "BitmapLine"
	label.mouse_filter = MOUSE_FILTER_IGNORE
	label.font = original.get_theme_font("normal_font")
	label.face = original.get_theme_font_size("normal_font_size")
	label.baseline = label.font.get_ascent(label.face)
	label.line.set_horizontal_alignment(original.horizontal_alignment)
	label.line.set_text_overrun_behavior(TextServer.OVERRUN_TRIM_ELLIPSIS)
	original.add_child(label)
	label.set_anchors_and_offsets_preset(PRESET_FULL_RECT)
	label.resized.connect(label._fit_width)
	label._fit_width()
	return label


func _layout_panel() -> void:
	if _items == null:
		return
	var list_top := _scroll.position.y
	var footer_height := _bottom.size.y
	var content_height := _items.get_combined_minimum_size().y
	var height_limit := maxf(0.0, _available_height - list_top - footer_height)
	var list_height := minf(content_height, height_limit)
	var overlap := minf(CAPPED_FOOTER_OVERLAP, list_height) if content_height >= height_limit else 0.0
	_scroll.visible = _available_height > list_top + footer_height
	_bottom.visible = _available_height >= list_top + footer_height
	_scroll.size.y = list_height
	_bottom.position = Vector2(0.0, list_top + list_height - overlap)


func _queue_refresh() -> void:
	if not _refresh_pending and is_visible_in_tree() and UiRuntime.is_window_shown(_panel):
		_refresh_pending = true
		_refresh.call_deferred()


func _refresh() -> void:
	_refresh_pending = false
	if not is_visible_in_tree() or not UiRuntime.is_window_shown(_panel):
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
		var info_box := _ui.find_named("info_text", row)
		var title_box := _ui.find_named("entry_text", row)
		var info := info_box.get_node("BitmapLine") as BitmapLine
		var title := title_box.get_node("BitmapLine") as BitmapLine
		info.text = entry.get("value", "")
		title.left_inset = maxf(0.0, info_box.position.x + info.line.get_line_width() - title_box.position.x)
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
	group.host.visible = not group.rows.is_empty()
	group.root.visible = group.enabled and (group.host.visible or has_country)


func _create_row(category: String, host: VBoxContainer, target: int) -> Control:
	var row := _ui.instance_template(CATEGORIES[category], host)
	row.custom_minimum_size.y = row.size.y
	_shift_children(row)
	_bitmap_label(row, "info_text")
	_bitmap_label(row, "entry_text")
	var button := _ui.find_named("outliner_standard", row) as Button
	button.flat = false
	button.remove_theme_stylebox_override("focus")
	if category == "ARMIES":
		button.pressed.connect(_map.focus_army.bind(target))
	else:
		button.pressed.connect(_map.focus_province.bind(target))
	return row


func _group_digits(value: int) -> String:
	var digits := str(value)
	for index in range(digits.length() - 3, 0, -3):
		digits = digits.insert(index, ",")
	return digits


static func _loc(key: String) -> String:
	return GameSession.assets.localisation_source(key)
