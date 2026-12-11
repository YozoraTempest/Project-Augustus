# SPDX-License-Identifier: GPL-3.0-only
extends Node

signal settings_requested
signal presented(seq: int)

const STOCK_DIALOG := preload("res://scenes/save/stock_dialog.gd")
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
var _popup: Window
var _directory: String
var _flags: UiFlagCache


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


func setup(directory: String, flags: UiFlagCache) -> void:
	_directory = directory
	_flags = flags


func enqueue(message: Dictionary, content: Dictionary) -> void:
	_pending.append([message, content])


func clear() -> void:
	_pending.clear()
	close()


func close() -> bool:
	if not is_instance_valid(_popup) or not _popup.visible:
		return false
	_popup.hide()
	return true


func present_next() -> void:
	if not _pending.is_empty() and (not is_instance_valid(_popup) or not _popup.visible):
		var entry: Array = _pending.front()
		open(entry[0], entry[1])


func open(message: Dictionary, content: Dictionary) -> void:
	var popup := _open_window(message, content)
	if popup == null:
		return
	close()
	_popup = popup
	for index in _pending.size():
		if _pending[index][0].seq == message.seq:
			_pending.remove_at(index)
			break
	presented.emit(message.seq)


func _open_window(message: Dictionary, content: Dictionary) -> Window:
	var popup := HERALD.open(self, _directory, _flags, message, content, settings_requested.emit)
	if popup != null:
		return popup
	var detail := "%s\n%s" % [message.date, content.detail]
	popup = STOCK_DIALOG.open_announcement(self, content.title, detail)
	if popup != null:
		return popup
	var fallback := AcceptDialog.new()
	fallback.title = content.title
	var text := ""
	for segment: Dictionary in GameSession.assets.compile_rich_text(detail):
		if segment.kind == "plain":
			text += segment.text
		elif segment.kind == "concept":
			text += segment.label
	fallback.dialog_text = text
	fallback.exclusive = false
	fallback.transient = true
	fallback.process_mode = Node.PROCESS_MODE_ALWAYS
	fallback.visibility_changed.connect(func() -> void:
		if not fallback.visible:
			fallback.queue_free())
	add_child(fallback)
	fallback.popup_centered()
	return fallback if fallback.visible else null
