# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested

const SOURCE := "interface/countrymilitaryview.gui"
const PAGE := "countrymilitaryview"
const PICKER := "domesticpanel_unit_select"
const LIST := "domesticpanel_unit_select_list"
const ROW := "domesticpanel_unit_selection_entry"
const Layout := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")
const StockDialog := preload("res://scenes/save/stock_dialog.gd")
const KINDS := ["infantry", "cavalry", "artillery"]
const PIPS := ["fire_offensive", "fire_defensive", "shock_offensive", "shock_defensive",
	"morale_offensive", "morale_defensive"]

var view: UiView
var _ui: UiRuntime
var _leaders: BaseButton
var _roster: PopupMenu
var _page: Control
var _picker: Control
var _original := false
var _candidate_rows: Dictionary = {}
var _kind := ""
var _data: Dictionary = {}
var _pending := false
var _outdated := true
var _receipt := ""


func setup(directory: String, origin: Vector2, source: Dictionary = {}) -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	_ui = UiRuntime.new()
	add_child(_ui)
	if source.is_empty() and not directory.is_empty():
		var loaded := GameSession.assets.load_ui_document(directory, SOURCE)
		if loaded.ok:
			source = loaded.document
	_original = _mount_original(source, origin)
	if not _original:
		_mount_fallback()
	view = _ui.view
	_page = view.get_control(PAGE)
	_picker = view.get_control(PICKER)
	_leaders = view.get_control_in(_page, "button_recruit_admiral") as BaseButton
	if _leaders != null:
		_roster = PopupMenu.new()
		add_child(_roster)
		_leaders.tooltip_text = GameText.label("SELECT_LEADER")
		_leaders.pressed.connect(_show_roster)

	var back := view.get_control_in(_picker, "back_button") as BaseButton
	if back != null:
		back.pressed.connect(_show_page)
	var outdated := view.get_control_in(_picker, "show_outdated_checkbox") as BaseButton
	if outdated != null:
		_outdated = outdated.button_pressed
		outdated.toggled.connect(func(shown: bool) -> void:
			_outdated = shown
			_show_candidates())
	var close := view.get_control_in(_page, "close_button") as BaseButton
	if close != null:
		close.set_meta("eu4_clicksound", "close_window")
		close.pressed.connect(close_requested.emit)
	for kind: String in KINDS:
		var button := _button(kind)
		if button != null:
			button.pressed.connect(_show_picker.bind(kind))
	if _original:
		view.set_text_in_any(_page, ["unit_types_label"], GameText.label("UP_UNIT_TYPE"))
		# 当前只呈现脚本给出的初始帧，模拟层尚无自动维护费开关。
		view.set_disabled_in_any(_page, ["automatic_full_maintenance_checkbox"], true)
		var overlay := view.get_control_in(_picker, "domesticpanel_overlay")
		if overlay != null:
			overlay.visibility_changed.connect(_fit_maintenance)
		_ui.layout_resolution_changed.connect(_fit_maintenance.unbind(1))
		var background := view.get_control_in(_page, "background") as TextureRect
		background.mouse_filter = Control.MOUSE_FILTER_STOP
		background.resized.connect(_resize.bind(background))
		_resize(background)
	else:
		size = _page.get_combined_minimum_size()
	_show_page()
	GameSession.ui_refresh.register(self, [self], _matches_commit, _refresh_committed)


func _matches_commit(change: Dictionary) -> bool:
	return change.get("date_changed", false) or (int(change.get("domains", 0)) & (AugustusSession.DIRTY_MERCENARIES | AugustusSession.DIRTY_LEADERS | AugustusSession.DIRTY_BLOCKADES | AugustusSession.DIRTY_MILITARY | AugustusSession.DIRTY_MANPOWER | AugustusSession.DIRTY_MODIFIERS | AugustusSession.DIRTY_TREASURY | AugustusSession.DIRTY_MONARCH_PWR | AugustusSession.DIRTY_DIPLOMACY)) != 0


func _refresh_committed(_change: Dictionary) -> void:
	_refresh()


func motion_definition() -> Control:
	return _page if _original else null


func _mount_original(source: Dictionary, origin: Vector2) -> bool:
	if source.is_empty() or not source.templates.has_all([PAGE, PICKER, ROW]):
		return false
	var page: Dictionary = source.templates[PAGE].duplicate(true)
	var picker: Dictionary = source.templates[PICKER].duplicate(true)
	var row: Dictionary = source.templates[ROW].duplicate(true)
	for pair: Array in [[page, "background"], [picker, LIST], [row, "unit_selection_button"]]:
		if Layout.child(pair[0], pair[1]).is_empty():
			return false
	var fields := ["button_recruit_admiral", "background", "window_title", "close_button", "unit_types_label", "icon_cost",
		"automatic_full_maintenance_checkbox", "automatic_full_maintenance_label",
		"icon_fire_mod", "icon_shock_mod", "land_morale_icon", "land_morale_value",
		"icon_military_tactics", "military_tactics_value", "combat_width_icon", "combat_width_value"]
	for kind: String in KINDS:
		fields.append("unit_type_" + kind)
		for suffix: String in ["_type_button", "_cost", "_fire", "_shock"]:
			fields.append(kind + suffix)
	page.children = page.children.filter(func(item: Dictionary) -> bool: return item.name in fields)
	row.children = row.children.filter(func(item: Dictionary) -> bool:
		return item.name not in ["power_offensive", "power_defensive"])
	Layout.shift(page, -origin)
	Layout.shift(picker, -origin)
	var document := source.duplicate()
	document.roots = [page, picker]
	document.templates = {ROW: row}
	document.coordinate_space = "baseline_1080"
	_ui.open_spec(document, GameSession.ui_font_cache)
	var background := _ui.view.get_control("background") as TextureRect
	return background != null and background.texture != null


func _mount_fallback() -> void:
	var buttons: Array = [UiSpec.text("window_title", {"text": GameText.label("HEADER_MILITARY")})]
	for kind: String in KINDS:
		buttons.append(UiSpec.button(kind + "_type_button"))
	buttons.append(UiSpec.button("button_recruit_admiral", {"text": GameText.label("SELECT_LEADER")}))
	buttons.append(UiSpec.button("close_button", {"text": GameText.label("CLOSE")}))
	var picker := UiSpec.column(PICKER, {"gap": 6}, [
		UiSpec.text("description"), UiSpec.column(LIST, {"gap": 3}),
		UiSpec.button("back_button", {"text": GameText.label("DOMESTIC_BACK")})])
	_ui.open_spec(UiSpec.document("military", [UiSpec.column(PAGE, {"gap": 6}, buttons), picker]))


func _resize(background: TextureRect) -> void:
	size = (_page.position + background.position + background.size).max(background.size)
	minimum_size_changed.emit()


func _fit_maintenance() -> void:
	var group: Array[Control] = []
	for field: String in ["automatic_full_maintenance_checkbox", "automatic_full_maintenance_label"]:
		var control := view.get_control_in(_page, field)
		if control != null:
			group.append(control)
	UiBuilder.fit_group_below_overlay(group, view.get_control_in(_picker, "domesticpanel_overlay"),
		view.get_control_in(_page, "background"))


func _button(kind: String) -> Button:
	return view.get_control_in(_page, kind + "_type_button") as Button


func _show_page() -> void:
	_kind = ""
	_picker.hide()
	_page.show()
	_present()


func _show_picker(kind: String) -> void:
	_kind = kind
	# 原版选择窗只覆盖军事页正文。保留页眉与下半部，阻止点击穿透到兵种按钮。
	_page.visible = _original
	_present()
	_picker.show()
	_show_candidates()


func _refresh() -> void:
	var committed: Dictionary = GameSession.session.get_land_unit_selection() if GameSession.is_started() else {}
	if _data != committed:
		_data = committed
		_present()
		_show_candidates()


func _present() -> void:
	var kinds: Dictionary = _data.get("kinds", {})
	for kind: String in KINDS:
		var entry: Dictionary = kinds.get(kind, {})
		var button := _button(kind)
		var selected := str(entry.get("selected", ""))
		if button != null:
			button.visible = _kind.is_empty()
			button.text = _text(selected) if not selected.is_empty() else "—"
			button.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
			button.disabled = entry.get("candidates", []).is_empty()
			button.tooltip_text = tr("AUG_NO_UNLOCKED_UNIT_TYPE") if selected.is_empty() else _text(selected)
			if not _receipt.is_empty():
				button.tooltip_text += "\n" + _receipt
		for field: String in ["cost", "fire", "shock"]:
			view.set_text_in_any(_page, [kind + "_" + field], str(entry.get(field, "—")))
	for pair: Array in [["land_morale_value", "morale"], ["military_tactics_value", "tactics"],
			["combat_width_value", "width"]]:
		view.set_text_in_any(_page, [pair[0]], str(_data.get(pair[1], "—")))


func _show_candidates() -> void:
	if _kind.is_empty():
		return
	view.set_text_in_any(_picker, ["description"], _text("SELECT_" + _kind.to_upper() + "_TYPE"))
	var list := view.get_control_in(_picker, LIST)
	var host: Node = list.get_node("Items") if _original else list
	var next := {}
	var state: Dictionary = _data.get("kinds", {}).get(_kind, {})
	var candidates: Array = state.get("candidates", [])
	var latest := 0
	for model: Dictionary in candidates:
		if model.unlocked:
			latest = maxi(latest, model.level)
	for model: Dictionary in candidates:
		var selected: bool = model.id == state.get("selected")
		if not _outdated and model.unlocked and model.level < latest:
			continue
		var key := [_kind, model.id]
		var entry: Dictionary = _candidate_rows.get(key, {})
		if entry.is_empty():
			entry = _candidate(model, list)
		if entry.is_empty():
			continue
		var button: BaseButton = entry.button
		var slot: Node = entry.slot
		host.move_child(slot, next.size())
		next[key] = entry
		button.disabled = not model.unlocked or _pending
		if _original:
			var level := view.get_control_in(entry.row, "level_required")
			view.set_control_text(level, str(model.level), UiType.palette_color(level, "G" if model.unlocked else "R"))
		button.set_meta("unit_model", model.id)
		var name := _text(model.id)
		button.tooltip_text = tr("AUG_UNIT_TYPE_STATS").format({
			"unit": name, "tech": GameText.label("mil_tech_short"), "level": model.level,
			"fire": GameText.label("FIRE"), "fire_offense": model.fire_offensive, "fire_defense": model.fire_defensive,
			"shock": GameText.label("SHOCK"), "shock_offense": model.shock_offensive, "shock_defense": model.shock_defensive,
			"morale": GameText.label("MORALE"), "morale_offense": model.morale_offensive, "morale_defense": model.morale_defensive,
		})
		if model.unlocked:
			button.tooltip_text += "\n" + (GameSession.assets.localisation_source("MIL_VIEW_TYPE").replace("$TYPE$", name) \
				if selected else tr("AUG_UNIT_TYPE_REFIT_EFFECT"))
	var retired: Array[Node] = []
	for key: Array in _candidate_rows.keys():
		if not next.has(key):
			retired.append(_candidate_rows[key].slot)
	UiListController.retire_rows(retired)
	_candidate_rows = next


func _candidate(model: Dictionary, list: Control) -> Dictionary:
	if not _original:
		var fallback := Button.new()
		fallback.text = tr("AUG_UNIT_TYPE_TECH_REQUIREMENT").format({
			"unit": _text(model.id), "tech": GameText.label("mil_tech_short"), "level": model.level,
		})
		list.add_child(fallback)
		fallback.pressed.connect(_select.bind(_kind, model.id))
		return {"button": fallback, "slot": fallback}
	var row := view.mount_clipped_list_template(ROW, LIST, _picker)
	if row == null:
		return {}
	view.set_text_in_any(row, ["name"], _text(model.id))
	for field: String in PIPS:
		var icon := view.get_control_in(row, field) as TextureRect
		if icon != null and icon.has_meta("eu4_sprite_sheet"):
			var sheet: Texture2D = icon.get_meta("eu4_sprite_sheet")
			var frames := int(icon.get_meta("eu4_sprite_frames"))
			icon.texture = _ui.font_cache.atlas_frame(sheet, frames, clampi(model[field], 0, frames - 1))
	var button := view.get_control_in(row, "unit_selection_button") as BaseButton
	button.pressed.connect(_select.bind(_kind, model.id))
	return {"button": button, "slot": row.get_parent(), "row": row}


func _select(kind: String, id: String) -> void:
	if _pending or id == _data.get("kinds", {}).get(kind, {}).get("selected"):
		return
	_pending = true
	_show_candidates()
	var result := await GameSession.dispatch_command("select_land_unit", {"kind": kind, "unit": id})
	_pending = false
	_refresh()
	if result.ok:
		GameSession.ui_feedback.play_cue("change_unit_type")
		_receipt = tr("AUG_UNIT_TYPE_SELECTED").format({"unit": _text(id)})
		_show_page()
	else:
		_show_candidates()
		StockDialog.open_notice(self, _text("HEADER_MILITARY"), result.message)


func _text(key: String) -> String:
	return GameSession.assets.localise_eu4(key)


func _show_roster() -> void:
	if not GameSession.is_started():
		return
	var data: Dictionary = GameSession.session.get_leader_roster(0)
	_roster.clear()
	_roster.add_separator(GameText.label("SELECT_LEADER") + "    Fire / Shock / Maneuver / Siege")
	for row: Dictionary in data.get("leaders", []):
		_roster.add_item("%s  %s" % [row.label, row.effects])
	if _roster.item_count == 1:
		_roster.add_item(GameText.label("NO_LEADER"))
	_roster.position = Vector2i(_leaders.get_screen_position())
	_roster.popup()
