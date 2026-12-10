# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const ENTRY := "countryactionentry"
const FILTERS := [["", "DIPLOMACY_FILTER_ALL"], ["neighbor", "MSG_FILTER_NEIGHBOURS"],
	["enemy", "MSG_FILTER_ENEMIES"], ["ally", "MSG_FILTER_ALLIES"], ["subject", "SHOW_SUBJECTS"]]
const CONTROLS := ["sort_search", "sort_search_edit", "sort_name", "sort_opinion", "sort_opinion_1",
	"sort_opinion_2", "sort_opinion_3", "sort_opinion_4", "sort_opinion_5", "diploopinion_list"]
const PITCH := 27

var _runtime: UiRuntime
var _flags: UiFlagCache
var _directory: String
var _open: Callable
var _list: ScrollContainer
var _edit: LineEdit
var _canvas: Control
var _pool: Array[Control] = []
var _source: Array = []
var _rows: Array = []
var _observer := ""
var _visibility_revision := -1
var _dirty := true
var _filter := ""
var _sort := "name"
var _reverse := false


func setup(runtime: UiRuntime, directory: String, flags: UiFlagCache, height: float, open_country: Callable) -> void:
	_runtime = runtime
	_flags = flags
	_directory = directory
	_open = open_country
	var view := runtime.view
	_edit = view.get_control("sort_search_edit") as LineEdit
	_edit.placeholder_text = GameSession.assets.localise_eu4("SEARCH_FIELD_TEXT")
	_edit.text = ""
	for state in ["normal", "focus"]:
		_edit.add_theme_stylebox_override(state, StyleBoxEmpty.new())
	_edit.text_changed.connect(func(_s: String): _relist(true))
	view.bind_button("sort_name", _set_sort.bind("name"))
	view.bind_button("sort_opinion", _set_sort.bind("incoming"))
	for i in FILTERS.size():
		var slot := "sort_opinion_%d" % (i + 1)
		view.bind_button(slot, _set_filter.bind(i))
		view.set_tooltip(slot, GameSession.assets.localise_eu4(FILTERS[i][1]))
	_list = view.get_control("diploopinion_list") as ScrollContainer
	_list.size = Vector2(231, maxf(PITCH, height - _list.position.y - 87))
	_canvas = Control.new()
	_canvas.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_list.get_node("Items").add_child(_canvas)
	_list.get_v_scroll_bar().value_changed.connect(func(_v: float): _paint())
	for i in ceili(_list.size.y / PITCH) + 1:
		var row := runtime.instance_template(ENTRY, _canvas)
		var hit := view.get_control_in(row, "button_diploaction") as Button
		hit.focus_mode = Control.FOCUS_NONE
		hit.pressed.connect(_activate.bind(row))
		for field: Control in row.get_children():
			if field != hit:
				field.mouse_filter = Control.MOUSE_FILTER_IGNORE
				if field is BaseButton:
					(field as BaseButton).focus_mode = Control.FOCUS_NONE
		row.hide()
		_pool.append(row)
	set_shown(false)


func invalidate() -> void:
	_dirty = true


func set_shown(shown: bool) -> void:
	for slot: String in CONTROLS:
		_runtime.view.set_visible(slot, shown)


func present(observer: String) -> void:
	var revision := GameSession.backend.get_player_visibility_revision()
	if not _dirty and observer == _observer and revision == _visibility_revision:
		return
	var switched := observer != _observer
	if switched:
		_edit.text = ""
		_filter = ""
	_observer = observer
	_visibility_revision = revision
	_dirty = false
	_source = GameSession.backend.get_diplomatic_opinions(observer)
	_relist(switched)


func _activate(row: Control) -> void:
	_open.call(row.get_meta("opinion_tag"))


func _set_sort(field: String) -> void:
	_reverse = not _reverse if field == _sort else field == "incoming"
	_sort = field
	_relist(true)


func _set_filter(index: int) -> void:
	var next := str(FILTERS[index][0])
	_filter = "" if _filter == next else next
	if index == 0:
		_edit.text = ""
	_relist(true)


func _relist(reset_scroll: bool) -> void:
	var query := _edit.text.strip_edges().to_lower()
	_rows = _source.filter(func(r: Dictionary) -> bool:
		return (_filter.is_empty() or r[_filter]) and (query.is_empty() or query in str(r.name).to_lower() or query in str(r.tag).to_lower()))
	_rows.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
		if _sort == "incoming" and a.incoming != b.incoming:
			return a.incoming > b.incoming if _reverse else a.incoming < b.incoming
		var order := str(a.name).naturalnocasecmp_to(b.name)
		return order > 0 if _sort == "name" and _reverse else order < 0)
	_canvas.custom_minimum_size.y = _rows.size() * PITCH
	if reset_scroll:
		_list.scroll_vertical = 0
	for i in FILTERS.size():
		_runtime.view.set_sprite_frame("sort_opinion_%d" % (i + 1), 2 if not _filter.is_empty() and _filter == FILTERS[i][0] else 1)
	_paint()


func _paint() -> void:
	var first := floori(float(_list.scroll_vertical) / PITCH)
	var view := _runtime.view
	for i in _pool.size():
		var row := _pool[i]
		var index := first + i
		row.visible = index < _rows.size()
		if not row.visible:
			continue
		var item: Dictionary = _rows[index]
		row.position = Vector2(0, index * PITCH)
		view.set_text_in_any(row, ["country_name"], item.name)
		for pair in [["country_opinion", "incoming"], ["country_opinion_2", "outgoing"]]:
			var n := int(item[pair[1]])
			var color_code := "§G" if n > 0 else ("§R" if n < 0 else "")
			view.set_text_in_any(row, [str(pair[0])], color_code + ("%+d" % n if n != 0 else "0") + "§!")
		if row.get_meta("opinion_tag", "") != item.tag:
			row.set_meta("opinion_tag", item.tag)
			var flag := view.get_control_in(row, "country_flag") as Button
			var style := StyleBoxTexture.new()
			style.texture = _flags.get_banner(_directory, item.tag)
			flag.custom_minimum_size = Vector2.ZERO
			flag.size = Vector2(21, 16)
			for state in ["normal", "hover", "pressed"]:
				flag.add_theme_stylebox_override(state, style)
