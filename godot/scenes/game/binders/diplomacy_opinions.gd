# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const Layout := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")
const UiValue := preload("res://ui/runtime/ui_value.gd")

const ENTRY := "countryactionentry"
const FILTERS := [["", "DIPLOMACY_FILTER_ALL"], ["neighbor", "MSG_FILTER_NEIGHBOURS"],
	["enemy", "MSG_FILTER_ENEMIES"], ["ally", "MSG_FILTER_ALLIES"], ["subject", "SHOW_SUBJECTS"]]
const CONTROLS := ["sort_search", "sort_search_edit", "sort_name", "sort_opinion", "sort_opinion_1",
	"sort_opinion_2", "sort_opinion_3", "sort_opinion_4", "sort_opinion_5", "diploopinion_list"]

var _runtime: UiRuntime
var _flags: UiFlagCache
var _directory: String
var _open: Callable
var _list: ScrollContainer
var _edit: LineEdit
var _canvas: Control
var _pool: Array[Control] = []
var _horizontal := false
var _source: Array = []
var _rows: Array = []
var _observer := ""
var _visibility_revision := -1
var _read_version: Dictionary = {}
var _dirty := true
var _filter := ""
var _sort := "name"
var _reverse := false


func setup(runtime: UiRuntime, directory: String, flags: UiFlagCache, open_country: Callable) -> void:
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
	_canvas = Control.new()
	_canvas.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var items := _list.get_node("Items") as BoxContainer
	_horizontal = items is HBoxContainer
	if _horizontal:
		_canvas.size_flags_vertical = Control.SIZE_EXPAND_FILL
	items.add_child(_canvas)
	_list.get_v_scroll_bar().value_changed.connect(func(_v: float): _paint())
	_list.get_h_scroll_bar().value_changed.connect(func(_v: float): _paint())
	_list.resized.connect(_paint)
	set_shown(false)


func _grow_pool(count: int) -> void:
	var view := _runtime.view
	while _pool.size() < count:
		var row := _runtime.instance_template(ENTRY, _canvas)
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


func invalidate() -> void:
	_dirty = true


func set_shown(shown: bool) -> void:
	for slot: String in CONTROLS:
		_runtime.view.set_visible(slot, shown)


func present(observer: String) -> void:
	var version: Dictionary = GameSession.backend.get_ui_read_version()
	var revision := GameSession.backend.get_player_visibility_revision()
	if not _dirty and observer == _observer and revision == _visibility_revision and version == _read_version:
		return
	var switched := observer != _observer
	if switched:
		_edit.text = ""
		_filter = ""
	_observer = observer
	_visibility_revision = revision
	_read_version = version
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
	if reset_scroll:
		_list.scroll_vertical = 0
		_list.scroll_horizontal = 0
	for i in FILTERS.size():
		_runtime.view.set_sprite_frame("sort_opinion_%d" % (i + 1), 2 if not _filter.is_empty() and _filter == FILTERS[i][0] else 1)
	_paint()


func _paint() -> void:
	var axis := 0 if _horizontal else 1
	var items := _canvas.get_parent() as BoxContainer
	var spacing := float(items.get_meta("ui_list_spacing", items.get_theme_constant("separation")))
	var definition := _runtime.top_level_template(ENTRY)
	var pitch := definition.size[axis] + spacing
	if pitch <= 0.0:
		return
	_canvas.custom_minimum_size[axis] = maxf(0.0, _rows.size() * pitch - spacing)
	var scroll := _list.scroll_horizontal if _horizontal else _list.scroll_vertical
	var first := floori(float(scroll) / pitch)
	var count := ceili(_list.size[axis] / pitch) + 1
	_grow_pool(mini(count, _rows.size()))
	var view := _runtime.view
	for i in _pool.size():
		var row := _pool[i]
		var index := first + i
		row.visible = i < count and index < _rows.size()
		if not row.visible:
			continue
		var item: Dictionary = _rows[index]
		row.position[axis] = definition.position[axis] + index * pitch
		view.set_text_in_any(row, ["country_name"], item.name)
		for pair in [["country_opinion", "incoming"], ["country_opinion_2", "outgoing"]]:
			var n := int(item[pair[1]])
			var value := "0" if n == 0 else "%+d" % n
			view.set_text_in_any(row, [str(pair[0])], UiValue.compare(value, n, 0, false, true))
		if row.get_meta("opinion_tag", "") != item.tag:
			row.set_meta("opinion_tag", item.tag)
			var flag := view.get_control_in(row, "country_flag") as Button
			var style := StyleBoxTexture.new()
			style.texture = _flags.get_flag(_directory, item.tag, str(flag.get_meta("eu4_sprite")))
			Layout.fit_intrinsic_art(flag, style.texture)
			for state in ["normal", "hover", "pressed"]:
				flag.add_theme_stylebox_override(state, style)
