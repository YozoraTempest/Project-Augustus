# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested
signal policy_picker_visibility_changed(shown: bool)

const UiValue := preload("res://ui/runtime/ui_value.gd")
const Layout := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")
const StockDialog := preload("res://scenes/save/stock_dialog.gd")
const WINDOW := "countrydecisionsview"
const NORMAL := "countrydecisionsview_decision_entry"
const MAJOR := "countrydecisionsview_major_decision_entry"
const ACTIVE := "countrydecisionsview_activepolicy"
const EMPTY := "countrydecisionsview_possiblepolicy"
const PICK := "countrydecisionsview_pickpolicy"
const MOD_ROW := "countrydecisionsview_policymodifier_row"
const MOD := "countrydecisionsview_policymodifier"
const POLICY_SLOTS := {"adm": "adminstrative_policies", "dip": "diplomacy_policies", "mil": "military_policies"}
const DIRTY := (
	AugustusSession.DIRTY_SCRIPT | AugustusSession.DIRTY_MODIFIERS | AugustusSession.DIRTY_TREASURY |
	AugustusSession.DIRTY_MONARCH_PWR | AugustusSession.DIRTY_PROVINCE_ECO |
	AugustusSession.DIRTY_DIPLOMACY | AugustusSession.DIRTY_MAP_CONTROL
)

var _runtime := UiRuntime.new()
var _original := false
var _picker: Control
var _picker_art: Control
var _policies: Control
var _policy_data := {}
var _policy_pending := false
var _decision_pending := false


func setup(directory: String, origin: Vector2) -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_runtime)
	if not directory.is_empty():
		var loaded := GameSession.assets.load_ui_document(directory, "interface/countrydecisionsview.gui")
		if loaded.ok and loaded.document.templates.has_all([WINDOW, NORMAL, MAJOR]):
			_mount(loaded.document, directory, origin)
	if not _original:
		_runtime.open_spec(UiSpec.document("decisions", [UiSpec.panel("fallback", {"gap": 6}, [
			UiSpec.text("window_title", {"text": tr("AUG_DECISIONS")}),
			UiSpec.button("open_policies"),
			UiSpec.list("decisions_listbox", {"min_size": Vector2(440, 300)}),
			UiSpec.button("close_button", {"text": tr("AUG_SCRIPT_CLOSE")}),
		]), UiSpec.panel("fallback_policies", {"gap": 6}, [
			UiSpec.text("policy_title"),
			UiSpec.list("policy_list", {"min_size": Vector2(440, 300)}),
			UiSpec.button("back", {"text": tr("AUG_SCRIPT_CLOSE")}),
		])], {"decision_row": UiSpec.button("select_button"), "fallback_policy": UiSpec.button("select")}))
		_picker = _runtime.view.get_control("fallback_policies")
		_picker.hide()
		_runtime.view.bind_button("open_policies", _open_policies)
		_runtime.view.bind_button("back", close_policy_picker)
		size = _runtime.view.get_control("fallback").get_combined_minimum_size()
	_runtime.view.bind_button("close_button", close_requested.emit)
	_runtime.watch_refresh(self, self, _matches, _refresh)


func _mount(source: Dictionary, directory: String, origin: Vector2) -> void:
	var document := source.duplicate()
	document.templates = source.templates.duplicate(true)
	var window: Dictionary = document.templates[WINDOW]
	Layout.shift(window, -origin)
	document.roots = UiBuilder.direct_markers(source.roots).values() + [window]
	document.coordinate_space = "baseline_1080"
	# The list places either row template; their children keep their declared offsets.
	document.templates.decision_row = UiSpec.slot_anchor("decision_row")
	document.templates.policy_slot = UiSpec.slot_anchor("policy_slot")
	if document.templates.has(MOD_ROW):
		UiRuntime.park_at_slot(document.templates[MOD_ROW])
	GameSession.ui_font_cache.use_directory(directory)
	_runtime.open_spec(document, GameSession.ui_font_cache)
	_runtime.show_window(WINDOW)
	var art := _runtime.view.get_control("domesticpanel_bg") as TextureRect
	if art == null or art.texture == null:
		return
	_original = true
	_policies = _runtime.view.get_control("policies_window")
	if _policies != null:
		for kind: String in POLICY_SLOTS:
			for suffix in ["_capacity", "_cost"]:
				UiBuilder.fit_centered_number(_runtime.view.get_control_in(_policies, kind + suffix) as RichTextLabel)
	_picker = _runtime.view.get_control("new_policy_window")
	if _picker != null:
		_mount_picker(art)
	_runtime.register_dynamic_overlay(_runtime.focus, WINDOW, func() -> Dictionary: return {"country": GameSession.get_player_country()})
	art.mouse_filter = Control.MOUSE_FILTER_STOP
	art.resized.connect(_fit.bind(art))
	_fit(art)


func _mount_picker(art: Control) -> void:
	_picker.hide()
	_picker.visibility_changed.connect(func() -> void:
		for slot in ["domesticpanel_bg", "close_button", "window_title", "policies_window", "decisions_window"]:
			_runtime.view.set_visible(slot, not _picker.visible)
		_fit(art)
		policy_picker_visibility_changed.emit(_picker.is_visible_in_tree()))
	_picker_art = _runtime.view.get_control_in(_picker, "bg")
	if _picker_art != null:
		_picker_art.mouse_filter = Control.MOUSE_FILTER_STOP
		_picker_art.mouse_force_pass_scroll_events = false
		_picker_art.resized.connect(_fit.bind(art))
	var back := _runtime.view.get_control_in(_picker, "back") as BaseButton
	if back == null:
		return
	_runtime.view.bind_button_in_any(_picker, ["back"], close_policy_picker)
	var declaration: Dictionary = back.get_meta("ui_declared_layout", {})
	var extra := UiBuilder._extension_text(declaration.get("extensions", []), "extra_shortcut")
	var keys: Array[InputEvent] = []
	for shortcut: String in [back.get_meta("eu4_shortcut", ""), extra]:
		var key := OS.find_keycode_from_string(shortcut)
		if key != KEY_NONE:
			var input := InputEventKey.new()
			input.keycode = key
			keys.append(input)
	if not keys.is_empty():
		back.shortcut = Shortcut.new()
		back.shortcut.events = keys


func _fit(art: Control) -> void:
	var extent := art.position + art.size
	if _picker_art != null and _picker.is_visible_in_tree():
		extent = _picker.position + _picker_art.position + _picker_art.size
	size = _runtime.focus.position + extent


func motion_definition() -> Control:
	return _runtime.focus if _original else null


func _matches(change: Dictionary) -> bool:
	return change.reset or (change.domains & DIRTY) != 0


func _refresh(_change: Dictionary) -> void:
	var model := GameSession.session.get_country_decisions(GameSession.get_player_country())
	_runtime.view.bind_keyed_list("decisions_listbox", "decision_row", model.get("decisions", []), "id", _bind_row)
	_policy_data = model.get("policy", {})
	if _original and _policies != null:
		_bind_policies()
	elif not _original:
		_runtime.view.set_button_text("open_policies", _policy_data.get("add_policy", ""))
		_runtime.view.set_text("policy_title", _policy_data.get("add_policy", ""))
	if _picker != null and _picker.visible:
		_bind_picker()
	var lines := PackedStringArray()
	for modifier: Dictionary in model.get("modifiers", []):
		var until: String = modifier.expires_on if modifier.expires_on else tr("AUG_PERMANENT")
		lines.append("%s – %s" % [until, modifier.summary])
	var title := _runtime.view.get_control("window_title")
	GameSession.ui_tooltip_manager.set_text_tooltip(title, "\n".join(lines))


func _bind_row(slot: Control, item: Dictionary, _fresh: bool) -> void:
	slot.set_meta("decision_id", item.id)
	var row := slot
	if _original:
		var template := MAJOR if item.major else NORMAL
		row = slot.get_child(0) as Control if slot.get_child_count() else null
		if row != null and row.get_meta("eu4_name") != template:
			slot.remove_child(row)
			row.free()
			row = null
		if row == null:
			row = _runtime.instance_template(template, slot)
			if row == null:
				return
			var overhang := Vector2.ZERO
			for child: Control in row.get_children():
				overhang = overhang.max(-child.position)
			var list := _runtime.view.get_control("decisions_listbox") as ScrollContainer
			var border := list.get_theme_stylebox("panel").get_offset()
			# The list replaces the prototype origin. Only overhang outside Godot's clip needs room.
			row.position = (overhang - border).max(Vector2.ZERO)
			# Keep the authored subtree when reset_pooled_row clears transient children.
			UiView.capture_row_defaults(row)
		slot.custom_minimum_size = row.size
	var view := _row_view(row)
	var button := view.get_control("select_button") as BaseButton
	if button == null:
		return
	if not row.has_meta("decision_bound"):
		row.set_meta("decision_bound", true)
		button.pressed.connect(func() -> void: _enact(slot.get_meta("decision_id")))
	button.disabled = not item.can_enact
	if _original:
		view.set_text("title", item.title)
		var banner := view.get_control("decisions_banner")
		if banner != null:
			banner.modulate = item.banner_color
		# The stock execute sprite has one frame, so its disabled state needs a tint.
		button.self_modulate = Color(0.65, 0.65, 0.65) if button.disabled else Color.WHITE
		var icon := view.get_control("decision_icon") as TextureRect
		if icon != null:
			icon.texture = GameSession.ui_font_cache.inline_icon("GFX_" + str(item.id))
			icon.visible = icon.texture != null
			if icon.visible:
				view.set_tooltip_ref("decision_icon", "decision", {"id": item.id})
		view.set_tooltip_ref("info_icon", "decision", {"id": item.id})
		# The checkbox belongs to the decision alert system, not enactment.
		view.set_visible("decision_checkbox", false)
	else:
		view.set_button_text("select_button", item.title)
	view.set_tooltip_ref("select_button", "decision", {"id": item.id})


func _enact(id: String) -> void:
	if _decision_pending:
		return
	_decision_pending = true
	await GameSession.dispatch_command("enact_decision", {"decision_id": id})
	_decision_pending = false


func _row_view(row: Control) -> UiView:
	if not row.has_meta("decisions_row_view"):
		row.set_meta("decisions_row_view", UiView.new(row, null, _runtime))
	return row.get_meta("decisions_row_view")


func _bind_policies() -> void:
	var view := _runtime.view
	var modifier_rows: Array = []
	for kind: String in POLICY_SLOTS:
		var category: Dictionary = _policy_data.get("kinds", {}).get(kind, {})
		var limit: Variant = category.get("limit")
		var monthly: Variant = category.get("monthly")
		var free_count := int(category.get("free", 0))
		var used := int(category.get("used", 0))
		var free_remaining := maxi(free_count - used, 0)
		var capacity_text := UiValue.compare(str(limit), free_remaining) if limit != null else "—"
		var cost_text := UiValue.styled(str(-monthly), "limit", monthly) if monthly != null else "—"
		view.set_text_in_any(_policies, [kind + "_capacity"], capacity_text)
		view.set_text_in_any(_policies, [kind + "_cost"], cost_text)
		var slots: Array = []
		for item: Dictionary in category.get("entries", []):
			if item.active:
				slots.append(item)
				if not item.modifiers.is_empty():
					modifier_rows.append(item)
		# 加号标记本系尚未消耗的免费位，与是否已经解锁政策无关。
		for i in range(used, int(limit)) if limit != null else []:
			slots.append({"id": "empty_" + str(i), "active": false, "free": i < free_count})
		var name: String = POLICY_SLOTS[kind]
		var box := view.get_control(name) as BoxContainer
		if box == null:
			continue
		view.bind_keyed_list(name, "policy_slot", slots, "id", _bind_policy_slot)
		if not box.sort_children.is_connected(UiListController.fit_template_overlap.bind(box, null)):
			box.sort_children.connect(UiListController.fit_template_overlap.bind(box, null))
	view.bind_keyed_list("modifiers_description_list", MOD_ROW, modifier_rows, "id", _bind_modifiers)


func _bind_policy_slot(slot: Control, item: Dictionary, _fresh: bool) -> void:
	var template := ACTIVE if item.active else EMPTY
	var row := slot.get_child(0) as Control if slot.get_child_count() else null
	if row != null and row.get_meta("eu4_name") != template:
		UiListController.retire_rows([row], true)
		row = null
	if row == null:
		row = _runtime.instance_template(template, slot)
		if row == null:
			return
		UiView.capture_row_defaults(row)
		var view := _row_view(row)
		if item.active:
			var activate := func() -> void: _confirm_policy(slot.get_meta("policy_item"))
			(view.get_control("button1") as BaseButton).pressed.connect(activate)
			(view.get_control("button2") as BaseButton).pressed.connect(activate)
		else:
			(view.get_control("button") as BaseButton).pressed.connect(_open_policies)
	slot.custom_minimum_size = row.size
	slot.set_meta("policy_item", item)
	var names := ["button1", "button2"] if item.active else ["button"]
	var view := _row_view(row)
	for i in names.size():
		var button := view.get_control(names[i]) as BaseButton
		if button == null:
			continue
		var tip: String = item.tooltip if item.active else _policy_data.add_policy
		if not item.active:
			_set_policy_art(button, "GFX_policy_icon_frame_free" if item.free else "GFX_policy_icon_frame_empty")
			if item.free:
				tip += "\n" + GameSession.assets.localise_eu4("FREE_POLICY_EXPLANATION")
		elif i < item.idea_icons.size():
			_set_policy_art(button, item.idea_icons[i])
		button.disabled = item.active and not item.can_submit
		GameSession.ui_tooltip_manager.set_text_tooltip(button, tip)


func _set_policy_art(button: BaseButton, sprite: String) -> void:
	if button.get_meta("policy_sprite", "") == sprite:
		return
	var texture := GameSession.ui_font_cache.texture_for(sprite)
	if texture == null:
		return
	for state: String in ["normal", "hover", "pressed", "disabled"]:
		var original := button.get_theme_stylebox(state) as StyleBoxTexture
		if original != null:
			var art := original.duplicate() as StyleBoxTexture
			art.texture = texture
			button.add_theme_stylebox_override(state, art)
	button.set_meta("policy_sprite", sprite)


func _bind_modifiers(row: Control, item: Dictionary, _fresh: bool) -> void:
	_runtime.view.bind_keyed_list("list", MOD, item.modifiers, "id", _bind_modifier, row)


func _bind_modifier(row: Control, item: Dictionary, _fresh: bool) -> void:
	var view := _row_view(row)
	view.set_text("modifier_value", item.value)
	GameSession.ui_tooltip_manager.set_text_tooltip(view.get_control("modifier_icon"), item.text)


func _open_policies() -> void:
	if _picker == null or _policy_data.is_empty():
		return
	_bind_picker()
	UiRuntime.set_window_shown(_picker, true)


func close_policy_picker() -> bool:
	if not UiRuntime.is_window_shown(_picker):
		return false
	UiRuntime.set_window_shown(_picker, false)
	return true


func _bind_picker() -> void:
	var total := 0
	var all: Array = []
	for kind: String in POLICY_SLOTS:
		var category: Dictionary = _policy_data.get("kinds", {}).get(kind, {})
		var entries: Array = category.get("entries", [])
		var items := entries.filter(func(item: Dictionary) -> bool: return not item.active)
		total += items.size()
		if _original:
			_runtime.view.set_text_in_any(_picker, [kind + "_count"], category.get("slot_count", "—"))
			_runtime.view.bind_keyed_list(kind + "_list", PICK, items, "id", _bind_policy_choice, _picker)
		else:
			all.append_array(entries)
	if _original:
		_runtime.view.set_text_in_any(_picker, ["no_policy_explanation"], _policy_data.get("no_options", "") if total == 0 else "")
	else:
		_runtime.view.bind_keyed_list("policy_list", "fallback_policy", all, "id", _bind_policy_choice, _picker)


func _bind_policy_choice(row: Control, item: Dictionary, _fresh: bool) -> void:
	var view := _row_view(row)
	var button := view.get_control("select") as BaseButton
	row.set_meta("policy_item", item)
	if not row.has_meta("policy_bound"):
		button.pressed.connect(func() -> void: _confirm_policy(row.get_meta("policy_item")))
		row.set_meta("policy_bound", true)
	if _original:
		view.set_text("title", item.title)
		view.set_text("effect", item.effects)
		var icon := view.get_control("policy_icon") as TextureRect
		if icon != null and not item.idea_icons.is_empty():
			var texture := GameSession.ui_font_cache.texture_for(item.idea_icons[0])
			if texture != null:
				icon.texture = texture
	else:
		view.set_button_text("select", item.title)
	button.disabled = not item.can_submit
	GameSession.ui_tooltip_manager.set_text_tooltip(button, item.tooltip)


func _confirm_policy(item: Dictionary) -> void:
	if not item.can_submit or _policy_pending:
		return
	var confirm := _apply_policy.bind(item)
	if StockDialog.open(self, item.confirm_title, item.confirm_body, confirm) != null:
		return
	var dialog := ConfirmationDialog.new()
	dialog.title = item.confirm_title
	dialog.dialog_text = item.title
	add_child(dialog)
	dialog.confirmed.connect(confirm)
	dialog.confirmed.connect(dialog.queue_free)
	dialog.canceled.connect(dialog.queue_free)
	dialog.popup_centered()


func _apply_policy(item: Dictionary) -> void:
	if _policy_pending:
		return
	_policy_pending = true
	var result := await GameSession.dispatch_command("set_policy", {
		"policy_id": item.id, "active": not item.active, "expected": item.expected,
	})
	_policy_pending = false
	if result.ok:
		close_policy_picker()
