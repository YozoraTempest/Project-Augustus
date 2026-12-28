# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested

const Layout := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")
const UpgradeDialog := preload("res://scenes/game/binders/eu4_subject_upgrade_dialog.gd")
const SOURCE := "interface/countrysubjectsview.gui"
const WINDOW := "countrysubjectview"
const COMPANY := "subject_trade_company_item"
const ROW := "subject_item"
const LIST := "subjects_listbox"
const DETAIL := "selected_subject_window"
const SUMMARY := "country_subjects_info"
const INTERACTION_WINDOW := "subject_interaction_window"
const INTERACTION_LIST := "subject_interaction_list"
const INTERACTION_ENTRY := "subject_interaction_entry"
const INTERACTION_ITEM := "subject_interaction_item"
const ART := ["subjectspanel_bg_bottom", "subject_overlay_bg"]
const SORT := {
	"sort_subjects_button": ["type_id", "SUBJECT_SORT_TYPE"],
	"sort_name_button": ["name", "SUBJECT_SORT_NAME"],
	"sort_relation_button": ["opinion", "SUBJECT_SORT_OPINION"],
	"sort_income_button": ["income", "SUBJECT_SORT_INCOME"],
	"sort_liberty_desire_button": ["liberty", "SUBJECT_SORT_BREAK"],
	"sort_armysize_button": ["regiments", "SUBJECT_SORT_ARMY"],
}
const DIRTY := (
	AugustusSession.DIRTY_PROVINCE_ECO | AugustusSession.DIRTY_MILITARY |
	AugustusSession.DIRTY_COURT | AugustusSession.DIRTY_SUCCESSION | AugustusSession.DIRTY_DIPLOMACY | AugustusSession.DIRTY_MODIFIERS |
	AugustusSession.DIRTY_MAP_CONTROL | AugustusSession.DIRTY_DYNAMIC_COUNTRIES |
	AugustusSession.DIRTY_COLONIES | AugustusSession.DIRTY_TREASURY | AugustusSession.DIRTY_TRADE_COMPANIES
)
const FALLBACK_TEXT := {
	"HEADER_SUBJECTS": "Subjects",
	"ANNEXTITLE": "Annex Vassal",
	"CANCEL_ANNEXTITLE": "Cancel Annexation",
	"INTEGRATETITLE": "Integrate",
	"CANCEL_INTEGRATETITLE": "Cancel Integration",
	"INTEGRATEDESC": "Start integrating your union partner.",
	"CANCEL_INTEGRATEDESC": "End integration and recall your diplomat.",
	"SHOW_OVERLORD": "Show Overlord",
	"SHOW_SUBJECTS": "Show Subjects",
	"CLOSE": "Close",
	"TARRIFFS_EFFICIENCY": "Tariff Efficiency",
	"DONE": "Done",
	"at_war": "At War",
	"PW_CAPITAL": "Capital",
	"liberty_desire": "Liberty Desire",
	"DIP": "Diplomatic",
	"DEFAULT_OVERLORD": "Overlord",
	"vassal_title": "Vassal",
	"colony_title": "Colony",
	"march_title": "March",
	"personal_union_title": "Personal Union",
	"client_state_title": "Client State",
	"tributary_title": "Tributary",
	"vassal_overlord_title": "Vassal",
	"colony_overlord_title": "Colony",
	"march_overlord_title": "March",
	"personal_union_overlord_title": "Personal Union",
	"client_state_overlord_title": "Client State",
	"tributary_overlord_title": "Tributary",
	"SUBJECT_SORT_TYPE": "Sort by type",
	"SUBJECT_SORT_NAME": "Sort by name",
	"SUBJECT_SORT_OPINION": "Sort by opinion",
	"SUBJECT_SORT_INCOME": "Sort by income",
	"SUBJECT_SORT_BREAK": "Sort by liberty desire",
	"SUBJECT_SORT_ARMY": "Sort by army size",
	"ANNEX_INPROGRESS3": "Annexation progress $PROGRESS|1$% ($VAL|G$/$COST|Y$), estimated to be done $DATE|Y$.\nUses $DRAIN$ DIP each month.",
	"AUG_ANNEX_PROGRESS_NO_DATE": "Progress $PROGRESS|1$% ($VAL|G$/$COST|Y$).\nUses $DRAIN$ DIP each month.",
	"NO_ANNEX_PROGRESS_AT_WAR": "Both countries need to be at peace for an annexation to progress.",
	"NO_ANNEX_PROGRESS_WHILE_CAPITAL_TAKEN": "Annexation will not progress while they don't control their capital.",
	"NO_ANNEX_PROGRESS_LIBERTY": "They must have less than $LIMIT$ Liberty desire for annexation to progress, but currently have $AMOUNT$.",
	"NO_ANNEX_PROGRESS_LACK_DIP": "Needs at least $COST$ DIP to progress.",
	"AUG_ANNEX_PAUSED_NO_DIP_SHORT": "No DIP",
	"AUG_ANNEX_PAUSED_NO_RATE_SHORT": "No progress",
	"AUG_ANNEX_PAUSED_NO_RATE": "No diplomatic power can be spent each month, so annexation cannot progress.",
	"ANNEXTOTALAMOUNT": "The annexation is estimated to cost a total of $COST$ DIP.",
	"ANNEX_NATION_ESTIMATED_DONE2": "Annexation is estimated to be done $DATE|Y$, and will cost $VAL|Y$ DIP per month, unless conditions change.",
}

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
var _interaction_open := false
var _interaction_tag := ""
var _interaction_rows: Array = []
var _annex_pending := false
var _upgrade_dialog: UpgradeDialog
var _upgrade_source: Dictionary
var _upgrade_origin := Vector2.ZERO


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
	if _original:
		_upgrade_source = source
		_upgrade_origin = origin
	else:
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
	visibility_changed.connect(func() -> void:
		if not is_visible_in_tree():
			_close_upgrades()
		_refresh())
	GameSession.world_committed.connect(_committed)
	_refresh()


func motion_definition() -> Control:
	return _runtime.focus if _original else null


func _input(event: InputEvent) -> void:
	if not is_visible_in_tree() or not event is InputEventKey or not event.pressed or event.echo:
		return
	if _upgrade_dialog != null and _upgrade_dialog.handle_key(event):
		get_viewport().set_input_as_handled()
		return
	if not _selected.is_empty() and event.get_keycode_with_modifiers() == _detail_shortcut:
		_select("")
		get_viewport().set_input_as_handled()


func _mount_original(source: Dictionary, origin: Vector2) -> bool:
	var templates: Dictionary = source.get("templates", {})
	if not templates.has_all([WINDOW, ROW, INTERACTION_ENTRY, "subject_interaction_item"]):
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
		"balance_label", "balance", "list"]):
		return false
	var interaction := Layout.child(_window, INTERACTION_WINDOW)
	if not _keep(interaction, ["background", "description", INTERACTION_LIST, "back_button"]):
		return false
	detail.layout.visible = false
	_keep(_window, ART + SORT.keys() + ["subjectspanel_bg_top", "window_title", "close_button",
		LIST, SUMMARY, DETAIL, INTERACTION_WINDOW, "liberty_desire_icon", "liberty_desire_value"])
	Layout.shift(_window, -origin)
	var mounted := source.duplicate()
	mounted.roots = UiBuilder.direct_markers(source.roots).values() + [_window]
	mounted.templates = {
		ROW: row,
		INTERACTION_ENTRY: templates[INTERACTION_ENTRY],
		"subject_interaction_item": templates["subject_interaction_item"],
	}
	if templates.has(COMPANY):
		var company: Dictionary = templates[COMPANY].duplicate(true)
		_keep(company, ["flag", "subject_company_icon", "name", "income", "icon_strong_merchant"])
		mounted.templates[COMPANY] = company
	mounted.coordinate_space = "baseline_1080"
	GameSession.ui_font_cache.use_directory(_directory)
	_runtime.open_spec(mounted, GameSession.ui_font_cache)
	_runtime.show_window(WINDOW)
	var background := _runtime.view.get_control(ART[0]) as TextureRect
	if background == null or background.texture == null:
		return false
	background.set_script(Layout.ArtHit)
	background.mouse_filter = Control.MOUSE_FILTER_STOP
	for slot: String in ["subjectspanel_bg_top", "subject_actions_blank_bg"]:
		var panel := _runtime.view.get_control(slot) as TextureRect
		if panel != null and panel.texture != null:
			panel.set_script(Layout.ArtHit)
			panel.mouse_filter = Control.MOUSE_FILTER_STOP
	_runtime.view.set_visible(INTERACTION_WINDOW, false)
	_runtime.view.bind_button_in_any(
		_runtime.view.get_control(INTERACTION_WINDOW), ["back_button"], _close_interactions)
	return true


static func _keep(spec: Dictionary, names: Array) -> bool:
	if spec.is_empty():
		return false
	spec.children = spec.children.filter(func(slot: Dictionary) -> bool: return slot.name in names)
	return true


func _mount_fallback() -> void:
	var row := UiSpec.button("fallback_subject", {"text": ""})
	_runtime.open_spec(UiSpec.document("subjects", [UiSpec.panel("fallback", {"gap": 6}, [
		UiSpec.text("window_title", {"text": _loc("HEADER_SUBJECTS")}),
		UiSpec.list("fallback_subjects", {"min_size": Vector2(520, 220), "item_template": row}),
		UiSpec.text("fallback_detail", {"min_size": Vector2(520, 48)}),
		UiSpec.row("fallback_actions", {"gap": 6}, [
			UiSpec.button("fallback_annex", {"text": _loc("ANNEXTITLE")}),
			UiSpec.button("fallback_cancel", {"text": _loc("CANCEL_ANNEXTITLE")}),
			UiSpec.button("fallback_upgrade", {"text": GameText.label(UpgradeDialog.TITLE)}),
		]),
		UiSpec.button("toggle_overlord", {"text": _loc("SHOW_OVERLORD")}),
		UiSpec.button("close_button", {"text": _loc("CLOSE")}),
	])], {"fallback_subject": row}))
	view = _runtime.view
	view.bind_button("fallback_annex", _dispatch_annex.bind("start_annexation"))
	view.bind_button("fallback_cancel", _dispatch_annex.bind("cancel_annexation"))
	view.bind_button("fallback_upgrade", _open_upgrades)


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
	var background := view.get_control(ART[0]) as Layout.ArtHit
	var header := view.get_control("subjectspanel_bg_top") as TextureRect
	if is_visible_in_tree() and header != null and Layout.child(_window, "subjectspanel_bg_top").layout.visible:
		header.visible = not _has_integrated_header(background, header)
	var extent := background.get_rect().end
	if not _selected.is_empty():
		var detail := view.get_control(DETAIL)
		var art := view.get_control("subject_actions_blank_bg")
		if art != null:
			extent = extent.max(detail.position + art.get_rect().end)
	size = _runtime.focus.position + extent


func _has_integrated_header(background: Layout.ArtHit, header: TextureRect) -> bool:
	if header.get_meta("eu4_sprite", "") != "GFX_country_diplomacy_view_bg_top" \
			or background.get_meta("eu4_sprite", "") != "GFX_country_subject_bg" \
			or not background.position.is_equal_approx(header.position) or background.texture == null:
		return false
	# 沿页眉中线检查顶框、页签和标题三行，分体底图留空时保留独立页眉。
	var image := background.art_image()
	for slot: Control in [view.get_control("close_button"), header, view.get_control("window_title")]:
		if slot == null:
			return false
		var point := Vector2(header.get_rect().get_center().x, slot.get_rect().get_center().y)
		if not background.get_rect().has_point(point):
			return false
		var local := point - background.position
		if image.get_pixelv(Vector2i(local * Vector2(image.get_size()) / background.size)).a < 1.0:
			return false
	return true


func _committed(change: Dictionary) -> void:
	if change.reset:
		_close_upgrades()
		_overlord = false
		_selected = ""
		_interaction_tag = ""
		if _interaction_open:
			_close_interactions()
		elif _original and view != null:
			view.set_visible(INTERACTION_WINDOW, false)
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
	var companies: Array[Dictionary] = []
	if not _overlord and GameSession.is_started():
		var page: Dictionary = GameSession.session.get_company_regions(0)
		for company: Dictionary in page.get("regions", []):
			companies.append({"company": true, "key": "company:" + page.country + ":" + company.region,
				"tag": page.country, "name": GameText.label(company.region), "strong": company.strong == true,
				"text": GameText.label(company.region) + " · " + str(company.members.size()), "tooltip": GameText.label(company.region)})
	if not _selected.is_empty() and not rows.any(func(row: Dictionary) -> bool: return row.tag == _selected):
		_selected = ""
	if _upgrade_dialog != null and not _upgrade_dialog.subject.is_empty():
		var upgrades := _upgrades(details.get(_upgrade_dialog.subject, {}))
		if _upgrade_dialog.subject != _selected or (upgrades.is_empty() and not _data.get("upgrades_loading", false)):
			_close_upgrades()
		elif not upgrades.is_empty():
			_upgrade_dialog.update_rows(upgrades)
	if not _original:
		if _interaction_tag.is_empty() or not rows.any(func(row: Dictionary) -> bool: return row.tag == _interaction_tag):
			_interaction_tag = _selected if not _selected.is_empty() else ""
	elif _interaction_open and not rows.any(func(row: Dictionary) -> bool: return row.tag == _interaction_tag):
		_interaction_open = false
		_interaction_tag = ""
		view.set_visible(INTERACTION_WINDOW, false)
	if not _original:
		view.set_button_text("toggle_overlord", toggle_caption)
		var fallback_rows: Array[Dictionary] = []
		for row: Dictionary in rows:
			fallback_rows.append({
				"tag": row.tag,
				"text": ("◆ " if row.kind == "colony" else "") + row.name + " · " + _kind_label(row),
				"tooltip": _subject_tooltip(row),
			})
		for item: Dictionary in fallback_rows:
			item.key = "subject:" + item.tag
		fallback_rows.append_array(companies)
		view.bind_keyed_list("fallback_subjects", "fallback_subject", fallback_rows, "key", _bind_fallback_row)
		var item: Dictionary = _data.get("subject_details", {}).get(_interaction_tag, {})
		var annex: Dictionary = item.get("annex", {})
		view.set_visible("fallback_upgrade", not _upgrades(item).is_empty())
		view.set_button_text("fallback_annex", _loc(_annex_title(annex, false)))
		view.set_button_text("fallback_cancel", _loc(_annex_title(annex, true)))
		if item.is_empty():
			view.set_text("fallback_detail", "")
			view.set_disabled("fallback_annex", true)
			view.set_disabled("fallback_cancel", true)
		else:
			var lines := PackedStringArray([item.name, _kind_label(item), _opinion(item)])
			if item.has("colonial_region_name"):
				lines.append(str(item.colonial_region_name))
			if item.has("tariff"):
				lines.append(_format("TARRIFFS_EFFICIENCY") + ": " + _money(item.tariff))
			if annex.get("active", false):
				lines.append_array(_annex_lines(annex))
				var pause := _annex_pause_text(annex)
				if not pause.is_empty():
					lines.append(pause)
			view.set_text("fallback_detail", "\n".join(lines))
			view.set_disabled("fallback_annex", _annex_pending
				or bool(annex.get("active", false)) or not bool(annex.get("can_start", false)))
			view.set_disabled("fallback_cancel", _annex_pending
				or not bool(annex.get("active", false)) or not bool(annex.get("can_cancel", false)))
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
	var entries: Array[Dictionary] = []
	for item: Dictionary in rows:
		var entry := item.duplicate()
		entry.key = "subject:" + item.tag
		entries.append(entry)
	entries.append_array(companies)
	view.bind_keyed_list(LIST, ROW, entries, "key", _bind_row)
	if _interaction_open:
		_show_interactions()
	else:
		_show_detail()


func _toggle_overlord() -> void:
	_close_upgrades()
	_interaction_tag = ""
	if _interaction_open:
		_close_interactions()
	_overlord = not _overlord
	_selected = ""
	if _overlord and _sort in ["income", "liberty"]:
		_sort = "name"
		_ascending = true
	_render()


func _change_sort(by: String) -> void:
	_ascending = not _ascending if _sort == by else by in ["name", "type_id"]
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
	var is_company := bool(item.get("company", false))
	var panel := row.get_node_or_null("CompanyRow") as Control
	if panel != null:
		panel.visible = is_company
	row.mouse_filter = Control.MOUSE_FILTER_STOP
	if is_company:
		for child in row.get_children():
			if child is Control and child != panel:
				child.hide()
		row.set_meta("subject_tag", "")
		row.tooltip_text = item.tooltip
		if panel == null and _runtime.top_level_template(COMPANY) != null:
			panel = _runtime.instance_template(COMPANY, row)
			panel.name = "CompanyRow"
		if panel != null:
			_set_flag(panel, item)
			view.set_text_in_any(panel, ["name"], item.text)
			view.set_text_in_any(panel, ["income"], "—")
			var strong := view.get_control_in(panel, "icon_strong_merchant")
			if strong != null: strong.visible = item.strong
		else:
			var label := view.get_control_in(row, "name")
			if label != null:
				label.show()
				view.set_control_text(label, item.text)
		return
	view.set_text_in_any(row, ["name"], item.name)
	view.set_text_in_any(row, ["relation"], _opinion(item))
	view.set_text_in_any(row, ["liberty_value"], "%d%%" % item.liberty if item.has("liberty") else "")
	view.set_text_in_any(row, ["armysize"], str(item.regiments))
	var income: Variant = item.get("tariff", item.get("income"))
	view.set_text_in_any(row, ["income"], _money(income))
	if item.has("dynamic"):
		_flags.register_dynamic_country(str(item.tag), str(item.parent_tag), item.get("color", Color.WHITE))
	_set_flag(row, item)
	_set_kind(row, "subject_type_icon", item)
	var hit := view.get_control_in(row, "interactions_dropdown_button") as BaseButton
	if hit != null:
		hit.tooltip_text = "%s · %s" % [item.name, _kind_label(item)]
		view.bind_button_in_any(row, ["interactions_dropdown_button"], _open_interactions.bind(item.tag))
	if not row.has_meta("subject_row_bound"):
		row.mouse_filter = Control.MOUSE_FILTER_STOP
		row.gui_input.connect(_on_row_input.bind(row))
		row.set_meta("subject_row_bound", true)
	row.set_meta("subject_tag", item.tag)
	row.tooltip_text = _subject_tooltip(item)


func _on_row_input(event: InputEvent, row: Control) -> void:
	if event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_LEFT:
		var tag := str(row.get_meta("subject_tag", ""))
		if not tag.is_empty():
			_select(tag)
		get_viewport().set_input_as_handled()


func _subject_tooltip(item: Dictionary) -> String:
	var lines := PackedStringArray([item.name, _kind_label(item)])
	if item.has("colonial_region_name"):
		lines.append(str(item.colonial_region_name))
	if item.has("tariff"):
		lines.append(_format("TARRIFFS_EFFICIENCY") + ": " + _money(item.tariff))
	return "\n".join(lines)


func _select(tag: String) -> void:
	_close_upgrades()
	_selected = "" if tag == _selected else tag
	if _interaction_open:
		_close_interactions()
	_show_detail()


func _show_detail() -> void:
	if not _original:
		_render()
		return
	var panel := view.get_control(DETAIL)
	if _interaction_open:
		panel.visible = false
		return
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
		_bind_annex_detail(panel, item)
	_fit_art()


func _bind_annex_detail(panel: Control, item: Dictionary) -> void:
	var annex: Dictionary = item.get("annex", {})
	var lines: Array[Dictionary] = []
	var index := 0
	if item.get("kind", "") == "colony":
		if item.has("colonial_region_name"):
			lines.append({
				"id": index,
				"text": str(item.colonial_region_name),
				"tooltip": str(item.colonial_region_name),
			})
			index += 1
		if item.has("tariff"):
			lines.append({
				"id": index,
				"text": _format("TARRIFFS_EFFICIENCY") + ": " + _money(item.tariff),
				"tooltip": _format("TARRIFFS_EFFICIENCY") + ": " + _money(item.tariff),
			})
			index += 1
	if annex.get("active", false):
		var tooltip := "\n".join(_annex_lines(annex))
		var pause := _annex_pause_text(annex)
		if not pause.is_empty():
			tooltip += "\n" + pause
		for line: String in _annex_short_lines(annex):
			lines.append({"id": index, "text": line, "tooltip": tooltip})
			index += 1
	if not _upgrades(item).is_empty() and UpgradeDialog.has_native_dialog(_upgrade_source):
		lines.append({"id": "relationship_upgrade", "text": GameText.label(UpgradeDialog.TITLE),
			"tooltip": GameText.label("UPGRADE_SUBJECT_TYPE_DESC"), "upgrade": true})
	view.bind_keyed_list("list", INTERACTION_ITEM, lines, "id", _bind_detail_line, panel)


func _bind_detail_line(row: Control, item: Dictionary, _is_new: bool) -> void:
	view.set_text_in_any(row, ["name"], item.text)
	row.tooltip_text = str(item.get("tooltip", ""))
	var upgrade := bool(item.get("upgrade", false))
	var button := view.get_control_in(row, "interact_button") as BaseButton
	if button != null:
		button.disabled = not upgrade
		button.tooltip_text = row.tooltip_text
		view.bind_button_in_any(row, ["interact_button"], _open_upgrades)
	var icon := view.get_control_in(row, "interact_icon") as TextureRect
	if icon != null:
		icon.texture = _runtime.font_cache.texture_for(UpgradeDialog.ICON) if upgrade else null
		icon.visible = icon.texture != null
		Layout.fit_intrinsic_art(icon, icon.texture)
	var declared: Vector2 = row.get_meta("eu4_box", Vector2.ZERO)
	var minimum := row.custom_minimum_size
	minimum.y = maxf(minimum.y, declared.y)
	if minimum.y <= 0.0 and button != null:
		minimum.y = button.get_combined_minimum_size().y
	row.custom_minimum_size = minimum
	var flag := view.get_control_in(row, "subject_flag")
	if flag != null:
		flag.visible = false


func _upgrades(item: Dictionary) -> Array:
	return [] if _overlord else item.get("upgrades", [])


func _open_upgrades() -> void:
	var item: Dictionary = _data.get("subject_details", {}).get(_selected, {})
	var upgrades := _upgrades(item)
	if upgrades.is_empty():
		return
	if _upgrade_dialog == null:
		_upgrade_dialog = UpgradeDialog.new()
		add_child(_upgrade_dialog)
		_upgrade_dialog.setup(_upgrade_source, _upgrade_origin, _flags, _directory)
	elif _upgrade_dialog.subject == _selected:
		return
	_upgrade_dialog.open(_selected, GameSession.get_player_country(), upgrades, GameSession.upgrade_subject)


func _close_upgrades() -> void:
	if _upgrade_dialog != null:
		_upgrade_dialog.close()


func _annex_short_lines(annex: Dictionary) -> PackedStringArray:
	var lines := PackedStringArray([
		"%.0f%%  %.1f/%.1f" % [
			float(annex.get("progress_percent", 0.0)),
			float(annex.get("progress_dip", 0.0)),
			float(annex.get("total_dip", 0.0)),
		],
		"%.1f/mo" % float(annex.get("monthly_dip", 0.0)),
	])
	var completes := str(annex.get("completes_on", "")).strip_edges()
	if not completes.is_empty():
		lines.append("%s %s" % [_text("DONE"), completes])
	var pause := _annex_pause_short(annex)
	if not pause.is_empty():
		lines.append(pause)
	return lines


func _annex_pause_short(annex: Dictionary) -> String:
	match str(annex.get("pause_reason", "")):
		"war", "battle":
			return _text("at_war")
		"capital":
			return _text("PW_CAPITAL")
		"liberty":
			return "%s %d/%d" % [
				_text("liberty_desire"),
				int(annex.get("liberty", 0)),
				int(annex.get("liberty_threshold", 50)),
			]
		"dip":
			return _text("AUG_ANNEX_PAUSED_NO_DIP_SHORT")
		"rate":
			return _text("AUG_ANNEX_PAUSED_NO_RATE_SHORT")
	return ""


func _annex_lines(annex: Dictionary) -> PackedStringArray:
	var values := {
		"PROGRESS|1": "%.1f" % float(annex.get("progress_percent", 0.0)),
		"VAL|G": "%.1f" % float(annex.get("progress_dip", 0.0)),
		"COST|Y": "%.1f" % float(annex.get("total_dip", 0.0)),
		"DRAIN": "%.1f" % float(annex.get("monthly_dip", 0.0)),
	}
	var completes := str(annex.get("completes_on", "")).strip_edges()
	var key := "AUG_ANNEX_PROGRESS_NO_DATE"
	if not completes.is_empty():
		values["DATE|Y"] = completes
		key = "INTEGRATE_INPROGRESS3" if annex.get("integration", false) else "ANNEX_INPROGRESS3"
		if _text(key) == key:
			key = "AUG_ANNEX_PROGRESS_NO_DATE"
	var lines := PackedStringArray()
	for line in _format(key, values).split("\n", false):
		if not line.strip_edges().is_empty():
			lines.append(line.strip_edges())
	return lines


func _annex_pause_text(annex: Dictionary) -> String:
	match str(annex.get("pause_reason", "")):
		"war", "battle":
			return _text("NO_ANNEX_PROGRESS_AT_WAR")
		"capital":
			return _text("NO_ANNEX_PROGRESS_WHILE_CAPITAL_TAKEN")
		"liberty":
			return _format("NO_ANNEX_PROGRESS_LIBERTY", {
				"LIMIT": int(annex.get("liberty_threshold", 50)),
				"AMOUNT": int(annex.get("liberty", 0)),
			})
		"rate":
			return _text("AUG_ANNEX_PAUSED_NO_RATE")
		"dip":
			return _format("NO_ANNEX_PROGRESS_LACK_DIP", {
				"COST": "%.1f" % float(annex.get("monthly_dip", 0.0)),
			})
	return ""


func _open_interactions(tag: String) -> void:
	_close_upgrades()
	var detail: Dictionary = _data.get("subject_details", {}).get(tag, {})
	var annex: Dictionary = detail.get("annex", {})
	if not annex.get("annexable", false) and not annex.get("active", false):
		_select(tag)
		return
	_selected = tag
	_interaction_tag = tag
	_interaction_open = true
	_show_detail()
	view.set_visible(DETAIL, false)
	_show_interactions()


func _close_interactions() -> void:
	if not _interaction_open:
		return
	_interaction_open = false
	_interaction_tag = ""
	if _original:
		view.set_visible(INTERACTION_WINDOW, false)
	_show_detail()
	_fit_art()


func _show_interactions() -> void:
	var detail: Dictionary = _data.get("subject_details", {}).get(_interaction_tag, {})
	var annex: Dictionary = detail.get("annex", {})
	var rows: Array[Dictionary] = []
	if annex.get("active", false):
		rows.append({
			"id": "cancel", "title": _annex_title(annex, true), "action": "cancel_annexation",
			"enabled": not _annex_pending and bool(annex.get("can_cancel", false)), "annex": annex,
		})
	elif annex.get("annexable", false):
		rows.append({
			"id": "start", "title": _annex_title(annex, false), "action": "start_annexation",
			"enabled": not _annex_pending and bool(annex.get("can_start", false)), "annex": annex,
		})
	if rows.is_empty():
		_close_interactions()
		return
	var window := view.get_control(INTERACTION_WINDOW)
	UiRuntime.set_window_shown(window, true)
	window.mouse_filter = Control.MOUSE_FILTER_STOP
	view.bind_keyed_list(INTERACTION_LIST, INTERACTION_ENTRY, rows, "id", _bind_interaction_row, window)


static func _annex_title(annex: Dictionary, cancel: bool) -> String:
	if annex.get("integration", false):
		return "CANCEL_INTEGRATETITLE" if cancel else "INTEGRATETITLE"
	return "CANCEL_ANNEXTITLE" if cancel else "ANNEXTITLE"


func _bind_interaction_row(row: Control, item: Dictionary, _is_new: bool) -> void:
	view.set_text_in_any(row, ["name"], _text(item.title))
	var flag := view.get_control_in(row, "subject_flag") as TextureRect
	if flag != null:
		flag.texture = _flags.get_flag(_directory, _interaction_tag, flag.get_meta("eu4_sprite", ""))
		Layout.fit_intrinsic_art(flag, flag.texture)
		flag.visible = flag.texture != null
	var annex: Dictionary = item.annex
	var tooltip: String
	if annex.get("integration", false):
		tooltip = _loc("CANCEL_INTEGRATEDESC" if annex.get("active", false) else "INTEGRATEDESC")
	else:
		tooltip = _format("ANNEXTOTALAMOUNT", {"COST": "%.1f" % float(annex.get("total_dip", 0.0))})
	row.tooltip_text = _text(item.title) + "\n" + tooltip
	if not row.has_meta("interaction_bound"):
		row.mouse_filter = Control.MOUSE_FILTER_STOP
		row.gui_input.connect(_on_interaction_input.bind(row))
		row.set_meta("interaction_bound", true)
	row.set_meta("interaction_action", item.action)
	row.set_meta("interaction_enabled", item.enabled)
	row.modulate = Color.WHITE if item.enabled else Color(0.6, 0.6, 0.6)


func _bind_fallback_row(row: Control, item: Dictionary, _is_new: bool) -> void:
	var button := row as Button
	if button == null:
		return
	button.disabled = item.get("company", false)
	button.text = str(item.text)
	button.tooltip_text = str(item.tooltip)
	if not button.has_meta("fallback_bound"):
		button.pressed.connect(func() -> void:
			_close_upgrades()
			_interaction_tag = str(button.get_meta("fallback_tag", ""))
			_selected = _interaction_tag
			_render())
		button.set_meta("fallback_bound", true)
	button.set_meta("fallback_tag", item.tag)


func _on_interaction_input(event: InputEvent, row: Control) -> void:
	if not (event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_LEFT):
		return
	if _annex_pending:
		return
	if not bool(row.get_meta("interaction_enabled", false)):
		return
	_dispatch_annex(str(row.get_meta("interaction_action", "")))
	get_viewport().set_input_as_handled()


func _dispatch_annex(action: String) -> void:
	if _annex_pending:
		return
	var target := _interaction_tag if not _interaction_tag.is_empty() else _selected
	if action.is_empty() or target.is_empty():
		return
	_set_annex_pending(true)
	await GameSession.dispatch_command(action, {"target": target})
	_set_annex_pending(false)
	_interaction_tag = target
	_refresh()


func _set_annex_pending(pending: bool) -> void:
	_annex_pending = pending
	if not _original:
		if view != null:
			_render()
	elif _interaction_open:
		_show_interactions()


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
	var type_id: String = item.type_id
	if _overlord:
		for key: String in [type_id + "_overlord_title", type_id + "_overlord"]:
			var label := _loc(key)
			if label != key:
				return label
		return _loc("DEFAULT_OVERLORD")
	var key := type_id + "_title"
	var label := _loc(key)
	return _loc(str(item.kind) + "_title") if label == key else label


static func _money(value: Variant) -> String:
	return "" if value == null else "%.2f" % float(value)


static func _opinion(item: Dictionary) -> String:
	return "%+d" % item.opinion if item.has("opinion") else ""


static func _loc(key: String) -> String:
	var text := "" if GameSession.assets == null else GameSession.assets.localise_eu4(key)
	return text if not text.is_empty() else str(FALLBACK_TEXT.get(key, key))


func _text(key: String) -> String:
	var text := "" if GameSession.assets == null else GameSession.assets.localisation_source(key)
	return text if not text.is_empty() else str(FALLBACK_TEXT.get(key, key))


func _format(key: String, values := {}) -> String:
	var message := _text(key)
	for field: String in values:
		message = message.replace("$" + field + "$", str(values[field]))
	return message
