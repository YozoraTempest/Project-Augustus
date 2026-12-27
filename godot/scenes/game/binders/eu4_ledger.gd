# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const UiValue := preload("res://ui/runtime/ui_value.gd")
const CHAPTERS := ["Country", "Military", "Economy", "Trade", "Relations"]
const FIRST := [0, 1, 3, 4, 5]
const TITLES := ["Country Overview", "Army Comparison", "Navy Comparison", "Economy", "Trade Nodes", "Current Wars", "Diplomatic Relations"]
const TITLE_KEYS := ["COUNTRY_OVERVIEW", "NATION_ARMIES", "NATION_NAVIES", "INCOME_OVERVIEW", "TRADE_NODES", "CURRENT_WARS", "RELATIONS"]
const PAGES := ["country", "army", "navy", "economy", "trade", "wars", "relations"]
const COLUMNS := [
	["name", "government", "religion", "provinces", "dev", "tech", "stability", "prestige", "legitimacy", "score"],
	["name", "infantry", "cavalry", "artillery", "men", "limit", "manpower", "capacity", "morale", "discipline"],
	["name", "heavy", "light", "galley", "transport", "ships", "limit", "sailors", "morale"],
	["name", "income", "tax", "production", "trade", "expense", "net", "treasury", "inflation", "loans"],
	["name", "value", "local", "incoming", "outgoing", "power", "share", "leader"],
	["name", "attacker", "defender", "date", "score", "attack", "defense"],
	["name", "opinion", "status", "reputation", "allies", "subjects"],
]
const WEIGHTS := {"name": 2.6, "government": 1.5, "religion": 1.5, "attacker": 1.6,
	"defender": 1.6, "leader": 1.6, "manpower": 1.3, "capacity": 1.3}
const LABELS := {"provinces": "Provs", "government": "Govt", "legitimacy": "Legit.", "production": "Prod.",
	"discipline": "Disc.", "capacity": "Max MP", "manpower": "MP", "stability": "Stab.", "inflation": "Infl.",
	"attack": "Atk. men", "defense": "Def. men", "reputation": "Dip. rep."}
const FILTERS := ["Known", "Neighbors", "At war"]
const BITS := [1, 2, 4]

var _ui := UiRuntime.new()
var _view: UiView
var _window: Control
var _pan: Callable
var _diplomacy: Callable
var _directory: String
var _flags := 0
var _shields: UiFlagCache
var _page := 0
var _index := false
var _sort := "name"
var _descending := false
var _search := ""
var _delay := Timer.new()
var _watch: int
var _list: ScrollContainer
var _height: float
var _shortcuts := {}
var _headers: Array[Button] = []
var _widths: Array[float] = []
var _fallback: ItemList


func setup(directory: String, parent: Control, pan: Callable, diplomacy: Callable) -> void:
	_directory = directory
	_pan = pan
	_diplomacy = diplomacy
	_ui.responsive = true
	parent.add_child(_ui)
	_ui.add_child(_delay)
	_delay.one_shot = true
	_delay.timeout.connect(_search_changed)
	if _open_ledger(directory):
		_ui.show_window("ledger")
		_window = _ui.focus
		# EU4 CENTER positions the origin relative to the parent, without subtracting the window extent.
		_window.position += Vector2(_window.anchor_left, _window.anchor_top) * _window.size
		_view = _ui.view
		_shields = UiFlagCache.new(GameSession.assets)
		_bind_window()
	else:
		_build_fallback()
	_window.hide()
	_watch = _ui.watch_refresh(_ui, _window, func(_change: Dictionary): return not _index, _refresh)


func _open_ledger(directory: String) -> bool:
	if directory.is_empty() or GameSession.assets == null:
		return false
	var loaded := GameSession.assets.load_ui_document(directory, "interface/ledger.gui")
	if not loaded.ok:
		return false
	_ui.repeated_templates = PackedStringArray([
		"filter_list_item", "ledger_index_bookmark", "ledger_index_page",
		"ledger_default_button", "ledger_default_button_text", "default_listbox_entry",
		"ledger_item_background", "ledger_default_shield", "ledger_default_textbox", "ledger_default_textbox_right",
	])
	# 文档只索引窗口和容器，表头与单元格还要用到顶层按钮、图标和文本框。
	var document: Dictionary = loaded.document.duplicate()
	document.templates = document.templates.duplicate()
	for spec: Dictionary in document.roots:
		if spec.name is String and spec.name in _ui.repeated_templates and not document.templates.has(spec.name):
			document.templates[spec.name] = spec
	GameSession.ui_font_cache.use_directory(directory)
	return _ui.open_spec(document, GameSession.ui_font_cache, "ledger")


func _title(i: int) -> String:
	var key := "LEDGER_" + str(TITLE_KEYS[i])
	var title := GameText.label(key)
	return TITLES[i] if title == key else title


func _bind_navigation(slot: String, action: Callable) -> void:
	_view.bind_button(slot, action)
	var key := OS.find_keycode_from_string(_view.get_control(slot).get_meta("eu4_shortcut", ""))
	if key != KEY_NONE:
		_shortcuts[key] = action


func _bind_window() -> void:
	_view.get_control("ledger_bg").mouse_filter = Control.MOUSE_FILTER_STOP
	for slot in ["ledger_linegraph_bg", "ledger_great_projects_bg", "ledger_linegraphs",
			"ledger_linegraph_legend", "ledger_piecharts", "ledger_index"]:
		_view.set_visible(slot, false)
	_bind_navigation("close", close)
	_bind_navigation("prev", _step.bind(-1))
	_bind_navigation("next", _step.bind(1))
	_bind_navigation("index", _toggle_index)
	for chapter in FIRST.size():
		_bind_navigation("bookmark_%d" % chapter, _select.bind(FIRST[chapter]))
	var edit := _view.get_control("ledger_text_filter") as LineEdit
	edit.text_changed.connect(func(_text: String): _delay.start(0.15))
	edit.text_submitted.connect(func(_text: String): edit.release_focus())
	var filters := _view.get_control("filter_list").get_node("Items")
	for i in FILTERS.size():
		var item := _ui.instance_template("filter_list_item", filters)
		item.custom_minimum_size = item.size
		_view.set_text_in_any(item, ["label"], FILTERS[i])
		var box := _view.get_control_in(item, "checkbox") as Button
		box.toggle_mode = true
		box.toggled.connect(_filter.bind(BITS[i]))
		if box is CheckButton and box.icon != null:
			var sprite: String = box.get_meta("eu4_sprite")
			var off := GameSession.ui_font_cache.inline_icon(sprite, 1)
			var on := GameSession.ui_font_cache.inline_icon(sprite, 2)
			box.icon = null
			box.add_theme_icon_override("unchecked", off)
			box.add_theme_icon_override("checked", on)
			for state in ["normal", "hover", "pressed", "hover_pressed", "focus", "disabled"]:
				box.add_theme_stylebox_override(state, StyleBoxEmpty.new())
			box.size = off.get_size()
	var contents := _view.get_control_in(_view.get_control("ledger_index"), "list").get_node("Items")
	for i in PAGES.size():
		if i in FIRST:
			_index_entry(contents, i, true)
		_index_entry(contents, i, false)
	_list = _view.get_control("default_listbox")
	var host := _list.get_node("Items") as Container
	_height = _ui.top_level_template("default_listbox_entry").size.y + host.get_theme_constant("separation")
	var bar := _view.get_control("ledger_sort_buttons")
	bar.resized.connect(_layout_columns)
	var max_columns := 0
	for columns: Array in COLUMNS:
		max_columns = maxi(max_columns, columns.size())
	for i in max_columns:
		var button := _ui.instance_template("ledger_default_button", bar) as Button
		button.set_meta("origin", button.position.x)
		var label := _ui.instance_template("ledger_default_button_text", button)
		button.custom_minimum_size.x = 0.0
		button.set_meta("caption", label)
		button.pressed.connect(_order.bind(i))
		_headers.append(button)
	_layout_columns()


func _index_entry(host: Node, i: int, chapter: bool) -> void:
	var row := _ui.instance_template("ledger_index_bookmark" if chapter else "ledger_index_page", host)
	row.custom_minimum_size.y = row.size.y
	var button := _view.get_control_in(row, "button") as Button
	button.text = GameText.label("LEDGER_" + CHAPTERS[FIRST.find(i)].to_upper()) if chapter else _title(i)
	if not chapter:
		_view.set_text_in_any(row, ["index"], str(i + 1))
	button.pressed.connect(_select.bind(i))


func layout(extent: Vector2, factor: float) -> void:
	if _window == null: return
	var fit := extent / _window.size.max(Vector2.ONE)
	_ui.fit_window(extent, minf(factor, minf(fit.x, fit.y)))


func toggle() -> void:
	if UiRuntime.is_window_shown(_window):
		close()
	else:
		UiRuntime.set_window_shown(_window, true)
		GameSession.ui_feedback.play_cue("click")
		GameSession.ui_refresh.request(_watch)


func close() -> void:
	if not _delay.is_stopped():
		_delay.stop()
		_search = (_view.get_control("ledger_text_filter") as LineEdit).text
	UiRuntime.set_window_shown(_window, false)
	GameSession.ui_feedback.play_cue("close_window")


func handle_key(event: InputEvent) -> bool:
	if _window == null or not event is InputEventKey or not event.pressed or event.echo or event.get_modifiers_mask() != 0:
		return false
	var focus := _ui.get_viewport().gui_get_focus_owner()
	var editing := focus is LineEdit or focus is TextEdit
	if event.keycode == KEY_L and not editing:
		toggle()
	elif not UiRuntime.is_window_shown(_window):
		return false
	elif _view != null:
		if not _shortcuts.has(event.keycode) or (editing and event.keycode != KEY_ESCAPE):
			return false
		_shortcuts[event.keycode].call()
	elif event.keycode == KEY_ESCAPE:
		close()
	elif editing:
		return false
	elif event.keycode in [KEY_LEFT, KEY_RIGHT]:
		_step(-1 if event.keycode == KEY_LEFT else 1)
	else:
		var chapter := [KEY_F1, KEY_F3, KEY_F4, KEY_F5, KEY_F6].find(event.keycode)
		if chapter < 0: return false
		_select(FIRST[chapter])
	_ui.get_viewport().set_input_as_handled()
	return true


func _step(delta: int) -> void:
	_select(posmod(_page + delta, PAGES.size()))


func _toggle_index() -> void:
	_index = not _index
	if _index:
		GameSession.ui_refresh.reads.cancel(self)
	_view.set_visible("ledger_index", _index)
	for slot in ["ledger_sort_buttons", "default_listbox", "ledger_text_filter", "filter_edit_box_bg", "filter_edit_box_icon"]:
		_view.set_visible(slot, not _index)
	_view.set_visible("filter_list", not _index and PAGES[_page] != "trade")
	if not _index:
		GameSession.ui_refresh.request(_watch)


func _select(i: int) -> void:
	if _list != null:
		if i != _page:
			_clear_rows()
		_list.scroll_vertical = 0
	elif _fallback != null:
		_fallback.clear()
	_page = i
	_sort = "name"
	_descending = false
	if _view != null:
		_layout_columns()
		_view.set_visible("filter_list", PAGES[i] != "trade")
	if _index:
		_toggle_index()
	else:
		GameSession.ui_refresh.request(_watch)


func _order(i: int) -> void:
	var key: String = COLUMNS[_page][i]
	_descending = not _descending if key == _sort else false
	_sort = key
	_layout_columns()
	_restart()


func _filter(enabled: bool, bit: int) -> void:
	_flags = (_flags | bit) if enabled else (_flags & ~bit)
	_restart()


func _search_changed() -> void:
	_search = (_view.get_control("ledger_text_filter") as LineEdit).text
	_restart()


func _restart() -> void:
	if _list.visible:
		_list.scroll_vertical = 0
	GameSession.ui_refresh.request(_watch)


func _layout_columns() -> void:
	var bar := _view.get_control("ledger_sort_buttons")
	var columns: Array = COLUMNS[_page]
	var weight := 0.0
	for key: String in columns:
		weight += WEIGHTS.get(key, 1.0)
	var x := 0.0
	_widths.clear()
	for i in _headers.size():
		var button := _headers[i]
		button.visible = i < columns.size()
		if not button.visible: continue
		var key: String = columns[i]
		var width: float = bar.size.x * WEIGHTS.get(key, 1.0) / weight
		_widths.append(width)
		button.position.x = x + float(button.get_meta("origin"))
		button.size = Vector2(width, bar.size.y)
		var caption: Control = button.get_meta("caption")
		caption.size.x = width
		var title: String = LABELS.get(key, key.capitalize())
		button.tooltip_text = key.capitalize()
		_view.set_control_text(caption, title + ((" ↓" if _descending else " ↑") if key == _sort else ""))
		x += width


func _clear_rows() -> void:
	var list := _view.list_controller("default_listbox")
	if list != null:
		list.bind_virtual(0, _height, Callable(), Callable())


func _refresh(change: Dictionary) -> void:
	if _index: return
	if change.get("reset", false):
		if _fallback != null:
			_fallback.clear()
		else:
			_clear_rows()
	var page: String = PAGES[_page]
	var source := GameSession.backend.read_ledger_page.bind(
		page, _sort, _descending, _search, 0 if page == "trade" else _flags)
	GameSession.ui_refresh.reads.read_source(self, _window, source, _present)


func _present(result: Dictionary) -> void:
	var total: int = result.get("total", 0)
	var fetch: Callable = result.get("range", Callable())
	if _fallback != null:
		_fill_fallback(fetch.call(0, 0) if total > 0 else [])
		return
	_view.set_text("ledger_header", _title(_page))
	_view.set_text("page_number", "%d / %d" % [_page + 1, PAGES.size()])
	if result.get("loading", false):
		_view.set_text("ledger_header", _title(_page) + " …")
	_view.bind_virtual_list("default_listbox", "default_listbox_entry", total, _height, fetch,
		_bind_row, 2, null, false, _read_row.bind(_page))
	_view.set_visible("default_listbox", total > 0)
	if total == 0: return
	# The stock scrollbar is mounted outside the clipped list. Publish the virtual
	# extent immediately so it is usable before Godot has drawn the new spacers.
	var bar := _list.get_v_scroll_bar()
	bar.max_value = total * _height
	bar.page = _list.size.y - _list.get_theme_stylebox("panel").get_minimum_size().y
	bar.visible = bar.max_value > bar.page


static func _read_row(data: Dictionary, page: int) -> Dictionary:
	var fields := PackedStringArray()
	for key: String in COLUMNS[page]:
		fields.append(_format(key, data[key], page))
	return {"source": data, "fields": fields}


func _bind_row(row: Control, prepared: Dictionary, index: int) -> void:
	var data: Dictionary = prepared.source
	if not row.has_meta("cells"):
		_create_cells(row)
	row.set_meta("entry", data)
	var cells: Array = row.get_meta("cells")
	var bg: Control = row.get_meta("background")
	bg.visible = index % 2 == 0
	var shield: Button = row.get_meta("shield")
	shield.visible = not str(data.tag).is_empty()
	if shield.visible and shield.get_meta("tag", "") != data.tag:
		var texture := _shields.get_flag(_directory, data.tag, shield.get_meta("eu4_sprite"))
		var style := StyleBoxTexture.new()
		style.texture = texture
		shield.add_theme_stylebox_override("normal", style)
		shield.set_meta("eu4_flag_states", true)
		UiFlagCache.fit_host(shield, texture)
		shield.set_meta("tag", data.tag)
	var x := 0.0
	for i in cells.size():
		var cell: RichTextLabel = cells[i]
		cell.visible = i < _widths.size()
		if not cell.visible: continue
		var key: String = COLUMNS[_page][i]
		var inset := shield.size.x if i == 0 and shield.visible else 0.0
		cell.position.x = x + inset + float(cell.get_meta("origin"))
		cell.size.x = _widths[i] - inset
		var text: String = prepared.fields[i]
		if key == "net" and data[key] != null:
			UiRichText.set_source(cell, UiValue.styled(text, "balance", data[key]), GameSession.ui_font_cache)
		else:
			cell.clear()
			cell.add_text(text)
		x += _widths[i]


func _create_cells(row: Control) -> void:
	row.mouse_filter = Control.MOUSE_FILTER_STOP
	row.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	row.gui_input.connect(_row_input.bind(row))
	row.set_meta("background", _ui.instance_template("ledger_item_background", row))
	var shield := _ui.instance_template("ledger_default_shield", row) as Button
	shield.custom_minimum_size = Vector2.ZERO
	shield.mouse_filter = Control.MOUSE_FILTER_IGNORE
	row.set_meta("shield", shield)
	var cells: Array[Control] = []
	for i in _headers.size():
		var slot := "ledger_default_textbox" if i == 0 else "ledger_default_textbox_right"
		var cell := _ui.instance_template(slot, row)
		cell.set_meta("origin", cell.position.x)
		cells.append(cell)
	row.set_meta("cells", cells)
	UiView.capture_row_defaults(row)


static func _format(key: String, value: Variant, page: int) -> String:
	if value == null: return "?"
	if not value is float: return str(value)
	var text := String.num(value, 2)
	if key == "net" and value > 0: text = "+" + text
	if key in ["discipline", "share"] or (key == "score" and PAGES[page] == "wars"): text += "%"
	return text


func _row_input(event: InputEvent, row: Control) -> void:
	if event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_LEFT:
		_jump(row.get_meta("entry"))


func _jump(data: Dictionary) -> void:
	close()
	if data.province > 0: _pan.call(data.province)
	if PAGES[_page] == "relations": _diplomacy.call(data.tag)


func _build_fallback() -> void:
	var center := CenterContainer.new()
	_ui.add_child(center)
	center.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	var panel := PanelContainer.new()
	center.add_child(panel)
	var box := VBoxContainer.new()
	panel.add_child(box)
	var tabs := HBoxContainer.new()
	box.add_child(tabs)
	for i in TITLES.size():
		var button := Button.new()
		button.text = TITLES[i]
		tabs.add_child(button)
		button.pressed.connect(_select.bind(i))
	var exit := Button.new()
	exit.text = "×"
	exit.pressed.connect(close)
	tabs.add_child(exit)
	_fallback = ItemList.new()
	_fallback.custom_minimum_size = Vector2(850, 460)
	box.add_child(_fallback)
	_fallback.item_clicked.connect(func(i: int, _pos: Vector2, button: int):
		if button == MOUSE_BUTTON_LEFT: _jump(_fallback.get_item_metadata(i)))
	_window = center


func _fill_fallback(rows: Array) -> void:
	_fallback.clear()
	var columns: Array = COLUMNS[_page]
	_fallback.add_item("   ".join(columns).capitalize())
	_fallback.set_item_disabled(0, true)
	for data: Dictionary in rows:
		var values := PackedStringArray()
		for key: String in columns:
			values.append(_format(key, data[key], _page))
		_fallback.set_item_metadata(_fallback.add_item("   ".join(values)), data)
