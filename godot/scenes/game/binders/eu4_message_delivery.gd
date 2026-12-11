# SPDX-License-Identifier: GPL-3.0-only
extends Node

const STOCK_DIALOG := preload("res://scenes/save/stock_dialog.gd")
const LOG := 1
const POPUP := 2
const PAUSE_POPUP := 4
const ROUTES := {
	LOG: ["LOG_SETTING_LOG", "Display in log", "log"],
	POPUP: ["LOG_SETTING_POPUP", "Open popup window", "dialog"],
	PAUSE_POPUP: ["LOG_SETTING_PAUSE", "Popup and Pause", "pause"],
}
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

var _pending: Array[Array] = []
var _popup: Window


static func routes(kind: String) -> int:
	var value: Variant = AppSettings.message_delivery.get(kind, LOG)
	return value & (LOG | POPUP | PAUSE_POPUP) if value is int else LOG


static func label_for(definition: Array) -> String:
	var label := GameSession.assets.localisation_source(definition[0])
	return definition[1] if label.is_empty() else label


func enqueue(title: String, detail: String) -> void:
	_pending.append([title, detail])


func clear() -> void:
	_pending.clear()
	if is_instance_valid(_popup):
		_popup.hide()


func present_next() -> void:
	if _pending.is_empty() or is_instance_valid(_popup):
		return
	var entry: Array = _pending.pop_front()
	_popup = STOCK_DIALOG.open(self, entry[0], entry[1])
	if _popup != null:
		return
	var fallback := AcceptDialog.new()
	_popup = fallback
	fallback.title = entry[0]
	var text := ""
	for segment: Dictionary in GameSession.assets.compile_rich_text(entry[1]):
		if segment.kind == "plain":
			text += segment.text
	fallback.dialog_text = text
	fallback.exclusive = true
	fallback.transient = true
	fallback.process_mode = Node.PROCESS_MODE_ALWAYS
	fallback.visibility_changed.connect(func() -> void:
		if not fallback.visible:
			fallback.queue_free())
	add_child(fallback)
	fallback.popup_centered()
