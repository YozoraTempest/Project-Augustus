# SPDX-License-Identifier: GPL-3.0-only
extends ConfirmationDialog

signal army_disband_requested(army_id: int)

const STOCK_DIALOG := preload("res://scenes/save/stock_dialog.gd")

var _army_id := 0
var _opened := false
var _was_paused := false
var _stock: Window


func _ready() -> void:
	confirmed.connect(_confirm)
	visibility_changed.connect(func():
		if not visible:
			_restore_processing())


func open_for_army(backend: AugustusSession, army_id: int) -> String:
	var info := backend.get_army_disband_info(army_id)
	if not info.error.is_empty():
		return info.error
	var confirmation := PackedStringArray([
		"%s · %s" % [info.name, info.province_name],
		_text("CONFIRM_DISBAND_DESC"),
		"",
		"%s %d" % [_text("UV_REGIMENTS"), info.regiment_count],
		_text("MIL_SCORE_MEN").replace("$VAL$", str(info.strength)).strip_edges(),
		"%s (%s): −%s" % [_text("EXPENSEAM"), _text("MONTHLY"), info.monthly_maintenance],
		_text("DISBAND_UNIT_RETURN_MANPOWER").replace("$NUMBER|Y$", str(info.manpower_returned)),
	])
	_open_confirmation(army_id, "\n".join(confirmation))
	return ""


func _open_confirmation(army_id: int, message: String) -> void:
	# 固定本次确认的军队编号，防止界面刷新后误操作另一支军队。
	_army_id = army_id
	_was_paused = get_tree().paused
	_opened = true
	get_tree().paused = true
	var modal_title := _text("CONFIRM_DISBAND_TITLE")
	_stock = STOCK_DIALOG.open(get_parent(), modal_title, message, army_disband_requested.emit.bind(army_id), _restore_processing)
	if _stock != null:
		return
	title = modal_title
	ok_button_text = _text("DISBAND_UNIT")
	cancel_button_text = _text("CANCEL")
	dialog_text = message
	get_label().autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	popup_centered(Vector2i(480, 0))


static func _text(key: String) -> String:
	var plain := ""
	for segment: Dictionary in GameSession.assets.localise_rich_text(key):
		if segment.kind == "plain":
			plain += segment.text
	return plain


func _confirm() -> void:
	# 保持场景暂停直到命令完成，再关闭窗口并清除本次目标。
	army_disband_requested.emit(_army_id)
	hide()


func _restore_processing() -> void:
	if _opened:
		get_tree().paused = _was_paused
		_opened = false
		_army_id = 0


func _exit_tree() -> void:
	_restore_processing()
	if is_instance_valid(_stock):
		_stock.hide()
