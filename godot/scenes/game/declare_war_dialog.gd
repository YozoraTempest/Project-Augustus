# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal close_requested

const GUI := "interface/countrydiplomacyview.gui"
const CONFIRM_GUI := "interface/eu3dialog.gui"
const CONFIRM_SHEET := "DefaultConfirm"
const SHEET := "DeclareWarDialog"
const DIPLOMACY := "countrydiplomacyview"
const GOAL := SHEET + "_wargoalentry"
const FRIEND := SHEET + "_allyentry"
const ENEMY := SHEET + "_enemyentry"
const GOAL_KEYS := {"no_cb": "nocasusbelli", "conquest": "cb_conquest",
	"reconquest": "cb_core", "coalition": "cb_super_badboy", "insult": "cb_insult"}
const OMIT := ["colonial_war_button", "colonial_war_text", "chance_string", "incomplete_enemy_forces_info_icon"]

var available := false
var _runtime: UiRuntime
var _view: UiView
var _flags: UiFlagCache
var _directory := ""
var _document: Dictionary
var _height_band := -1
var _backend: AugustusSession
var _tag := ""
var _goal := ""
var _province := 0
var _calls := PackedStringArray()
var _data := {}
var _pending := false
var _epoch := 0
var _confirmation: Window
var _confirm_runtime: UiRuntime


func setup(directory: String) -> void:
	var loaded := GameSession.assets.load_ui_document(directory, GUI)
	if not loaded.ok or not loaded.document.templates.has_all([SHEET, DIPLOMACY, GOAL, FRIEND, ENEMY]):
		return
	_directory = directory
	_flags = UiFlagCache.new(GameSession.assets)
	_document = loaded.document
	if not _setup_confirmation(directory):
		return
	_runtime = UiRuntime.new()
	add_child(_runtime)
	_layout_sheet()
	get_viewport().size_changed.connect(_layout_sheet)
	GameSession.world_committed.connect(func(change: Dictionary) -> void:
		if visible and not _pending and (change.reset or change.domains != 0 or change.date_changed):
			_refresh())


func _setup_confirmation(directory: String) -> bool:
	var loaded := GameSession.assets.load_ui_document(directory, CONFIRM_GUI)
	if not loaded.ok or not loaded.document.templates.has(CONFIRM_SHEET):
		return false
	var document: Dictionary = loaded.document.duplicate()
	var frame: Dictionary = document.templates[CONFIRM_SHEET].duplicate(true)
	frame.layout.mode.anchor = "UPPER_LEFT"
	frame.layout.mode.position = {"x": 15, "y": 0}
	frame.layout.mode.show_position = frame.layout.mode.position
	frame.layout.mode.hide_position = frame.layout.mode.position
	var background := _child(frame, "Background")
	background.kind = "icon"
	background.layout.mode.size = frame.layout.mode.size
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
	_confirm_runtime = UiRuntime.new()
	_confirmation.add_child(_confirm_runtime)
	_confirm_runtime.open_spec(document, GameSession.ui_font_cache)
	var view := _confirm_runtime.view
	var art := view.get_control("Background") as TextureRect
	var tiled := NinePatchRect.new()
	tiled.texture = art.texture
	tiled.size = art.size
	for side: Side in [SIDE_LEFT, SIDE_RIGHT, SIDE_TOP, SIDE_BOTTOM]:
		tiled.set_patch_margin(side, 32)
	tiled.axis_stretch_horizontal = NinePatchRect.AXIS_STRETCH_MODE_TILE
	tiled.axis_stretch_vertical = NinePatchRect.AXIS_STRETCH_MODE_TILE
	tiled.mouse_filter = Control.MOUSE_FILTER_IGNORE
	art.add_child(tiled)
	art.texture = null
	var description := view.get_control("Description") as RichTextLabel
	description.scroll_active = true
	view.bind_button("DeclineButton", _cancel_confirmation)
	view.bind_button("AgreeButton", _accept_confirmation)
	_confirmation.close_requested.connect(_cancel_confirmation)
	_confirmation.window_input.connect(_confirmation_key)
	return true


func _layout_sheet() -> void:
	var resolution := get_viewport_rect().size
	var source: Dictionary = _document.templates[SHEET]
	var band: int = _resolution_rule(_child(source, "Background"), resolution)
	if _height_band == band:
		return
	_height_band = band
	var document := _document.duplicate()
	var frame: Dictionary = document.templates[SHEET].duplicate(true)
	# 底图在子页内向上 15 px；在共同页签坐标系里把它放回外交页的原点。
	frame.layout.mode.position = {"x": 12, "y": 15}
	frame.layout.mode.show_position = frame.layout.mode.position
	frame.layout.mode.hide_position = frame.layout.mode.position
	frame.children = frame.children.filter(func(spec: Dictionary) -> bool: return spec.name not in OMIT)
	var backdrop := _child(frame, "Background")
	# 宣战底图只画下半窗。外交页的上半窗和它共用描边，顺序不可颠倒。
	var chrome: Dictionary = document.templates[DIPLOMACY]
	var header := _child(chrome, "domesticpanel_bg_top").duplicate(true)
	var header_dy := int(backdrop.layout.mode.position.y) - int(header.layout.mode.position.y)
	# 两张底图的金边不在同一纹理列；保留原版页眉和正文各自的 x。
	header.layout.mode.position.y = backdrop.layout.mode.position.y
	frame.children.push_front(header)
	for name: String in ["window_title", "close_button"]:
		var item := _child(chrome, name).duplicate(true)
		if name == "window_title":
			item.layout.mode.position.x = 22
			item.layout.mode.position.y = 77
		else:
			item.layout.mode.position.y += header_dy
		frame.children.append(item)
	for item: Dictionary in frame.children:
		_apply_resolution(item, resolution)
		match item.name:
			"LeftShield", "RightShield":
				item.kind = "icon"
				item.style.sprite = ""
				item.layout.mode.size = {"x": 92, "y": 92}
			"AgreeButton":
				item.style.text = "CONFIRM"
			"no_wargoal_name":
				item.layout.mode.max_size.x = 165
			"allies", "enemies":
				var template: Dictionary = document.templates[FRIEND if item.name == "allies" else ENEMY]
				# 原版列表在左边留出旗帜，在右边留出响应图标和滚动条。
				var flag_x: int = _child(template, "country_flag").layout.mode.position.x
				item.layout.mode.position.x += flag_x
				item.layout.mode.size.x += 14 - flag_x
		if item.name.ends_with("_total_amount_icon"):
			item.style.sprite = "GFX_icon_manpower"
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
	_install_seam_backing(background, _child(chrome, "domesticpanel_bg_bottom").style.sprite)
	var header_art := _view.get_control("domesticpanel_bg_top")
	header_art.mouse_filter = Control.MOUSE_FILTER_STOP
	background.mouse_filter = Control.MOUSE_FILTER_STOP
	var description := _view.get_control("Description") as RichTextLabel
	description.scroll_active = true
	description.mouse_filter = Control.MOUSE_FILTER_PASS
	var goal_list := _view.get_control("war_goals") as ScrollContainer
	goal_list.size.y = _view.get_control("no_wargoal_banner").position.y - goal_list.position.y
	for name: String in ["allies", "enemies", "war_goals"]:
		_view.get_control(name).clip_contents = true
	_view.bind_button("AgreeButton", _confirm)
	_view.bind_button("DeclineButton", close_requested.emit)
	_view.bind_button("close_button", close_requested.emit)
	_tooltip("close_button", _loc("CLOSE"))
	_view.bind_button("no_wargoal_banner", _choose.bind("no_cb", 0))
	for shield: String in ["LeftShield", "RightShield"]:
		var icon := _view.get_control(shield) as TextureRect
		icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		icon.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
		icon.mouse_filter = Control.MOUSE_FILTER_PASS
	available = true
	_view.get_control(SHEET).size = background.texture.get_size() + background.position
	size = Vector2(maxf(header_art.size.x, background.size.x), background.size.y)
	if not _data.is_empty():
		_present()


func _install_seam_backing(background: TextureRect, sprite: String) -> void:
	var atlas := AtlasTexture.new()
	atlas.atlas = GameSession.ui_font_cache.texture_for(sprite)
	atlas.region = Rect2(17, 119, 541, 13)
	atlas.filter_clip = true
	var backing := TextureRect.new()
	backing.name = "DiplomacySeamBacking"
	backing.texture = atlas
	backing.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	backing.mouse_filter = Control.MOUSE_FILTER_IGNORE
	backing.position = background.position + atlas.region.position
	backing.size = Vector2(547, 13)
	# 绸带与金框之间只有一段缺底；两端外侧的镂空仍由原贴图控制。
	var frame := background.get_parent()
	frame.add_child(backing)
	frame.move_child(backing, 0)


static func _child(parent: Dictionary, wanted: String) -> Dictionary:
	for item: Dictionary in parent.children:
		if item.name == wanted:
			return item
	return {}


static func _resolution_rule(spec: Dictionary, resolution: Vector2) -> int:
	var rules: Array = spec.layout.responsive_rules
	for index in rules.size():
		var rule: Dictionary = rules[index]
		if (rule.min_height == null or resolution.y >= rule.min_height) \
				and (rule.max_height == null or resolution.y <= rule.max_height) \
				and (rule.min_width == null or resolution.x >= rule.min_width) \
				and (rule.max_width == null or resolution.x <= rule.max_width):
			return index
	return -1


static func _apply_resolution(spec: Dictionary, resolution: Vector2) -> void:
	# 用视口一次性选中底图及控件覆盖，之后由 Court 对整页统一缩放。
	var index := _resolution_rule(spec, resolution)
	if index >= 0:
		var rule: Dictionary = spec.layout.responsive_rules[index]
		var mode: Dictionary = spec.layout.mode
		if rule.offset_override != null:
			mode.position = rule.offset_override if mode.position == null else mode.position.merged(rule.offset_override, true)
		if rule.size_override != null:
			mode.size = rule.size_override if mode.size == null else mode.size.merged(rule.size_override, true)
		var variants: Array = spec.extensions.filter(func(item: Dictionary) -> bool: return item.key == "if_resolution")
		for field: Dictionary in variants[index].value.value:
			match str(field.key).to_lower():
				"spritetype":
					spec.style.sprite = field.value.value
				"maxheight":
					mode.max_size.y = field.value.value
	spec.layout.responsive_rules = []


func open_for_country(backend: AugustusSession, tag: String) -> String:
	if not available:
		return GameSession.assets.localise_eu4("FE_NO_COUNTRY_SELECTED")
	_backend = backend
	_tag = tag
	_goal = ""
	_province = 0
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
	var next: Dictionary = _backend.get_declaration_preview(_tag, _goal, _province, _calls)
	if next == _data:
		return
	_data = next
	_present()


func _present() -> void:
	_view.set_disabled("AgreeButton", _pending or not _data.ok)
	_view.set_text("Title", _loc("WARTITLE"))
	if not _data.ok:
		_view.set_text("Description", _data.message)
		_tooltip("AgreeButton", _data.message)
		return
	_goal = _data.selected.kind
	_province = _data.selected.province
	_tooltip("AgreeButton", "")
	_render()


func _render() -> void:
	_set_shield("LeftShield", _data.attacker, _data.attacker_name)
	_set_shield("RightShield", _data.defender, _data.defender_name)
	var ae := _expansion_text(_data)
	_view.set_text("aggressive_expansion_desc", ae)
	_tooltip("aggressive_expansion_icon", ae)
	var label: String = GOAL_KEYS[_goal]
	var description := "%s: §Y%s§!\n%s" % [_loc("CASUS_BELLI"), _loc(label), _loc(label + "_desc")]
	if not _data.stability_reasons.is_empty():
		description += "\n\n§Y%s§!\n%s" % [_loc("STABILITY_EFFECTS"), _stability_text(_data)]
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
		row.custom_minimum_size.y = 25
		var text := _loc(GOAL_KEYS[item.kind])
		if item.has("province_name"):
			text += " · " + str(item.province_name)
		var title := _view.get_control_in(row, "name") as RichTextLabel
		UiRichText.set_source(title, text, GameSession.ui_font_cache)
		var button := _view.get_control_in(row, "banner") as Button
		button.toggle_mode = true
		button.set_pressed_no_signal(item.kind == _goal and item.province == _province)
		_button_frame(button, 2 if button.button_pressed else 1)
		GameSession.ui_tooltip_manager.set_text_tooltip(button, text, "")
		button.pressed.connect(_choose.bind(item.kind, item.province))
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
		flag.texture = _flags.get_flag(_directory, item.tag, "GFX_flag_smallest")
		if flag.texture != null:
			flag.size = flag.texture.get_size()
		var title := _view.get_control_in(row, "name") as RichTextLabel
		title.autowrap_mode = TextServer.AUTOWRAP_OFF
		title.clip_contents = true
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
		_button_frame(button, 3 if cobelligerent else (2 if checked else 1), 4.0)
		if forced or (friendly and not toggles):
			button.material = GameSession.ui_feedback.disabled_material()
		var tip := _loc("DIPLOMACYACTION_ACCEPT" if item.accepted else "DIPLOMACYACTION_NOACCEPT")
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
		state.visible = not item.subject
		state.texture = GameSession.ui_font_cache.inline_icon(str(state.get_meta("eu4_sprite")), 2 if item.accepted else 1)


func _choose(kind: String, province: int) -> void:
	if _pending:
		return
	_goal = kind
	_province = province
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
	if _data.stability_delta != 0 \
			or _data.war_exhaustion_milli != 0 or _data.ae_milli != 0 or _data.breaks_truce:
		var view := _confirm_runtime.view
		view.set_text("Title", _loc("CONFIRM_DECLARE_WAR_TITLE"))
		view.set_text("Description", _loc("CONFIRM_DECLARE_WAR_DESC_PREPEND")
			+ _stability_text(_data) + "\n\n" + _exhaustion_text(_data) + "\n" + _expansion_text(_data))
		view.get_control("Description").mouse_filter = Control.MOUSE_FILTER_STOP
		var bounds := Vector2(530, 320)
		var screen := get_viewport_rect().size
		var factor := minf(AppSettings.gui_scale, minf(screen.x / bounds.x, screen.y / bounds.y))
		_confirm_runtime.scale = Vector2.ONE * factor
		var popup_size := Vector2i((bounds * factor).ceil())
		_confirmation.popup_centered(popup_size)
		_confirmation.size = popup_size
		view.get_control("DeclineButton").grab_focus()
		return
	_submit()


func _confirmation_key(event: InputEvent) -> void:
	if not event is InputEventKey or not event.pressed or event.echo:
		return
	if event.keycode in [KEY_ESCAPE, KEY_Z]:
		_confirmation.set_input_as_handled()
		_cancel_confirmation()
	elif event.keycode in [KEY_ENTER, KEY_KP_ENTER, KEY_C]:
		_confirmation.set_input_as_handled()
		(_confirm_runtime.view.get_control("AgreeButton") as BaseButton).pressed.emit()


func _cancel_confirmation() -> void:
	if not _confirmation.visible:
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
		lines.append("§R%d§!: %s" % [reason.delta, _loc(reason.key)])
	if nominal != int(quote.stability_delta) or lines.is_empty():
		lines.append("%s: §R%d§!" % [_loc("stability"), quote.stability_delta])
	return "\n".join(lines)


func _exhaustion_text(quote: Dictionary) -> String:
	return _loc("WAREX_FROM_STABHIT").replace("$VALUE|0R$", "§R%s§!" % _milli(quote.war_exhaustion_milli))


func _expansion_text(quote: Dictionary) -> String:
	return _loc("AGGRESSIVE_EXPANSION").replace("$VAL$", _milli(-int(quote.ae_milli)))


static func _milli(value: int) -> String:
	return str(float(value) / 1000.0).trim_suffix(".0")


func _clear_list(key: String) -> VBoxContainer:
	var host := _view.get_control(key).get_node("Items") as VBoxContainer
	for row: Node in host.get_children():
		host.remove_child(row)
		row.queue_free()
	return host


func _set_shield(slot: String, tag: String, country_name: String) -> void:
	var icon := _view.get_control(slot) as TextureRect
	icon.texture = _flags.get_flag(_directory, tag, "standarddialogshield")
	_tooltip(slot, country_name)


static func _row(source: Dictionary) -> Dictionary:
	var spec := source.duplicate(true)
	spec.layout.mode.position = {"x": 0, "y": 0}
	spec.layout.mode.show_position = spec.layout.mode.position
	spec.layout.mode.hide_position = spec.layout.mode.position
	spec.layout.mode.size.x = 175
	var is_goal: bool = source.name == GOAL
	var flag_x: int = 0 if is_goal else _child(spec, "country_flag").layout.mode.position.x
	for item: Dictionary in spec.children:
		item.layout.mode.position.x -= flag_x
		match item.name:
			"name":
				item.interaction.pass_through = true
				if is_goal:
					item.layout.mode.max_size.x = 156
				else:
					item.layout.mode.position.x += 4
					item.layout.mode.max_size.x = 127
			"banner":
				item.layout.mode.size = {"x": 170, "y": 24}
			"country_flag":
				item.kind = "icon"
			"call_checkbox":
				# 24 px 原图有透明边；命中区停在本行，不挡住下一行。
				item.layout.mode.size = {"x": 24, "y": 20}
			"favors_cost":
				item.layout.visible = false
	return spec


static func _button_frame(button: Button, frame: int, lower_margin := 0.0) -> void:
	var style := StyleBoxTexture.new()
	style.texture = GameSession.ui_font_cache.inline_icon(str(button.get_meta("eu4_sprite")), frame)
	style.expand_margin_bottom = lower_margin
	for state: String in ["normal", "hover", "pressed", "disabled", "hover_pressed"]:
		button.add_theme_stylebox_override(state, style)


static func _compact(value: int) -> String:
	return str(value) if value < 1000 else ("%.1fk" % (float(value) / 1000.0) if value < 10000 else "%.0fk" % (float(value) / 1000.0))


func _loc(key: String) -> String:
	return GameSession.assets.localisation_source(key)


func _tooltip(slot: String, source: String) -> void:
	GameSession.ui_tooltip_manager.set_text_tooltip(_view.get_control(slot), source, "")
