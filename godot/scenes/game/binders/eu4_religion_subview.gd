# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const Layout := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")
const StockDialog := preload("res://scenes/save/stock_dialog.gd")
const Progress := preload("res://ui/runtime/ui_progress.gd")
const Value := preload("res://ui/runtime/ui_value.gd")
const COLUMNS := {"name": "NAME", "religion": "RELIGION", "unity": "UNITY", "time": "TIME", "mission": "MONTHLY_COST"}
const ROW := "countryreligionview_provincelistitem"
const ASSIGN := "assign_automatic_missionary"
const AUTOMATIC_LIST := "missionary_icon_list"
const AUTOMATIC_ROW := "automated_missionary_button_entry"
const TOLERANCE := ["own", "heretic", "heathen"]
const CLAIM := "defender_of_the_faith_button"
const CLAIM_KIND := "claim_defender_of_faith"
const HOLDER := "defender_of_the_faith_shield"
const TIER_CLAIM := "defender_of_the_faith_emperor_button"
const TIER_HOLDER := "defender_of_the_faith_emperor_shield"
const TIER := "defender_of_the_faith_tier"
const PIETY_ACTIONS := ["low_piety_action", "high_piety_action"]

var _view: UiView
var _directory: String
var _flags: UiFlagCache
var _data := {}
var _sort := "name"
var _descending := false
var _subjects := false
var _pending := false
var _claim := {}
var _confirmation: Window


static func slots() -> Array:
	var names := ["religious_school_window", "religion_modifiers_listbox", "religion_sub_modifiers_listbox",
		"label_tolerance", "muslim_specific_window", "missionary_strength_icon", "missionary_strength_value",
		"conversion", "province_listbox", "show_subjects", "show_subjects_title", "full_unity_bg", "full_unity",
		"automatic_missionariy_BG", "automatic_missionary_title", AUTOMATIC_LIST, ASSIGN,
		"defender_title", CLAIM, HOLDER, TIER, TIER_CLAIM, TIER_HOLDER, "convert_button"]
	for kind: String in TOLERANCE:
		names.append("icon_tolerance_" + kind)
		names.append("val_tolerance_" + kind)
	for key: String in COLUMNS:
		names.append("sort_" + key)
	return names


static func templates() -> Array:
	return [ROW, "religion_modifier_item", "religion_sub_modifier_item", AUTOMATIC_ROW]


func setup(runtime: UiRuntime, directory: String) -> void:
	_view = runtime.view
	_directory = directory
	_flags = UiFlagCache.new(GameSession.assets)
	_view.root.visibility_changed.connect(_dismiss_claim)
	for entry: String in templates():
		var template := runtime.top_level_template(entry)
		if template != null:
			template.custom_minimum_size = template.size
	runtime.layout_resolution_changed.connect(_place_piety.unbind(1))
	var modifiers := _view.get_control("religion_modifiers_listbox") as ScrollContainer
	if modifiers != null and modifiers.vertical_scroll_mode == ScrollContainer.SCROLL_MODE_AUTO:
		var items := modifiers.get_node("Items") as VBoxContainer
		if items != null:
			var fit := _fit_modifier_scroll.bind(modifiers, items)
			items.minimum_size_changed.connect(fit, CONNECT_DEFERRED)
			modifiers.resized.connect(fit, CONNECT_DEFERRED)
	for key: String in COLUMNS:
		var slot := "sort_" + key
		if _view.has_control(slot):
			_view.bind_button(slot, _sort_by.bind(key))
			_tip(_view.get_control(slot), _loc(COLUMNS[key]))
	if _view.has_control("show_subjects"):
		_view.bind_checkbox("show_subjects", _include_subjects)
	for slot: String in [CLAIM, TIER_CLAIM, HOLDER, TIER_HOLDER]:
		if _view.has_control(slot):
			_view.bind_button(slot, _claim_title.bind(_view.get_control(slot)))
	_text("automatic_missionary_title", _loc("AUTOMATIC_MISSIONARY_TITLE"))
	_tip(_view.get_control("automatic_missionary_title"), _loc("AUTOMATIC_MISSIONARY_TITLE_TT"))
	var box := _view.get_control(AUTOMATIC_LIST) as BoxContainer
	if box != null:
		box.sort_children.connect(UiListController.fit_template_overlap.bind(box, null))
	var assign := _view.get_control(ASSIGN) as BaseButton
	if assign != null:
		assign.disabled = true
		_view.bind_button(ASSIGN, _adjust_automatic.bind(1, assign))
		_tip(assign, _loc("AUTOMATIC_MISSIONARY_BUTTON_TT"))
	for key in ["invite_scholar_button", "convert_button"]:
		if _view.has_control(key):
			_view.set_disabled(key, true)
	for slot: String in PIETY_ACTIONS:
		if _view.has_control(slot):
			_view.bind_button(slot, _use_piety.bind(slot))
	for key in ["low_piety", "high_piety"]:
		_tip(_view.get_control(key), _loc("negative_piety" if key.begins_with("low") else "positive_piety"))


## 仅行间距超出内框时隐藏滑块，保留滚轮、原版行距及较长列表的滚动条。
static func _fit_modifier_scroll(list: ScrollContainer, items: VBoxContainer) -> void:
	var gap := items.get_theme_constant("separation")
	var inner := list.size.y - list.get_theme_stylebox("panel").get_minimum_size().y
	var rows := items.get_combined_minimum_size().y - gap * maxi(items.get_child_count() - 1, 0)
	list.vertical_scroll_mode = ScrollContainer.SCROLL_MODE_SHOW_NEVER if rows <= inner else ScrollContainer.SCROLL_MODE_AUTO


func present(data: Dictionary) -> void:
	var prior := _data
	_data = data
	_show("religious_school_window", not str(data.get("school", "")).is_empty())
	_text("religious_school_name", data.get("school", ""))
	_tip(_view.get_control("invite_scholar_button"), data.get("school", ""))
	if _view.has_control("religion_modifiers_listbox") and prior.get("modifiers") != data.get("modifiers"):
		_view.bind_keyed_list("religion_modifiers_listbox", "religion_modifier_item", data.get("modifiers", []), "id", _modifier)
	if _view.has_control("religion_sub_modifiers_listbox") and prior.get("school_items") != data.get("school_items"):
		_view.bind_keyed_list("religion_sub_modifiers_listbox", "religion_sub_modifier_item", data.get("school_items", []), "id", _modifier)
	for kind: String in TOLERANCE:
		var slot := "icon_tolerance_" + kind
		var frame := int(data.get(kind + "_icon", 0))
		_show(slot, frame > 0)
		if frame > 0 and _view.has_control(slot):
			_view.set_sprite_frame(slot, frame)
		var number := float(data.get(kind, 0.0))
		var text := Value.styled("%.1f" % number, "tolerance", number) if data.has(kind) else ""
		_text("val_tolerance_" + kind, text)
		_tip(_view.get_control(slot), _loc("MODIFIER_TOLERANCE_" + kind.to_upper()) + " " + text)
	var strength := Value.compare(data.get("strength", ""), float(data.get("strength_permille", 0)))
	_text("missionary_strength_value", strength)
	_tip(_view.get_control("missionary_strength_icon"), _loc("GLOBAL_MISSIONARY_STRENGTH") + " " + strength)
	_show("muslim_specific_window", data.has("piety"))
	if data.has("piety"):
		_text("current_piety_value", Value.highlight(str(data.piety)))
		_place_piety()
		var current := GameSession.assets.localisation_source("CURRENT_PIETY_IS").replace("$VALUE$", Value.highlight(str(data.piety)))
		_tip(_view.get_control("current_piety"), current)
		_tip(_view.get_control("current_piety_value"), current)
		for slot: String in PIETY_ACTIONS:
			var action: Dictionary = data.get(slot, {})
			_show(slot, not action.is_empty())
			if _view.has_control(slot):
				_view.set_disabled(slot, _pending or not action.has("order"))
				_tip(_view.get_control(slot), action.get("tip", ""))
	if prior.get("defender") != data.get("defender") or prior.get("claim_cost") != data.get("claim_cost"):
		_dismiss_claim()
	_defender()
	_automatic_missionaries()
	if prior.get("provinces") != data.get("provinces") or prior.is_empty():
		_render_rows()


func _automatic_missionaries() -> void:
	if not _view.get_control(AUTOMATIC_LIST) is BoxContainer or _view.runtime.top_level_template(AUTOMATIC_ROW) == null:
		return
	var count := int(_data.get("automatic_missionaries", 0))
	var editable := not _pending and bool(_data.get("can_automate_missionaries", false))
	if _view.has_control(ASSIGN):
		_view.set_disabled(ASSIGN, not editable or count >= int(_data.get("missionary_capacity", 0)))
	_view.bind_keyed_list(AUTOMATIC_LIST, AUTOMATIC_ROW, range(count), "", _automatic_icon)


func _automatic_icon(row: Control, _index: int, fresh: bool) -> void:
	var button := _view.get_control_in(row, "missionary_icon") as BaseButton
	if button == null:
		return
	if fresh:
		button.button_mask = MOUSE_BUTTON_MASK_LEFT | MOUSE_BUTTON_MASK_RIGHT
		_view.bind_button_in_any(row, ["missionary_icon"], _adjust_automatic.bind(-1, button))
		_tip(button, GameSession.assets.localisation_source("AUTOMATIC_MISSIONARY_TOOLTIP"))
	button.disabled = _pending or not _data.get("can_automate_missionaries", false)


func _adjust_automatic(delta: int, button: BaseButton) -> void:
	var count := int(_data.get("automatic_missionaries", 0)) + delta
	_dispatch("set_automatic_missionaries", {"count": count}, button)


func _use_piety(slot: String) -> void:
	var action: Dictionary = _data.get(slot, {})
	if action.has("order"):
		_dispatch("piety_action", action.order, _view.get_control(slot))


func _place_piety() -> void:
	if not _data.has("piety"):
		return
	var pointer := _view.get_control("current_piety")
	var track := _view.get_control("current_piety_progress_bg")
	var label := _view.get_control("current_piety_value") as RichTextLabel
	if pointer == null or track == null:
		return
	var center := track.get_rect().get_center()
	center.x += track.size.x * clampf(float(_data.piety), -100.0, 100.0) / 200.0
	pointer.position = center - pointer.size * 0.5
	if label != null:
		label.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
		label.autowrap_mode = TextServer.AUTOWRAP_OFF
		label.size.x = maxf(label.size.x, label.get_content_width())
		label.position = center - label.size * 0.5


func _modifier(row: Control, item: Dictionary, _new: bool) -> void:
	var label := _view.get_control_in(row, "modifier_bonus")
	if label != null:
		_view.set_control_text(label, item.text)
	var icon := _view.get_control_in(row, "modifier_icon") as TextureRect
	if icon == null:
		return
	var cache := _view.runtime.font_cache
	var art := cache.texture_for(item.get("sprite", "GFX_idea_" + str(item.id)))
	if art == null and not item.has("sprite"):
		art = cache.texture_from_path(_directory.path_join("gfx/interface/ideas_EU4/%s.dds" % item.id))
	icon.texture = art if art != null else cache.texture_for("GFX_idea_unknown")
	Layout.fit_intrinsic_art(icon, icon.texture)
	_tip(icon, item.text)


func _defender() -> void:
	var available := _data.has("defender")
	var holder: String = _data.get("defender", "")
	var tier := int(_data.get("tier", 0))
	var claim_slot := TIER_CLAIM if tier > 0 else CLAIM
	var shield_slot := TIER_HOLDER if tier > 0 else HOLDER
	_show("defender_title", available)
	for slot: String in [CLAIM, TIER_CLAIM]:
		_show(slot, slot == claim_slot and available and holder.is_empty())
	for slot: String in [HOLDER, TIER_HOLDER]:
		_show(slot, slot == shield_slot and not holder.is_empty())
	_show(TIER, tier > 0)
	if tier > 0 and _view.has_control(TIER):
		_view.set_sprite_frame(TIER, tier)
	var next := _claim_order() if _data.has("claim_cost") and holder != GameSession.get_player_country() else {}
	if next != _claim:
		_dismiss_claim()
		_claim = next
	if not available:
		return
	var active_slot := claim_slot if holder.is_empty() else shield_slot
	if not holder.is_empty():
		var shield := _view.get_control(shield_slot) as BaseButton
		if shield != null and shield.get_meta("holder", "") != holder:
			var art := _flags.bind_button(shield, _directory, holder, shield.get_meta("eu4_sprite"))
			UiFlagCache.fit_host(shield, art)
			shield.set_meta("holder", holder)
	var title := GameSession.assets.localisation_source("DEFENDER_OF_FAITH" if _claim.is_empty() else "CONFIRMDOF")
	var tip := title + "\n" + str(_data.get("defender_tip", ""))
	if _view.has_control(active_slot):
		_view.set_disabled(active_slot, _claim.is_empty() or _pending)
		_tip(_view.get_control(active_slot), tip)
	_tip(_view.get_control(TIER), tip)
	_tip(_view.get_control("defender_title"), tip)


static func _claim_order() -> Dictionary:
	var quote: Dictionary = GameSession.session.get_commerce_view('{"kind":"trade_propagation"}')
	for action: Dictionary in quote.get("actions", []):
		if action.kind == CLAIM_KIND and action.get("order") is Dictionary:
			return action.order
	return {}


func _dismiss_claim() -> void:
	if is_instance_valid(_confirmation):
		_confirmation.hide()
	_confirmation = null


func _claim_title(button: BaseButton) -> void:
	if _pending or _claim.is_empty() or is_instance_valid(_confirmation) or not button.is_visible_in_tree() or button.disabled:
		return
	GameSession.ui_tooltip_manager.end_hover_within(_view.root)
	var title := _loc("CONFIRMDOF")
	var price := GameSession.assets.localisation_source("DEFENDER_MONEY").replace("$VALUE$", Value.highlight(_data.claim_cost))
	var body := GameSession.assets.localisation_source("CONFIRMDOFDESC") + "\n" + price
	var apply := _submit_claim.bind(button, _claim)
	_confirmation = StockDialog.open(_view.root, title, body, apply)
	if _confirmation == null:
		var fallback := ConfirmationDialog.new()
		fallback.title = title
		fallback.dialog_text = GameText.label("CONFIRMDOFDESC") + "\n" + GameText.label("DEFENDER_MONEY").replace("$VALUE$", _data.claim_cost)
		fallback.ok_button_text = GameText.label("OK")
		fallback.cancel_button_text = GameText.label("CANCEL")
		fallback.confirmed.connect(apply)
		fallback.visibility_changed.connect(func() -> void:
			if not fallback.visible:
				fallback.queue_free())
		_view.root.add_child(fallback)
		_confirmation = fallback
		fallback.popup_centered()


func _submit_claim(button: BaseButton, order: Dictionary) -> void:
	if not is_instance_valid(_confirmation) or not button.is_visible_in_tree() or order != _claim:
		return
	_confirmation = null
	if order != _claim_order():
		present(GameSession.session.get_country_religion_overview())
		return
	_dispatch(CLAIM_KIND, order, button)


func _include_subjects(value: bool) -> void:
	_subjects = value
	_render_rows()


func _sort_by(key: String) -> void:
	_descending = key == _sort and not _descending
	_sort = key
	_render_rows()


func _before(a: Dictionary, b: Dictionary) -> bool:
	if a[_sort] == b[_sort]:
		return a.id < b.id
	if _sort in ["mission", "time"] and (a[_sort] < 0 or b[_sort] < 0):
		return a[_sort] >= 0
	return a[_sort] > b[_sort] if _descending else a[_sort] < b[_sort]


func _render_rows() -> void:
	if not _view.has_control("province_listbox"):
		return
	var rows: Array = []
	for item: Dictionary in _data.get("provinces", []):
		if _subjects or not item.subject:
			rows.append(item)
	rows.sort_custom(_before)
	for key in ["full_unity", "full_unity_bg"]:
		_show(key, rows.is_empty() and _data.has("provinces"))
	for key: String in COLUMNS:
		_show("sort_" + key, not rows.is_empty())
	_show("province_listbox", not rows.is_empty())
	_view.bind_keyed_list("province_listbox", ROW, rows, "id", _province)


func _province(row: Control, item: Dictionary, fresh: bool) -> void:
	var icon := _view.get_control_in(row, "province_religion")
	if icon != null:
		icon.visible = item.icon > 0
		if icon.visible and icon.has_meta("eu4_sprite_sheet"):
			_view.set_control_frame(icon, item.icon)
		_tip(icon, item.religion)
	_view.set_text_in_any(row, ["name"], item.name)
	_tip(_view.get_control_in(row, "name"), item.name + "\n" + item.owner)
	_view.set_text_in_any(row, ["religion"], item.religion)
	_view.set_text_in_any(row, ["unity"], Value.highlight("%+.2f%%" % item.unity))
	_view.set_text_in_any(row, ["time"], "---")
	var time := _view.get_control_in(row, "time")
	if time != null:
		time.visible = not item.active
		_tip(time, "%d %s" % [item.time, _loc("DAYS")] if item.time >= 0 else item.get("error", ""))
	var meter := _view.get_control_in(row, "missionary_progress") as TextureRect
	var frame := _view.get_control_in(row, "missionary_progress_frame")
	if frame != null:
		frame.visible = item.active
	if meter != null:
		meter.visible = item.active
		if item.active:
			if not meter.has_meta("religion_progress") or not is_instance_valid(meter.get_meta("religion_progress")):
				meter.set_meta("religion_progress", Progress.attach(meter, _view.runtime.font_cache))
			var bar: TextureProgressBar = meter.get_meta("religion_progress")
			bar.max_value = 1000
			bar.value = item.progress
			_tip(meter, "%.1f%%" % (float(item.progress) / 10.0))
	var button := _view.get_control_in(row, "send_missionary") as BaseButton
	if button == null:
		return
	if fresh:
		_view.bind_button_in_any(row, ["send_missionary"], _mission.bind(button))
	button.set_meta("mission", item)
	button.disabled = not item.enabled
	var caption := Value.highlight(str(item.cost) + "¤") if item.has("cost") else "---"
	if item.active:
		caption = _loc("RECALL")
	_view.set_text_in_any(row, ["send_missionary_text"], caption)
	var tip: String = item.get("error", item.owner)
	if item.enabled:
		tip = _loc("CANCEL_MISSIONARY") if item.active else _loc("CV_SEND_MISSIONARY").replace("$PROVINCE$", item.name)
		if item.time < 0:
			tip += "\n" + _loc("MISSIONARY_NO_END_DATE").replace("$NAME$", item.name)
		else:
			tip += "\n%d %s" % [item.time, _loc("DAYS")]
	if item.has("cost"):
		tip += "\n%s: %s¤" % [_loc("MONTHLY_COST"), item.cost]
	_tip(button, tip)


func _mission(button: BaseButton) -> void:
	var item: Dictionary = button.get_meta("mission")
	if item.enabled:
		_dispatch("cancel_conversion" if item.active else "start_conversion", {"province_id": item.id}, button)


func _dispatch(kind: String, args: Dictionary, button: BaseButton) -> void:
	if _pending or button.disabled or not button.is_visible_in_tree() or button.get_mouse_filter_with_override() == Control.MOUSE_FILTER_IGNORE:
		return
	_pending = true
	button.disabled = true
	_automatic_missionaries()
	var result: Dictionary = await GameSession.dispatch_command(kind, args)
	_pending = false
	if not is_instance_valid(_view.root):
		return
	present(GameSession.session.get_country_religion_overview())
	if not result.ok and is_instance_valid(button):
		_render_rows()
		_tip(button, result.message)


func _text(slot: String, value: String) -> void:
	if _view.has_control(slot):
		_view.set_text(slot, value)


func _show(slot: String, value: bool) -> void:
	if _view.has_control(slot):
		_view.set_visible(slot, value)


static func _loc(key: String) -> String:
	return GameSession.assets.localise_eu4(key)


static func _tip(control: Control, text: String) -> void:
	GameSession.ui_tooltip_manager.set_text_tooltip(control, text)
