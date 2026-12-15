# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested

const SOURCE := "interface/papacy.gui"
const ROOT := "papacy_window"
const GOLDEN_WINDOW := "golden_bulls_window"
const StockDialog := preload("res://scenes/save/stock_dialog.gd")
const DIRTY := AugustusSession.DIRTY_PAPACY | AugustusSession.DIRTY_AGES \
	| AugustusSession.DIRTY_MODIFIERS | AugustusSession.DIRTY_TREASURY
const CARDINAL_LIST := "active_cardinal_list"
const CARDINAL_ENTRY := "cardinal_window"
const ACTION_ENTRY := "papacy_action"
const BULL_LIST := "bull_list"
const BULL_ENTRY := "golden_bull_entry"
const SORT_KEYS := ["loyalty", "amount", "influence", "invested", "chance"]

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
var _golden_open := false
var _sort_key := "amount"
var _sort_descending := true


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
	_window = _runtime.focus if _original else _view.get_control("papacy_fallback")
	if _original:
		_install_original()
	else:
		_install_fallback()
	close_requested.connect(close)
	if _window != null:
		_window.mouse_filter = Control.MOUSE_FILTER_STOP
		UiRuntime.set_window_shown(_window, false)
		_refresh_id = _runtime.watch_refresh(self, _window, _matches, _refresh)


func _mount_original(source: Dictionary) -> bool:
	if not source.get("templates", {}).has_all([ROOT, CARDINAL_ENTRY, ACTION_ENTRY,
			BULL_ENTRY]):
		return false
	var window: Dictionary = source.templates[ROOT].duplicate(true)
	var document: Dictionary = source.duplicate()
	var mounted: Dictionary = source.templates.duplicate()
	var cardinal: Dictionary = mounted[CARDINAL_ENTRY].duplicate(true)
	var mode: Variant = cardinal.get("layout", {}).get("mode")
	if mode is Dictionary:
		var anchored: Dictionary = mode.duplicate(true)
		anchored["position"] = null
		cardinal["layout"]["mode"] = anchored
	mounted[CARDINAL_ENTRY] = cardinal
	document.templates = mounted
	document.roots = UiBuilder.direct_markers(source.roots).values() + [window]
	document.coordinate_space = "baseline_1080"
	GameSession.ui_font_cache.use_directory(_directory)
	_runtime.open_spec(document, GameSession.ui_font_cache)
	_runtime.show_window(ROOT)
	_runtime.focus.mouse_filter = Control.MOUSE_FILTER_STOP
	return true


func _mount_fallback() -> void:
	var action_item := UiSpec.button("fallback_action_row", {"text": ""})
	var bull_item := UiSpec.button("fallback_bull_row", {"text": ""})
	var cardinal_item := UiSpec.text("fallback_cardinal_row")
	_runtime.responsive = false
	_runtime.open_spec(UiSpec.document("papacy_fallback", [
		UiSpec.panel("papacy_fallback", {"gap": 6, "padding": [16, 16, 16, 16], "theme_token": "panel.card"}, [
			UiSpec.text("fallback_title", {"text": GameText.label("AUG_PAPACY_TITLE"), "theme_token": "text.heading"}),
			UiSpec.text("fallback_controller"),
			UiSpec.text("fallback_influence"),
			UiSpec.text("fallback_chance"),
			UiSpec.text("fallback_treasury"),
			UiSpec.text("fallback_reform_desire"),
			UiSpec.row("fallback_top_buttons", {"gap": 6}, [
				UiSpec.button("invest_button", {"text": GameText.label("AUG_PAPACY_INVEST")}),
				UiSpec.button("buy_indulgence_button", {"text": GameText.label("AUG_PAPACY_INDULGENCE")}),
			]),
			UiSpec.text("fallback_actions_label", {"text": GameText.label("AUG_PAPACY_ACTIONS")}),
			UiSpec.list("fallback_actions", {"min_size": Vector2(560, 240), "item_template": action_item}),
			UiSpec.text("fallback_bulls_label", {"text": GameText.label("AUG_PAPACY_GOLDEN_BULLS")}),
			UiSpec.list("fallback_bulls", {"min_size": Vector2(560, 180), "item_template": bull_item}),
			UiSpec.text("fallback_cardinals_label", {"text": GameText.label("AUG_PAPACY_CARDINALS")}),
			UiSpec.list("fallback_cardinals", {"min_size": Vector2(560, 160), "item_template": cardinal_item}),
			UiSpec.button("close_button", {"text": GameText.label("AUG_PAPACY_CLOSE")}),
		]),
	], {"fallback_action_row": action_item, "fallback_bull_row": bull_item,
		"fallback_cardinal_row": cardinal_item}), GameSession.ui_font_cache)
	_view = _runtime.view
	var panel := _view.get_control("papacy_fallback")
	if panel != null:
		panel.set_anchors_and_offsets_preset(Control.PRESET_CENTER, Control.PRESET_MODE_MINSIZE)
		panel.grow_horizontal = Control.GROW_DIRECTION_BOTH
		panel.grow_vertical = Control.GROW_DIRECTION_BOTH
		panel.mouse_filter = Control.MOUSE_FILTER_STOP


func _install_original() -> void:
	for slot: String in ["papacy_top_emperor_bg", "papacy_bottom_emperor_bg",
			"papacy_bottom_emperor_finished_bg", "council_of_trent_window",
			"council_of_trent_finished_window", "active_cardinal_list_with_council",
			"active_cardinal_list_with_finished_council"]:
		_view.set_visible(slot, false)
	for slot: String in ["papacy_bg", "papacy_top_bg", "papacy_bottom_bg"]:
		if _view.has_control(slot):
			_view.set_visible(slot, true)
	_view.set_visible(GOLDEN_WINDOW, false)
	_bind_button("close_button", close_requested.emit)
	_bind_button("invest_button", _dispatch_command.bind("invest_papal_influence", {}, "AUG_PAPACY_TITLE"))
	_bind_button("buy_indulgence_button", _dispatch_command.bind("buy_indulgence", {}, "AUG_PAPACY_TITLE"))
	_bind_button("pick_golden_bull_button", _toggle_golden_bulls)
	_bind_button("appoint_cardinal_button", _unavailable_notice)
	_bind_button("ecumenical_council_button", _unavailable_notice)
	for key: String in SORT_KEYS:
		var sort_slot := "sort_" + key
		if _view.has_control(sort_slot):
			_bind_button(sort_slot, _sort_by.bind(key))
	for slot: String in ["appoint_cardinal_button", "ecumenical_council_button"]:
		if _view.has_control(slot):
			_view.set_disabled(slot, true)
			_set_tip(slot, tr("AUG_PAPACY_UNAVAILABLE"))
	_view.note_read_source("get_papacy_overview", ["controller_shield", "influence_value",
		"chance_value", "curia_treasury_value", "reform_desire_value", "active_cardinal_list",
		"action_gridbox", "picked_bull_label", "picked_golden_bull_icon", "bull_list"])


func _install_fallback() -> void:
	_bind_button("close_button", close_requested.emit)
	_bind_button("invest_button", _dispatch_command.bind("invest_papal_influence", {}, "AUG_PAPACY_TITLE"))
	_bind_button("buy_indulgence_button", _dispatch_command.bind("buy_indulgence", {}, "AUG_PAPACY_TITLE"))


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
	_golden_open = false
	if _view.has_control(GOLDEN_WINDOW):
		UiRuntime.set_window_shown(_view.get_control(GOLDEN_WINDOW), false)
	if _view.has_control(CARDINAL_LIST):
		_view.get_control(CARDINAL_LIST).show()
	UiRuntime.set_window_shown(_window, true)
	GameSession.ui_refresh.request(_refresh_id)
	_refresh({})


func close() -> void:
	if _window == null or not UiRuntime.is_window_shown(_window):
		return
	_close_golden_bulls()
	UiRuntime.set_window_shown(_window, false)
	_hide_cardinal_scrollbar()
	GameSession.ui_tooltip_manager.end_hover_within(self)
	GameSession.ui_feedback.play_cue("close_window")


func handle_key(event: InputEvent) -> bool:
	if _window == null or not UiRuntime.is_window_shown(_window):
		return false
	if event.is_action_pressed("ui_cancel") or (
			event is InputEventKey and event.pressed and not event.echo and event.keycode == KEY_ESCAPE):
		if _golden_open:
			_close_golden_bulls()
		else:
			close()
		return true
	return false


func try_shortcut(key: Key) -> bool:
	if key != KEY_X or _window == null:
		return false
	if not bool(_data.get("own_is_catholic", false)) and not UiRuntime.is_window_shown(_window):
		return false
	toggle()
	return true


func layout(extent: Vector2, factor: float) -> void:
	if _original and _runtime != null:
		_runtime.fit_window(extent, factor)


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
	var data: Variant = GameSession.session.get_papacy_overview()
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
	_present_top(data)
	_present_cardinals(data)
	_present_actions(data)
	_present_golden_bulls(data)


func _present_top(data: Dictionary) -> void:
	var shield := _view.get_control("controller_shield") as BaseButton
	var controller := str(data.get("controller", ""))
	var tooltip := str(data.get("controller_tooltip", ""))
	if shield != null:
		shield.visible = not controller.is_empty()
		if shield.visible:
			var texture := _flags.bind_button(shield, _directory, controller,
				str(shield.get_meta("eu4_sprite", "GFX_shield_thin")))
			_fit_flag_button(shield, texture)
		GameSession.ui_tooltip_manager.set_text_tooltip(shield, tooltip)
	_set_text("influence_value", str(data.get("own_influence_text", "")))
	_set_tip("influence_value", str(data.get("own_influence_tooltip", "")))
	_set_text("chance_value", str(data.get("own_chance_text", "")))
	var chance_tip := tr("AUG_PAPACY_CHANCE_TOOLTIP").format({
		"chance": str(data.get("own_chance_text", "")),
		"invested": str(data.get("own_invested_text", ""))})
	_set_tip("chance_value", chance_tip)
	_set_text("curia_treasury_value", str(data.get("curia_treasury_text", "")))
	_set_tip("curia_treasury_value", str(data.get("tithe_tooltip", "")))
	_set_tip("tithe_state", str(data.get("tithe_tooltip", "")))
	_set_text("reform_desire_value", str(data.get("reform_desire_text", "")))
	var desire_tip := str(data.get("reform_desire_tooltip", ""))
	_set_tip("reform_desire_value", desire_tip)
	_set_tip("reform_desire_icon", desire_tip)
	var crusade := _view.get_control("crusade_target_shield") as BaseButton
	var crusade_tag := str(data.get("crusade_target", ""))
	if crusade != null:
		crusade.visible = not crusade_tag.is_empty()
		if crusade.visible:
			var texture := _flags.bind_button(crusade, _directory, crusade_tag,
				str(crusade.get_meta("eu4_sprite", "GFX_shield_thin")))
			_fit_flag_button(crusade, texture)
		GameSession.ui_tooltip_manager.set_text_tooltip(crusade, str(data.get("crusade_tooltip", "")))
	var papal := bool(data.get("own_is_papal", false))
	for slot: String in ["appoint_cardinal_button", "ecumenical_council_button"]:
		var unavailable := _view.get_control(slot) as BaseButton
		if unavailable == null:
			continue
		unavailable.visible = papal
		unavailable.disabled = true
		unavailable.mouse_default_cursor_shape = Control.CURSOR_ARROW
		GameSession.ui_tooltip_manager.set_text_tooltip(unavailable, tr("AUG_PAPACY_UNAVAILABLE"))
	for slot: String in ["invest_button", "buy_indulgence_button"]:
		if _view.has_control(slot):
			_view.set_visible(slot, not papal)
	var invest := _view.get_control("invest_button") as BaseButton
	if invest != null:
		var invest_tip := tr("AUG_PAPACY_INVEST_TOOLTIP").format({
			"cost": str(data.get("invest_cost_text", ""))})
		var invest_error := str(data.get("invest_error_text", ""))
		if not invest_error.is_empty():
			invest_tip += "\n" + invest_error
		invest.disabled = not bool(data.get("can_invest", false)) or _pending
		invest.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if not invest.disabled else Control.CURSOR_ARROW
		GameSession.ui_tooltip_manager.set_text_tooltip(invest, invest_tip)
	var indulgence := _view.get_control("buy_indulgence_button") as BaseButton
	if indulgence != null:
		var indulgence_tip := tr("AUG_PAPACY_INDULGENCE_TOOLTIP").format({
			"cost": str(data.get("buy_indulgence_cost_text", ""))})
		var indulgence_error := str(data.get("buy_indulgence_error_text", ""))
		if not indulgence_error.is_empty():
			indulgence_tip += "\n" + indulgence_error
		indulgence.disabled = not bool(data.get("can_buy_indulgence", false)) or _pending
		indulgence.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if not indulgence.disabled else Control.CURSOR_ARROW
		GameSession.ui_tooltip_manager.set_text_tooltip(indulgence, indulgence_tip)


func _present_cardinals(data: Dictionary) -> void:
	var cardinals: Array = []
	for cardinal: Variant in data.get("cardinals", []):
		if cardinal is Dictionary:
			cardinals.append(cardinal)
	cardinals.sort_custom(_compare_cardinals)
	if _view.has_control(CARDINAL_LIST):
		_view.bind_keyed_list(CARDINAL_LIST, CARDINAL_ENTRY, cardinals, "id", _bind_cardinal)


func _compare_cardinals(left: Dictionary, right: Dictionary) -> bool:
	var l := _cardinal_metric(left)
	var r := _cardinal_metric(right)
	if l != r:
		return l > r if _sort_descending else l < r
	var ln := str(left.get("name", left.get("id", ""))).to_lower()
	var rn := str(right.get("name", right.get("id", ""))).to_lower()
	if ln != rn:
		return ln < rn
	return str(left.get("id", "")) < str(right.get("id", ""))


func _cardinal_metric(item: Dictionary) -> int:
	match _sort_key:
		"loyalty":
			return int(item.get("loyalty", 0))
		"amount":
			return int(item.get("cardinals", 0))
		"influence":
			var value: Variant = item.get("influence_milli")
			return int(value) if value != null else -1
		"invested":
			return int(item.get("invested", 0))
		"chance":
			return int(item.get("chance_permille", 0))
	return 0


func _sort_by(key: String) -> void:
	if _data.is_empty():
		return
	if _sort_key == key:
		_sort_descending = not _sort_descending
	else:
		_sort_key = key
		_sort_descending = true
	if _original:
		_present_cardinals(_data)
	else:
		_present_fallback_cardinals(_data)


func _bind_cardinal(row: Control, item: Dictionary, _fresh: bool) -> void:
	var box: Vector2 = row.get_meta("eu4_box", row.size)
	row.custom_minimum_size = Vector2(box.x if box.x > 0.0 else row.size.x,
		box.y if box.y > 0.0 else row.size.y)
	var country := str(item.get("country", item.get("id", "")))
	var shield := _view.get_control_in(row, "cardinal_vote_shield") as BaseButton
	if shield != null:
		var texture := _flags.bind_button(shield, _directory, country,
			str(shield.get_meta("eu4_sprite", "GFX_shield_small")))
		_fit_flag_button(shield, texture)
	_view.set_text_in_any(row, ["number_of_cardinals"], str(int(item.get("cardinals", 0))))
	_view.set_text_in_any(row, ["influence"], str(item.get("influence_text", "—")))
	_view.set_text_in_any(row, ["invested"], str(item.get("invested_text", "0")))
	var chance := _view.get_control_in(row, "chance_of_pope")
	if chance != null:
		_view.set_control_text(chance, str(item.get("chance_text", "0.0%")))
	var tooltip := str(item.get("tooltip", ""))
	for control: Variant in [row, shield, chance, _view.get_control_in(row, "number_of_cardinals"),
			_view.get_control_in(row, "influence"), _view.get_control_in(row, "invested")]:
		if control != null:
			GameSession.ui_tooltip_manager.set_text_tooltip(control, tooltip)


func _present_actions(data: Dictionary) -> void:
	var actions: Array = []
	for action: Variant in data.get("actions", []):
		if action is Dictionary:
			actions.append(action)
	if _view.has_control("action_gridbox"):
		_view.bind_grid("action_gridbox", ACTION_ENTRY, actions, "id", _bind_action)


func _bind_action(row: Control, item: Dictionary, _fresh: bool) -> void:
	var box: Vector2 = row.get_meta("eu4_box", row.size)
	var slot := _grid_slot(row)
	row.custom_minimum_size = Vector2(maxf(box.x, slot.x) if box.x > 0.0 else row.size.x,
		maxf(box.y, slot.y) if box.y > 0.0 else row.size.y)
	var action_id := str(item.get("id", ""))
	row.set_meta("action_id", action_id)
	var button := _view.get_control_in(row, "action_button") as BaseButton
	if button == null:
		return
	if button.has_meta("eu4_sprite_sheet"):
		_view.set_control_frame(button, int(item.get("frame", 1)))
	var enabled := bool(item.get("can_trigger", false)) and not _pending
	button.disabled = not enabled
	button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if enabled else Control.CURSOR_ARROW
	_bind_press(button, _action_from_row.bind(row))
	var tooltip := str(item.get("tooltip", ""))
	GameSession.ui_tooltip_manager.set_text_tooltip(button, tooltip)
	GameSession.ui_tooltip_manager.set_text_tooltip(row, tooltip)


func _present_golden_bulls(data: Dictionary) -> void:
	var bulls: Array = []
	for bull: Variant in data.get("golden_bulls", []):
		if bull is Dictionary:
			bulls.append(bull)
	var active := str(data.get("active_golden_bull", ""))
	_set_text("picked_bull_label", str(data.get("active_golden_bull_name", "")))
	_set_tip("picked_bull_label", str(data.get("active_golden_bull_tooltip", "")))
	var icon := _view.get_control("picked_golden_bull_icon") as TextureRect
	if icon != null:
		if active.is_empty():
			icon.visible = false
			icon.texture = null
		else:
			var texture := _sprite_texture("GFX_" + active)
			icon.texture = texture
			icon.visible = texture != null
			icon.mouse_filter = Control.MOUSE_FILTER_IGNORE
			GameSession.ui_tooltip_manager.set_text_tooltip(icon, str(data.get("active_golden_bull_tooltip", "")))
	var pick := _view.get_control("pick_golden_bull_button") as BaseButton
	if pick != null:
		GameSession.ui_tooltip_manager.set_text_tooltip(pick, tr("AUG_PAPACY_PICK_BULL"))
	_set_text("bull_cost", str(bulls[0].get("cost", "")) if not bulls.is_empty() else "")
	if _view.has_control(BULL_LIST):
		_view.bind_keyed_list(BULL_LIST, BULL_ENTRY, bulls, "id", _bind_bull)


func _bind_bull(row: Control, item: Dictionary, _fresh: bool) -> void:
	var box: Vector2 = row.get_meta("eu4_box", row.size)
	row.custom_minimum_size = Vector2(box.x if box.x > 0.0 else row.size.x,
		box.y if box.y > 0.0 else row.size.y)
	var bull_id := str(item.get("id", ""))
	row.set_meta("bull_id", bull_id)
	var button := _view.get_control_in(row, "bull_button") as BaseButton
	if button != null:
		var texture := _sprite_texture(str(item.get("icon", "")))
		if texture != null:
			_apply_button_art(button, texture)
		var enabled := bool(item.get("can_pick", false)) and not _pending
		button.disabled = not enabled
		button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if enabled else Control.CURSOR_ARROW
		_bind_press(button, _bull_from_row.bind(row))
	var name_text := str(item.get("name", bull_id))
	if bool(item.get("active", false)):
		name_text += " ✓"
	_view.set_text_in_any(row, ["bull_name"], name_text)
	var tooltip := str(item.get("tooltip", ""))
	for control: Variant in [row, button, _view.get_control_in(row, "bull_name")]:
		if control != null:
			GameSession.ui_tooltip_manager.set_text_tooltip(control, tooltip)


func _present_fallback(data: Dictionary) -> void:
	if not bool(data.get("available", false)):
		return
	_set_text("fallback_title", GameText.label("AUG_PAPACY_TITLE"))
	_set_text("fallback_controller", tr("AUG_PAPACY_FALLBACK_CONTROLLER").format({
		"controller": str(data.get("controller_name", "—"))}))
	_set_text("fallback_influence", tr("AUG_PAPACY_FALLBACK_INFLUENCE").format({
		"value": str(data.get("own_influence_text", "")),
		"growth": str(data.get("own_monthly_influence_text", "")),
		"invested": str(data.get("own_invested_text", ""))}))
	_set_text("fallback_chance", tr("AUG_PAPACY_FALLBACK_CHANCE").format({
		"chance": str(data.get("own_chance_text", ""))}))
	_set_text("fallback_treasury", tr("AUG_PAPACY_FALLBACK_TREASURY").format({
		"treasury": str(data.get("curia_treasury_text", "")),
		"tithe": str(data.get("monthly_tithe_text", ""))}))
	_set_text("fallback_reform_desire", tr("AUG_PAPACY_FALLBACK_REFORM_DESIRE").format({
		"value": str(data.get("reform_desire_text", ""))}))
	var invest := _view.get_control("invest_button") as BaseButton
	if invest != null:
		invest.disabled = not bool(data.get("can_invest", false)) or _pending
		var tip := tr("AUG_PAPACY_INVEST_TOOLTIP").format({"cost": str(data.get("invest_cost_text", ""))})
		var error := str(data.get("invest_error_text", ""))
		if not error.is_empty():
			tip += "\n" + error
		GameSession.ui_tooltip_manager.set_text_tooltip(invest, tip)
	var indulgence := _view.get_control("buy_indulgence_button") as BaseButton
	if indulgence != null:
		indulgence.disabled = not bool(data.get("can_buy_indulgence", false)) or _pending
		var tip := tr("AUG_PAPACY_INDULGENCE_TOOLTIP").format({
			"cost": str(data.get("buy_indulgence_cost_text", ""))})
		var error := str(data.get("buy_indulgence_error_text", ""))
		if not error.is_empty():
			tip += "\n" + error
		GameSession.ui_tooltip_manager.set_text_tooltip(indulgence, tip)
	var actions: Array = []
	var fallback_actions: Variant = data.get("all_actions", data.get("actions", []))
	for action: Variant in fallback_actions:
		if action is Dictionary:
			actions.append(action)
	if _view.has_control("fallback_actions"):
		_view.bind_keyed_list("fallback_actions", "fallback_action_row", actions, "id", _bind_fallback_action)
	var bulls: Array = []
	for bull: Variant in data.get("golden_bulls", []):
		if bull is Dictionary:
			bulls.append(bull)
	if _view.has_control("fallback_bulls"):
		_view.bind_keyed_list("fallback_bulls", "fallback_bull_row", bulls, "id", _bind_fallback_bull)
	_present_fallback_cardinals(data)
	_set_text("fallback_bulls_label", tr("AUG_PAPACY_GOLDEN_BULLS_SUMMARY").format({
		"active": str(data.get("active_golden_bull_name", "—"))}))


func _present_fallback_cardinals(data: Dictionary) -> void:
	var cardinals: Array = []
	for cardinal: Variant in data.get("cardinals", []):
		if cardinal is Dictionary:
			cardinals.append(cardinal)
	cardinals.sort_custom(_compare_cardinals)
	if _view.has_control("fallback_cardinals"):
		_view.bind_keyed_list("fallback_cardinals", "fallback_cardinal_row", cardinals, "id",
			_bind_fallback_cardinal)


func _bind_fallback_action(row: Control, item: Dictionary, _fresh: bool) -> void:
	var button := row as Button
	if button == null:
		return
	var action_id := str(item.get("id", ""))
	row.set_meta("action_id", action_id)
	var cost := str(item.get("cost_text", ""))
	button.text = str(item.get("name", action_id)) + ("" if cost.is_empty() else "  (%s)" % cost)
	button.disabled = not bool(item.get("can_trigger", false)) or _pending
	GameSession.ui_tooltip_manager.set_text_tooltip(button, str(item.get("tooltip", "")))
	_bind_press(button, _action_from_row.bind(row))


func _bind_fallback_bull(row: Control, item: Dictionary, _fresh: bool) -> void:
	var button := row as Button
	if button == null:
		return
	var bull_id := str(item.get("id", ""))
	row.set_meta("bull_id", bull_id)
	var active := bool(item.get("active", false))
	button.text = "%s  (%s)%s" % [str(item.get("name", bull_id)), str(item.get("cost", "")),
		" ✓" if active else ""]
	button.disabled = not bool(item.get("can_pick", false)) or _pending
	GameSession.ui_tooltip_manager.set_text_tooltip(button, str(item.get("tooltip", "")))
	_bind_press(button, _bull_from_row.bind(row))


func _bind_fallback_cardinal(row: Control, item: Dictionary, _fresh: bool) -> void:
	var text := "%s  #%d  %s  %s" % [str(item.get("name", item.get("id", ""))),
		int(item.get("cardinals", 0)), str(item.get("influence_text", "—")),
		str(item.get("chance_text", "0.0%"))]
	if row is RichTextLabel:
		_view.set_control_text(row, text)
	else:
		row.tooltip_text = text
	GameSession.ui_tooltip_manager.set_text_tooltip(row, str(item.get("tooltip", text)))


func _action_from_row(row: Control) -> void:
	_trigger_action(str(row.get_meta("action_id", "")))


func _trigger_action(action_id: String) -> void:
	if _pending or action_id.is_empty():
		return
	await _dispatch_command("trigger_papal_action", {"action_id": action_id}, "AUG_PAPACY_TITLE")


func _bull_from_row(row: Control) -> void:
	_pick_bull(str(row.get_meta("bull_id", "")))


func _pick_bull(bull_id: String) -> void:
	if _pending or bull_id.is_empty():
		return
	await _dispatch_command("pick_golden_bull", {"bull_id": bull_id}, "AUG_PAPACY_TITLE")


func _toggle_golden_bulls() -> void:
	if _view == null or not _view.has_control(GOLDEN_WINDOW):
		return
	_golden_open = not _golden_open
	GameSession.ui_tooltip_manager.end_hover_within(self)
	var golden := _view.get_control(GOLDEN_WINDOW)
	if _golden_open and _view.has_control(BULL_LIST):
		_view.get_control(BULL_LIST).show()
	UiRuntime.set_window_shown(golden, _golden_open)
	if not _golden_open:
		_hide_bull_scrollbar()
	GameSession.ui_feedback.play_cue("click")


func _close_golden_bulls() -> void:
	if not _golden_open:
		return
	_golden_open = false
	if _view.has_control(GOLDEN_WINDOW):
		UiRuntime.set_window_shown(_view.get_control(GOLDEN_WINDOW), false)
	_hide_bull_scrollbar()


func _unavailable_notice() -> void:
	_show_notice(GameText.label("AUG_PAPACY_TITLE"), tr("AUG_PAPACY_UNAVAILABLE"))


func _dispatch_command(kind: String, args: Dictionary, title_key: String) -> void:
	if _pending:
		return
	_pending = true
	var epoch := _epoch
	_refresh({})
	var result: Dictionary = await GameSession.dispatch_command(kind, args)
	if epoch != _epoch:
		_pending = false
		return
	_pending = false
	if not bool(result.get("ok", false)):
		_show_notice(title_key, str(result.get("message", "")))
	if UiRuntime.is_window_shown(_window):
		_refresh({})


func _show_notice(title: String, message: String) -> void:
	if message.is_empty():
		return
	var label := GameText.label(title)
	StockDialog.open_notice(self, label, message)


func _bind_button(slot: String, callback: Callable) -> void:
	if _view.has_control(slot):
		_view.bind_button(slot, callback)


func _bind_press(button: BaseButton, handler: Callable) -> void:
	var key := "papacy_press_handler"
	if button.has_meta(key):
		var previous: Callable = button.get_meta(key)
		if previous.is_valid() and button.pressed.is_connected(previous):
			button.pressed.disconnect(previous)
	if not button.pressed.is_connected(handler):
		button.pressed.connect(handler)
	button.set_meta(key, handler)


func _apply_button_art(button: BaseButton, texture: Texture2D) -> void:
	var style := StyleBoxTexture.new()
	style.texture = texture
	for state in ["normal", "hover", "pressed", "disabled", "focus"]:
		button.add_theme_stylebox_override(state, style)
	button.flat = false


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


func _sprite_texture(sprite: String) -> Texture2D:
	if sprite.is_empty() or _runtime == null:
		return null
	return _runtime.font_cache.texture_for(sprite)


func _set_text(slot: String, text: String) -> void:
	if _view != null and _view.has_control(slot):
		_view.set_text(slot, text)


func _set_tip(slot: String, text: String) -> void:
	if _view != null and _view.has_control(slot):
		GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control(slot), text)


func _hide_cardinal_scrollbar() -> void:
	if _view != null and _view.has_control(CARDINAL_LIST):
		_view.get_control(CARDINAL_LIST).hide()


func _hide_bull_scrollbar() -> void:
	if _view != null and _view.has_control(BULL_LIST):
		_view.get_control(BULL_LIST).hide()
