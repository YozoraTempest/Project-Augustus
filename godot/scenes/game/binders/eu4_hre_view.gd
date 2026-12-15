# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested

const SOURCE := "interface/hre.gui"
const ROOT := "hre_window"
const VOTE := preload("res://scenes/game/binders/eu4_hre_vote_dialog.gd")
const StockDialog := preload("res://scenes/save/stock_dialog.gd")
const DIRTY := AugustusSession.DIRTY_HRE | AugustusSession.DIRTY_DIPLOMACY | AugustusSession.DIRTY_MODIFIERS
const ELECTORS := "hre_electors"
const ELECTORS_COUNT := 7
const ELECTOR_ENTRY := "hre_elector"
const EMPTY_ELECTOR_ENTRY := "hre_empty_elector"
const REFORM_ENTRY := "hre_reform_entry"
const EMPEROR_REFORM_ENTRY := "hre_reform_entry_emperor"
const MEMBER_ENTRY := "hre_member"
const FREE_CITIES_GRID := "hre_free_cities_grid"
const MEMBERS_GRID := "hre_members_grid"
const FREE_CITIES_GRIDBOX := "free_cities_grid"
const MEMBERS_GRIDBOX := "members_grid"
const FREE_CITIES_LIST := "hre_free_cities"
const MEMBERS_LIST := "hre_members"
const REFORMS_STANDARD := "reform_container_nodlc"
const REFORMS_MAINLINE := "reform_container_mainline"
const REFORMS_LEFT := "reform_container_left_branch"
const REFORMS_RIGHT := "reform_container_right_branch"
const LISTS := [FREE_CITIES_LIST, MEMBERS_LIST, "hre_league", "hre_heretic_league"]
const CLOSABLE_LISTS := [FREE_CITIES_LIST, MEMBERS_LIST]

var _runtime: UiRuntime
var _view: UiView
var _window: Control
var _original := false
var _directory := ""
var _pending := false
var _epoch := -1
var _data: Dictionary = {}
var _refresh_id := 0
var _flags: UiFlagCache
var _vote_dialog: Control
var _free_grid: Control
var _members_grid: Control


func setup(directory: String) -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_directory = directory
	_runtime = UiRuntime.new()
	_runtime.responsive = true
	add_child(_runtime)
	_flags = UiFlagCache.new(GameSession.assets)
	var loaded := GameSession.assets.load_ui_document(directory, SOURCE) if not directory.is_empty() else {}
	if loaded.get("ok", false) and not loaded.document.is_empty():
		_original = _mount_original(loaded.document)
	if not _original:
		_mount_fallback()
	_view = _runtime.view
	_window = _runtime.focus if _original else _view.get_control("hre_fallback")
	if _original:
		_install_original()
	else:
		_install_fallback()
	_vote_dialog = VOTE.new()
	add_child(_vote_dialog)
	_vote_dialog.setup(directory)
	_vote_dialog.vote_chosen.connect(_on_vote_chosen)
	close_requested.connect(close)
	if _window != null:
		_window.mouse_filter = Control.MOUSE_FILTER_STOP
		UiRuntime.set_window_shown(_window, false)
		_refresh_id = _runtime.watch_refresh(self, _window, _matches, _refresh)


func _mount_original(source: Dictionary) -> bool:
	var templates: Dictionary = source.get("templates", {})
	if not templates.has_all([ROOT, ELECTOR_ENTRY, EMPTY_ELECTOR_ENTRY, REFORM_ENTRY,
			EMPEROR_REFORM_ENTRY, MEMBER_ENTRY, FREE_CITIES_GRID, MEMBERS_GRID]):
		return false
	var window: Dictionary = templates[ROOT].duplicate(true)
	var mounted_templates: Dictionary = templates.duplicate()
	mounted_templates[FREE_CITIES_GRID] = _rename_gridbox(templates[FREE_CITIES_GRID], FREE_CITIES_GRIDBOX)
	mounted_templates[MEMBERS_GRID] = _rename_gridbox(templates[MEMBERS_GRID], MEMBERS_GRIDBOX)
	var document: Dictionary = source.duplicate()
	document.templates = mounted_templates
	document.roots = UiBuilder.direct_markers(source.roots).values() + [window]
	document.coordinate_space = "baseline_1080"
	GameSession.ui_font_cache.use_directory(_directory)
	_runtime.open_spec(document, GameSession.ui_font_cache)
	_runtime.show_window(ROOT)
	_runtime.focus.mouse_filter = Control.MOUSE_FILTER_STOP
	return true


func _rename_gridbox(template: Dictionary, gridbox_name: String) -> Dictionary:
	var copy: Dictionary = template.duplicate(true)
	for child: Variant in copy.get("children", []):
		if child is Dictionary and str(child.get("name", "")) == "gridbox":
			child.name = gridbox_name
	return copy


func _mount_fallback() -> void:
	var elector_item := UiSpec.text("elector_row")
	var reform_item := UiSpec.button("reform_row", {"text": ""})
	_runtime.responsive = false
	_runtime.open_spec(UiSpec.document("hre_fallback", [
		UiSpec.panel("hre_fallback", {"gap": 6, "padding": [16, 16, 16, 16], "theme_token": "panel.card"}, [
			UiSpec.text("fallback_title", {"text": GameText.label("AUG_HRE_TITLE"), "theme_token": "text.heading"}),
			UiSpec.text("fallback_emperor"),
			UiSpec.text("fallback_authority"),
			UiSpec.text("fallback_religion"),
			UiSpec.text("fallback_electors_label", {"text": tr("AUG_HRE_ELECTORS")}),
			UiSpec.list("fallback_electors", {"min_size": Vector2(560, 140), "item_template": elector_item}),
			UiSpec.text("fallback_reforms_label", {"text": tr("AUG_HRE_REFORMS")}),
			UiSpec.list("fallback_reforms", {"min_size": Vector2(560, 180), "item_template": reform_item}),
			UiSpec.text("fallback_members"),
			UiSpec.text("fallback_free_cities"),
			UiSpec.row("fallback_buttons", {"gap": 6}, [
				UiSpec.button("vote_button", {"text": tr("AUG_HRE_VOTE")}),
				UiSpec.button("join_button", {"text": tr("AUG_HRE_JOIN")}),
				UiSpec.button("leave_button", {"text": tr("AUG_HRE_LEAVE")}),
				UiSpec.button("add_all_button", {"text": tr("AUG_HRE_ADD_ALL")}),
				UiSpec.button("dismantel_button", {"text": tr("AUG_HRE_DISMANTLE_ACTION")}),
				UiSpec.button("close_button", {"text": GameText.label("HRE_CLOSE")}),
			]),
		]),
	], {"elector_row": elector_item, "reform_row": reform_item}), GameSession.ui_font_cache)
	_view = _runtime.view
	var panel := _view.get_control("hre_fallback")
	if panel != null:
		panel.set_anchors_and_offsets_preset(Control.PRESET_CENTER, Control.PRESET_MODE_MINSIZE)
		panel.grow_horizontal = Control.GROW_DIRECTION_BOTH
		panel.grow_vertical = Control.GROW_DIRECTION_BOTH
		panel.mouse_filter = Control.MOUSE_FILTER_STOP


func _install_original() -> void:
	for slot: String in ["join_league_button", "join_heretic_league_button", "hre_league",
			"hre_heretic_league", "imperialdiet_label", "permanent_diet_location",
			"hre_war_peace_icon", "hre_status_icon", "hre_heretic_religion_icon",
			"hre_religion_icon_2", "incident_label", "incident_options", "past_incidents_label",
			"previous_incidents_container"]:
		_view.set_visible(slot, false)
	_view.set_visible("no_incidents_label", true)
	_view.set_visible("emepror_feature_window", false)
	_bind_button("close_button", close_requested.emit)
	_bind_button("vote_button", _open_vote)
	_bind_button("dismantel_button", _dispatch_command.bind("dismantle_hre", {}, "HRE_DISMANTLE"))
	_bind_button("leave_button", _dispatch_command.bind("leave_hre", {}, "HRE_HRE"))
	_bind_button("join_button", _dispatch_command.bind("join_hre", {}, "HRE_HRE"))
	_bind_button("add_all_button", _dispatch_command.bind("add_all_provinces_to_hre", {}, "HRE_HRE"))
	_prepare_member_lists()
	_view.note_read_source("get_hre_overview", ["emperor_shield", "influence_value",
		"influence_growth", "hre_electors", "hre_free_cities", "hre_members", "vote_button",
		"join_button", "leave_button", "dismantel_button", "add_all_button"])


func _prepare_member_lists() -> void:
	for pair: Array in [[FREE_CITIES_LIST, FREE_CITIES_GRID, "_free_grid"],
			[MEMBERS_LIST, MEMBERS_GRID, "_members_grid"]]:
		var list := _view.get_control(pair[0]) as ScrollContainer
		if list == null:
			continue
		list.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
		var items := list.get_node_or_null("Items") as BoxContainer
		if items == null:
			continue
		var row := _runtime.instance_template(pair[1], items)
		if row == null:
			continue
		if pair[0] == FREE_CITIES_LIST:
			_free_grid = row
		else:
			_members_grid = row


func _install_fallback() -> void:
	_bind_button("close_button", close_requested.emit)
	_bind_button("vote_button", _open_vote)
	_bind_button("dismantel_button", _dispatch_command.bind("dismantle_hre", {}, "HRE_DISMANTLE"))
	_bind_button("leave_button", _dispatch_command.bind("leave_hre", {}, "HRE_HRE"))
	_bind_button("join_button", _dispatch_command.bind("join_hre", {}, "HRE_HRE"))
	_bind_button("add_all_button", _dispatch_command.bind("add_all_provinces_to_hre", {}, "HRE_HRE"))


func toggle() -> void:
	if _window == null:
		return
	if UiRuntime.is_window_shown(_window):
		close()
	else:
		open()


func is_open() -> bool:
	return _window != null and UiRuntime.is_window_shown(_window)


func open() -> void:
	if _window == null:
		return
	for slot: String in CLOSABLE_LISTS:
		if _view.has_control(slot):
			_view.get_control(slot).show()
	UiRuntime.set_window_shown(_window, true)
	GameSession.ui_refresh.request(_refresh_id)
	_refresh({})


func close() -> void:
	if _window == null or not UiRuntime.is_window_shown(_window):
		return
	if _vote_dialog != null:
		_vote_dialog.close()
	UiRuntime.set_window_shown(_window, false)
	_hide_list_scrollbars()
	GameSession.ui_tooltip_manager.end_hover_within(self)
	GameSession.ui_feedback.play_cue("close_window")


func handle_key(event: InputEvent) -> bool:
	if _window == null or not UiRuntime.is_window_shown(_window):
		return false
	if _vote_dialog != null and _vote_dialog.handle_key(event):
		return true
	if event.is_action_pressed("ui_cancel") or (
			event is InputEventKey and event.pressed and not event.echo and event.keycode == KEY_ESCAPE):
		close()
		return true
	return false


func try_shortcut(key: Key) -> bool:
	if key != KEY_C or _window == null:
		return false
	toggle()
	return true


func layout(extent: Vector2, factor: float) -> void:
	if _original and _runtime != null:
		_runtime.fit_window(extent, factor)
		if _vote_dialog != null:
			_vote_dialog.layout(extent, factor)


func _matches(change: Dictionary) -> bool:
	return change.get("reset", false) or (int(change.get("domains", 0)) & DIRTY) != 0


func _refresh(change: Dictionary) -> void:
	var version: Dictionary = GameSession.session.get_ui_read_version()
	var epoch := int(change.get("epoch", version.epoch)) if change.has("epoch") else int(version.epoch)
	if epoch != _epoch:
		_epoch = epoch
		_pending = false
	if not GameSession.is_started():
		return
	var data: Variant = GameSession.session.get_hre_overview()
	if not data is Dictionary or data.is_empty():
		return
	if bool(data.get("loading", false)):
		return
	_data = data
	if _original:
		_present_original(_data)
	else:
		_present_fallback(_data)


func _present_original(data: Dictionary) -> void:
	if not bool(data.get("available", false)):
		return
	_present_emperor(data)
	_present_authority(data)
	_present_religion(data)
	_present_electors(data)
	_present_reforms(data)
	_present_members(data)
	_present_buttons(data)


func _present_emperor(data: Dictionary) -> void:
	var shield := _view.get_control("emperor_shield") as BaseButton
	var emperor := str(data.get("emperor", ""))
	var tooltip := str(data.get("emperor_tooltip", ""))
	var shown := not emperor.is_empty() and not bool(data.get("dissolved", false))
	if shield != null:
		shield.visible = shown
		if shown:
			var texture := _flags.bind_button(shield, _directory, emperor,
				str(shield.get_meta("eu4_sprite", "GFX_shield_thin")))
			_fit_flag_button(shield, texture)
			shield.disabled = texture == null
			GameSession.ui_tooltip_manager.set_text_tooltip(shield, tooltip)
	for slot: String in ["benefits_icon", "diplomatic_actions_icon"]:
		if _view.has_control(slot):
			_set_tip(slot, tooltip)


func _present_authority(data: Dictionary) -> void:
	_set_text("influence_value", str(data.get("authority_text", "")))
	_set_text("influence_growth", str(data.get("monthly_authority_text", "")))
	var tooltip := str(data.get("authority_tooltip", ""))
	for slot: String in ["hre_imperial_authority_icon", "imperialauthority_label",
			"influence_value", "influence_growth"]:
		_set_tip(slot, tooltip)


func _present_religion(data: Dictionary) -> void:
	var tooltip := str(data.get("religion_tooltip", ""))
	var icon := _view.get_control("hre_religion_icon") as TextureRect
	if icon != null:
		icon.visible = true
		var frame: Variant = data.get("dominant_religion_icon")
		if frame != null and icon.has_meta("eu4_sprite_sheet"):
			_view.set_control_frame(icon, int(frame))
		GameSession.ui_tooltip_manager.set_text_tooltip(icon, tooltip)
	_set_text("dominantfaith_label", str(data.get("dominant_religion_name", "")))
	for slot: String in ["hre_official_religion_icon", "dominantfaith_label"]:
		_set_tip(slot, tooltip)


func _present_electors(data: Dictionary) -> void:
	var items: Array = []
	for elector: Variant in data.get("electors", []):
		if elector is Dictionary:
			items.append(elector)
	var index := 0
	while items.size() < ELECTORS_COUNT:
		items.append({"id": "empty_%d" % index, "empty": true, "is_own": false,
			"name": "", "vote": "", "vote_name": "", "relation_text": "", "tooltip": ""})
		index += 1
	if _view.has_control(ELECTORS):
		_view.bind_grid(ELECTORS, ELECTOR_ENTRY, items, "id", _bind_elector)


func _bind_elector(row: Control, item: Dictionary, _fresh: bool) -> void:
	var box: Vector2 = row.get_meta("eu4_box", row.size)
	var slot := _grid_slot(row)
	row.custom_minimum_size = Vector2(maxf(box.x, slot.x) if box.x > 0.0 else row.size.x,
		maxf(box.y, slot.y) if box.y > 0.0 else row.size.y)
	var shield := _view.get_control_in(row, "elector_shield") as BaseButton
	var vote := _view.get_control_in(row, "elector_vote_shield") as BaseButton
	var relation := _view.get_control_in(row, "relation")
	var empty := bool(item.get("empty", false))
	if shield != null:
		shield.visible = not empty
		if not empty:
			var tag := str(item.get("id", ""))
			var texture := _flags.bind_button(shield, _directory, tag,
				str(shield.get_meta("eu4_sprite", "GFX_shield_thin")))
			_fit_flag_button(shield, texture)
	var vote_tag := str(item.get("vote", ""))
	if vote != null:
		vote.visible = not empty and not vote_tag.is_empty()
		if vote.visible:
			var vote_texture := _flags.bind_button(vote, _directory, vote_tag,
				str(vote.get_meta("eu4_sprite", "GFX_shield_small")))
			_fit_flag_button(vote, vote_texture)
	if relation != null:
		_view.set_control_text(relation, "" if empty else str(item.get("relation_text", "")))
	var tooltip := str(item.get("tooltip", ""))
	for control: Variant in [row, shield, vote, relation]:
		if control != null:
			GameSession.ui_tooltip_manager.set_text_tooltip(control, tooltip)


func _present_reforms(data: Dictionary) -> void:
	var reforms: Array = []
	for reform: Variant in data.get("reforms", []):
		if reform is Dictionary:
			reforms.append(reform)
	var emperor := str(data.get("reform_track", "standard")) == "emperor"
	_set_visible("feature_window", not emperor)
	_set_visible("emepror_feature_window", emperor)
	_set_visible("left_branch_label", emperor)
	_set_visible("right_branch_label", emperor)
	_set_visible("reforms_label", not emperor)
	if not emperor:
		if _view.has_control(REFORMS_STANDARD):
			_view.bind_grid(REFORMS_STANDARD, REFORM_ENTRY, reforms, "id", _bind_reform)
		return
	for pair: Array in [[REFORMS_MAINLINE, "mainline"], [REFORMS_LEFT, "left_branch"],
			[REFORMS_RIGHT, "right_branch"]]:
		var filtered: Array = reforms.filter(func(reform: Dictionary) -> bool:
			return str(reform.get("branch", "")) == pair[1])
		if _view.has_control(pair[0]):
			_view.bind_grid(pair[0], EMPEROR_REFORM_ENTRY, filtered, "id", _bind_reform)


func _bind_reform(row: Control, item: Dictionary, _fresh: bool) -> void:
	var box: Vector2 = row.get_meta("eu4_box", row.size)
	var slot := _grid_slot(row)
	row.custom_minimum_size = Vector2(maxf(box.x, slot.x) if box.x > 0.0 else row.size.x,
		maxf(box.y, slot.y) if box.y > 0.0 else row.size.y)
	var reform_id := str(item.get("id", ""))
	row.set_meta("reform_id", reform_id)
	var button := _view.get_control_in(row, "reform_button") as BaseButton
	if button != null:
		var texture := _sprite_texture(str(item.get("icon", "")))
		if texture != null:
			_apply_button_art(button, texture)
		var enabled := bool(item.get("can_enact", false)) and not _pending
		button.disabled = not enabled
		button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if enabled else Control.CURSOR_ARROW
		_bind_press(button, _enact_from_row.bind(row))
	var frame := _view.get_control_in(row, "reform_selected_frame")
	if frame != null:
		frame.visible = bool(item.get("enacted", false))
		frame.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var checkbox := _view.get_control_in(row, "reform_checkbox") as BaseButton
	if checkbox != null:
		checkbox.mouse_filter = Control.MOUSE_FILTER_IGNORE
		checkbox.focus_mode = Control.FOCUS_NONE
		if checkbox.has_meta("eu4_sprite_sheet"):
			_view.set_control_frame(checkbox, 2 if bool(item.get("enacted", false)) else 1)
	_view.set_text_in_any(row, ["name"], str(item.get("name", reform_id)))
	var tooltip := str(item.get("tooltip", ""))
	for control: Variant in [row, button, checkbox, _view.get_control_in(row, "name"),
			_view.get_control_in(row, "reform_selected_frame")]:
		if control != null:
			GameSession.ui_tooltip_manager.set_text_tooltip(control, tooltip)


func _present_members(data: Dictionary) -> void:
	var free_cities: Array = []
	for city: Variant in data.get("free_cities", []):
		if city is Dictionary:
			free_cities.append(city)
	var members: Array = []
	for member: Variant in data.get("members", []):
		if member is Dictionary:
			members.append(member)
	if _free_grid != null and _view.has_control(FREE_CITIES_GRIDBOX):
		_view.bind_grid(FREE_CITIES_GRIDBOX, MEMBER_ENTRY, free_cities, "tag", _bind_member)
		_fit_grid_row(_free_grid, _view.get_control(FREE_CITIES_GRIDBOX) as GridContainer)
	if _members_grid != null and _view.has_control(MEMBERS_GRIDBOX):
		_view.bind_grid(MEMBERS_GRIDBOX, MEMBER_ENTRY, members, "tag", _bind_member)
		_fit_grid_row(_members_grid, _view.get_control(MEMBERS_GRIDBOX) as GridContainer)
	_set_text("freecity_label", GameText.label("AUG_HRE_FREE_CITIES"))
	_set_text("members_label", tr("AUG_HRE_MEMBER_STAT").replace("{num}", str(members.size())))


func _fit_grid_row(row: Control, grid: GridContainer) -> void:
	if row == null or grid == null:
		return
	var columns := maxi(grid.columns, 1)
	var rows := ceili(float(grid.get_child_count()) / float(columns))
	var slot: Vector2 = grid.get_meta("ui_grid_slot_size", Vector2.ZERO)
	var extent := Vector2(columns * slot.x, maxf(rows * slot.y, slot.y))
	grid.position = Vector2.ZERO
	grid.size = extent
	grid.custom_minimum_size = extent
	row.custom_minimum_size = extent
	row.size = extent


func _bind_member(row: Control, item: Dictionary, _fresh: bool) -> void:
	var slot := _grid_slot(row)
	var box: Vector2 = row.get_meta("eu4_box", row.size)
	if slot.x > 0.0 and slot.y > 0.0:
		row.custom_minimum_size = slot
	else:
		row.custom_minimum_size = Vector2(box.x if box.x > 0.0 else row.size.x,
			box.y if box.y > 0.0 else row.size.y)
	var tag := str(item.get("tag", item.get("id", "")))
	var shield := _view.get_control_in(row, "member_shield") as BaseButton
	if shield != null:
		var texture := _flags.bind_button(shield, _directory, tag,
			str(shield.get_meta("eu4_sprite", "GFX_shield_small")))
		_fit_flag_button(shield, texture)
	var free_city := _view.get_control_in(row, "free_city_outliner")
	if free_city != null:
		free_city.visible = bool(item.get("is_free_city", false))
		free_city.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var elector := _view.get_control_in(row, "elector_outliner")
	if elector != null:
		elector.visible = bool(item.get("is_elector", false))
		elector.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var tooltip := str(item.get("tooltip", ""))
	for control: Variant in [row, shield, free_city, elector]:
		if control != null:
			GameSession.ui_tooltip_manager.set_text_tooltip(control, tooltip)


func _present_buttons(data: Dictionary) -> void:
	var dissolved := bool(data.get("dissolved", false))
	var vote_button := _view.get_control("vote_button") as BaseButton
	if vote_button != null:
		vote_button.visible = bool(data.get("own_is_elector", false)) and not dissolved
		var can_vote := bool(data.get("can_vote", false)) and not _pending
		vote_button.disabled = not can_vote
		vote_button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if can_vote else Control.CURSOR_ARROW
		GameSession.ui_tooltip_manager.set_text_tooltip(vote_button, str(data.get("vote_error_text", "")))
	var dismantle := _view.get_control("dismantel_button") as BaseButton
	if dismantle != null:
		dismantle.visible = not dissolved
		var can_dismantle := bool(data.get("can_dismantle", false)) and not _pending
		dismantle.disabled = not can_dismantle
		dismantle.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if can_dismantle else Control.CURSOR_ARROW
		GameSession.ui_tooltip_manager.set_text_tooltip(dismantle, str(data.get("dismantle_tooltip", "")))
	var is_member := bool(data.get("is_member", false))
	for entry: Array in [["leave_button", is_member and not dissolved, "can_leave", "leave_tooltip"],
			["join_button", not is_member and not dissolved, "can_join", "join_tooltip"],
			["add_all_button", is_member and not dissolved, "can_add_all_provinces", "add_all_provinces_tooltip"]]:
		var button := _view.get_control(entry[0]) as BaseButton
		if button == null:
			continue
		button.visible = bool(entry[1])
		var enabled := bool(data.get(entry[2], false)) and not _pending
		button.disabled = not enabled
		button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if enabled else Control.CURSOR_ARROW
		GameSession.ui_tooltip_manager.set_text_tooltip(button, str(data.get(entry[3], "")))


func _present_fallback(data: Dictionary) -> void:
	if not bool(data.get("available", false)):
		return
	_set_text("fallback_title", GameText.label("AUG_HRE_TITLE"))
	var emperor := str(data.get("emperor_name", ""))
	_set_text("fallback_emperor", tr("AUG_HRE_FALLBACK_EMPEROR").format({"name": emperor if not emperor.is_empty() else "—"}))
	_set_text("fallback_authority", tr("AUG_HRE_FALLBACK_AUTHORITY").format({
		"value": str(data.get("authority_text", "")),
		"growth": str(data.get("monthly_authority_text", ""))}))
	_set_text("fallback_religion", tr("AUG_HRE_FALLBACK_RELIGION").format({
		"religion": str(data.get("dominant_religion_name", ""))}))
	var electors: Array = []
	for elector: Variant in data.get("electors", []):
		if elector is Dictionary:
			electors.append(elector)
	if _view.has_control("fallback_electors"):
		_view.bind_keyed_list("fallback_electors", "elector_row", electors, "id", _bind_fallback_elector)
	var reforms: Array = []
	for reform: Variant in data.get("reforms", []):
		if reform is Dictionary:
			reforms.append(reform)
	if _view.has_control("fallback_reforms"):
		_view.bind_keyed_list("fallback_reforms", "reform_row", reforms, "id", _bind_fallback_reform)
	var members: Array = data.get("members", [])
	_set_text("fallback_members", tr("AUG_HRE_FALLBACK_MEMBERS").format({
		"members": members.size(), "free": int(data.get("free_cities", []).size())}))
	_set_text("fallback_free_cities", tr("AUG_HRE_FALLBACK_MEMBERS_SUMMARY").format({
		"count": int(data.get("free_cities", []).size())}))
	var dissolved := bool(data.get("dissolved", false))
	var vote_button := _view.get_control("vote_button") as BaseButton
	if vote_button != null:
		vote_button.visible = bool(data.get("own_is_elector", false)) and not dissolved
		vote_button.disabled = not bool(data.get("can_vote", false)) or _pending
		GameSession.ui_tooltip_manager.set_text_tooltip(vote_button, str(data.get("vote_error_text", "")))
	var dismantle := _view.get_control("dismantel_button") as BaseButton
	if dismantle != null:
		dismantle.visible = not dissolved
		dismantle.disabled = not bool(data.get("can_dismantle", false)) or _pending
		GameSession.ui_tooltip_manager.set_text_tooltip(dismantle, str(data.get("dismantle_tooltip", "")))
	var is_member := bool(data.get("is_member", false))
	for entry: Array in [["leave_button", is_member and not dissolved, "can_leave", "leave_tooltip"],
			["join_button", not is_member and not dissolved, "can_join", "join_tooltip"],
			["add_all_button", is_member and not dissolved, "can_add_all_provinces", "add_all_provinces_tooltip"]]:
		var button := _view.get_control(entry[0]) as BaseButton
		if button == null:
			continue
		button.visible = bool(entry[1])
		button.disabled = not bool(data.get(entry[2], false)) or _pending
		GameSession.ui_tooltip_manager.set_text_tooltip(button, str(data.get(entry[3], "")))


func _bind_fallback_elector(row: Control, item: Dictionary, _fresh: bool) -> void:
	var text := "%s — %s (%s)" % [str(item.get("name", item.get("id", ""))),
		str(item.get("vote_name", "—")), str(item.get("relation_text", "—"))]
	if row is RichTextLabel:
		_view.set_control_text(row, text)
	else:
		row.tooltip_text = text
	GameSession.ui_tooltip_manager.set_text_tooltip(row, str(item.get("tooltip", text)))


func _bind_fallback_reform(row: Control, item: Dictionary, _fresh: bool) -> void:
	var button := row as Button
	if button == null:
		return
	var reform_id := str(item.get("id", ""))
	row.set_meta("reform_id", reform_id)
	var status := tr("AUG_HRE_ENACTED") if bool(item.get("enacted", false)) else str(item.get("votes_text", ""))
	button.text = "%s  [%s]" % [str(item.get("name", reform_id)), status]
	var enabled := bool(item.get("can_enact", false)) and not _pending
	button.disabled = not enabled
	button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if enabled else Control.CURSOR_ARROW
	GameSession.ui_tooltip_manager.set_text_tooltip(button, str(item.get("tooltip", "")))
	_bind_press(button, _enact_from_row.bind(row))


func _enact_from_row(row: Control) -> void:
	_enact_reform(str(row.get_meta("reform_id", "")))


func _enact_reform(reform_id: String) -> void:
	if _pending or reform_id.is_empty():
		return
	await _dispatch_command("enact_imperial_reform", {"reform_id": reform_id}, "HRE_REFORMS")


func _open_vote() -> void:
	if _pending or not bool(_data.get("can_vote", false)):
		if not str(_data.get("vote_error_text", "")).is_empty():
			_show_notice(GameText.label("HRE_VOTE"), str(_data.get("vote_error_text", "")))
		return
	if _vote_dialog == null:
		return
	_vote_dialog.open(_data)
	if _original and _window != null:
		_vote_dialog.layout(get_viewport_rect().size, AppSettings.gui_scale)


func _on_vote_chosen(candidate: String) -> void:
	if _pending or candidate.is_empty():
		return
	await _dispatch_command("cast_imperial_vote", {"candidate": candidate}, "HRE_VOTE", true)


func _dispatch_command(kind: String, args: Dictionary, title_key: String, close_vote := false) -> void:
	if _pending:
		return
	_pending = true
	var epoch := _epoch
	var had_vote: bool = close_vote and _vote_dialog != null and _vote_dialog.is_open()
	if close_vote and _vote_dialog != null:
		_vote_dialog.close()
	_refresh({})
	var result: Dictionary = await GameSession.dispatch_command(kind, args)
	if epoch != _epoch:
		_pending = false
		return
	_pending = false
	if not bool(result.get("ok", false)):
		_show_notice(GameText.label(title_key), str(result.get("message", "")))
		if had_vote and _data is Dictionary and not _data.is_empty():
			_open_vote()
	if UiRuntime.is_window_shown(_window):
		_refresh({})


func _show_notice(title: String, message: String) -> void:
	if message.is_empty():
		return
	StockDialog.open_notice(self, title, message)


func _bind_button(slot: String, callback: Callable) -> void:
	if _view.has_control(slot):
		_view.bind_button(slot, callback)


func _bind_press(button: BaseButton, handler: Callable) -> void:
	var key := "hre_press_handler"
	if button.has_meta(key):
		var previous: Callable = button.get_meta(key)
		if previous.is_valid() and button.pressed.is_connected(previous):
			button.pressed.disconnect(previous)
	if not button.pressed.is_connected(handler):
		button.pressed.connect(handler)
	button.set_meta(key, handler)


func _grid_slot(row: Control) -> Vector2:
	var grid := row.get_parent() as GridContainer
	if grid == null:
		return Vector2.ZERO
	var slot: Variant = grid.get_meta("ui_grid_slot_size")
	return slot if slot is Vector2 else Vector2.ZERO


func _fit_flag_button(button: BaseButton, texture: Texture2D) -> void:
	if button == null or texture == null:
		return
	var declared: Vector2 = button.get_meta("eu4_box", Vector2.ZERO)
	button.size = Vector2(
		declared.x if declared.x > 0.0 else float(texture.get_width()),
		declared.y if declared.y > 0.0 else float(texture.get_height()))


func _apply_button_art(button: BaseButton, texture: Texture2D) -> void:
	var style := StyleBoxTexture.new()
	style.texture = texture
	for state in ["normal", "hover", "pressed", "disabled", "focus"]:
		button.add_theme_stylebox_override(state, style)
	button.flat = false


func _sprite_texture(sprite: String) -> Texture2D:
	if sprite.is_empty() or _runtime == null:
		return null
	return _runtime.font_cache.texture_for(sprite)


func _set_text(slot: String, text: String) -> void:
	if _view != null and _view.has_control(slot):
		_view.set_text(slot, text)


func _set_visible(slot: String, shown: bool) -> void:
	if _view != null and _view.has_control(slot):
		_view.set_visible(slot, shown)


func _set_tip(slot: String, text: String) -> void:
	if _view != null and _view.has_control(slot):
		GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control(slot), text)


func _hide_list_scrollbars() -> void:
	for slot: String in CLOSABLE_LISTS:
		var control := _view.get_control(slot)
		if control != null and control is CanvasItem:
			(control as CanvasItem).hide()
