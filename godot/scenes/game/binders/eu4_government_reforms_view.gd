# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested

const SOURCE := "interface/countryreformview.gui"
const ROOT := "gov_view_reform_select"
const REFORM_ENTRY := "gov_view_reform_entry"
const LEVEL_TEMPLATES := [
	"gov_view_reform_level_entry_1",
	"gov_view_reform_level_entry_2",
	"gov_view_reform_level_entry_3",
	"gov_view_reform_level_entry_4",
]
const ROW_MARKER := "number_of_reforms_per_row"
const LIST := "reform_level_list"
const BACK := "back_button"
const EXPAND := "expand_administration_button"
const MODIFIER_SLOTS := 6
const DIRTY := AugustusSession.DIRTY_GOVERNMENT | AugustusSession.DIRTY_MODIFIERS | AugustusSession.DIRTY_SCRIPT
const Layout := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")
const Progress := preload("res://ui/runtime/ui_progress.gd")
const StockDialog := preload("res://scenes/save/stock_dialog.gd")
const ICON_FALLBACK := ["GFX_idea_unknown", "GFX_idea_empty"]
const ORIGINAL_SLOTS := [
	"reform_domesticpanel_overlay", "government_type_icon", "government_type",
	"reform_upgrades_available", "reform_upgrades_next", "reform_progress",
	"reform_progress_overlay", "reform_progress_label", LIST, BACK, EXPAND,
]

var _runtime: UiRuntime
var _view: UiView
var _window: Control
var _original := false
var _directory := ""
var _pending := false
var _epoch := -1
var _data: Dictionary = {}
var _refresh_id := 0
var _reform_bar: TextureProgressBar
var _administration := preload("res://scenes/game/binders/administration_actions.gd").new()
var _expand_button: BaseButton
var _tier_rows: Array[Dictionary] = []
var _layout_key: Array = []
var _per_row := 0
var _capacity_exceeded := false
var _logged_frames: Dictionary = {}
var _logged_icons: Dictionary = {}
var _logged_desc: Dictionary = {}
var _dialog: Window


func setup(directory: String, origin := Vector2.INF) -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_directory = directory
	_runtime = UiRuntime.new()
	_runtime.responsive = origin == Vector2.INF
	add_child(_runtime)
	var loaded := GameSession.assets.load_ui_document(directory, SOURCE) if not directory.is_empty() else {}
	if loaded.get("ok", false) and loaded.get("document", {}) is Dictionary \
			and not loaded.document.is_empty():
		_original = _mount_original(loaded.document, Vector2.ZERO if _runtime.responsive else origin)
	if not _original:
		_mount_fallback()
	_view = _runtime.view
	_window = _runtime.focus if _original else _view.get_control("government_reforms_fallback")
	_expand_button = _view.get_control(EXPAND) as BaseButton
	if _view.has_control(BACK):
		_view.bind_button(BACK, close_requested.emit)
		_view.set_tooltip(BACK, _loc("BACK", _t("AUG_GOV_FALLBACK_BACK")))
	close_requested.connect(close)
	if _window != null:
		UiRuntime.set_window_shown(_window, false)
		_refresh_id = _runtime.watch_refresh(self, _window, _matches, _refresh)
	if _original:
		_runtime.layout_resolution_changed.connect(_update_row_capacity)


func _update_row_capacity(_resolution: Vector2) -> void:
	var per_row := roundi(_runtime.position_marker(ROW_MARKER).x)
	if per_row > 0 and per_row != _per_row:
		_per_row = per_row
		_layout_key = []
		if is_shown() and not _data.is_empty():
			_present_original(_data)


func _mount_original(source: Dictionary, origin: Vector2) -> bool:
	var templates: Dictionary = source.get("templates", {})
	if not templates.has_all([ROOT, REFORM_ENTRY] + LEVEL_TEMPLATES):
		return false
	var markers := UiBuilder.direct_markers(source.roots)
	if not markers.has(ROW_MARKER):
		return false
	_per_row = roundi(UiBuilder.marker_position(markers[ROW_MARKER], get_viewport_rect().size).x)
	if _per_row <= 0:
		return false
	var window: Dictionary = templates[ROOT].duplicate(true)
	Layout.shift(window, -origin)
	var document: Dictionary = source.duplicate()
	document.roots = markers.values() + [window]
	document.coordinate_space = "baseline_1080"
	GameSession.ui_font_cache.use_directory(_directory)
	_runtime.open_spec(document, GameSession.ui_font_cache)
	_runtime.show_window(ROOT)
	var view := _runtime.view
	for slot: String in ORIGINAL_SLOTS:
		if not view.has_control(slot):
			return false
	var background := view.get_control("reform_domesticpanel_overlay") as TextureRect
	if background == null or background.texture == null:
		return false
	background.mouse_filter = Control.MOUSE_FILTER_STOP
	var meter := view.get_control("reform_progress") as TextureRect
	if meter != null:
		_reform_bar = Progress.attach(meter, _runtime.font_cache)
	_expand_button = view.get_control(EXPAND) as BaseButton
	if _expand_button != null:
		_expand_button.disabled = true
		_expand_button.focus_mode = Control.FOCUS_NONE
		_expand_button.mouse_filter = Control.MOUSE_FILTER_STOP
		_expand_button.mouse_default_cursor_shape = Control.CURSOR_ARROW
	view.note_read_source("get_government_overview", [
		"government_type_icon", "government_type", "reform_upgrades_available", "reform_upgrades_next",
		"reform_progress", "reform_progress_label", LIST, EXPAND,
	])
	return true


func _mount_fallback() -> void:
	_runtime.responsive = false
	var candidate := UiSpec.button("fallback_candidate_row", {"text": ""})
	var back := UiSpec.button(BACK, {"text": _t("AUG_GOV_FALLBACK_BACK")})
	_runtime.open_spec(UiSpec.document("government_reforms_fallback", [
		UiSpec.panel("government_reforms_fallback", {
			"gap": 6.0, "padding": [14.0, 14.0, 14.0, 14.0], "theme_token": "panel.card",
		}, [
			UiSpec.text("fallback_title", {"theme_token": "text.heading", "text": _t("AUG_GOV_TITLE")}),
			UiSpec.text("fallback_type"),
			UiSpec.text("fallback_rank"),
			UiSpec.text("fallback_progress"),
			UiSpec.text("fallback_next"),
			UiSpec.button(EXPAND, {"text": tr("AUG_ADMIN_EXPAND_ADMINISTRATION")}),
			UiSpec.text("fallback_candidates_label", {"text": _t("AUG_GOV_FALLBACK_CANDIDATES")}),
			UiSpec.list("fallback_candidates", {
				"min_size": Vector2(560, 260), "item_template": candidate,
			}),
			UiSpec.text("fallback_status"),
			UiSpec.row("fallback_buttons", {"gap": 6.0}, [back]),
		]),
	], {"fallback_candidate_row": candidate}), GameSession.ui_font_cache)
	_view = _runtime.view
	var panel := _view.get_control("government_reforms_fallback")
	if panel != null:
		panel.set_anchors_and_offsets_preset(Control.PRESET_CENTER, Control.PRESET_MODE_MINSIZE)
		panel.grow_horizontal = Control.GROW_DIRECTION_BOTH
		panel.grow_vertical = Control.GROW_DIRECTION_BOTH
		panel.mouse_filter = Control.MOUSE_FILTER_STOP


func is_shown() -> bool:
	return _window != null and UiRuntime.is_window_shown(_window)


func toggle() -> void:
	if _window == null:
		return
	if UiRuntime.is_window_shown(_window):
		close_requested.emit()
	else:
		open()


func open() -> void:
	if _window == null:
		return
	UiRuntime.set_window_shown(_window, true)
	GameSession.ui_refresh.request(_refresh_id)
	_refresh({})


func close() -> void:
	_administration.dismiss()
	if _window == null or not UiRuntime.is_window_shown(_window):
		return
	if _dialog != null and is_instance_valid(_dialog) and _dialog.visible:
		_dialog.hide()
	UiRuntime.set_window_shown(_window, false)
	GameSession.ui_tooltip_manager.end_hover_within(self)
	GameSession.ui_feedback.play_cue("close_window")


func handle_key(event: InputEvent) -> bool:
	if _window == null or not UiRuntime.is_window_shown(_window):
		return false
	if _dialog != null and is_instance_valid(_dialog) and _dialog.visible:
		return false
	if event.is_action_pressed("ui_cancel") or (
			event is InputEventKey and event.pressed and not event.echo and event.keycode == KEY_ESCAPE):
		close_requested.emit()
		return true
	return false


func layout(extent: Vector2, factor: float) -> void:
	if _original and _runtime != null and _runtime.responsive:
		_runtime.fit_window(extent, factor)


func _matches(change: Dictionary) -> bool:
	return change.get("reset", false) or (int(change.get("domains", 0)) & DIRTY) != 0


func _refresh(change: Dictionary) -> void:
	var version: Dictionary = GameSession.session.get_ui_read_version()
	var epoch := int(change.get("epoch", version.epoch)) if change.has("epoch") else int(version.epoch)
	if epoch != _epoch:
		_epoch = epoch
		_pending = false
		_data.clear()
		_layout_key = []
		_capacity_exceeded = false
		if _original:
			_retire_tier_rows()
		if _dialog != null and is_instance_valid(_dialog):
			_dialog.hide()
		_present_loading()
	if not GameSession.is_started():
		return
	var data: Variant = GameSession.session.get_government_overview()
	if not data is Dictionary or data.is_empty():
		return
	if bool(data.get("loading", false)):
		if _data.is_empty():
			_present_loading()
		else:
			_present(_data)
		return
	_data = data
	_present(_data)


func _present(data: Dictionary) -> void:
	_administration.bind(self, _expand_button, GameSession.session.get_administration(0, ""), ["expand_administration"], _refresh.bind({}))
	if _expand_button != null:
		_expand_button.disabled = _expand_button.disabled or _pending
		_expand_button.focus_mode = Control.FOCUS_NONE if _expand_button.disabled else Control.FOCUS_ALL
	if _original:
		_present_original(data)
	else:
		_present_fallback(data)


func _present_loading() -> void:
	if _original:
		_set_text("reform_progress_label", _t("AUG_GOV_LOADING"))
		_set_text("reform_upgrades_available", "")
		_set_text("reform_upgrades_next", "")
	else:
		_set_text("fallback_status", _t("AUG_GOV_LOADING"))


func _present_original(data: Dictionary) -> void:
	_capacity_exceeded = false
	var kind := str(data.get("government_kind", ""))
	var type_label := str(data.get("government_type_name", ""))
	if type_label.is_empty():
		type_label = _t("AUG_GOV_UNKNOWN_KIND") if kind.is_empty() else kind
	var rank_name := str(data.get("rank_name", ""))
	_set_text("government_type", rank_name if not rank_name.is_empty() else type_label)
	var type_tip := _join_lines([type_label, rank_name])
	for slot: String in ["government_type", "government_type_icon"]:
		_set_tip(slot, type_tip)
	_present_type_icon(data, kind)
	_set_text("reform_upgrades_available", str(data.get("upgrades_available_text", "")))
	_set_tip("reform_upgrades_available", str(data.get("upgrades_available_tooltip", "")))
	_set_text("reform_upgrades_next", str(data.get("upgrades_next_text", "")))
	_set_tip("reform_upgrades_next", str(data.get("upgrades_next_tooltip", "")))
	_set_text("reform_progress_label", str(data.get("progress_label", "")))
	var progress_tip := str(data.get("progress_tooltip", ""))
	for slot: String in ["reform_progress", "reform_progress_overlay", "reform_progress_label"]:
		_set_tip(slot, progress_tip)
	_update_progress_bar(data)
	var tiers: Array = []
	for tier: Variant in _list(data.get("tiers")):
		if tier is Dictionary:
			tiers.append(tier)
	if not bool(data.get("has_government_content", true)) and tiers.is_empty():
		_set_text("reform_upgrades_available", _t("AUG_GOV_NO_GOVERNMENT"))
		_set_text("reform_upgrades_next", "")
		_set_text("reform_progress_label", "")
		_retire_tier_rows()
		_layout_key = []
		return
	var capacity := _per_row * LEVEL_TEMPLATES.size()
	for tier: Dictionary in tiers:
		var visible := _list(tier.get("visible_reforms"))
		if visible.size() > capacity:
			_show_capacity_error(tier, visible.size(), capacity)
			return
	var key := _layout_signature(tiers)
	if key != _layout_key or _tier_rows.size() != tiers.size() or _tier_host() == null:
		_rebuild_tier_rows(tiers)
		_layout_key = key
	for index in range(tiers.size()):
		if index < _tier_rows.size():
			_update_tier_row(_tier_rows[index], tiers[index])


func _present_type_icon(data: Dictionary, kind: String) -> void:
	var icon := _view.get_control("government_type_icon") as TextureRect
	if icon == null:
		return
	var frame := clampi(int(data.get("government_type_icon_frame", 1)), 1, 5)
	_view.set_sprite_frame("government_type_icon", frame)
	var source := str(data.get("government_type_icon_frame_source", "default"))
	if source != "countrytechnologyview.gui":
		var log_key := "%s:%s" % [kind, source]
		if not _logged_frames.has(log_key):
			_logged_frames[log_key] = true
			push_warning("Government type icon frame for kind '%s' uses frame %d (%s); verify against vanilla."
				% [kind, frame, source])


func _update_progress_bar(data: Dictionary) -> void:
	if _reform_bar == null:
		return
	var permille: Variant = data.get("progress_ratio_permille")
	var ratio := 0.0
	if permille != null:
		ratio = clampf(float(permille) / 1000.0, 0.0, 1.0)
	elif bool(data.get("can_afford_next_tier", false)) or bool(data.get("is_last_tier", false)):
		ratio = 1.0
	_reform_bar.max_value = 1000.0
	_reform_bar.value = ratio * 1000.0


func _layout_signature(tiers: Array) -> Array:
	var key: Array = []
	for index in range(tiers.size()):
		var tier: Dictionary = tiers[index]
		var visible := _list(tier.get("visible_reforms")).size()
		var rows := 1 if visible <= 0 else clampi(ceili(float(visible) / float(_per_row)), 1, LEVEL_TEMPLATES.size())
		key.append([int(tier.get("tier_index", index)), rows])
	return key


func _tier_host() -> Container:
	var list_control := _view.get_control(LIST) if _view != null else null
	if list_control == null or not list_control is ScrollContainer:
		return null
	return (list_control as ScrollContainer).get_node_or_null("Items") as Container


func _retire_tier_rows() -> void:
	var items := _tier_host()
	if items != null:
		var old: Array[Node] = []
		for child in items.get_children():
			old.append(child)
		UiListController.retire_rows(old)
	_tier_rows.clear()


func _rebuild_tier_rows(tiers: Array) -> void:
	var list_control := _view.get_control(LIST) as ScrollContainer
	_retire_tier_rows()
	if list_control == null:
		return
	var items := _tier_host()
	if items == null:
		return
	var previous_scroll := list_control.scroll_vertical
	for index in range(tiers.size()):
		var tier: Dictionary = tiers[index]
		var visible := _list(tier.get("visible_reforms")).size()
		var rows := 1 if visible <= 0 else clampi(ceili(float(visible) / float(_per_row)), 1, LEVEL_TEMPLATES.size())
		var template_name: String = LEVEL_TEMPLATES[rows - 1]
		var row := _runtime.instance_template(template_name, items) as Control
		if row == null:
			push_error("Missing original government reform tier template: %s" % template_name)
			continue
		var box: Vector2 = row.get_meta("eu4_box", row.size)
		if box.x > 0.0 and box.y > 0.0:
			row.custom_minimum_size = box
		row.size_flags_horizontal = Control.SIZE_SHRINK_BEGIN
		row.size_flags_vertical = Control.SIZE_SHRINK_BEGIN
		_tier_rows.append({
			"row": row, "rows": rows, "tier_index": int(tier.get("tier_index", index)),
		})
	if previous_scroll > 0:
		list_control.set_deferred("scroll_vertical", previous_scroll)


func _update_tier_row(entry: Dictionary, tier: Dictionary) -> void:
	var row := entry.get("row", null) as Control
	if row == null or not is_instance_valid(row):
		return
	var title_text := str(tier.get("display_title", tier.get("title", "")))
	var title_control := _view.get_control_in(row, "reform_level_title")
	if title_control != null:
		_view.set_control_text(title_control, title_text)
		var lock_tip := str(tier.get("lock_reason_text", ""))
		GameSession.ui_tooltip_manager.set_text_tooltip(
			title_control, _join_lines([title_text, lock_tip]))
	var banner := _view.get_control_in(row, "reform_level_title_banner")
	if banner != null:
		GameSession.ui_tooltip_manager.set_text_tooltip(banner, str(tier.get("lock_reason_text", "")))
	var visible := _list(tier.get("visible_reforms"))
	var rows := maxi(1, int(entry.get("rows", 1)))
	for row_index in range(rows):
		var slot := "reform_level_%d" % (row_index + 1)
		var listbox := _view.get_control_in(row, slot) as ScrollContainer
		if listbox == null:
			continue
		# 原版每行列表框声明为 500×500；仅内容行参与命中，避免遮挡后续层与按钮。
		listbox.mouse_filter = Control.MOUSE_FILTER_IGNORE
		var items := listbox.get_node_or_null("Items") as Control
		if items != null:
			items.mouse_filter = Control.MOUSE_FILTER_IGNORE
		var start := row_index * _per_row
		var end := mini(start + _per_row, visible.size())
		var slice: Array = visible.slice(start, end) if start < end else []
		_view.bind_keyed_list(slot, REFORM_ENTRY, slice, "id", _bind_reform_candidate, row)
	var selected: Variant = tier.get("selected")
	_update_selected_details(row, selected if selected is Dictionary else {}, tier)


func _bind_reform_candidate(row: Control, item: Dictionary) -> void:
	row.set_meta("government_reform", item)
	var box: Vector2 = row.get_meta("eu4_box", row.size)
	row.custom_minimum_size = Vector2(
		box.x if box.x > 0.0 else row.size.x, box.y if box.y > 0.0 else row.size.y)
	row.size_flags_horizontal = Control.SIZE_SHRINK_BEGIN
	row.size_flags_vertical = Control.SIZE_SHRINK_BEGIN
	var reform_id := str(item.get("id", ""))
	var icon_key := str(item.get("icon_key", ""))
	var icon := _view.get_control_in(row, "reform_icon") as TextureRect
	var frame := _view.get_control_in(row, "reform_selected_frame")
	var button := _view.get_control_in(row, "reform_button") as BaseButton
	var texture := _reform_icon_texture(reform_id, icon_key)
	var selected := bool(item.get("selected", false))
	var enabled := bool(item.get("can_select", false)) and not _pending and not _capacity_exceeded
	if icon != null:
		icon.mouse_filter = Control.MOUSE_FILTER_IGNORE
		icon.material = null if selected or enabled else GameSession.ui_feedback.disabled_material()
		if texture != null:
			icon.texture = texture
			icon.visible = true
			Layout.fit_intrinsic_art(icon, texture)
		else:
			icon.texture = null
			icon.visible = false
	if frame != null:
		frame.mouse_filter = Control.MOUSE_FILTER_IGNORE
		frame.visible = selected
	var tip := str(item.get("tooltip", ""))
	if button != null:
		button.disabled = not enabled
		button.focus_mode = Control.FOCUS_ALL if enabled else Control.FOCUS_NONE
		button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if enabled else Control.CURSOR_ARROW
		GameSession.ui_tooltip_manager.set_text_tooltip(button, tip)
		var handler := _on_candidate_pressed.bind(row)
		var bound: Variant = button.get_meta("government_reform_handler") \
			if button.has_meta("government_reform_handler") else null
		if not button.pressed.is_connected(handler):
			if bound is Callable and button.pressed.is_connected(bound):
				button.pressed.disconnect(bound)
			button.pressed.connect(handler)
			button.set_meta("government_reform_handler", handler)
			var callbacks: Array = button.get_meta("ui_bound_presses", [])
			if not callbacks.has(handler):
				callbacks.append(handler)
				button.set_meta("ui_bound_presses", callbacks)
	GameSession.ui_tooltip_manager.set_text_tooltip(row, tip)


func _update_selected_details(row: Control, selected: Dictionary, tier: Dictionary) -> void:
	var has_selection := not selected.is_empty()
	var title := _view.get_control_in(row, "selected_reform_title")
	var desc := _view.get_control_in(row, "selected_reform_description")
	var name_text := str(selected.get("name", tier.get("status_title", "")))
	var desc_text := str(selected.get("desc", tier.get("status_description", "")))
	var lock_tip := str(tier.get("lock_reason_text", ""))
	var detail_tip := desc_text if lock_tip.is_empty() else lock_tip
	var modifier_rows: Array = _list(selected.get("modifier_rows", [])) if has_selection else []
	if title != null:
		_view.set_control_text(title, name_text)
		GameSession.ui_tooltip_manager.set_text_tooltip(
			title, str(selected.get("tooltip", detail_tip)))
	if desc != null:
		_view.set_control_text(desc, desc_text)
		GameSession.ui_tooltip_manager.set_text_tooltip(desc, desc_text if has_selection else detail_tip)
		# 原版 entry_* 的说明槽(271,56)与修正图标/数值槽(265..477,49..115)声明矩形重叠；
		# 有修正时保留说明文本但让修正槽显示，无修正时才显示说明。
		desc.visible = not desc_text.is_empty() and modifier_rows.is_empty()
	if has_selection and bool(selected.get("desc_missing", false)):
		var id := str(selected.get("id", ""))
		if not _logged_desc.has(id):
			_logged_desc[id] = true
			push_warning("Government reform description missing: id=%s key=%s_desc" % [id, id])
	for index in range(1, MODIFIER_SLOTS + 1):
		var desc_control := _view.get_control_in(row, "modifier_desc_%d" % index)
		var icon_control := _view.get_control_in(row, "modifier_icon_%d" % index) as TextureRect
		var entry: Dictionary = {}
		if index - 1 < modifier_rows.size() and modifier_rows[index - 1] is Dictionary:
			entry = modifier_rows[index - 1]
		var full_text := str(entry.get("text", ""))
		if desc_control != null:
			desc_control.visible = not entry.is_empty()
			_view.set_control_text(desc_control, str(entry.get("value_text", "")))
			GameSession.ui_tooltip_manager.set_text_tooltip(desc_control, full_text)
		if icon_control != null:
			icon_control.visible = not entry.is_empty()
			if icon_control.visible:
				var key := str(entry.key)
				var texture := _sprite_texture("GFX_idea_" + key)
				if texture == null:
					var file := "gfx/interface/ideas_EU4/%s.dds" % key
					texture = _runtime.font_cache.texture_from_path(_directory.path_join(file))
				icon_control.texture = texture if texture != null else _sprite_texture("GFX_idea_unknown")
				Layout.fit_intrinsic_art(icon_control, icon_control.texture)
				GameSession.ui_tooltip_manager.set_text_tooltip(icon_control, full_text)


func _reform_icon_texture(reform_id: String, icon_key: String) -> Texture2D:
	var sprite := "government_reform_" + icon_key if not icon_key.is_empty() else ""
	if not sprite.is_empty():
		var texture := _sprite_texture(sprite)
		if texture != null:
			return texture
	for fallback: String in ICON_FALLBACK:
		var texture := _sprite_texture(fallback)
		if texture != null:
			_log_missing_icon(reform_id, icon_key, fallback)
			return texture
	_log_missing_icon(reform_id, icon_key, "")
	return null


func _log_missing_icon(reform_id: String, icon_key: String, fallback: String) -> void:
	var log_key := "%s:%s" % [reform_id, icon_key]
	if _logged_icons.has(log_key):
		return
	_logged_icons[log_key] = true
	if fallback.is_empty():
		push_warning("Government reform icon missing and no fallback texture: id=%s icon_key=%s" % [reform_id, icon_key])
	else:
		push_warning("Government reform icon missing: id=%s icon_key=%s; using %s" % [reform_id, icon_key, fallback])


func _show_capacity_error(tier: Dictionary, count: int, capacity: int) -> void:
	_capacity_exceeded = true
	_retire_tier_rows()
	_layout_key = []
	var message := _t("AUG_GOV_CAPACITY_EXCEEDED").format({
		"count": count, "capacity": capacity,
	})
	push_error("Government reform layout capacity exceeded: country=%s tier=%d key=%s visible=%d capacity=%d per_row=%d resolution=%s" % [
		str(_data.get("country", "")), int(tier.get("tier_index", -1)), str(tier.get("tier_key", "")),
		count, capacity, _per_row, str(get_viewport_rect().size),
	])
	_set_text("reform_progress_label", message)
	_set_tip("reform_progress_label", message)
	_set_text("reform_upgrades_available", "")


func _present_fallback(data: Dictionary) -> void:
	_capacity_exceeded = false
	_set_text("fallback_title", _t("AUG_GOV_TITLE"))
	var type_name := str(data.get("government_type_name", ""))
	_set_text("fallback_type", _t("AUG_GOV_FALLBACK_TYPE").format({
		"type": type_name if not type_name.is_empty() else "—"}))
	var rank_name := str(data.get("rank_name", ""))
	_set_text("fallback_rank", _t("AUG_GOV_FALLBACK_RANK").format({
		"rank": rank_name if not rank_name.is_empty() else "—"}))
	var points := _points(int(data.get("reform_progress_milli", 0)))
	var cost_value: Variant = data.get("next_cost_milli")
	var required := _points(int(cost_value)) if cost_value != null else "—"
	_set_text("fallback_progress", _t("AUG_GOV_FALLBACK_PROGRESS").format({
		"points": points, "required": required}))
	var next_text := str(data.get("upgrades_next_text", ""))
	if next_text.is_empty():
		next_text = str(data.get("progress_tooltip", ""))
	_set_text("fallback_next", next_text)
	var rows: Array = []
	for tier: Variant in _list(data.get("tiers")):
		if not tier is Dictionary:
			continue
		var tier_title := str(tier.get("title", tier.get("tier_key", "")))
		for reform: Variant in _list(tier.get("visible_reforms")):
			if reform is Dictionary:
				var row: Dictionary = reform.duplicate()
				row["key"] = "%d:%s" % [int(tier.get("tier_index", 0)), str(reform.get("id", ""))]
				row["tier_title"] = tier_title
				rows.append(row)
	if _view.has_control("fallback_candidates"):
		_view.bind_keyed_list("fallback_candidates", "fallback_candidate_row", rows, "key",
			_bind_fallback_candidate)
	if rows.is_empty():
		_set_text("fallback_status",
			_t("AUG_GOV_NO_GOVERNMENT") if not bool(data.get("has_government_content", true))
			else _t("AUG_GOV_UNAVAILABLE"))
	else:
		_set_text("fallback_status", "")


func _bind_fallback_candidate(row: Control, item: Dictionary) -> void:
	var button := row as BaseButton
	if button == null:
		return
	row.set_meta("government_reform", item)
	var tier_title := str(item.get("tier_title", ""))
	var name := str(item.get("name", item.get("id", "")))
	var label := name if tier_title.is_empty() else "%s — %s" % [tier_title, name]
	if bool(item.get("selected", false)):
		label += " — " + _t("AUG_GOV_SELECTED")
	elif not bool(item.get("can_select", false)) and not str(item.get("disabled_reason_text", "")).is_empty():
		label += " — " + str(item.get("disabled_reason_text", ""))
	button.text = label
	button.alignment = HORIZONTAL_ALIGNMENT_LEFT
	var enabled := bool(item.get("can_select", false)) and not _pending and not _capacity_exceeded
	button.disabled = not enabled
	button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND if enabled else Control.CURSOR_ARROW
	var tip := str(item.get("tooltip", ""))
	GameSession.ui_tooltip_manager.set_text_tooltip(button, tip)
	var handler := _on_candidate_pressed.bind(row)
	var bound: Variant = button.get_meta("government_fallback_handler") \
		if button.has_meta("government_fallback_handler") else null
	if not button.pressed.is_connected(handler):
		if bound is Callable and button.pressed.is_connected(bound):
			button.pressed.disconnect(bound)
		button.pressed.connect(handler)
		button.set_meta("government_fallback_handler", handler)
		var callbacks: Array = button.get_meta("ui_bound_presses", [])
		if not callbacks.has(handler):
			callbacks.append(handler)
			button.set_meta("ui_bound_presses", callbacks)


func _on_candidate_pressed(row: Control) -> void:
	if _pending or _capacity_exceeded:
		return
	if _dialog != null and is_instance_valid(_dialog) and _dialog.visible:
		return
	var item: Dictionary = row.get_meta("government_reform", {}) if row.has_meta("government_reform") else {}
	if item.is_empty():
		return
	if not bool(item.get("can_select", false)):
		return
	_confirm_and_dispatch(item)


func _confirm_and_dispatch(item: Dictionary) -> void:
	if _pending or _capacity_exceeded:
		return
	if _dialog != null and is_instance_valid(_dialog) and _dialog.visible:
		return
	var title := str(item.get("confirm_title", ""))
	if title.is_empty():
		title = _t("AUG_GOV_TITLE")
	var body := str(item.get("confirm_body", ""))
	if body.is_empty():
		body = str(item.get("tooltip", ""))
	var original_dialog := StockDialog.open(self, title, body, _dispatch_reform.bind(item))
	if original_dialog != null:
		_track_dialog(original_dialog)
		return
	var dialog := ConfirmationDialog.new()
	dialog.title = title
	dialog.dialog_text = body
	dialog.ok_button_text = _t("AUG_GOV_ENACT")
	dialog.cancel_button_text = _t("AUG_GOV_CANCEL")
	add_child(dialog)
	_track_dialog(dialog)
	dialog.confirmed.connect(_dispatch_reform.bind(item))
	dialog.canceled.connect(dialog.queue_free)
	dialog.visibility_changed.connect(func() -> void:
		if not dialog.visible:
			dialog.queue_free())
	dialog.popup_centered()


func _dispatch_reform(item: Dictionary) -> void:
	if _pending:
		return
	var reform_id := str(item.get("id", ""))
	if reform_id.is_empty():
		return
	var args := {"reform_id": reform_id}
	var expected_government: Variant = item.get("expected_government")
	if expected_government != null and not str(expected_government).is_empty():
		args["expected_government"] = str(expected_government)
	var expected_current: Variant = item.get("expected_current")
	if expected_current != null and not str(expected_current).is_empty():
		args["expected_current"] = str(expected_current)
	var expected_cost: Variant = item.get("expected_cost_milli")
	if expected_cost != null:
		args["expected_cost_milli"] = int(expected_cost)
	_pending = true
	_present(_data)
	var epoch := int(GameSession.session.get_ui_read_version().epoch)
	await GameSession.dispatch_command("enact_government_reform", args)
	if epoch != int(GameSession.session.get_ui_read_version().epoch):
		_pending = false
		return
	_pending = false
	if UiRuntime.is_window_shown(_window):
		_refresh({})


func _track_dialog(dialog: Window) -> void:
	_dialog = dialog
	dialog.visibility_changed.connect(func() -> void:
		if _dialog == dialog and not dialog.visible:
			_dialog = null)
	dialog.tree_exited.connect(func() -> void:
		if _dialog == dialog:
			_dialog = null)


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


static func _list(value: Variant) -> Array:
	return value if value is Array else []


static func _join_lines(lines: Array) -> String:
	var parts: Array[String] = []
	for line: Variant in lines:
		var text := str(line) if line != null else ""
		if not text.strip_edges().is_empty():
			parts.append(text)
	return "\n".join(parts)


static func _points(milli: int) -> String:
	var negative := milli < 0
	var value: int = -milli if negative else milli
	var whole := value / 1000
	var fraction := value % 1000
	if fraction == 0:
		return ("-" if negative else "") + str(whole)
	var digits := "%03d" % fraction
	while digits.ends_with("0"):
		digits = digits.substr(0, digits.length() - 1)
	return ("-" if negative else "") + str(whole) + "." + digits


func _t(key: String) -> String:
	return tr(key)


static func _loc(key: String, fallback: String) -> String:
	var text := GameSession.assets.localisation_source(key)
	return text if not text.is_empty() else fallback
