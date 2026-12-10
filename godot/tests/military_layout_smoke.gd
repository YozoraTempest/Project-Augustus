# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

const ARMY := "res://scenes/game/binders/eu4_army_view.gd"
const REORGANIZATION := "res://scenes/game/binders/eu4_army_reorganization.gd"
const RECRUITMENT := "res://scenes/game/binders/eu4_recruitment_view.gd"
const DISBAND := "res://scenes/game/army_disband_dialog.gd"
const REGIMENT := {"kind_id": "infantry", "kind": "Infantry", "unit": null, "name": "First Regiment", "strength": 1000}

var _failed := false
var _directory := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
var _assets: AugustusAssetBridge


func _initialize() -> void:
	_test.call_deferred()


func _test() -> void:
	if _directory.is_empty():
		_expect(false, "Set AUGUSTUS_TEST_EU4_DIR to the installed EU4 directory")
		quit(1)
		return
	_assets = root.get_node("GameSession").assets
	var fallback_directory := ProjectSettings.globalize_path("res://tests/fixtures/m15_world")
	for script in [ARMY, REORGANIZATION, RECRUITMENT]:
		var panel := _panel(script)
		_expect(not panel.setup("") and not panel.setup(fallback_directory) and not panel.visible,
			"Missing original UI leaves the panel inactive: " + script)
		panel.free()
	await _check_army()
	await _check_reorganization()
	await _check_recruitment()
	await _check_disband(fallback_directory)
	if not _failed:
		print("[MILITARY_LAYOUT_SMOKE] PASS")
	quit(int(_failed))


func _check_army() -> void:
	root.size = Vector2i(1920, 1080)
	var army := _panel(ARMY)
	if not _expect(army.setup(_directory) and army._reorg_ready, "Installed army assets mount with reorganization"):
		army.free()
		return
	army.layout_hud(1.0)
	_expect(army._details.position == Vector2(20, 260) and army._header.position == Vector2(100, 150)
		and army._card_host.position == Vector2(20, 192), "Army panels use the tall authored endpoints and summary slot")
	_expect(army._card_art.texture != null and army._card_art.size == army._card_art.texture.get_size()
		and army._card_art.get_meta("eu4_sprite") == "GFX_unitpanel_bg"
		and army._card_art.get_parent().get_parent() == army._card,
		"Army card retains its unitpanel/actual hierarchy and declared sprite dimensions")
	army._present_rows([REGIMENT])
	var row: Control = army._rows.get_child(0).get_child(0)
	var label: Control = army._view.get_control_in(row, "subunit_name")
	_expect(label.get_rect() == Rect2(34, 8, 192, 32) and row.size == Vector2(360, 50),
		"Regiment name and row geometry are loaded from unitpanel_sub.gui")
	root.size = Vector2i(1280, 720)
	army.layout_hud(1.0)
	_expect(army._details.position == Vector2(20, 230) and army._header.position == Vector2(100, 120)
		and army._card_host.position == Vector2(20, 162)
		and row == army._rows.get_child(0).get_child(0), "Compact rule moves existing army panels without replacing rows")
	army.free()

	var main := _document("unitpanel_main")
	var card := _document("unitpanel_card")
	var sub := _document("unitpanel_sub")
	var list := _child(main.templates.single_unitpanel, "subunitlist")
	list.layout.mode.position.x += 12
	list.layout.mode.size.y += 16
	card.templates.unitpanel.layout.mode.size.y = 105
	card.templates.unitpanel.layout.mode.hide_position.x = -1020
	var actual := _child(card.templates.unitpanel, "actual")
	actual.layout.mode.position = {"x": 7, "y": 11}
	_child(actual, "unitpanel_bg_pc").layout.mode.position.x = -17
	var entry: Dictionary = sub.templates.subunit_entry
	entry.layout.mode.size.y = 63
	_child(entry, "band_regiment").layout.mode.position.x = -45
	_child(entry, "subunit_name").layout.mode.position.x += 11
	army = _panel(ARMY)
	if not _expect(army._mount(_directory, main, card, sub), "Modified army templates mount"):
		army.free()
		return
	army.layout_hud(1.0)
	army._present_rows([REGIMENT])
	row = army._rows.get_child(0).get_child(0)
	label = army._view.get_control_in(row, "subunit_name")
	_expect(army._list.position.x == 17 and army._list.size.y == 316 and row.position.x == 45
		and row.get_parent().custom_minimum_size.y == 63 and label.position.x == 45,
		"Army respects the changed list, negative row artwork, text offset and row height")
	_expect(army._right_card.get_parent().position == Vector2(0, 92) and army._make_selection_card(1).get_parent().custom_minimum_size.y == 105,
		"Multi-selection uses the changed card height while draft cards keep their own original step")
	_expect(army._card_art.get_parent().position == Vector2(7, 11), "Changed actual parent moves the live card's artwork and controls")
	army.show()
	army._set_panel_mode(false)
	_expect(army.WINDOW_MOTION.current_offset(army._card_host) == Vector2(-520, 0)
		and army.WINDOW_MOTION.current_offset(army._details) == Vector2(-470, 0),
		"Standalone card and detail use their own authored animation endpoints")
	army.WINDOW_MOTION.set_immediate(army._card_host, true)
	army._army = {"name": "First Army", "province_name": "Paris", "morale_ratio": 1.0, "morale_tooltip": "", "regiments": [REGIMENT]}
	army._can_reorganize = true
	army._toggle_reorganization()
	_expect(army._card_host.position == Vector2(0, 130) and not army._header.visible,
		"Draft cards use the authored start without the normal selection header overlapping")
	root.size = Vector2i(960, 600)
	army.layout_hud(1.0)
	var draft_art := _screen_rect(army._reorg._background)
	var card_art := _screen_rect(army._card_art)
	_expect(draft_art.position.x >= card_art.end.x - 0.01 and draft_art.end.x <= 961
		and draft_art.position.y >= -1 and draft_art.end.y <= 601,
		"Compact reorganization keeps the draft next to the summary on screen (%s, %s)" % [draft_art, card_art])
	_expect(army._reorg.position == Vector2.ZERO and draft_art.position.is_equal_approx(
		Vector2(480, 300) + Vector2(-315, -310) * army._reorg._ui.scale), "Compact fit keeps the original center anchor")
	army.free()


func _check_reorganization() -> void:
	root.size = Vector2i(1920, 1080)
	var reorg := _panel(REORGANIZATION)
	if not _expect(reorg.setup(_directory), "Installed reorganization templates mount"):
		reorg.free()
		return
	var art: Rect2 = reorg.fit_window(Vector2(1920, 1080), 1.0)
	_expect(art == Rect2(645, 230, 762, 565)
		and reorg._ui.find_named("select_button_left").get_rect() == Rect2(80, 523, 202, 32),
		"Original reorganization window centers and uses the original button geometry")
	reorg.begin({"name": "First Army", "regiments": [REGIMENT]})
	var row: Control = reorg._rows[0][0]
	var requests: Array = []
	reorg.commit_requested.connect(func(indices: PackedInt32Array, select_right: bool) -> void:
		requests.append([indices, select_right]))
	var select_right: Button = reorg._ui.find_named("select_button_right")
	_expect(select_right.disabled, "The empty destination cannot be selected before transferring a regiment")
	reorg._ui.find_named("transferbutton", row).pressed.emit()
	_expect(not select_right.disabled, "The destination becomes selectable after transfer")
	select_right.pressed.emit()
	_expect(reorg.summaries[0].count == 0 and reorg.summaries[1].strength == 1000
		and requests == [[PackedInt32Array([0]), true]], "Transfer and select preserve regiment identity and draft commit")
	reorg.free()

	var main := _document("reorg_window_main")
	var panel: Dictionary = main.templates.reorg_window
	panel.layout.mode.position.x += 34
	panel.layout.mode.size.x += 50
	var background := _child(panel, "reorg_bg")
	background.layout.mode.size = {"x": 810, "y": 580}
	var sub := _document("reorg_window_sub")
	for spec: Dictionary in sub.roots:
		if spec.name == "unitlist_start":
			spec.layout.mode.position = {"x": 17, "y": 140}
	var entry: Dictionary = sub.templates.reorg_entry_right
	entry.layout.mode.size.y = 47
	var arrow := _child(entry, "transferbutton")
	var old_arrow_pos := Vector2(float(arrow.layout.mode.position.x), float(arrow.layout.mode.position.y))
	arrow.layout.mode.position.x = -41
	arrow.layout.mode.position.y += 12
	reorg = _panel(REORGANIZATION)
	if not _expect(reorg._mount(main, sub), "Modified reorganization templates mount"):
		reorg.free()
		return
	art = reorg.fit_window(Vector2(1920, 1080), 1.0)
	_expect(art == Rect2(679, 230, 810, 580) and reorg._ui.find_named("select_button_left").position.x == 105,
		"Changed panel size updates the centered button reference")
	_expect(reorg.draft_positions.get("unitlist_start") == Vector2(17, 140), "Draft positions are loaded from the modified original positionType")
	reorg.begin({"name": "First Army", "regiments": []}, {"name": "Second Army", "regiments": [REGIMENT]})
	await process_frame
	var right: ScrollContainer = reorg._lists[1]
	row = reorg._rows[1][0]
	var transfer: Button = reorg._ui.find_named("transferbutton", row)
	_expect(right.get_global_rect().encloses(transfer.get_global_rect()) and row.get_parent().custom_minimum_size.y == 47
		and right.position.x + row.position.x == 407, "Shifted transfer button stays usable without moving the regiment anchor")
	var new_arrow_rect := _screen_rect(transfer)
	var shift := transfer.position - old_arrow_pos
	_click(root, new_arrow_rect.position - shift + Vector2.ONE * 3)
	_expect(reorg.summaries[1].count == 1, "The original arrow location no longer transfers a regiment")
	_click(root, new_arrow_rect.get_center())
	_expect(reorg.summaries[0].count == 1 and reorg.summaries[1].count == 0,
		"Clicking the moved transfer button changes the actual draft")
	reorg.free()


func _check_recruitment() -> void:
	var recruit := _panel(RECRUITMENT)
	if not _expect(recruit.setup(_directory), "Installed recruitment templates mount"):
		recruit.free()
		return
	_expect(recruit._ui.focus.position == Vector2(28, 137)
		and recruit._offers.infantry.position + recruit._offers.infantry.get_parent().position == Vector2(0, 4)
		and recruit._offers.artillery.position + recruit._offers.artillery.get_parent().position == Vector2(0, 92)
		and recruit._queue.get_parent().get_rect() == Rect2(0, 267, 433, 144),
		"Recruitment uses the original province subtree, offer positions and queue dimensions")
	recruit.free()

	var source := _document("provinceview")
	var province := _child(source.templates.provinceview, "province_window")
	var army := _child(province, "build_army_view")
	province.layout.mode.position.x += 19
	army.layout.mode.position.y += 13
	_child(army, "buildqueue").layout.mode.size.y = 159
	for spec: Dictionary in source.roots:
		if spec.name == "build_unit":
			spec.layout.mode.position = {"x": 8, "y": 12}
		if spec.name == "build_unit_offset":
			spec.layout.mode.position = {"x": 3, "y": 53}
	var entry: Dictionary = source.templates.queue_entry
	entry.layout.mode.size.y = 42
	entry.layout.mode.position = {"x": 5, "y": 2}
	_child(entry, "subunit_date").layout.mode.position.x = 267
	source.templates.unit.layout.mode.size.y = 49
	_child(source.templates.unit, "unit_name").layout.mode.position.x = 62
	recruit = _panel(RECRUITMENT)
	if not _expect(recruit._mount(_directory, source), "Modified recruitment templates mount"):
		recruit.free()
		return
	_expect(recruit._ui.focus.get_global_rect().position == Vector2(39, 637)
		and recruit._offers.artillery.position + recruit._offers.artillery.get_parent().position == Vector2(14, 118)
		and recruit._queue.get_parent().size.y == 159,
		"Recruitment follows changed ancestor offsets, offer position/step and queue height")
	var offer: Control = recruit._offers.artillery
	_expect(offer.size.y == 49 and recruit._ui.find_named("unit_name", offer).position.x == 66,
		"Recruitment offer height and label follow the edited unit template")
	var order := {"id": 2, "kind_id": "infantry", "queued": true, "can_cancel": true,
		"progress": 0, "days_remaining": 20, "started_on": "1444.11.11", "completes_on": "1444.12.01",
		"refund_cost": 5, "refund_manpower": 500}
	recruit._fill_queue([order])
	var row: Control = recruit._orders[2]
	var date: Control = recruit._ui.find_named("subunit_date", row)
	_expect(row.get_parent().custom_minimum_size.y == 42 and row.position == Vector2(5, 2)
		and date.position.x == 267 and row.get_node("CancelMark").visible,
		"Queue row height, date position and cancel affordance use the changed template")
	recruit._fill_queue([])
	_expect(recruit._queue.get_child_count() == 0, "Removing a queue order removes its row")
	var closed: Array = []
	recruit.close_requested.connect(func() -> void: closed.append(true))
	recruit.show()
	recruit._ui.find_named("back_button").pressed.emit()
	_expect(closed == [true] and not recruit.visible, "Recruitment's back button closes the mounted view")
	recruit.free()

	var host := Control.new()
	root.add_child(host)
	host.position = Vector2(103, 58)
	host.size = Vector2(475, 480)
	host.scale = Vector2(0.8, 0.8)
	recruit = _panel(RECRUITMENT)
	if _expect(recruit._mount(_directory, source, host), "Recruitment mounts under the live province host"):
		recruit.show()
		var back: Control = recruit._ui.find_named("back_button")
		var expected := host.get_global_transform() * (Vector2(28, 150) + back.position)
		_expect(recruit.get_parent() == host and back.get_global_rect().position.is_equal_approx(expected),
			"Live recruitment uses a single province ancestor and inherits its scale")
		var closed_live: Array = []
		recruit.close_requested.connect(func() -> void: closed_live.append(true))
		await process_frame
		_click(root, _screen_rect(back).get_center())
		_expect(closed_live == [true] and not recruit.visible, "Scaled original back button closes recruitment by screen hit: %s, target %s" % [root.gui_get_hovered_control(), _screen_rect(back)])
	host.free()


func _check_disband(fallback_directory: String) -> void:
	var session := root.get_node("GameSession")
	var original: String = session.game_directory
	var dialog: ConfirmationDialog = load(DISBAND).new()
	dialog.process_mode = Node.PROCESS_MODE_ALWAYS
	dialog.hide()
	root.add_child(dialog)
	var requests: Array[int] = []
	dialog.army_disband_requested.connect(func(id: int) -> void: requests.append(id))
	session.game_directory = _directory
	dialog._open_confirmation(41, "First Army · Paris")
	var stock: Window = dialog._stock
	if _expect(is_instance_valid(stock) and stock.visible and paused, "Disband mounts a paused original confirmation"):
		_expect(not dialog.visible and stock.name == "DefaultConfirm", "Disband uses DefaultConfirm instead of the fallback")
		stock.close_requested.emit()
		_expect(not paused and requests.is_empty(), "Closing stock confirmation restores time without disbanding")
		await process_frame
		dialog._open_confirmation(42, "Second Army · Paris")
		stock = dialog._stock
		var shortcut := InputEventKey.new()
		shortcut.keycode = KEY_C
		shortcut.pressed = true
		stock.window_input.emit(shortcut)
		_expect(not paused and requests == [42], "Original confirmation shortcut submits the captured army once")
		if stock.visible:
			stock.hide()
	session.game_directory = fallback_directory
	dialog._open_confirmation(43, "Third Army · Paris")
	_expect(dialog.visible and paused and dialog.dialog_text == "Third Army · Paris", "Missing original assets use the native confirmation")
	dialog.hide()
	_expect(not paused and requests == [42], "Native cancel restores time without submitting")
	dialog.free()
	session.game_directory = original


func _click(window: Window, point: Vector2) -> void:
	var motion := InputEventMouseMotion.new()
	motion.position = point
	window.push_input(motion, true)
	for down in [true, false]:
		var click := InputEventMouseButton.new()
		click.position = point
		click.button_index = MOUSE_BUTTON_LEFT
		click.pressed = down
		window.push_input(click, true)


func _screen_rect(control: Control) -> Rect2:
	return control.get_global_transform_with_canvas() * Rect2(Vector2.ZERO, control.size)


func _panel(path: String) -> Control:
	var panel: Control = load(path).new()
	root.add_child(panel)
	return panel


func _document(file: String) -> Dictionary:
	return _assets.load_ui_document(_directory, "interface/" + file + ".gui").document.duplicate(true)


func _child(spec: Dictionary, name: String) -> Dictionary:
	for child: Dictionary in spec.children:
		if child.name == name:
			return child
	return {}


func _expect(condition: bool, message: String) -> bool:
	if not condition:
		_failed = true
		push_error(message)
	return condition
