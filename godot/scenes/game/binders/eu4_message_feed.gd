# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal opened_changed(opened: bool)
signal bottom_log_opened_changed(opened: bool)
signal delivery_settings_requested
signal diplomatic_offer_requested(offer: Dictionary)

const UiValue := preload("res://ui/runtime/ui_value.gd")
const WindowMotion := preload("res://ui/runtime/ui_window_motion.gd")
const GameCalendar := preload("res://scenes/map/map_season.gd")
const CountryFilters := preload("res://scenes/game/binders/eu4_message_filters.gd")
const Delivery := preload("res://scenes/game/binders/eu4_message_delivery.gd")
const Layout := preload("res://scenes/game/binders/eu4_diplomatic_layout.gd")
const SOURCE := "interface/menubar.gui"
const FILTERS := ["msg_icons_filter_me", "msg_icons_filter_interesting", "msg_icons_filter_other"]
const FILTER_TOOLTIPS := ["FILTER_ME", "FILTER_INTERESTING", "FILTER_OTHER"]
const BOTTOM_FILTERS := ["logfilter_me", "logfilter_interesting", "logfilter_other"]
const BOTTOM_CATEGORIES := {"messagecat_combat": "COMBAT", "messagecat_diplomacy": "DIPLOMACY",
	"messagecat_government": "GOVERNMENT", "messagecat_trade": "TRADE", "messagecat_events": "EVENTS"}
const COMBAT_EVENTS := ["war_declared", "war_joined", "peace_signed", "separate_peace_signed",
	"military_access_granted", "military_access_canceled", "coalition_joined", "coalition_left"]
const MESSAGE_LIFETIME_DAYS := 90

var dock_from_bottom := 0.0
var dock_from_right := 0.0
var _runtime: UiRuntime
var _view: UiView
var _body: Control
var _background: TextureRect
var _container: Control
var _menubar: Control
var _list: ScrollContainer
var _message_row_height := 0.0
var _bottom_log: Control
var _log_row_height := 0.0
var _bottom_filters := [true, true, true]
var _bottom_categories: Dictionary
var _presets: PopupMenu
var _country_filters: CountryFilters
var _delivery: Delivery
var _popup_blocked: Callable
var _flags: UiFlagCache
var _flag_region := Rect2()
var _message_icons: Dictionary[String, Texture2D] = {}
var _directory := ""
var _epoch := -1
var _cursor := 0
var _day := -1
# Private actionable rows are never copied to the log, replay or popup queue.
var _inbox: Array[Dictionary] = []
var _challenge: ConfirmationDialog
var _challenge_pending := false
var _challenge_waiting := false
var _messages: Array[Dictionary] = []
var _messages_by_seq: Dictionary[int, Dictionary] = {}
var _visible_messages: Array[Dictionary] = []
var _log_entries: Array[Dictionary] = []
var _enabled := [true, true, false]
# 在主线程实例化时载入，避免 Godot 4.7.2 后台解析脚本时 preload 着色器泄漏 RefCounted。
var _flash_blend: Shader = load("res://scenes/game/binders/eu4_message_flash.gdshader")
var _flash_sheet: Texture2D
var _flash_frames := 0
var _flash_fps := 0.0
var _flash_looping := false
var _flash_started: Dictionary[int, int] = {}
var _flashes: Dictionary[int, TextureRect] = {}


func setup(directory: String, _map: ProvinceMapView, popup_blocked := Callable()) -> void:
	if _delivery != null:
		return
	set_process(false)
	mouse_filter = MOUSE_FILTER_IGNORE
	_popup_blocked = popup_blocked
	_delivery = Delivery.new()
	add_child(_delivery)
	_delivery.settings_requested.connect(delivery_settings_requested.emit)
	_delivery.presented.connect(_mark_announcement_read)
	_directory = directory
	_flags = UiFlagCache.new(GameSession.assets)
	_delivery.setup(directory, _flags, popup_blocked)
	_setup_log(directory)
	GameSession.ui_refresh.register(self, [self], _matches_inbox, _on_inbox_commit)


func _setup_log(directory: String) -> void:
	var loaded := GameSession.assets.load_ui_document(directory, SOURCE)
	if not loaded.ok or not loaded.document.templates.has_all(["menubar", "message_item"]):
		return
	var menubar: Dictionary = loaded.document.templates.menubar.duplicate()
	menubar.children = menubar.children.filter(func(child: Dictionary) -> bool:
		return child.name in ["message_window_container", "messagelog_window"])
	if menubar.children.is_empty():
		return
	var document: Dictionary = loaded.document.duplicate()
	document.coordinate_space = "baseline_1080"
	document.roots = [menubar]
	_runtime = UiRuntime.new()
	_runtime.responsive = true
	add_child(_runtime)
	GameSession.ui_font_cache.use_directory(directory)
	_runtime.open_spec(document, GameSession.ui_font_cache)
	_view = _runtime.view
	_body = _view.get_control("message_window")
	_list = _view.get_control("message_list") as ScrollContainer
	_background = _view.get_control("menubar_bg") as TextureRect
	var toggle_background := _view.get_control("ToggleMessageBackground") as TextureRect
	_container = _view.get_control("message_window_container")
	_menubar = _view.get_control("menubar")
	_setup_bottom_log(loaded.document.templates.has("logtext"))
	if _body == null or _list == null or _background == null or _background.texture == null \
			or toggle_background == null or toggle_background.texture == null:
		if _container != null:
			_container.hide()
		return
	_update_dock()
	_background.mouse_filter = MOUSE_FILTER_STOP
	_prepare_template()
	for index in FILTERS.size():
		var filter := _view.get_control(FILTERS[index]) as Button
		filter.tooltip_text = GameSession.assets.localise_eu4(FILTER_TOOLTIPS[index])
		filter.toggled.connect(_set_filter.bind(index))
	_view.bind_button("ToggleMessageInterface", _toggle)
	_setup_settings()
	_sync_filters()
	_sync_toggle()


func has_log() -> bool:
	return _runtime != null and _runtime.visible and _container != null and _container.visible and _list != null


func has_delivery_log() -> bool:
	return has_log() or _bottom_log != null


func layout_hud(view_size: Vector2, factor: float) -> void:
	if _runtime != null and _runtime.visible:
		_runtime.fit_window(view_size, factor)
		if has_log():
			_update_dock()
	if _country_filters != null:
		_country_filters.fit_window(view_size, factor)


func _setup_bottom_log(has_row: bool) -> void:
	var window := _view.get_control("messagelog_window")
	if window == null:
		return
	var backdrop := _view.get_control_in(window, "log_bg") as TextureRect
	var list := _view.get_control_in(window, "messagelog") as ScrollContainer
	WindowMotion.set_immediate(window, false)
	if not has_row or list == null or backdrop == null or backdrop.texture == null:
		return
	_bottom_log = window
	backdrop.mouse_filter = MOUSE_FILTER_STOP
	var row := _runtime.top_level_template("logtext")
	row.custom_minimum_size.y = row.size.y
	_log_row_height = row.size.y
	var line := _view.get_control_in(row, "messagelogbutton") as Button
	var spec := Layout.child(_runtime._template_specs.logtext, "messagelogbutton")
	match str(spec.style.text_align):
		"left": line.alignment = HORIZONTAL_ALIGNMENT_LEFT
		"right": line.alignment = HORIZONTAL_ALIGNMENT_RIGHT
	line.mouse_filter = MOUSE_FILTER_PASS
	line.focus_mode = FOCUS_NONE
	for index in BOTTOM_FILTERS.size():
		var name: String = BOTTOM_FILTERS[index]
		var filter := _view.get_control_in(window, name) as BaseButton
		if filter == null:
			continue
		filter.tooltip_text = _loc(FILTER_TOOLTIPS[index])
		_bind_bottom_filter(filter, func(on: bool) -> void: _bottom_filters[index] = on)
	for name: String in BOTTOM_CATEGORIES:
		var filter := _view.get_control_in(window, name) as BaseButton
		if filter == null:
			continue
		_bottom_categories[name] = true
		filter.tooltip_text = _loc(BOTTOM_CATEGORIES[name])
		_bind_bottom_filter(filter, func(on: bool) -> void: _bottom_categories[name] = on)


func _bind_bottom_filter(button: BaseButton, apply: Callable) -> void:
	var name: String = button.get_meta("eu4_name")
	button.set_pressed_no_signal(true)
	if int(button.get_meta("eu4_sprite_frames", 1)) > 1:
		_view.set_sprite_frame(name, 2)
	button.toggled.connect(func(on: bool) -> void:
		apply.call(on)
		if int(button.get_meta("eu4_sprite_frames", 1)) > 1:
			_view.set_sprite_frame(name, 2 if on else 1)
		_refresh_bottom_log())


func toggle_bottom_log() -> void:
	if _bottom_log == null:
		return
	var opened := not UiRuntime.is_window_shown(_bottom_log)
	if opened:
		_refresh_bottom_log()
	UiRuntime.set_window_shown(_bottom_log, opened)
	bottom_log_opened_changed.emit(opened)


func _refresh_bottom_log() -> void:
	_log_entries = _messages.filter(func(message: Dictionary) -> bool:
		var category := "messagecat_combat" if message.event.type in COMBAT_EVENTS else "messagecat_diplomacy"
		return _bottom_filters[_bucket(message)] and _bottom_categories.get(category, true)
	)
	_view.bind_virtual_list("messagelog", "logtext", _log_entries.size(), _log_row_height,
		func(start: int, count: int) -> Array: return _log_entries.slice(start, start + count),
		_bind_log_entry, 3, _bottom_log, true)


func _bind_log_entry(row: Control, message: Dictionary) -> void:
	var line := _view.get_control_in(row, "messagelogbutton") as Button
	var raw := "%s  %s" % [message.date, _message_content(message).detail]
	var plain := ""
	for segment: Dictionary in GameSession.assets.compile_rich_text(raw):
		if segment.kind == "plain":
			plain += segment.text
		elif segment.kind == "concept":
			plain += segment.label
	line.text = plain
	line.tooltip_text = plain


func _update_dock() -> void:
	var body_origin := _body.position - WindowMotion.current_offset(_body)
	var origin := _menubar.position + _container.get_begin() + body_origin + _background.position
	dock_from_bottom = -origin.y
	dock_from_right = -origin.x


func _prepare_template() -> void:
	var row := _runtime.top_level_template("message_item")
	var background := _view.get_control_in(row, "background") as Button
	background.mouse_filter = MOUSE_FILTER_STOP
	background.mouse_default_cursor_shape = CURSOR_POINTING_HAND
	row.mouse_filter = MOUSE_FILTER_PASS
	row.custom_minimum_size.y = row.size.y
	_message_row_height = row.size.y
	var flash := _view.get_control_in(row, "new_flash") as TextureRect
	if flash != null:
		flash.hide()
		if flash.texture != null:
			_flash_sheet = flash.get_meta("eu4_sprite_sheet", flash.texture)
			_flash_frames = int(flash.get_meta("eu4_sprite_frames"))
			var sprite := GameSession.assets.resolve_eu4_sprite(flash.get_meta("eu4_sprite"))
			_flash_fps = float(sprite.get("animation_rate_fps", 0.0))
			_flash_looping = bool(sprite.get("looping", false))
	# 给原版向左伸出的消息图标留出滚动裁剪空间，条目内的相对间距不变。
	var gutter := maxf(0.0, -_view.get_control_in(row, "icon").position.x)
	_list.position.x -= gutter
	_list.size.x += gutter
	for child: Control in row.get_children():
		child.position.x += gutter
	var title := _view.get_control_in(row, "title") as RichTextLabel
	title.autowrap_mode = TextServer.AUTOWRAP_OFF


func _has_new_messages(change: Dictionary) -> bool:
	return change.get("message_epoch", -1) != _epoch or change.get("message_cursor", -1) != _cursor


func _matches_inbox(change: Dictionary) -> bool:
	return _has_new_messages(change) or (not _messages.is_empty() and change.get("date_changed", false)) \
		or (int(change.get("domains", 0)) & (AugustusSession.DIRTY_DIPLOMACY | AugustusSession.DIRTY_SUCCESSION)) != 0


func _on_inbox_commit(change: Dictionary) -> void:
	var domains := int(change.get("domains", 0))
	var initial := _epoch < 0 or bool(change.get("reset", false))
	if initial or domains & (AugustusSession.DIRTY_DIPLOMACY | AugustusSession.DIRTY_SUCCESSION):
		_poll_succession()
	if initial or domains & AugustusSession.DIRTY_DIPLOMACY:
		_poll_offers()
	var delta := {}
	if _epoch < 0 or _has_new_messages(change):
		delta = GameSession.session.poll_country_messages(_epoch, _cursor)
	if not delta.is_empty() or (not _messages.is_empty() and change.get("date_changed", false)):
		var date := str(change.date) if change.has("date") else str(GameSession.get_clock_state().get("date", ""))
		_update_messages(delta, date)


func _poll_succession() -> void:
	_challenge_waiting = false
	if _challenge_pending or not GameSession.is_started():
		return
	var offer: Dictionary = GameSession.session.get_succession_challenge()
	if is_instance_valid(_challenge):
		if _challenge.get_meta("offer") == offer:
			return
		_challenge.queue_free()
		_challenge = null
	if offer.is_empty():
		return
	if _popup_blocked.is_valid() and _popup_blocked.call():
		_challenge_waiting = true
		set_process(true)
		return
	_challenge = ConfirmationDialog.new()
	add_child(_challenge)
	_challenge.set_meta("offer", offer)
	_challenge.title = str(offer.name)
	_challenge.dialog_text = "%s\n%s" % [offer.title, offer.until]
	_challenge.ok_button_text = GameSession.assets.localise_eu4("DECLARE_WAR")
	_challenge.cancel_button_text = GameSession.assets.localise_eu4("DECLINE")
	_challenge.get_ok_button().disabled = not offer.allowed
	_challenge.confirmed.connect(_answer_challenge.bind("accept_succession", offer.junior))
	_challenge.canceled.connect(_answer_challenge.bind("decline_succession", offer.junior))
	_challenge.popup_centered()


func _answer_challenge(action: String, junior: String) -> void:
	_challenge_pending = true
	_challenge.queue_free()
	_challenge = null
	await GameSession.dispatch_command(action, {"target": junior})
	_challenge_pending = false
	_poll_succession()


func _poll_offers() -> void:
	if not has_log():
		return
	var offers: Array[Dictionary] = []
	if GameSession.is_started():
		var inbox := GameSession.session.get_tributary_inbox()
		if inbox.get("loading", false):
			# 联机朝贡查询期间保留同一席位的旧行，避免查询完成后重复提示。
			var epoch: int = GameSession.session.get_ui_read_version().epoch
			var player := GameSession.get_player_country()
			for item in _inbox:
				if not item.has("response") and item.epoch == epoch and item.target == player:
					offers.append(item)
		else:
			offers.assign(inbox.get("offers", []))
		offers.append_array(GameSession.session.get_peace_inbox().get("offers", []))
		offers.append_array(GameSession.session.get_diplomatic_inbox().get("offers", []))
	if _inbox == offers:
		return
	var previous := _inbox.map(_offer_key)
	var fresh := offers.any(func(item: Dictionary) -> bool: return _offer_key(item) not in previous)
	_inbox = offers
	if fresh:
		GameSession.ui_feedback.play_cue("alert_new")
		if not is_open():
			_toggle()
		_list.scroll_vertical = 0
	if is_open() or offers.is_empty():
		_refresh_rows()


static func _offer_key(offer: Dictionary) -> Array:
	return [offer.get("response", "respond_tributary"), offer.epoch, offer.target, offer.offer_id]


func _open_offer(offer: Dictionary) -> void:
	_poll_offers()
	if _popup_blocked.is_valid() and _popup_blocked.call():
		return
	var key := _offer_key(offer)
	for current in _inbox:
		if _offer_key(current) == key:
			diplomatic_offer_requested.emit(current)
			return


func _update_messages(delta: Dictionary, today: String) -> void:
	var reset: bool = not delta.is_empty() and _epoch != delta.epoch
	var changed := reset
	if reset:
		_messages.clear()
		_messages_by_seq.clear()
		_flash_started.clear()
		_delivery.clear()
	var pause := false
	var alerted := false
	if not delta.is_empty():
		_epoch = delta.epoch
		_cursor = delta.cursor
		for message: Dictionary in delta.messages:
			var routes := Delivery.routes(message)
			if not reset and routes & (Delivery.POPUP | Delivery.PAUSE_POPUP):
				_delivery.enqueue(message, _message_content(message))
				alerted = true
				pause = pause or bool(routes & Delivery.PAUSE_POPUP)
			if not has_delivery_log() or not routes & Delivery.LOG:
				continue
			var entry := message.duplicate()
			entry.id = message.seq
			entry.retire_day = _game_day(message.date) + MESSAGE_LIFETIME_DAYS
			_messages.push_front(entry)
			_messages_by_seq[int(message.seq)] = entry
			changed = true
			if not reset and _flash_fps > 0.0 and _flash_frames > 0:
				_flash_started[int(message.seq)] = Time.get_ticks_msec()
	if alerted:
		GameSession.ui_feedback.play_cue("alert_new")
	if pause and not GameSession.session.is_network_game():
		GameSession.session.set_game_paused(true)
	if not today.is_empty():
		var day := _game_day(today)
		if day != _day or changed:
			_day = day
			for index in range(_messages.size() - 1, -1, -1):
				var message := _messages[index]
				if day > int(message.retire_day):
					_flash_started.erase(int(message.seq))
					_messages_by_seq.erase(int(message.seq))
					_messages.remove_at(index)
					changed = true
	if changed and has_log() and UiRuntime.is_window_shown(_body):
		_refresh_rows()
	if changed and UiRuntime.is_window_shown(_bottom_log):
		_refresh_bottom_log()


static func _game_day(date: String) -> int:
	return int(date.get_slice(".", 0)) * 365 + GameCalendar.day_of_year(date)


func _process(_delta: float) -> void:
	if _challenge_waiting and (not _popup_blocked.is_valid() or not _popup_blocked.call()):
		_poll_succession()
	_paint_flashes()


func _paint_flashes() -> void:
	if not UiRuntime.is_window_shown(_body) or not is_visible_in_tree():
		set_process(_challenge_waiting)
		return
	var now := Time.get_ticks_msec()
	for seq: int in _flashes.keys():
		var flash := _flashes[seq]
		var cursor := float(now - _flash_started.get(seq, 0)) * 0.001 * _flash_fps
		var button := _view.get_control_in(flash.get_parent(), "background") as Button
		if not _flash_started.has(seq) or (cursor >= _flash_frames and not _flash_looping):
			_stop_flash(flash, button)
			_flash_started.erase(seq)
			_flashes.erase(seq)
			continue
		if flash.material == null:
			var blend := ShaderMaterial.new()
			blend.shader = _flash_blend
			blend.set_shader_parameter("columns", float(_flash_frames))
			blend.set_shader_parameter("looping", _flash_looping)
			flash.material = blend
			flash.texture = _flash_sheet
		(flash.material as ShaderMaterial).set_shader_parameter("cursor", fposmod(cursor, _flash_frames))
		button.self_modulate.a = 0.0
		flash.show()
	set_process(_challenge_waiting or not _flashes.is_empty())


static func _stop_flash(flash: TextureRect, button: Button) -> void:
	flash.hide()
	flash.material = null
	button.self_modulate.a = 1.0


func _refresh_rows() -> void:
	_visible_messages = _messages.filter(func(message: Dictionary) -> bool:
		return _enabled[_bucket(message)] and not message.get("read", false)
	)
	for index in range(_inbox.size() - 1, -1, -1):
		var item := _inbox[index]
		_visible_messages.push_front({"id": _offer_key(item), "seq": -1 - index, "actor": item.actor, "target": item.target,
			"date": item.date, "offer": item})
	_bind_message_window()


func _bucket(message: Dictionary) -> int:
	return _country_filters.bucket(message) if _country_filters != null else int(message.bucket)


func _bind_message_window() -> void:
	_view.bind_virtual_list("message_list", "message_item", _visible_messages.size(), _message_row_height,
		func(start: int, count: int) -> Array: return _visible_messages.slice(start, start + count),
		_bind_message, 3, _body, true)
	_paint_flashes()


func _set_filter(on: bool, index: int) -> void:
	_enabled[index] = on
	_sync_filters()
	_refresh_filter_results()


func _refresh_filter_results() -> void:
	_refresh_rows()
	_list.scroll_vertical = 0
	if UiRuntime.is_window_shown(_bottom_log):
		_refresh_bottom_log()


func _sync_filters() -> void:
	for index in FILTERS.size():
		var filter := _view.get_control(FILTERS[index]) as Button
		filter.set_pressed_no_signal(_enabled[index])
		_view.set_sprite_frame(FILTERS[index], 2 if _enabled[index] else 1)


func _setup_settings() -> void:
	var settings := _view.get_control("menubar_msg_settings") as Button
	if settings == null:
		return
	_country_filters = CountryFilters.new()
	add_child(_country_filters)
	if _country_filters.setup(_directory, _flags):
		settings.tooltip_text = GameSession.assets.localise_eu4("MSG_FILTER_TOOLTIP_HEADER")
		settings.pressed.connect(_country_filters.toggle)
		_country_filters.selection_changed.connect(_refresh_filter_results)
		return
	_country_filters.free()
	_country_filters = null
	_setup_presets(settings)


func _setup_presets(settings: Button) -> void:
	_presets = PopupMenu.new()
	add_child(_presets)
	_presets.add_item(_loc("MENU_MESSAGES_ALL"))
	var player_messages := "%s / %s" % [_loc("TO_ME"), _loc("FROM_ME")]
	_presets.add_item("%s / %s" % [player_messages, _loc("INTERESTING")])
	_presets.add_item(player_messages)
	_presets.id_pressed.connect(func(id: int) -> void:
		_enabled = [true, id <= 1, id == 0]
		_sync_filters()
		_refresh_filter_results()
	)
	settings.tooltip_text = _loc("MENU_BAR_MESSAGE_SETTINGS")
	settings.pressed.connect(func() -> void:
		var origin := Vector2i(settings.get_screen_transform().origin)
		_presets.reset_size()
		_presets.position = origin - _presets.size
		_presets.popup()
	)


func _toggle() -> void:
	var opened := not UiRuntime.is_window_shown(_body)
	UiRuntime.set_window_shown(_body, opened)
	_sync_toggle()
	opened_changed.emit(opened)
	if opened:
		_refresh_rows()
	else:
		close_filters()
		set_process(_challenge_waiting)


func is_open() -> bool:
	return UiRuntime.is_window_shown(_body)


func close_filters() -> void:
	if _country_filters != null:
		_country_filters.close()


func close_filters_from_event(event: InputEvent) -> bool:
	return _country_filters != null and _country_filters.close_from_event(event)


func _sync_toggle() -> void:
	const NAME := "ToggleMessageInterface"
	var opened := UiRuntime.is_window_shown(_body)
	_view.set_sprite_frame(NAME, 2 if opened else 1)
	_view.set_tooltip(NAME, "%s: %s" % [_loc("OPEN_LOG"), _loc("CLOSE")] if opened else _loc("OPEN_LOG"))


func _loc(key: String) -> String:
	return GameSession.assets.localisation_source(key)


func _bind_message(row: Control, message: Dictionary) -> void:
	var seq := int(message.seq)
	_untrack_row_flash(row)
	row.set_meta("message_seq", seq)
	var button := _view.get_control_in(row, "background") as Button
	var flash := _view.get_control_in(row, "new_flash") as TextureRect
	if flash != null:
		_stop_flash(flash, button)
		if _flash_started.has(seq):
			_flashes[seq] = flash
			set_process(true)
			if not row.tree_exiting.is_connected(_untrack_row_flash.bind(row)):
				row.tree_exiting.connect(_untrack_row_flash.bind(row))
	var content: Dictionary
	if message.has("offer"):
		content = {"title": message.offer.title, "detail": message.offer.detail, "sprite": "GFX_msg_diplo"}
		_view.bind_button_in_any(row, ["background"], _open_offer.bind(message.offer))
	else:
		content = _message_content(message)
		_view.bind_button_in_any(row, ["background"], _open_announcement.bind(message, content))
	_view.set_text_in_any(row, ["title"], content.title)
	var icon := _view.get_control_in(row, "icon") as TextureRect
	if not _message_icons.has(content.sprite):
		_message_icons[content.sprite] = GameSession.ui_font_cache.texture_for(content.sprite)
	icon.texture = _message_icons[content.sprite]
	for pair in [["flag", message.actor], ["other_flag", message.target]]:
		var flag := _view.get_control_in(row, pair[0]) as RichTextLabel
		flag.clear()
		if not pair[1].is_empty():
			var texture := _flags.get_flag(_directory, pair[1], "GFX_flag_smallest")
			if texture != null:
				# 同一旗框的透明留边与国家无关；消息行的坐标对齐实际旗面。
				if not _flag_region.has_area():
					_flag_region = Rect2(texture.get_image().get_used_rect())
				var art := AtlasTexture.new()
				art.atlas = texture
				art.region = _flag_region
				art.filter_clip = true
				flag.add_image(art)
	GameSession.ui_tooltip_manager.set_text_tooltip(button, "%s · %s\n%s" % [message.date, content.title, content.detail])


func _untrack_row_flash(row: Control) -> void:
	_flashes.erase(int(row.get_meta("message_seq", -1)))


func _open_announcement(message: Dictionary, content: Dictionary) -> void:
	if not message.get("read", false) and (not _popup_blocked.is_valid() or not _popup_blocked.call()):
		_delivery.open(message, content)


func handle_announcement_key(event: InputEvent) -> bool:
	return _delivery != null and event is InputEventKey \
			and _delivery.handle_key(event, _popup_blocked.is_valid() and _popup_blocked.call())


func _mark_announcement_read(seq: int) -> void:
	GameSession.ui_tooltip_manager.end_hover_within(self)
	var message: Dictionary = _messages_by_seq.get(seq, {})
	if message.is_empty() or message.get("read", false):
		return
	message.read = true
	_flash_started.erase(seq)
	if has_log() and is_open() and _enabled[_bucket(message)]:
		_visible_messages.erase(message)
		_bind_message_window()


func _message_content(message: Dictionary) -> Dictionary:
	var event: Dictionary = message.event
	var title := ""
	var detail := ""
	var sprite := "GFX_msg_combat" if event.type in COMBAT_EVENTS else "GFX_msg_diplo"
	var opposing: String = message.opposing_leader_name
	var actor: String = message.actor_name
	var target: String = message.target_name
	if actor == target and message.actor != message.target:
		actor = "%s (%s)" % [actor, message.actor]
		target = "%s (%s)" % [target, message.target]
	match event.type:
		"war_declared":
			title = _loc("DECLWAROTHER_TITLE")
			detail = _loc("DECLWAROTHER_LOG").replace("$AGRESSOR$", actor).replace("$WAR$", _loc("TUT_BAS_CHAPTER04_TITLE")).replace("$DEFENDER$", target)
		"war_joined":
			title = _loc("ENEMYMILALLHONOUR_TITLE")
			if opposing == message.actor_name or opposing == message.target_name:
				opposing = "%s (%s)" % [opposing, event.opposing_leader]
			detail = actor if target.is_empty() else _loc("ENEMYMILALLHONOUR_LOG").replace(
					"$RECIPIENT$", actor).replace("$ACTOR$", target).replace("$TARGETLIST$", opposing)
		"peace_signed", "separate_peace_signed":
			var terms: PackedStringArray = []
			var offered := bool(event.get("offered", false))
			var payer := actor if offered else target
			var recipient := target if offered else actor
			if not message.ceded.is_empty():
				terms.append(_loc("SECEDE_PROVINCES").replace(
					"$WHO$", payer).replace("$WHAT$", ", ".join(message.ceded)).replace("$TO$", recipient))
			if not message.ducats.is_empty():
				terms.append(_loc("PAY_CASH_TO").replace(
					"$WHO$", payer).replace("$WHAT$", message.ducats).replace("$WHOM$", recipient).strip_edges())
			for core: Dictionary in message.get("returned_cores", []):
				terms.append(_loc("RETURN_CORE_TOOLTIP").replace(
					"$COUNTRY$", payer).replace("$PROVINCE$", core.province_name).replace("$TO$", core.recipient_name))
			for ally: String in message.get("annulled_alliances", []):
				terms.append(_loc("MILALLBANOTHER_LOG").replace("$ACTOR$", payer).replace("$RECIPIENT$", ally))
			if event.type == "separate_peace_signed":
				title = _loc("separate_peace")
			elif terms.is_empty():
				title = _loc("WHITEPEACEOTHER_TITLE")
			else:
				title = _loc("PEACEACCEPTOTHER_TITLE")
			if terms.is_empty():
				detail = _loc("WHITEPEACEOTHER_LOG").replace("$OTHER$", actor).replace("$COUNTRYSIDE$", target)
			else:
				detail = _loc("PEACEACCEPTOTHER_LOG").replace("$RECIPIENT$", target).replace("$ACTOR$", actor).replace("$TERMS$", " ".join(terms))
		"alliance_formed":
			title = _loc("MILLALLINVACCEPTOTHER_TITLE")
			detail = _loc("MILLALLINVACCEPTOTHER_LOG").replace("$ACTOR$", actor).replace("$RECIPIENT$", target)
		"alliance_broken":
			title = _loc("MILALLBANOTHER_TITLE")
			detail = _loc("MILALLBANOTHER_LOG").replace("$ACTOR$", actor).replace("$RECIPIENT$", target)
		"military_access_granted":
			title = _loc("ACCMILOTHER_TITLE")
			detail = _loc("ACCMILOTHER_LOG").replace("$RECIPIENT$", target).replace("$ACTOR$", actor)
		"military_access_canceled":
			title = _loc("CANMILOTHE_TITLE")
			detail = _loc("CANMILOTHE_LOG").replace("$ACTOR$", actor).replace("$RECIPIENT$", target)
		"coalition_joined", "coalition_left":
			var key := "FORMCOALITIONINVACCEPTOTHER" if event.type == "coalition_joined" else "LEAVECOALITIONOTHER"
			title = _loc(key + "_TITLE")
			detail = _loc(key + "_LOG").replace("$ACTOR$", actor).replace("$RECIPIENT$", target)
		"claim_fabricated":
			title = _loc("FABRICATECLAIMSTHEM_TITLE")
			detail = _loc("FABRICATECLAIMSTHEM_LOG").replace("$WHO$", actor).replace("$TARGET$", message.province)
		"subject_changed":
			if event.kind == null:
				title = _loc("PEACETREATY_RELEASE_VASSAL")
				detail = _loc("RELEASE_VASSAL_TOOLTIP").replace("$VASSAL$", target).replace("$OVERLORD$", actor)
			else:
				var kind: String = event.kind
				match kind:
					"vassal":
						title = _loc("VASALLACCEPTOTHER_TITLE")
						detail = _loc("VASALLACCEPTOTHER_LOG").replace("$RECIPIENT$", target).replace("$ACTOR$", actor)
					"personal_union":
						title = _loc("PERSONAL_UNION")
						detail = _loc("COURT_PU_IS_LESSER").replace("$SUBJECT$", target).replace("$OVERLORD$", actor)
					"march":
						title = _loc("MARCH")
						detail = _loc("X_IS_SUBJECT_OF_Y").replace(
							"$COUNTRY|Y$", UiValue.highlight(target)).replace(
							"$OVERLORD|Y$", UiValue.highlight(actor))
	if title.is_empty() and Delivery.TYPES.has(event.type):
		title = Delivery.label_for(Delivery.TYPES[event.type])
	if detail.is_empty():
		detail = actor if target.is_empty() else "%s → %s" % [actor, target]
	return {"title": title, "detail": detail, "sprite": sprite,
		"actor_name": actor, "target_name": target, "opposing_leader_name": opposing}
