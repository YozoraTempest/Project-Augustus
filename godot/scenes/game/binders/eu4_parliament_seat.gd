# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const StockDialog := preload("res://scenes/save/stock_dialog.gd")

var _ui: UiRuntime
var _action: Callable
var _add: Button
var _held: Control
var _quote := {}
var _confirmation: Window
var _pending := false


func _init(ui: UiRuntime, action: Callable) -> void:
	_ui = ui
	_action = action
	var header := ui.view.get_control("top_section_window")
	_add = ui.view.get_control_in(header, "add_parliament") as Button
	_held = ui.view.get_control_in(header, "have_parliament")
	if _add != null:
		_add.pressed.connect(_confirm)
	clear()


func clear() -> void:
	if is_instance_valid(_confirmation):
		_confirmation.hide()
	_quote = {}
	for control in [_add, _held]:
		if control != null:
			control.hide()
			GameSession.ui_tooltip_manager.end_hover_within(control)


func present(province: Dictionary, state_open: bool) -> void:
	if state_open or province.get("kind") != "land" or province.get("owner") != GameSession.get_player_country():
		clear()
		return
	_update(GameSession.session.get_parliament_seat_quote(province.id))


func _update(next: Dictionary) -> void:
	if next != _quote:
		clear()
		_quote = next
	if _quote.is_empty():
		return
	var control := _held if _quote.seated else _add
	if control == null:
		return
	control.show()
	if control == _add:
		_add.disabled = _pending or not _quote.has("order")
	GameSession.ui_tooltip_manager.set_text_tooltip(control, _quote.title + "\n" + _quote.detail)


func _confirm() -> void:
	if _pending or is_instance_valid(_confirmation) or not _quote.has("order"):
		return
	GameSession.ui_tooltip_manager.end_hover_within(_add)
	var apply := _submit.bind(_quote.order)
	_confirmation = StockDialog.open(_ui, _quote.title, _quote.detail, apply, _closed)
	if _confirmation == null:
		var fallback := ConfirmationDialog.new()
		fallback.title = _quote.title
		fallback.dialog_text = _quote.detail
		fallback.confirmed.connect(apply)
		fallback.visibility_changed.connect(func() -> void:
			if not fallback.visible:
				_closed()
				fallback.queue_free())
		_ui.add_child(fallback)
		_confirmation = fallback
		fallback.popup_centered()


func _closed() -> void:
	_confirmation = null


func _submit(order: Dictionary) -> void:
	if _pending or order != _quote.get("order") or not _add.is_visible_in_tree():
		return
	_pending = true
	_add.disabled = true
	await _action.call("assign_parliament_seat", order)
	_pending = false
	if is_instance_valid(_add) and not _quote.is_empty():
		_update(GameSession.session.get_parliament_seat_quote(_quote.province))
