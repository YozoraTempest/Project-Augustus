# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested

const Layout := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")
const SOURCE := "interface/countrysubjectsview.gui"
const WINDOW := "countrysubjectview"
const ROW := "subject_item"
const LIST := "subjects_listbox"
const DETAIL := "selected_subject_window"
const SUMMARY := "country_subjects_info"
const ART := ["subjectspanel_bg_bottom", "subject_overlay_bg"]
const SORT := {
	"sort_subjects_button": ["kind", "SUBJECT_SORT_TYPE"],
	"sort_name_button": ["name", "SUBJECT_SORT_NAME"],
	"sort_relation_button": ["opinion", "SUBJECT_SORT_OPINION"],
	"sort_income_button": ["income", "SUBJECT_SORT_INCOME"],
	"sort_liberty_desire_button": ["liberty", "SUBJECT_SORT_BREAK"],
	"sort_armysize_button": ["regiments", "SUBJECT_SORT_ARMY"],
}
const DIRTY := (
	AugustusSession.DIRTY_PROVINCE_ECO | AugustusSession.DIRTY_MILITARY |
	AugustusSession.DIRTY_DIPLOMACY | AugustusSession.DIRTY_MODIFIERS |
	AugustusSession.DIRTY_MAP_CONTROL
)

var view: UiView
var _runtime: UiRuntime
var _original := false
var _directory := ""
var _flags: UiFlagCache
var _window: Dictionary
var _data: Dictionary
var _sort := "name"
var _ascending := true
var _overlord := false
var _selected := ""
var _detail_shortcut := KEY_NONE


func setup(directory: String, origin: Vector2, source: Dictionary = {}) -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	_directory = directory
	_flags = UiFlagCache.new(GameSession.assets)
	_runtime = UiRuntime.new()
	add_child(_runtime)
	if source.is_empty() and not directory.is_empty():
		var loaded := GameSession.assets.load_ui_document(directory, SOURCE)
		if loaded.ok:
			source = loaded.document
	_original = _mount_original(source, origin)
	if not _original:
		_mount_fallback()
	view = _runtime.view
	view.bind_button("close_button", close_requested.emit)
	view.bind_button("toggle_overlord", _toggle_overlord)
	if _original:
		for button: String in SORT:
			view.bind_button(button, _change_sort.bind(SORT[button][0]))
			view.set_tooltip(button, _loc(SORT[button][1]))
		var detail := view.get_control(DETAIL)
		view.bind_button_in_any(detail, ["close_button"], _select.bind(""))
		_detail_shortcut = OS.find_keycode_from_string(view.get_control_in(detail, "close_button").get_meta("eu4_shortcut", ""))
		_runtime.layout_resolution_changed.connect(_fit_art.unbind(1))
		_fit_art()
	else:
		size = view.get_control("fallback").get_combined_minimum_size()
	visibility_changed.connect(_refresh)
	GameSession.world_committed.connect(_committed)
	_refresh()


func motion_definition() -> Control:
	return _runtime.focus if _original else null


func _input(event: InputEvent) -> void:
	if (is_visible_in_tree() and not _selected.is_empty() and event is InputEventKey
			and event.pressed and not event.echo and event.get_keycode_with_modifiers() == _detail_shortcut):
		_select("")
		get_viewport().set_input_as_handled()


func _mount_original(source: Dictionary, origin: Vector2) -> bool:
	var templates: Dictionary = source.get("templates", {})
	if not templates.has_all([WINDOW, ROW]):
		return false
	_window = templates[WINDOW].duplicate(true)
	var row: Dictionary = templates[ROW].duplicate(true)
	var list := Layout.child(_window, LIST)
	if list.is_empty() or list.kind != "list" or not _keep(row, [
		"name", "interactions_dropdown_button", "flag", "subject_type_icon", "relation",
		"liberty_value", "armysize", "income",
	]):
		return false
	if not _keep(Layout.child(_window, SUMMARY), ["vassal_income", "vassal_income_label",
		"vassal_income_efficiency_value", "vassal_income_value", "total_subjects_income_label",
		"total_subjects_income", "toggle_overlord"]):
		return false
	var detail := Layout.child(_window, DETAIL)
	if not _keep(detail, ["subject_actions_blank_bg", "close_button", "subject_name", "flag",
		"subject_type", "development_icon", "development", "manpower_icon", "manpower",
		"treasury_icon", "treasury", "income_label", "income", "expenses_label", "expenses",
		"balance_label", "balance"]):
		return false
	detail.layout.visible = false
	_keep(_window, ART + SORT.keys() + ["subjectspanel_bg_top", "window_title", "close_button",
		LIST, SUMMARY, DETAIL, "liberty_desire_icon", "liberty_desire_value"])
	Layout.shift(_window, -origin)
	var mounted := source.duplicate()
	mounted.roots = UiBuilder.direct_markers(source.roots).values() + [_window]
	mounted.templates = {ROW: row}
	mounted.coordinate_space = "baseline_1080"
	GameSession.ui_font_cache.use_directory(_directory)
	_runtime.open_spec(mounted, GameSession.ui_font_cache)
	_runtime.show_window(WINDOW)
	var background := _runtime.view.get_control(ART[0]) as TextureRect
	if background == null or background.texture == null:
		return false
	background.set_script(Layout.ArtHit)
	background.mouse_filter = Control.MOUSE_FILTER_STOP
	var details_bg := _runtime.view.get_control("subject_actions_blank_bg") as TextureRect
	if details_bg != null and details_bg.texture != null:
		details_bg.set_script(Layout.ArtHit)
		details_bg.mouse_filter = Control.MOUSE_FILTER_STOP
	return true


static func _keep(spec: Dictionary, names: Array) -> bool:
	if spec.is_empty():
		return false
	spec.children = spec.children.filter(func(slot: Dictionary) -> bool: return slot.name in names)
	return true


func _mount_fallback() -> void:
	_runtime.open_spec(UiSpec.document("subjects", [UiSpec.panel("fallback", {"gap": 6}, [
		UiSpec.text("window_title", {"text": _loc("HEADER_SUBJECTS")}),
		UiSpec.text("subject_lines"),
		UiSpec.button("toggle_overlord", {"text": _loc("SHOW_OVERLORD")}),
		UiSpec.button("close_button", {"text": _loc("CLOSE")}),
	])]))


func _fit_art() -> void:
	var band := ""
	var extension := 0.0
	for candidate: String in ["huge", "large"]:
		var marker := _runtime.position_marker("countrysubjectsview_scaling_%s_min_inc" % candidate)
		if get_viewport_rect().size.y >= marker.x:
			band = "_" + candidate
			extension = marker.y
			break
	for slot: String in ART:
		var spec := Layout.child(_window, slot)
		if spec.is_empty() or not spec.layout.responsive_rules.is_empty():
			continue
		var icon := view.get_control(slot) as TextureRect
		var sprite: String = spec.style.sprite
		var texture := _runtime.font_cache.texture_for(sprite + band)
		if texture == null and not band.is_empty():
			texture = _runtime.font_cache.texture_for(sprite)
		if texture != null:
			icon.texture = texture
			Layout.fit_intrinsic_art(icon, texture)
	var list := view.get_control(LIST)
	if Layout.child(_window, LIST).layout.responsive_rules.is_empty():
		list.size.y = list.get_meta("eu4_box", list.size).y + extension
	if Layout.child(_window, SUMMARY).layout.responsive_rules.is_empty():
		view.get_control(SUMMARY).position.y = Layout.shown(Layout.child(_window, SUMMARY)).y + extension
	var extent := view.get_control(ART[0]).get_rect().end
	if not _selected.is_empty():
		var detail := view.get_control(DETAIL)
		var art := view.get_control("subject_actions_blank_bg")
		if art != null:
			extent = extent.max(detail.position + art.get_rect().end)
	size = _runtime.focus.position + extent


func _committed(change: Dictionary) -> void:
	if change.reset:
		_overlord = false
		_selected = ""
	if change.reset or change.month_ticked or (int(change.domains) & DIRTY) != 0:
		_refresh()


func _refresh() -> void:
	if not is_visible_in_tree():
		return
	_data = {}
	if GameSession.is_started():
		_data = GameSession.backend.get_country_diplomacy(GameSession.get_player_country(), false, true)
	if _data.get("overlords", PackedStringArray()).is_empty():
		_overlord = false
	_render()


func _render() -> void:
	var toggle := view.get_control("toggle_overlord")
	toggle.visible = not _data.get("overlords", PackedStringArray()).is_empty()
	var toggle_caption := _loc("SHOW_SUBJECTS" if _overlord else "SHOW_OVERLORD")
	toggle.tooltip_text = toggle_caption
	var rows: Array[Dictionary] = []
	var details: Dictionary = _data.get("subject_details", {})
	for tag: String in _data.get("overlords" if _overlord else "subjects", PackedStringArray()):
		rows.append(details[tag])
	rows.sort_custom(_ordered)
	if not _original:
		view.set_button_text("toggle_overlord", toggle_caption)
		view.set_text("subject_lines", "\n".join(rows.map(func(row: Dictionary) -> String:
			return "%s · %s · %s" % [row.name, _kind_label(row), _opinion(row)])))
		size = view.get_control("fallback").get_combined_minimum_size()
		return
	for button: String in ["sort_income_button", "sort_liberty_desire_button"]:
		view.get_control(button).visible = not _overlord
	var own_liberty: Variant = _data.get("own_liberty")
	view.set_visible("liberty_desire_icon", _overlord and own_liberty != null)
	view.set_visible("liberty_desire_value", _overlord and own_liberty != null)
	view.set_text("liberty_desire_value", "" if own_liberty == null else "%d%%" % own_liberty)
	for slot: String in ["vassal_income", "vassal_income_label", "vassal_income_efficiency_value",
			"vassal_income_value", "total_subjects_income_label", "total_subjects_income"]:
		view.set_visible(slot, not _overlord and _data.has("vassal_income"))
	view.set_text("vassal_income_efficiency_value", str(_data.get("vassal_rate", "")))
	view.set_text("vassal_income_value", _money(_data.get("vassal_income")))
	view.set_text("total_subjects_income", _money(_data.get("vassal_income")))
	view.bind_keyed_list(LIST, ROW, rows, "tag", _bind_row)
	if not _selected.is_empty() and not rows.any(func(row: Dictionary) -> bool: return row.tag == _selected):
		_selected = ""
	_show_detail()


func _toggle_overlord() -> void:
	_overlord = not _overlord
	_selected = ""
	if _overlord and _sort in ["income", "liberty"]:
		_sort = "name"
		_ascending = true
	_render()


func _change_sort(by: String) -> void:
	_ascending = not _ascending if _sort == by else by in ["name", "kind"]
	_sort = by
	_render()


func _ordered(left: Dictionary, right: Dictionary) -> bool:
	var a: Variant = left.get(_sort)
	var b: Variant = right.get(_sort)
	if a == b:
		return left.tag < right.tag
	if a == null or b == null:
		return b == null
	if _sort == "income":
		a = float(a)
		b = float(b)
	return a < b if _ascending else a > b


func _bind_row(row: Control, item: Dictionary, _is_new: bool) -> void:
	row.custom_minimum_size.y = row.get_meta("eu4_box", row.size).y
	view.set_text_in_any(row, ["name"], item.name)
	view.set_text_in_any(row, ["relation"], _opinion(item))
	view.set_text_in_any(row, ["liberty_value"], "%d%%" % item.liberty if item.has("liberty") else "")
	view.set_text_in_any(row, ["armysize"], str(item.regiments))
	view.set_text_in_any(row, ["income"], _money(item.get("income")))
	_set_flag(row, item)
	_set_kind(row, "subject_type_icon", item)
	var hit := view.get_control_in(row, "interactions_dropdown_button") as BaseButton
	if hit != null:
		hit.tooltip_text = "%s · %s" % [item.name, _kind_label(item)]
		view.bind_button_in_any(row, ["interactions_dropdown_button"], _select.bind(item.tag))


func _select(tag: String) -> void:
	_selected = "" if tag == _selected else tag
	_show_detail()


func _show_detail() -> void:
	var panel := view.get_control(DETAIL)
	panel.visible = not _selected.is_empty()
	if panel.visible:
		var item: Dictionary = _data.subject_details[_selected]
		var country := GameSession.backend.get_country_preview(_selected)
		var budget := GameSession.backend.get_country_economy_info(_selected)
		var manpower := GameSession.backend.get_country_manpower(_selected)
		view.set_text_in_any(panel, ["subject_name"], item.name)
		view.set_text_in_any(panel, ["development"], str(country.development) if country.get("development") != null else "")
		view.set_text_in_any(panel, ["manpower"], str(manpower.get("available", "")))
		view.set_text_in_any(panel, ["treasury"], _money(budget.get("treasury")))
		view.set_text_in_any(panel, ["income"], _money(budget.get("total_income")))
		view.set_text_in_any(panel, ["expenses"], _money(budget.get("total_expense")))
		view.set_text_in_any(panel, ["balance"], _money(budget.get("monthly_balance")))
		_set_flag(panel, item)
		_set_kind(panel, "subject_type", item)
	_fit_art()


func _set_flag(host: Control, item: Dictionary) -> void:
	var icon := view.get_control_in(host, "flag") as TextureRect
	if icon != null:
		icon.texture = _flags.get_flag(_directory, item.tag, icon.get_meta("eu4_sprite", ""))
		Layout.fit_intrinsic_art(icon, icon.texture)


func _set_kind(host: Control, slot: String, item: Dictionary) -> void:
	var icon := view.get_control_in(host, slot) as TextureRect
	if icon != null:
		icon.texture = _runtime.font_cache.texture_for(str(item.get("kind_sprite", "")))
		icon.visible = icon.texture != null
		Layout.fit_intrinsic_art(icon, icon.texture)


func _kind_label(item: Dictionary) -> String:
	var suffix := "_overlord_title" if _overlord else "_title"
	var key: String = item.kind + suffix
	var label := _loc(key)
	return _loc("DEFAULT_OVERLORD") if _overlord and label == key else label


static func _money(value: Variant) -> String:
	return "" if value == null else "%.2f" % float(value)


static func _opinion(item: Dictionary) -> String:
	return "%+d" % item.opinion if item.has("opinion") else ""


static func _loc(key: String) -> String:
	return GameSession.assets.localise_eu4(key)
