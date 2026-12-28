# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal settings_requested
signal presented(seq: int)

const HERALD := preload("res://scenes/game/binders/eu4_message_herald.gd")
const LOG := 1
const POPUP := 2
const PAUSE_POPUP := 4
const ICON := 8
const MAP := 16
const ROUTES := {
	LOG: ["LOG_SETTING_LOG", "Display in log", "log"],
	POPUP: ["LOG_SETTING_POPUP", "Open popup window", "dialog"],
	PAUSE_POPUP: ["LOG_SETTING_PAUSE", "Popup and Pause", "pause"],
	ICON: ["LOG_SETTING_ICON", "Icon", "icon"],
	MAP: ["LOG_SETTING_MAP", "Show on map", "map"],
}
# 三列分别对应当前玩家为发起方、对象、旁观方。对象分组按 messagetypes.txt 的声明。
const EVENT_MESSAGES := {
	"war_declared": ["WEDECLWAR:from_me", "DECLWAR:to_me", "DECLWAROTHER"],
	"war_joined": ["WEMILALLHONOUR:from_me", "MILALLHONOUR:to_me", "OTHERMILALLHONOUR"],
	"peace_signed": ["PEACEACCEPT:to_me", "PEACEWEACCEPT:from_me", "PEACEACCEPTOTHER"],
	"separate_peace_signed": ["PEACEACCEPT:to_me", "PEACEWEACCEPT:from_me", "PEACEACCEPTOTHER"],
	"alliance_formed": ["MILALLACCEPT:to_me", "MILALLWEACCEPT:from_me", "MILLALLINVACCEPTOTHER"],
	"alliance_broken": ["MILALLWEBAN:from_me", "MILALLBAN:to_me", "MILALLBANOTHER"],
	"military_access_granted": ["ACCMILUS:to_me", "WEACCMIL:from_me", "ACCMILOTHER"],
	"military_access_canceled": ["WECANMIL:from_me", "CANCMILUS:to_me", "CANMILOTHE"],
	"coalition_joined": ["FORMCOALITIONACCEPT:to_me", "FORMCOALITIONWEACCEPT:from_me", "FORMCOALITIONINVACCEPTOTHER"],
	"coalition_left": ["LEAVECOALITION:to_me", "LEAVECOALITIONWEACCEPT:from_me", "LEAVECOALITIONOTHER"],
	"claim_fabricated": ["FABRICATECLAIMSME:to_me", "FABRICATECLAIMSTHEM:to_me", ""],
	"subject_changed": ["VASALLACCEPT:to_me", "VASALLWEACCEPT:from_me", "VASALLACCEPTOTHER"],
}
const SUBJECT_RELEASE := ["WEVASALLBREAK:from_me", "VASALLBREAK:to_me", "VASALLBREAKOTHER"]
const WHITE_PEACE := ["WHITEPEACEWE:to_me", "WHITEPEACEWE:to_me", "WHITEPEACEOTHER"]
const TYPES := {
	"war_declared": ["DECLWAROTHER_TITLE", "Declared war", "military"],
	"war_joined": ["ENEMYMILALLHONOUR_TITLE", "Joined war", "diplomacy"],
	"peace_signed": ["PEACEACCEPTOTHER_TITLE", "Accepted peace", "military"],
	"separate_peace_signed": ["separate_peace", "Separate peace", "military"],
	"alliance_formed": ["MILLALLINVACCEPTOTHER_TITLE", "Accepted military alliance", "military"],
	"alliance_broken": ["MILALLBANOTHER_TITLE", "Broke military alliance", "military"],
	"military_access_granted": ["ACCMILOTHER_TITLE", "Granted military access", "military"],
	"military_access_canceled": ["CANMILOTHE_TITLE", "Canceled military access", "military"],
	"coalition_joined": ["FORMCOALITIONINVACCEPTOTHER_TITLE", "Entered coalition", "military"],
	"coalition_left": ["LEAVECOALITIONOTHER_TITLE", "Left coalition", "military"],
	"claim_fabricated": ["FABRICATECLAIMSTHEM_TITLE", "Fabricated claim", "diplomacy"],
	"subject_changed": ["SHOW_SUBJECTS", "Subjects", "diplomacy"],
}

static var _catalog: Dictionary = {}
static var _catalog_directory := ""

var _pending: Array[Array] = []
var _blocked: Callable
var _directory: String
var _flags: UiFlagCache
var _stack_slot := 0
var _handled_keys: Dictionary[int, bool] = {}


static func load_catalog() -> Array[Dictionary]:
	var rows := GameSession.assets.message_settings()
	_catalog.clear()
	_catalog_directory = GameSession.game_directory
	for row: Dictionary in rows:
		_catalog[row.id] = row.audiences
	return rows


static func settings_key(id: String, audience: String) -> String:
	return id + ":" + audience


static func settings_routes(id: String, audience: String, defaults: int) -> int:
	var value: Variant = AppSettings.message_delivery.get(settings_key(id, audience), defaults)
	return value & (LOG | POPUP | PAUSE_POPUP | ICON | MAP) if value is int else defaults


static func routes(message: Dictionary) -> int:
	if _catalog.is_empty() or _catalog_directory != GameSession.game_directory:
		load_catalog()
	var kind: String = message.event.type
	var variants: Array = EVENT_MESSAGES.get(kind, [])
	if variants.is_empty():
		return LOG
	var player := GameSession.get_player_country()
	var self_actor: bool = not player.is_empty() and message.actor == player
	var self_target: bool = not player.is_empty() and message.target == player
	if kind == "subject_changed" and message.event.get("kind") == null:
		variants = SUBJECT_RELEASE
	elif kind == "peace_signed" and message.ceded.is_empty() and message.ducats.is_empty() \
			and message.returned_cores.is_empty() and message.annulled_alliances.is_empty():
		variants = WHITE_PEACE
	var address: String = variants[0] if self_actor else (variants[1] if self_target else variants[2])
	if kind == "war_joined" and message.event.get("opposing_leader", "") == player and not player.is_empty():
		address = "ENEMYMILALLHONOURSUBJECT:interesting" if message.event.role == "subject" else "ENEMYMILALLHONOUR:interesting"
	elif kind == "separate_peace_signed" and not self_actor and not self_target and message.bucket == 0:
		address = "PEACEWEINVOLVED:to_me"
	var id := address.get_slice(":", 0)
	var audience := address.get_slice(":", 1)
	if audience.is_empty():
		audience = "interesting" if message.bucket == 1 else "default"
	var defaults: Dictionary = _catalog.get(id, {})
	if not defaults.has(audience):
		# 没有对应原版分组时保留项目既有通知。
		var legacy: Variant = AppSettings.message_delivery.get(kind, LOG)
		return legacy & (LOG | POPUP | PAUSE_POPUP) if legacy is int else LOG
	return settings_routes(id, audience, defaults[audience]) & (LOG | POPUP | PAUSE_POPUP)


static func label_for(definition: Array) -> String:
	var label := GameSession.assets.localisation_source(definition[0])
	return definition[1] if label.is_empty() else label


func setup(directory: String, flags: UiFlagCache, blocked := Callable()) -> void:
	mouse_filter = MOUSE_FILTER_IGNORE
	_directory = directory
	_flags = flags
	_blocked = blocked
	set_process(false)


func enqueue(message: Dictionary, content: Dictionary) -> void:
	_pending.append([message, content])
	if _pending.size() == 1:
		present_next.call_deferred()


func clear() -> void:
	_pending.clear()
	set_process(false)
	for popup: Control in get_children():
		popup.hide()


func handle_key(event: InputEvent, blocked: bool) -> bool:
	if not event is InputEventKey:
		return false
	var key: int = event.keycode
	if not event.pressed:
		return _handled_keys.erase(key)
	var held: bool = event.echo and _handled_keys.has(key)
	if not event.echo:
		_handled_keys.erase(key)
	elif not held:
		return false
	var popup := _front_popup()
	if blocked or popup == null or not popup.is_visible_in_tree():
		return held
	var cancel := event.is_action_pressed("ui_cancel", true)
	var keys: PackedInt32Array = popup.get_meta(HERALD.CONFIRM_KEYS)
	if not cancel and not keys.has(event.get_keycode_with_modifiers()):
		return held
	_handled_keys[key] = true
	if cancel:
		popup.hide()
	else:
		var confirm: Button = popup.get_meta(HERALD.CONFIRM)
		confirm.pressed.emit()
	present_next()
	return true


func _process(_delta: float) -> void:
	present_next()


func present_next() -> void:
	var ready := not _pending.is_empty() and _front_popup() == null
	# 仅存在被其他弹窗挡住的待投递消息时，等待遮挡解除。
	var waiting := ready and _blocked.is_valid() and bool(_blocked.call())
	set_process(waiting)
	if ready and not waiting:
		var entry: Array = _pending.front()
		open(entry[0], entry[1])


func open(message: Dictionary, content: Dictionary) -> void:
	move_to_front()
	if _front_popup() == null:
		_stack_slot = 0
	var popup := HERALD.open(self, _directory, _flags, message, content, settings_requested.emit, _stack_slot)
	_stack_slot += 1
	popup.visibility_changed.connect(func() -> void:
		if not popup.visible:
			popup.queue_free()
			var next := _front_popup()
			if next != null:
				var confirm: Button = next.get_meta(HERALD.CONFIRM)
				confirm.grab_focus()
			elif not _pending.is_empty():
				present_next.call_deferred())
	for index in _pending.size():
		if _pending[index][0].seq == message.seq:
			_pending.remove_at(index)
			break
	presented.emit(message.seq)


func _front_popup() -> Control:
	for index in range(get_child_count() - 1, -1, -1):
		var popup := get_child(index) as Control
		if popup.visible:
			return popup
	return null
