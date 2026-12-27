# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested

const GUI := "interface/countrydiplomacyview.gui"
const CONFIRM_GUI := "interface/eu3dialog.gui"
const CONFIRM_SHEET := "DefaultConfirm"
const SHEET := "DeclareWarDialog"
const DOCK_REFERENCE := "CallAllyDialog"
const DIPLOMACY := "countrydiplomacyview"
const Layout := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")
const StockDialog := preload("res://scenes/save/stock_dialog.gd")
const GOAL := SHEET + "_wargoalentry"
const FRIEND := SHEET + "_allyentry"
const ENEMY := SHEET + "_enemyentry"
const GOAL_KEYS := {"cb_claim_throne": "cb_claim_throne", "cb_restore_personal_union": "cb_restore_personal_union","no_cb": "nocasusbelli", "conquest": "cb_conquest",
	"reconquest": "cb_core", "coalition": "cb_super_badboy", "insult": "cb_insult"}
const OMIT := ["colonial_war_button", "colonial_war_text", "chance_string", "incomplete_enemy_forces_info_icon"]

class ConfirmationRuntime extends UiRuntime:
	var shortcuts: Dictionary

	func _input(event: InputEvent) -> void:
		if not event is InputEventKey:
			return
		var button: BaseButton = shortcuts.get(event.keycode)
		# 在 GUI 层处理默认接受键之前拦截，让取消按钮保有焦点。
		if button != null or event.is_action("ui_accept"):
			get_viewport().set_input_as_handled()
		if button != null and event.pressed and not event.echo:
			button.pressed.emit()

var available := false
var _runtime: UiRuntime
var _view: UiView
var _flags: UiFlagCache
var _directory := ""
var _document: Dictionary
var _host_header: TextureRect
var _host_backing: TextureRect
var _slot: Control
var _seam: Layout.ArtHit
var _confirm_spec: Dictionary
var _list_insets: Dictionary[String, float] = {}
var _backend: AugustusSession
var _tag := ""
var _goal := ""
var _province := 0
var _reign := ""
var _seat_epoch := -1
var _calls := PackedStringArray()
var _data := {}
var _pending := false
var _epoch := 0
var _confirmation: Window
var _confirm_runtime: ConfirmationRuntime


func setup(directory: String, _host_origin := Vector2.ZERO, host_header: TextureRect = null, host_backing: TextureRect = null) -> void:
	var loaded := GameSession.assets.load_ui_document(directory, GUI)
	if not loaded.ok or not loaded.document.templates.has_all([SHEET, DIPLOMACY, GOAL, FRIEND, ENEMY]):
		return
	_directory = directory
	_flags = UiFlagCache.new(GameSession.assets)
	_document = loaded.document
	_host_header = host_header
	_host_backing = host_backing
	_runtime = UiRuntime.new()
	add_child(_runtime)
	_mount_sheet()
	if available and not _setup_confirmation(directory):
		_setup_fallback_confirmation()
	get_viewport().size_changed.connect(_layout_sheet)
	GameSession.world_committed.connect(func(change: Dictionary) -> void:
		if not visible or _tag.is_empty():
			return
		if _seat_epoch != int(_backend.get_ui_read_version().epoch):
			dismiss()
			close_requested.emit()
			return
		if (_pending and _goal == "take_mandate" and _confirmation.visible
				and _data.order.frame != _backend.get_world_revision()):
			_cancel_confirmation()
		elif not _pending and (change.reset or change.domains != 0 or change.date_changed or _goal == "take_mandate"):
			_refresh())


func _setup_confirmation(directory: String) -> bool:
	var loaded := GameSession.assets.load_ui_document(directory, CONFIRM_GUI)
	if not loaded.ok or not loaded.document.templates.has(CONFIRM_SHEET):
		return false
	var document: Dictionary = loaded.document.duplicate()
	var frame: Dictionary = document.templates[CONFIRM_SHEET]
	_confirm_spec = frame
	document.roots = [frame]
	document.templates = {}
	document.coordinate_space = "baseline_1080"
	_confirmation = Window.new()
	_confirmation.name = CONFIRM_SHEET
	_confirmation.hide()
	_confirmation.transient = true
	_confirmation.exclusive = true
	_confirmation.unresizable = true
	_confirmation.borderless = true
	_confirmation.transparent = true
	_confirmation.transparent_bg = true
	add_child(_confirmation)
	_confirm_runtime = ConfirmationRuntime.new()
	_confirmation.add_child(_confirm_runtime)
	_confirm_runtime.open_spec(document, GameSession.ui_font_cache)
	var view := _confirm_runtime.view
	_confirm_runtime.set_anchors_and_offsets_preset(Control.PRESET_TOP_LEFT)
	var description := view.get_control("Description") as RichTextLabel
	var agree := view.get_control("AgreeButton") as Button
	var decline := view.get_control("DeclineButton") as Button
	if description == null or agree == null or decline == null or not view.has_control("Title"):
		_confirmation.free()
		_confirmation = null
		_confirm_runtime = null
		return false
	description.scroll_active = true
	view.bind_button("DeclineButton", _cancel_confirmation)
	view.bind_button("AgreeButton", _accept_confirmation)
	_confirm_runtime.shortcuts = StockDialog.button_shortcuts(frame, agree, decline)
	_confirmation.close_requested.connect(_cancel_confirmation)
	return true


func _setup_fallback_confirmation() -> void:
	var dialog := ConfirmationDialog.new()
	dialog.transient = true
	dialog.exclusive = true
	dialog.dialog_hide_on_ok = false
	dialog.title = GameSession.assets.localise_eu4("CONFIRM_DECLARE_WAR_TITLE")
	dialog.ok_button_text = GameSession.assets.localise_eu4("OK")
	dialog.cancel_button_text = GameSession.assets.localise_eu4("CANCEL")
	dialog.confirmed.connect(_accept_confirmation)
	dialog.canceled.connect(_cancel_confirmation)
	add_child(dialog)
	_confirmation = dialog


func _mount_sheet() -> void:
	var document := _document.duplicate()
	var frame: Dictionary = document.templates[SHEET].duplicate(true)
	frame.children = frame.children.filter(func(spec: Dictionary) -> bool: return spec.name not in OMIT)
	for item: Dictionary in frame.children:
		match item.name:
			"AgreeButton":
				item.style.text = "CONFIRM"
		if item.name.ends_with("_value"):
			item.style.text = ""
	document.roots = [frame]
	document.templates = {GOAL: _row(document.templates[GOAL]),
		FRIEND: _row(document.templates[FRIEND]), ENEMY: _row(document.templates[ENEMY])}
	document.coordinate_space = "baseline_1080"
	_runtime.open_spec(document, GameSession.ui_font_cache)
	_view = _runtime.view
	var background := _view.get_control("Background") as TextureRect
	if background == null or background.texture == null:
		return
	_runtime.set_anchors_and_offsets_preset(Control.PRESET_TOP_LEFT)
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	background.set_script(Layout.ArtHit)
	background.mouse_filter = Control.MOUSE_FILTER_STOP
	_seam = Layout.ArtHit.new()
	_seam.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	_seam.stretch_mode = TextureRect.STRETCH_SCALE
	_seam.mouse_filter = Control.MOUSE_FILTER_STOP
	var panel := background.get_parent()
	panel.add_child(_seam)
	panel.move_child(_seam, background.get_index())
	var description := _view.get_control("Description") as RichTextLabel
	description.scroll_active = true
	description.mouse_filter = Control.MOUSE_FILTER_PASS
	for name: String in ["allies", "enemies", "war_goals"]:
		_view.get_control(name).clip_contents = true
	_view.bind_button("AgreeButton", _confirm)
	_view.bind_button("DeclineButton", close_requested.emit)
	_view.bind_button("no_wargoal_banner", _choose.bind("no_cb", 0))
	for shield: String in ["LeftShield", "RightShield"]:
		var icon := _view.get_control(shield) as TextureRect
		icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		icon.mouse_filter = Control.MOUSE_FILTER_PASS
	available = true
	_layout_sheet()


func _layout_sheet() -> void:
	if not available:
		return
	var resolution := get_viewport_rect().size
	_runtime.set_layout_resolution(resolution)
	var root := _view.get_control(SHEET)
	var background := _view.get_control("Background") as TextureRect
	if _host_header != null:
		if _slot == null:
			_slot = Control.new()
			_slot.mouse_filter = MOUSE_FILTER_IGNORE
			var reference: Dictionary = _document.templates.get(DOCK_REFERENCE, {})
			var backing := Layout.shown(_child(_document.templates[SHEET], "Background"))
			Layout.dock_sheet(_slot, _host_header, reference, backing, false)
			tree_exiting.connect(_slot.queue_free, CONNECT_ONE_SHOT)
			_runtime.place_template(root, _slot, _runtime)
		_layout_seam(root, background)
	size = get_global_transform().affine_inverse() * (background.get_global_transform() * background.size)
	for side: String in ["allies", "enemies"]:
		var list := _view.get_control(side) as ScrollContainer
		var row: Dictionary = _document.templates[FRIEND if side == "allies" else ENEMY]
		var flag_x := Layout.shown(_child(row, "country_flag")).x
		# 左侧扩展裁剪范围，让负坐标的旗帜可见；列表右缘与外置滚动条保持原位。
		var change: float = flag_x - _list_insets.get(side, 0.0)
		list.position.x += change
		list.size.x -= change
		_list_insets[side] = flag_x


func _layout_seam(panel: Control, art: Layout.ArtHit) -> void:
	if _host_backing == null or _host_backing.texture == null:
		_seam.hide()
		return
	var to_panel := panel.get_global_transform().affine_inverse()
	var source := (to_panel * _host_backing.get_global_transform()) * Rect2(Vector2.ZERO, _host_backing.size)
	var header_end := to_panel * (_host_header.get_global_transform() * _host_header.size)
	var start := maxf(header_end.y, source.position.y)
	var image := art.art_image()
	var ratio := art.size.y / image.get_height()
	var title := _view.get_control("Title")
	var limit := clampi(ceili((title.position.y - art.position.y) / ratio), 0, image.get_height())
	var row := clampi(floori((start - art.position.y) / ratio), 0, limit)
	var center := floori(image.get_width() * 0.5)
	# 只补页眉和宣战标题之间、底图尚未遮满的接缝。
	while row < limit and image.get_pixel(center, row).a < 1.0:
		row += 1
	var end := minf(art.position.y + row * ratio, source.end.y)
	_seam.visible = end > start
	if not _seam.visible:
		return
	var scale_y := _host_backing.texture.get_height() / source.size.y
	var slice := AtlasTexture.new()
	slice.atlas = _host_backing.texture
	slice.region = Rect2(0, (start - source.position.y) * scale_y, slice.atlas.get_width(), (end - start) * scale_y)
	slice.filter_clip = true
	_seam.texture = slice
	_seam.position = Vector2(source.position.x, start)
	_seam.size = Vector2(source.size.x, end - start)


static func _child(parent: Dictionary, wanted: String) -> Dictionary:
	for item: Dictionary in parent.children:
		if item.name == wanted:
			return item
	return {}


func open_for_country(backend: AugustusSession, tag: String) -> String:
	if not available:
		return GameSession.assets.localise_eu4("FE_NO_COUNTRY_SELECTED")
	_backend = backend
	_tag = tag
	_goal = ""
	_province = 0
	_reign = ""
	_seat_epoch = int(backend.get_ui_read_version().epoch)
	_calls.clear()
	_data.clear()
	_pending = false
	_epoch += 1
	_refresh()
	if not _data.get("ok", false):
		var reason := str(_data.get("message", ""))
		dismiss()
		return reason
	return ""


func dismiss() -> void:
	_epoch += 1
	_tag = ""
	if _confirmation != null:
		_confirmation.hide()
	hide()


func _refresh() -> void:
	var next: Dictionary = _backend.get_declaration_preview(_tag, _goal, _province, _calls, _reign)
	if next == _data:
		return
	_data = next
	_present()


func _present() -> void:
	_view.set_disabled("AgreeButton", _pending or not _data.ok)
	_view.set_text("Title", _loc("WARTITLE"))
	if not _data.ok:
		if _goal == "take_mandate":
			_view.set_text("aggressive_expansion_desc", "—")
			_tooltip("aggressive_expansion_icon", "")
			for side: String in ["enemies", "allies"]:
				for kind: String in ["infantry", "cavalry", "artillery", "total_amount"]:
					_view.set_text("%s_%s_value" % [side, kind], "—")
					_tooltip("%s_%s_icon" % [side, kind], "")
		_view.set_text("Description", _data.message)
		_tooltip("AgreeButton", _data.message)
		return
	_goal = _data.selected.kind
	_province = int(_data.selected.get("province", 0))
	_reign = str(_data.selected.get("reign", ""))
	_tooltip("AgreeButton", "")
	_render()


func _render() -> void:
	_set_shield("LeftShield", _data.attacker, _data.attacker_name)
	_set_shield("RightShield", _data.defender, _data.defender_name)
	var ae := _expansion_text(_data)
	_view.set_text("aggressive_expansion_desc", ae)
	_tooltip("aggressive_expansion_icon", ae)
	var label: String = GOAL_KEYS.get(_goal, _goal)
	var name_text: String = _data.selected.title if _goal == "take_mandate" else _loc(label)
	var detail: String = _data.selected.description if _goal == "take_mandate" else _loc(label + "_desc")
	var description := "%s: %s\n%s" % [_loc("CASUS_BELLI"), GameSession.assets.colorize_text(name_text, "highlight"), detail]
	if not _data.stability_reasons.is_empty() or _data.stability_delta != 0:
		description += "\n\n%s\n%s" % [GameSession.assets.colorize_text(_loc("STABILITY_EFFECTS"), "highlight"), _stability_text(_data)]
	description += "\n\n" + _exhaustion_text(_data)
	for row: Dictionary in _data.enemies:
		if row.subject:
			description += "\n" + _loc("CW_WARNSUBJECTS").replace("$ENEMY$", _data.defender_name).replace("$COUNTRY$", row.name)
	_view.set_text("Description", description)
	_view.set_sprite_frame("no_wargoal_banner", 2 if _goal == "no_cb" else 1)
	var box := _clear_list("war_goals")
	for item: Dictionary in _data.goals:
		if item.kind == "no_cb":
			continue
		var row := _runtime.instance_template(GOAL, box)
		row.custom_minimum_size.y = row.size.y
		var text: String = item.title if item.kind == "take_mandate" else _loc(GOAL_KEYS.get(item.kind, item.kind))
		var province := int(item.get("province", 0))
		var reign := str(item.get("reign", ""))
		if item.has("province_name"):
			text += " · " + str(item.province_name)
		var title := _view.get_control_in(row, "name") as RichTextLabel
		UiRichText.set_source(title, text, GameSession.ui_font_cache)
		var button := _view.get_control_in(row, "banner") as Button
		button.toggle_mode = true
		button.set_pressed_no_signal(item.kind == _goal and province == _province and reign == _reign)
		_button_frame(button, 2 if button.button_pressed else 1)
		GameSession.ui_tooltip_manager.set_text_tooltip(button, text, "")
		button.pressed.connect(_choose.bind(item.kind, province, reign))
	for side: String in ["enemies", "allies"]:
		_render_allies(side)
		var forces: Dictionary = _data[side + "_forces"]
		for kind: String in ["infantry", "cavalry", "artillery", "total_amount"]:
			var field := "manpower" if kind == "total_amount" else kind
			var value: Variant = forces.get(field)
			var shown := "—" if value == null else _compact(int(value))
			var tip := _loc("manpower" if field == "manpower" else field.to_upper())
			_view.set_text("%s_%s_value" % [side, kind], shown)
			_tooltip("%s_%s_icon" % [side, kind], tip if value == null else "%s: %d" % [tip, value])


func _render_allies(side: String) -> void:
	var list := _clear_list(side)
	var friendly := side == "allies"
	for item: Dictionary in _data[side]:
		var row := _runtime.instance_template(FRIEND if friendly else ENEMY, list)
		row.custom_minimum_size.y = row.size.y
		var flag := _view.get_control_in(row, "country_flag") as TextureRect
		flag.texture = _flags.get_flag(_directory, item.tag, flag.get_meta("eu4_sprite"))
		Layout.fit_intrinsic_art(flag, flag.texture)
		var title := _view.get_control_in(row, "name") as RichTextLabel
		UiRichText.set_source(title, item.name, GameSession.ui_font_cache)
		var button := _view.get_control_in(row, "call_checkbox") as Button
		var promise := _view.get_control_in(row, "promise_land_checkbox") as Button
		var state := _view.get_control_in(row, "ai_accept") as TextureRect
		var coalition := _view.get_control_in(row, "ai_coalition") as TextureRect
		var cobelligerent: bool = item.co_belligerent
		var forced: bool = item.subject or cobelligerent
		var toggles: bool = friendly and (item.toggle or item.tag in _calls) and not forced
		var checked: bool = forced or (friendly and item.included)
		button.disabled = not toggles
		button.toggle_mode = true
		button.set_pressed_no_signal(checked)
		_button_frame(button, 3 if cobelligerent else (2 if checked else 1))
		if forced or (friendly and not toggles):
			button.material = GameSession.ui_feedback.disabled_material()
		var tip := _loc("CALL_CHECKBOX_DESC")
		if item.has("accepted"):
			tip = _loc("DIPLOMACYACTION_ACCEPT" if item.accepted else "DIPLOMACYACTION_NOACCEPT")
		if forced:
			var key := "FULL_ALLY_CHECKBOX_WILL_AUTOJOIN" if item.subject else "FULL_ALLY_CHECKBOX_WILL_CALL"
			var role := _loc("LEDGER_SUBJECT" if item.subject else "attitude_allied").to_lower()
			tip = _loc("CALL_CHECKBOX_AUTOJOIN") if friendly else _loc(key) \
				.replace("$COUNTRY$", item.name).replace("$SUBJECTORALLY$", role)
		GameSession.ui_tooltip_manager.set_text_tooltip(button, _loc("CALL_CHECKBOX_DESC") if toggles else tip, "")
		if toggles:
			button.pressed.connect(_toggle_ally.bind(item.tag))
		# 防守列表中此槽和响应图重合；进攻方只有邀约，许地未实装。
		promise.visible = friendly and not forced
		promise.disabled = true
		promise.material = GameSession.ui_feedback.disabled_material()
		if coalition != null:
			coalition.hide()
		GameSession.ui_tooltip_manager.set_text_tooltip(row, tip, "")
		state.visible = not item.subject and item.has("accepted")
		if state.visible:
			state.texture = GameSession.ui_font_cache.inline_icon(str(state.get_meta("eu4_sprite")), 2 if item.accepted else 1)


func _choose(kind: String, province: int, reign := "") -> void:
	if _pending:
		return
	_goal = kind
	_province = province
	_reign = reign
	_refresh()


func _toggle_ally(tag: String) -> void:
	if _pending:
		return
	var index := _calls.find(tag)
	if index < 0:
		_calls.append(tag)
	else:
		_calls.remove_at(index)
	_refresh()


func _confirm() -> void:
	if _pending or not visible or _tag.is_empty() or not _data.get("ok", false):
		return
	_refresh()
	if not _data.ok:
		return
	_pending = true
	_view.set_disabled("AgreeButton", true)
	if _goal == "take_mandate" or _data.stability_delta != 0 \
			or _data.war_exhaustion_milli != 0 or _data.ae_milli != 0 or _data.breaks_truce:
		var heading := _loc("CONFIRM_DECLARE_WAR_DESC_PREPEND")
		if _goal == "take_mandate":
			heading += "\n%s · %s\n" % [_data.selected.title, _data.defender_name]
			for ally: Dictionary in _data.allies:
				if ally.tag in _calls:
					heading += str(ally.name) + " "
			if not _calls.is_empty():
				heading += "\n"
		_show_confirmation(heading
			+ _stability_text(_data) + "\n\n" + _exhaustion_text(_data) + "\n" + _expansion_text(_data))
		return
	_submit()


func _show_confirmation(description: String) -> void:
	if _confirm_runtime == null:
		var dialog := _confirmation as ConfirmationDialog
		var plain := ""
		for segment: Dictionary in GameSession.assets.compile_rich_text(description):
			match segment.kind:
				"plain": plain += segment.text
				"concept": plain += segment.label
		dialog.dialog_text = plain
		dialog.popup_centered()
		dialog.get_cancel_button().grab_focus()
		return
	var view := _confirm_runtime.view
	view.set_text("Title", _loc("CONFIRM_DECLARE_WAR_TITLE"))
	view.set_text("Description", description)
	view.get_control("Description").mouse_filter = Control.MOUSE_FILTER_STOP
	var screen := get_viewport_rect().size
	_confirm_runtime.set_layout_resolution(screen)
	var panel := view.get_control(CONFIRM_SHEET)
	var bounds := Rect2(Vector2.ZERO, panel.size)
	for child: Node in panel.get_children():
		if child is Control and child.visible:
			bounds = bounds.merge(child.get_rect())
	var factor := minf(AppSettings.gui_scale, minf(screen.x / bounds.size.x, screen.y / bounds.size.y))
	_confirm_runtime.scale = Vector2.ONE * factor
	_confirm_runtime.position = -(panel.position + bounds.position) * factor
	var spec := UiBuilder.resolve_node_for_resolution(_confirm_spec, screen)
	var start := Layout.anchor_reference(spec, screen) + (panel.position + bounds.position) * factor
	_confirmation.min_size = Vector2i((bounds.size * factor).ceil())
	_confirmation.popup(Rect2i(Vector2i(start), _confirmation.min_size))
	view.get_control("DeclineButton").grab_focus()


func _cancel_confirmation() -> void:
	if not _pending:
		return
	_confirmation.hide()
	_pending = false
	_refresh()
	_view.set_disabled("AgreeButton", not _data.ok)


func _accept_confirmation() -> void:
	if not _confirmation.visible:
		return
	_confirmation.hide()
	_submit()


func _submit() -> void:
	if _seat_epoch != int(_backend.get_ui_read_version().epoch):
		dismiss()
		close_requested.emit()
		return
	var epoch := _epoch
	var error := await GameSession.declare_war(_data, _calls)
	if epoch != _epoch:
		return
	_pending = false
	if error.is_empty():
		close_requested.emit()
	else:
		_refresh()
		_view.set_disabled("AgreeButton", not _data.ok)
		_view.set_text("Description", error)


func _stability_text(quote: Dictionary) -> String:
	var lines := PackedStringArray()
	var nominal := 0
	for reason: Dictionary in quote.stability_reasons:
		nominal += int(reason.delta)
		lines.append("%s: %s" % [GameSession.assets.colorize_text(str(reason.delta), "negative"), _loc(reason.key)])
	if nominal != int(quote.stability_delta) or lines.is_empty():
		lines.append("%s: %s" % [_loc("stability"), GameSession.assets.colorize_text(str(quote.stability_delta), "negative")])
	return "\n".join(lines)


func _exhaustion_text(quote: Dictionary) -> String:
	return _loc("WAREX_FROM_STABHIT").replace("$VALUE|0R$", GameSession.assets.colorize_text(_milli(quote.war_exhaustion_milli), "negative"))


func _expansion_text(quote: Dictionary) -> String:
	return _loc("AGGRESSIVE_EXPANSION").replace("$VAL$", _milli(-int(quote.ae_milli)))


static func _milli(value: int) -> String:
	return str(float(value) / 1000.0).trim_suffix(".0")


func _clear_list(key: String) -> Container:
	var host := _view.get_control(key).get_node("Items") as Container
	UiListController.retire_rows(host.get_children())
	return host


func _set_shield(slot: String, tag: String, country_name: String) -> void:
	var icon := _view.get_control(slot) as TextureRect
	icon.texture = _flags.get_flag(_directory, tag, str(icon.get_meta("eu4_sprite", "")))
	Layout.fit_intrinsic_art(icon, icon.texture)
	_tooltip(slot, country_name)


static func _row(source: Dictionary) -> Dictionary:
	var spec := source.duplicate(true)
	var is_goal: bool = source.name == GOAL
	var flag_x := 0.0 if is_goal else Layout.shown(_child(spec, "country_flag")).x
	for item: Dictionary in spec.children:
		Layout.shift(item, Vector2(-flag_x, 0))
		match item.name:
			"name":
				item.interaction.pass_through = true
			"country_flag":
				Layout.flag_icon(item)
			"favors_cost":
				item.layout.visible = false
	return spec


static func _button_frame(button: Button, frame: int) -> void:
	var style := StyleBoxTexture.new()
	style.texture = GameSession.ui_font_cache.inline_icon(str(button.get_meta("eu4_sprite")), frame)
	for state: String in ["normal", "hover", "pressed", "disabled", "hover_pressed"]:
		button.add_theme_stylebox_override(state, style)


static func _compact(value: int) -> String:
	return str(value) if value < 1000 else ("%.1fk" % (float(value) / 1000.0) if value < 10000 else "%.0fk" % (float(value) / 1000.0))


func _loc(key: String) -> String:
	return GameSession.assets.localisation_source(key)


func _tooltip(slot: String, source: String) -> void:
	GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control(slot), source, "")
