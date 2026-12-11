# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

const SOURCE := "interface/countrytradeview.gui"
const BINDER := "res://scenes/game/binders/eu4_trade_view.gd"

func _initialize() -> void:
	_run.call_deferred()

func _run() -> void:
	var directory := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
	if directory.is_empty():
		var fallback: Control = load(BINDER).new()
		root.add_child(fallback)
		fallback.setup("")
		_finish("" if fallback._fallback_rows != null else "Missing fallback list")
		return
	var game := root.get_node("GameSession")
	var session: AugustusSession = game.session
	var error := session.load_opening(directory)
	if error.is_empty(): error = session.start_game("FRA")
	if error.is_empty(): error = session.start_simulation_runtime(false)
	if not error.is_empty():
		_finish(error)
		return
	var loaded: Dictionary = game.assets.load_ui_document(directory, SOURCE)
	if not loaded.ok:
		_finish("Cannot read stock trade layout")
		return
	var document: Dictionary = loaded.document.duplicate(true)
	var stock := _panel(directory, {})
	if stock._runtime == null:
		_finish("Stock layout fell back")
		return
	var stock_button := _send_button(stock)
	if stock_button == null:
		_finish("No available merchant in the original list")
		return
	var from := stock_button.position
	stock.free()
	for control: Dictionary in document.templates.trade_node_item.children:
		if control.name == "send_merchant":
			control.layout.mode.position.x -= 110
	document.templates.trade_node_item.children = document.templates.trade_node_item.children.filter(
		func(control: Dictionary) -> bool: return control.name != "income_indicator")
	var modified := _panel(directory, document)
	var send := _send_button(modified)
	if send == null or not is_equal_approx(send.position.x, from.x - 110):
		_finish("Send button did not follow the declaration")
		return
	if modified._runtime.view.get_control_in(send.get_parent(), "income_indicator") != null:
		_finish("Optional control was not removed")
		return
	var list: ScrollContainer = modified._runtime.view.get_control("tradenode_list")
	await create_timer(0.4).timeout
	list.ensure_control_visible(send)
	await process_frame
	var center := send.get_global_rect().get_center()
	_click(center + Vector2(110, 0))
	await process_frame
	if modified._merchant_window.visible:
		_finish("Old click position still opens the merchant menu")
		return
	_click(center)
	await process_frame
	if not modified._merchant_window.visible:
		_finish("New click position did not open the merchant menu")
		return
	var action: BaseButton
	for candidate: BaseButton in modified._merchant_window.find_children("*", "BaseButton", true, false):
		if candidate.is_visible_in_tree() and candidate.get_parent().name == "Items":
			action = candidate
			break
	if action == null:
		_finish("Original merchant sheet did not expose an action")
		return
	await process_frame
	_click(action.get_global_rect().get_center())
	if not await _until(func() -> bool: return _has_merchant(session)):
		_finish("Player action did not commit a merchant")
		return
	var node := ""
	for row: Dictionary in session.get_trade_overview():
		if "recall" in row.actions:
			node = row.id
			break
	var receipt: Dictionary = await game.dispatch_command("recall_merchant", {"node": node})
	if not receipt.ok or _has_merchant(session):
		_finish("Recall did not commit: " + str(receipt))
		return
	_finish("")

func _panel(directory: String, document: Dictionary) -> Control:
	root.size = Vector2i(1920, 1080)
	var panel: Control = load(BINDER).new()
	root.add_child(panel)
	panel.setup(directory, null, document)
	panel._refresh()
	return panel

func _send_button(panel: Control) -> BaseButton:
	for button: BaseButton in panel._runtime.view.root.find_children("*", "BaseButton", true, false):
		if button.has_meta("trade_action") and not button.disabled:
			return button
	return null

func _has_merchant(session: AugustusSession) -> bool:
	for row: Dictionary in session.get_trade_overview():
		if "recall" in row.actions:
			return true
	return false

func _click(position: Vector2) -> void:
	var event := InputEventMouseButton.new()
	event.button_index = MOUSE_BUTTON_LEFT
	event.position = position
	event.pressed = true
	root.push_input(event)
	event = event.duplicate()
	event.pressed = false
	root.push_input(event)

func _until(predicate: Callable) -> bool:
	for _frame in 300:
		await process_frame
		if predicate.call(): return true
	return false

func _finish(error: String) -> void:
	if error.is_empty(): print("[M2C_TRADE] PASS")
	else: printerr("[M2C_TRADE] ", error)
	quit(int(not error.is_empty()))
