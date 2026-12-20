# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const StockDialog := preload("res://scenes/save/stock_dialog.gd")

var _dialog: Window
var _pending := false


func dismiss() -> void:
	if is_instance_valid(_dialog):
		_dialog.hide()
	_dialog = null


func confirm(host: Control, kind: String, item: Dictionary, refresh: Callable) -> void:
	if _pending or is_instance_valid(_dialog) or not host.is_visible_in_tree() or not item.has("order"):
		return
	GameSession.ui_tooltip_manager.end_hover_within(host)
	var apply := _submit.bind(host, kind, item, refresh)
	var body := str(item.get("confirm", item.tip))
	_dialog = StockDialog.open(host, item.title, body, apply)
	if _dialog == null:
		var fallback := ConfirmationDialog.new()
		fallback.title = item.title
		for segment: Dictionary in GameSession.assets.compile_rich_text(body):
			if segment.kind == "plain":
				fallback.dialog_text += segment.text
			elif segment.kind == "concept":
				fallback.dialog_text += segment.label
		fallback.confirmed.connect(apply)
		fallback.visibility_changed.connect(func() -> void:
			if not fallback.visible:
				fallback.queue_free())
		host.add_child(fallback)
		_dialog = fallback
		fallback.popup_centered()


func _submit(host: Control, kind: String, item: Dictionary, refresh: Callable) -> void:
	if _pending or not host.is_visible_in_tree():
		return
	_pending = true
	var result := await GameSession.dispatch_command(kind, item.order)
	_pending = false
	if not is_instance_valid(host) or not host.is_inside_tree():
		return
	refresh.call()
	if not result.ok and host.is_visible_in_tree() and item.order.epoch == GameSession.session.get_ui_read_version().epoch:
		StockDialog.open_notice(host, item.title, result.message)
