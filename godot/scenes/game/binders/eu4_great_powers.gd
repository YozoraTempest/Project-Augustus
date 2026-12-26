# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested
signal sort_requested(column: String, descending: bool)

const SOURCE := "interface/great_powers.gui"
# 行槽同时是 Rust 投影的列键。原版 tech 的表头名与行名不同。
const COLUMNS := {
	"rank": ["great_power_rank_sort", "GREATPOWERWIN_RANK", "Rank", 72],
	"name": ["great_power_name_sort", "GREATPOWERWIN_NAME", "Name", 180],
	"rating": ["great_power_rating_sort", "GREATPOWERWIN_RATING", "Rating", 90],
	"development": ["great_power_development_sort", "GREATPOWERWIN_DEV", "Development", 146],
	"tech": ["great_power_tech_cost_sort", "GREATPOWERWIN_TECH", "Institutions", 132],
}

var _runtime: UiRuntime
var _view: UiView
var _entry := "gp_entry"
var _original := false
var _flags: UiFlagCache
var _directory: String
var _rows: Array = []
var _column := "rank"
var _descending := false
var _headers := {}


func toggle(directory: String) -> void:
	if _view == null:
		var loaded := GameSession.assets.load_ui_document(directory, SOURCE) if not directory.is_empty() else {}
		setup(loaded.get("document", {}), false, GameSession.ui_font_cache, directory)
		GameSession.ui_refresh.register(self, [self], _matches, _refresh)
	if visible:
		close()
	else:
		show()
		_refresh({})


func _matches(change: Dictionary) -> bool:
	return change.get("reset", false) or (int(change.get("domains", 0)) & AugustusSession.DIRTY_GREAT_POWERS) != 0


func _refresh(_change: Dictionary) -> void:
	if not visible:
		return
	if not GameSession.session.get_great_power_status().get("enabled", false):
		close()
		return
	present(GameSession.session.get_great_powers_page())


## 宿主传入已经解析的文档和同一内容栈的资源缓存。旧窗口只表示布局选择。
func setup(document: Dictionary = {}, prefer_old := false, cache: UiFontCache = null, directory := "") -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_runtime = UiRuntime.new()
	add_child(_runtime)
	_directory = directory
	_original = _mount(document, prefer_old, cache)
	if not _original:
		_mount_fallback()
	_view = _runtime.view
	_runtime.focus.mouse_filter = Control.MOUSE_FILTER_STOP
	_view.bind_button("close_button", close)
	_view.set_text("gp_label", _label("GREATPOWERWIN_TITLE", "Great Powers"))
	for key: String in COLUMNS:
		var slot := _view.get_control(COLUMNS[key][0])
		var button := slot as Button
		if button == null:
			# iconType 不发 pressed。热区随图标尺寸和锚点一起变化。
			button = Button.new()
			button.flat = true
			slot.add_child(button)
			button.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		button.focus_mode = Control.FOCUS_ALL
		button.pressed.connect(_sort_by.bind(key))
		_headers[key] = button
	_refresh_headers()
	resized.connect(_layout)
	_layout()


func _mount(document: Dictionary, prefer_old: bool, cache: UiFontCache) -> bool:
	var templates: Dictionary = document.get("templates", {})
	for suffix: String in (["_old", ""] if prefer_old else ["", "_old"]):
		var window := "great_powers" + suffix
		var entry := "gp_entry" + suffix
		if not templates.has_all([window, entry]):
			continue
		var slots := _direct_slots(templates[window])
		var fields := _direct_slots(templates[entry])
		if not slots.has_all(["gp_list", "close_button", "gp_label"]) or not fields.has_all(COLUMNS.keys() + ["shield"]):
			continue
		if not COLUMNS.values().all(func(column: Array) -> bool: return slots.has(column[0])):
			continue
		# CENTER 声明的是窗口左上角相对屏幕中心的偏移。
		var mounted := document.duplicate()
		mounted.coordinate_space = "baseline_1080"
		_runtime.responsive = true
		if not _runtime.open_spec(mounted, cache, window):
			continue
		_runtime.show_window(window)
		var view := _runtime.view
		if not COLUMNS.values().all(func(column: Array) -> bool:
			var icon := view.get_control(column[0]) as TextureRect
			return icon != null and icon.texture != null
		):
			continue
		_entry = entry
		# 列表容器按最小尺寸排版，保留所选行模板声明的行高。
		var template := _runtime.top_level_template(entry)
		template.custom_minimum_size = template.size
		if cache != null and cache.backend != null:
			_flags = UiFlagCache.new(cache.backend)
		# 霸权与列强是两套数据。保留原声明位置，不给未开放的区域绑定任何行或点击。
		for key in ["hegemony_label", "hegemons"]:
			if view.has_control(key):
				view.set_visible(key, false)
		if view.has_control("great_powers_bg"):
			view.get_control("great_powers_bg").mouse_filter = Control.MOUSE_FILTER_IGNORE
		return true
	return false


func _direct_slots(template: Dictionary) -> Dictionary:
	var slots := {}
	for child: Dictionary in template.children:
		slots[child.name] = true
	return slots


func _mount_fallback() -> void:
	_runtime.responsive = false
	var headers := []
	var cells := []
	for key: String in COLUMNS:
		var column: Array = COLUMNS[key]
		var minimum := Vector2(column[3], 28)
		headers.append(UiSpec.button(column[0], {"min_size": minimum}))
		cells.append(UiSpec.text(key, {"min_size": minimum}))
	var grace_size := Vector2(128, 28)
	headers.append(UiSpec.text("", {"min_size": grace_size, "text": tr("Grace until")}))
	cells.append(UiSpec.text("grace", {"min_size": grace_size}))
	# 池化行复制后仍由原生 GridContainer 测量内容与行高。
	var grid := {"columns": cells.size(), "h_gap": 6}
	var row := UiSpec.grid(_entry, grid, cells)
	var panel := UiSpec.panel("powers", {"gap": 8, "padding": [12, 12, 12, 12], "theme_token": "panel.card"}, [
		UiSpec.text("gp_label", {"theme_token": "text.heading"}),
		UiSpec.grid("headers", grid, headers),
		UiSpec.list("gp_list", {"min_size": Vector2(0, 320)}),
		UiSpec.button("close_button", {"text": _label("CLOSE", "Close")}),
	])
	_runtime.open_spec(UiSpec.document("great_powers_fallback", [panel], {_entry: row}))
	_runtime.show_window("powers")
	_runtime.focus.set_anchors_and_offsets_preset(Control.PRESET_CENTER, Control.PRESET_MODE_MINSIZE)
	_runtime.focus.grow_horizontal = Control.GROW_DIRECTION_BOTH
	_runtime.focus.grow_vertical = Control.GROW_DIRECTION_BOTH


func _layout() -> void:
	var bounds := _runtime.focus.size if _original else _runtime.focus.get_combined_minimum_size()
	if bounds.x > 0 and bounds.y > 0:
		_runtime.fit_window(size, minf(1.0, minf(size.x / bounds.x, size.y / bounds.y)))


func present(page: Dictionary) -> void:
	_rows = page.get("rows", [])
	var label := _view.get_control("gp_label")
	if label != null:
		GameSession.ui_tooltip_manager.set_text_tooltip(label, str(page.get("score_formula", "")))
	_render()


func _sort_by(key: String) -> void:
	_descending = not _descending if key == _column else false
	_column = key
	_refresh_headers()
	_render()
	sort_requested.emit(key, _descending)


func _refresh_headers() -> void:
	for key: String in COLUMNS:
		var column: Array = COLUMNS[key]
		var title := _label(column[1], column[2])
		if key == _column:
			title += " ↓" if _descending else " ↑"
		var button: Button = _headers[key]
		if not _original:
			button.clip_text = true
			button.text = title
		GameSession.ui_tooltip_manager.set_text_tooltip(button, title)


func _render() -> void:
	GameSession.ui_tooltip_manager.end_hover_within(self)
	var order := range(_rows.size())
	order.sort_custom(_before)
	var sorted := order.map(func(index: int) -> Dictionary: return _rows[index])
	_view.bind_keyed_list("gp_list", _entry, sorted, "id", _bind_row)


# Godot sort_custom 本身不稳定。两方向都把无值项放在末尾，同值按授权页的原顺序。
func _before(a: int, b: int) -> bool:
	var left: String = _rows[a][_column].sort
	var right: String = _rows[b][_column].sort
	if left == right:
		return a < b
	if left.is_empty() or right.is_empty():
		return right.is_empty()
	return left > right if _descending else left < right


func _bind_row(row: Control, data: Dictionary) -> void:
	var active: bool = data.grace_state == "active"
	for key: String in COLUMNS:
		var text: String = data[key].text
		if key == "name" and _original and active:
			text = "* " + text
		var cell := _view.get_control_in(row, key) as RichTextLabel
		if not _original:
			cell.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
		_view.set_control_text(cell, text)
	if not _original:
		var grace: String = data.grace_expires if active else ("—" if data.grace_state == "none" else "?")
		_view.set_control_text(_view.get_control_in(row, "grace"), grace)
	else:
		var shield := _view.get_control_in(row, "shield") as BaseButton
		if shield != null:
			shield.mouse_filter = Control.MOUSE_FILTER_IGNORE
			shield.focus_mode = Control.FOCUS_NONE
			var flag := _flags.bind_button(shield, _directory, data.tag, shield.get_meta("eu4_sprite")) if _flags != null else null
			shield.visible = flag != null
			UiFlagCache.fit_host(shield, flag)
	var hint: String = data.name.text
	if active:
		hint = _label("LEAVING_GREAT_POWER", "$COUNTRY|Y$ · Grace until $DATE|Y$").replace(
			"$COUNTRY|Y$", hint).replace("$DATE|Y$", data.grace_expires)
	if data.has("score_formula"):
		hint += "
" + str(data.score_formula)
	GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control_in(row, "name"), hint)


func _label(key: String, fallback: String) -> String:
	var value := GameText.label(key)
	return tr(fallback) if value == key else value


func close() -> void:
	hide()
	present({})
	close_requested.emit()


func _unhandled_key_input(event: InputEvent) -> void:
	if is_visible_in_tree() and event.is_action_pressed("ui_cancel"):
		get_viewport().set_input_as_handled()
		close()
