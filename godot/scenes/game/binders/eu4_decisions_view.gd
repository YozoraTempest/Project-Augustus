# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested

const Layout := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")
const WINDOW := "countrydecisionsview"
const NORMAL := "countrydecisionsview_decision_entry"
const MAJOR := "countrydecisionsview_major_decision_entry"
const PRUNED := ["policies_window", "new_policy_window", "decision_checkbox"]
const DIRTY := (
	AugustusSession.DIRTY_SCRIPT | AugustusSession.DIRTY_MODIFIERS | AugustusSession.DIRTY_TREASURY |
	AugustusSession.DIRTY_MONARCH_PWR | AugustusSession.DIRTY_PROVINCE_ECO |
	AugustusSession.DIRTY_DIPLOMACY | AugustusSession.DIRTY_MAP_CONTROL
)

var _runtime := UiRuntime.new()
var _original := false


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
			UiSpec.list("decisions_listbox", {"min_size": Vector2(440, 300)}),
			UiSpec.button("close_button", {"text": tr("AUG_SCRIPT_CLOSE")}),
		])], {"decision_row": UiSpec.button("select_button")}))
		size = _runtime.view.get_control("fallback").get_combined_minimum_size()
	_runtime.view.bind_button("close_button", close_requested.emit)
	_runtime.watch_refresh(self, self, _matches, _refresh)


func _mount(source: Dictionary, directory: String, origin: Vector2) -> void:
	var document := source.duplicate()
	document.templates = {}
	for key: String in [WINDOW, NORMAL, MAJOR]:
		var spec: Dictionary = source.templates[key].duplicate(true)
		spec.children = spec.children.filter(func(child: Dictionary) -> bool: return child.name not in PRUNED)
		document.templates[key] = spec
	var window: Dictionary = document.templates[WINDOW]
	Layout.shift(window, -origin)
	document.roots = UiBuilder.direct_markers(source.roots).values() + [window]
	document.coordinate_space = "baseline_1080"
	# One pooled slot can host either authored row, including its own origin.
	var mode: Dictionary = document.templates[NORMAL].layout.mode.duplicate()
	mode.position = null
	document.templates.decision_row = UiSpec.slot_anchor("decision_row", {"mode": mode})
	GameSession.ui_font_cache.use_directory(directory)
	_runtime.open_spec(document, GameSession.ui_font_cache)
	_runtime.show_window(WINDOW)
	var art := _runtime.view.get_control("domesticpanel_bg") as TextureRect
	if art == null or art.texture == null:
		return
	_original = true
	_runtime.register_dynamic_overlay(_runtime.focus, WINDOW, func() -> Dictionary: return {"country": GameSession.get_player_country()})
	art.mouse_filter = Control.MOUSE_FILTER_STOP
	art.resized.connect(_fit.bind(art))
	_fit(art)


func _fit(art: Control) -> void:
	size = art.position + _runtime.focus.position + art.size


func motion_definition() -> Control:
	return _runtime.focus if _original else null


func _matches(change: Dictionary) -> bool:
	return change.reset or (change.domains & DIRTY) != 0


func _refresh(_change: Dictionary) -> void:
	var model := GameSession.session.get_country_decisions(GameSession.get_player_country())
	_runtime.view.bind_keyed_list("decisions_listbox", "decision_row", model.get("decisions", []), "id", _bind_row)
	var lines := PackedStringArray()
	for modifier: Dictionary in model.get("modifiers", []):
		var until: String = modifier.expires_on if modifier.expires_on else tr("AUG_PERMANENT")
		lines.append("%s – %s" % [until, modifier.summary])
	var title := _runtime.view.get_control("window_title")
	GameSession.ui_tooltip_manager.set_text_tooltip(title, "\n".join(lines))


func _bind_row(slot: Control, item: Dictionary, fresh: bool) -> void:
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
			# Keep the authored subtree when reset_pooled_row clears transient children.
			UiView.capture_row_defaults(row)
			fresh = true
		slot.custom_minimum_size = row.get_rect().end
	var view: UiView = row.get_meta("decision_view") if row.has_meta("decision_view") else null
	if view == null:
		view = UiView.new(row, null, _runtime)
		row.set_meta("decision_view", view)
		var button := view.get_control("select_button") as BaseButton
		button.pressed.connect(func() -> void: _enact(slot.get_meta("decision_id")))
	if _original:
		view.set_text("title", item.title)
	else:
		view.set_button_text("select_button", item.title)
	view.set_disabled("select_button", not item.can_enact)
	if fresh:
		view.set_tooltip_ref("select_button", "decision", {"id": item.id})
		if _original:
			view.set_tooltip_ref("info_icon", "decision", {"id": item.id})


func _enact(id: String) -> void:
	GameSession.dispatch_command("enact_decision", {"decision_id": id})
