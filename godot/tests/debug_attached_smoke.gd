# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

static func run(tree: SceneTree, expect: Callable) -> bool:
	# The preceding smoke checks queue node deletion at the end of the frame.
	await tree.process_frame
	var host := tree.root.get_node("GameSession")
	var session: AugustusSession = host.session
	var directory := ProjectSettings.globalize_path("user://debug-test-%s-%s" % [OS.get_process_id(), Time.get_ticks_usec()])
	var panel := UiRuntime.new()
	panel.name = "DebugTestPanel"
	tree.root.add_child(panel)
	var previous_scene := tree.current_scene
	tree.current_scene = panel
	var clicks: Array[String] = []
	var changes: Array[Variant] = []
	var button := Button.new()
	button.pressed.connect(func() -> void: clicks.append("click"))
	_add(panel, button, "take_loan")
	var toggle := CheckBox.new()
	toggle.toggled.connect(func(value: bool) -> void: changes.append(value))
	_add(panel, toggle, "toggle")
	var slider := HSlider.new()
	slider.value_changed.connect(func(value: float) -> void: changes.append(value))
	_add(panel, slider, "range")
	var text := LineEdit.new()
	text.text_changed.connect(func(value: String) -> void: changes.append(value))
	_add(panel, text, "text")
	var rich_text := RichTextLabel.new()
	rich_text.clear()
	rich_text.add_text("Treasury: ")
	rich_text.add_text("500")
	_add(panel, rich_text, "treasury")
	var list := ItemList.new()
	list.add_item("France")
	list.set_item_metadata(0, "FRA")
	list.item_selected.connect(func(value: int) -> void: changes.append(value))
	_add(panel, list, "country_list")
	panel.view = UiView.new(panel)
	var scene := tree.current_scene
	expect.call(UiInspector.ui_list_panels(scene).size() == 1, "active debug panel is listed")
	var inspection := UiInspector.ui_inspect(scene, ".", "take_loan")
	expect.call(inspection.get("control", {}).get("name") == "take_loan", "UI inspector resolves eu4_name")
	var treasury := UiInspector.ui_inspect(scene, ".", "treasury")
	expect.call(treasury.get("control", {}).get("text") == "Treasury: 500", "UI inspector reads the rendered rich text")
	for operation: Array in [["take_loan", "click", null], ["toggle", "toggle", true], ["range", "set_range", 15], ["text", "set_text", "FRA"], ["country_list", "select_list_item", "FRA"]]:
		expect.call(UiDriver.ui_action(scene, ".", operation[0], operation[1], operation[2]).ok, "UI driver " + operation[1])
	expect.call(clicks == ["click"] and changes == [true, 15.0, "FRA", 0], "UI driver emits the real control signals")
	button.hide()
	expect.call(UiDriver.ui_action(scene, ".", "take_loan", "click").get("error_code") == "ui.control_hidden", "hidden controls cannot be activated")
	button.show()
	button.disabled = true
	expect.call(UiDriver.ui_action(scene, ".", "take_loan", "click").get("error_code") == "ui.control_disabled", "disabled controls cannot be activated")
	button.disabled = false
	expect.call(UiDriver.ui_action(scene, ".", "missing", "click").get("error_code") == "ui.control_not_found", "missing controls return a stable error")
	expect.call(not session.is_debug_enabled() and session.exec_console_line("cash").error_code == "debug.disabled", "production debug commands are disabled")
	expect.call(host.mount_debug_console() == null and session.complete_debug_command("ad").is_empty(),
		"production does not mount debug UI or enumerate commands")
	expect.call(session.get_tooltip("debug.province", {"province_id": 1}).is_empty(), "debug tooltips are gated")
	expect.call(host.start_debug_ipc(directory) == "debug.disabled" and not FileAccess.file_exists(directory.path_join("ipc.json")), "production has no IPC listener")
	session.set_debug_enabled(true)
	var console: CanvasLayer = host.mount_debug_console()
	var runtime: UiRuntime = console.runtime
	var badge := runtime.view.get_control("DebugBadge")
	var console_panel := runtime.view.get_control("console_panel")
	expect.call(runtime.source_file == "native://debug_console" and not console_panel.visible and not badge.visible,
		"UiSpec mounts the console and untainted badge hidden")
	_key(tree.root, KEY_F10)
	var input := runtime.view.get_control("command") as LineEdit
	var output := runtime.view.get_control("output") as RichTextLabel
	expect.call(console_panel.visible and input.has_focus(), "F10 opens the UiSpec console and focuses its input")
	_key(tree.root, KEY_QUOTELEFT)
	expect.call(not console_panel.visible, "backtick hides the console")
	_key(tree.root, KEY_F10)
	input.text = "hel"
	_key(tree.root, KEY_TAB)
	expect.call(input.text == "help ", "Tab completes a command prefix from the console grammar")
	_key(tree.root, KEY_ENTER)
	expect.call(output.get_parsed_text().begins_with("> help"), "Enter executes the UiSpec command action")
	input.text = "draft"
	_key(tree.root, KEY_UP)
	expect.call(input.text == "help", "Up recalls a submitted command")
	_key(tree.root, KEY_DOWN)
	expect.call(input.text == "draft", "Down restores the unsent draft")
	input.text = "missing_command"
	_key(tree.root, KEY_ENTER)
	expect.call(output.get_parsed_text().contains("session.not_started"), "console errors reach the log through UiFeedbackBus")
	var content_dir := directory.path_join("opening")
	var load_error := _opening(content_dir, session)
	expect.call(load_error.is_empty(), "debug opening loads: " + load_error)
	if load_error.is_empty():
		expect.call(session.start_game("FRA").is_empty(), "debug opening starts")
		var context: UiDataContext = host.ui_root_context.create_child("debug_test")
		context.subscribe("finances", "player")
		panel.bind_sheet({"BINDINGS": {"treasury": {"text": "finances.treasury"}}}, context)
		await tree.process_frame
		await tree.process_frame
		var date_before: String = session.get_clock_state().get("date", "")
		for days: int in [-1, 5_000_000_000]:
			var invalid := session.advance_days(days, PackedStringArray())
			expect.call(not invalid.ok and invalid.get("error_code") == "advance.invalid_days", "debug advance rejects %d days" % days)
		expect.call(session.get_clock_state().get("date") == date_before, "invalid debug advance leaves the date unchanged")
		expect.call(session.start_simulation_runtime(tree.paused).is_empty(), "live debug runtime starts")
		var before: Dictionary = session.get_country_finances("FRA")
		var cash: Dictionary = await host.exec_debug_line("cash 500")
		var adm: Dictionary = session.dispatch_debug_command("add_power", {"kind": "adm", "amount": 30})
		var after: Dictionary = session.get_country_finances("FRA")
		expect.call(cash.ok and adm.ok and after.get("treasury") != before.get("treasury"), "cash and adm commands change session resources")
		expect.call(session.is_debug_tainted() and badge.visible, "debug taint updates the DEBUG badge")
		input.text = "help"
		_key(tree.root, KEY_ENTER)
		await _wait_until(tree, func() -> bool: return output.get_parsed_text().contains("usage"))
		expect.call(output.get_parsed_text().contains("usage"), "console help displays a JSON result")
		var stability: Dictionary = await host.exec_debug_line("stability -1")
		expect.call(stability.ok, "test province has an unrest modifier source")
		_check_hover(tree, host, console, panel, expect)
		var advance: Dictionary = await host.exec_debug_line("advance 2")
		expect.call(advance.ok and session.get_clock_state().date == "1444.11.13", "console advances the clock")
		var advanced_days: Variant = advance.get("data", {}).get("outcome", {}).get("days")
		expect.call(advanced_days is int and advanced_days == 2, "console receipts preserve integer fields")
		var step := UiDriver.ui_action(scene, "DebugConsolePanel", "step_day", "click")
		await _wait_until(tree, func() -> bool: return session.get_clock_state().date == "1444.11.14")
		expect.call(step.ok and session.get_clock_state().date == "1444.11.14", "UiSpec +1d action advances the live clock")
		var observe: Dictionary = await host.exec_debug_line("observe")
		expect.call(observe.ok and host.is_started() and session.get_player_country().is_empty(), "observe keeps the live game running")
	expect.call(host.start_debug_ipc(directory).is_empty(), "enabled Godot IPC listens")
	var discovery: Variant = JSON.parse_string(FileAccess.get_file_as_string(directory.path_join("ipc.json")))
	if discovery is Dictionary:
		var unauthorized := await _rpc(tree, discovery, "debug_exec", {"line":"help"}, false)
		expect.call(unauthorized.get("http") == 401, "Godot IPC rejects requests without a token: %s" % unauthorized)
		var invalid_advance := await _rpc(tree, discovery, "advance", {"days": -1})
		expect.call(invalid_advance.get("ok") == false and invalid_advance.get("error_code") == "advance.invalid_days", "Godot IPC rejects negative days")
		var command := await _rpc(tree, discovery, "debug_exec", {"line":"help"})
		expect.call(command.get("ok") == true, "Godot frame pump dispatches debug_exec: %s" % command)
		var advance := await _rpc(tree, discovery, "advance", {"days": 1})
		var status := await _rpc(tree, discovery, "status", {})
		expect.call(advance.get("ok") == true and status.get("data", {}).get("clock", {}).get("date") == "1444.11.15",
			"IPC advance replies after the new date is committed")
		var inspect := await _rpc(tree, discovery, "ui_inspect", {"panel_id":".", "control_name":"take_loan"})
		expect.call(inspect.get("data", {}).get("control", {}).get("name") == "take_loan", "Godot frame pump dispatches ui_inspect: %s" % inspect)
		var console_inspection := await _rpc(tree, discovery, "ui_inspect", {"panel_id":"DebugConsolePanel", "control_name":"DebugBadge"})
		var badge_bindings: Dictionary = console_inspection.get("data", {}).get("control", {}).get("bindings", {})
		expect.call(badge_bindings.get("visible", [{}])[0].get("path") == "console.tainted",
			"attached inspection discovers the mounted console and its badge binding")
		var action := await _rpc(tree, discovery, "ui_action", {"panel_id":".", "control_name":"take_loan", "op":"click"})
		expect.call(action.get("ok") == true and clicks.size() == 2, "Godot frame pump dispatches ui_action and emits pressed")
		var saved := await _rpc(tree, discovery, "session_save", {"path":"debug.augustus"})
		expect.call(saved.get("ok") == true, "Godot saves the tainted observer session")
		var loaded := await _rpc(tree, discovery, "session_load", {"path":"debug.augustus"})
		expect.call(loaded.get("data", {}).get("debug_tainted") == true and badge.visible, "taint and badge survive session_load: %s" % loaded)
		var rejected := await _rpc(tree, discovery, "session_save", {"path":"../out.augustus"})
		expect.call(rejected.get("error_code") == "save.invalid_path", "attached saves stay inside the debug saves directory")
	else:
		expect.call(false, "Godot IPC publishes its discovery file")
	host.stop_debug_ipc()
	expect.call(not FileAccess.file_exists(directory.path_join("ipc.json")), "stopping Godot IPC removes the discovery file")
	host.clear_game()
	session.set_debug_enabled(false)
	host.remove_child(console)
	host._debug_console = null
	console.free()
	tree.current_scene = previous_scene
	panel.free()
	await tree.process_frame
	_remove_test_directory(directory)
	if not Node.get_orphan_node_ids().is_empty():
		Node.print_orphan_nodes()
	expect.call(Node.get_orphan_node_ids().is_empty(), "attached debug test leaves zero orphan nodes")
	return true

static func _wait_until(tree: SceneTree, condition: Callable) -> void:
	var deadline := Time.get_ticks_msec() + 2000
	while not condition.call() and Time.get_ticks_msec() < deadline:
		await tree.process_frame

static func _key(window: Window, code: Key) -> void:
	var event := InputEventKey.new()
	event.keycode = code
	event.physical_keycode = code
	event.pressed = true
	window.push_input(event)

static func _check_hover(tree: SceneTree, host: Node, console: CanvasLayer, panel: UiRuntime, expect: Callable) -> void:
	var hover := console.get_node("DebugHover")
	var manager: UiTooltipManager = host.ui_tooltip_manager
	var source := Control.new()
	panel.add_child(source)
	source.size = Vector2(48, 48)
	_key(tree.root, KEY_F9)
	expect.call(hover.is_processing(), "F9 activates debug hover")
	hover._update_province(source, 1)
	var tip := manager.inspect()
	expect.call(tip.get("tooltip_id") == "debug.province", "F9 uses the shared single-layer tooltip")
	if not tip.is_empty():
		expect.call(manager._label.get_parsed_text().contains("Development:"),
			"the debug tooltip shows province simulation data")
		var inspect := UiInspector.ui_inspect(panel, ".", "treasury")
		expect.call(inspect.tooltip.tooltip_id == "debug.province" and inspect.tooltip.rect.has("x"),
			"UiInspector exposes the active tooltip and its rectangle")
		var binding: Dictionary = inspect.control.bindings.text[0]
		var subscription: Dictionary = inspect.data_context_snapshot.subscriptions.finances
		expect.call(binding.path == "finances.treasury" and binding.slice == "finances"
			and binding.revision is int and binding.revision == subscription.revision,
			"UiInspector reports the binding and last applied Slice revision")
	_key(tree.root, KEY_F9)
	expect.call(not hover.is_processing() and manager.inspect().is_empty(), "F9 closes its tooltip and disables hover processing")
	source.free()

static func _add(panel: UiRuntime, control: Control, logical_name: String) -> void:
	control.set_meta("eu4_name", logical_name)
	panel.add_child(control)

static func _rpc(tree: SceneTree, info: Dictionary, method: String, params: Dictionary, authorize := true) -> Dictionary:
	# curl runs separately so GameSession can keep pumping the scene tree while the HTTP call waits.
	var request_file := ProjectSettings.globalize_path("user://debug-request-%d.json" % OS.get_process_id())
	var file := FileAccess.open(request_file, FileAccess.WRITE)
	file.store_string(JSON.stringify({"jsonrpc":"2.0", "id":1, "method":method, "params":params}))
	file.close()
	var args := PackedStringArray(["-sS", "--include", "--max-time", "5", "--noproxy", "*", "-H", "Content-Type: application/json"])
	if authorize:
		args.append_array(["-H", "X-Augustus-Token: " + str(info.token)])
	args.append_array(["--data-binary", "@" + request_file, "http://127.0.0.1:%d/" % int(info.port)])
	var request := Thread.new()
	request.start(_http_request.bind(args))
	while request.is_alive():
		await tree.process_frame
	var received: String = request.wait_to_finish()
	DirAccess.remove_absolute(request_file)
	var split := received.find("\n\n")
	var status := received.get_slice(" ", 1).to_int()
	if status != 200:
		return {"http": status}
	var envelope: Variant = JSON.parse_string(received.substr(split + 2))
	return envelope.get("result", {"rpc_error": envelope.get("error")}) if envelope is Dictionary else {}

static func _http_request(args: PackedStringArray) -> String:
	var output: Array = []
	var command := "curl.exe" if OS.get_name() == "Windows" else "curl"
	OS.execute(command, args, output, true)
	return str(output[0]).replace("\r\n", "\n") if not output.is_empty() else ""

static func _opening(directory: String, session: AugustusSession) -> String:
	# Tiny synthetic opening exercises the real EU4 loader and Godot bridge in CI.
	var files := {
		"map/default.map": "width = 4 height = 4 max_provinces = 2 definitions = definitions.csv provinces = provinces.bmp terrain = terrain.bmp rivers = rivers.bmp terrain_definition = terrain.txt tree_definition = trees.bmp",
		"map/definitions.csv": "province;red;green;blue;x;x\n1;128;0;0;Test;\n",
		"map/terrain.txt": "categories = { plains = { supply_limit = 1 } } terrain = { grasslands = { type = plains color = { 1 } } } tree = { }",
		"common/country_tags/test.txt": "FRA = countries/Test.txt",
		"common/countries/Test.txt": "color = { 128 0 0 }",
		"history/countries/FRA - Test.txt": "technology_group = western",
		"history/provinces/1 - Test.txt": "owner = FRA controller = FRA add_core = FRA base_tax = 4 base_production = 3 base_manpower = 2 trade_goods = grain",
		"common/technology.txt": "groups = { western = { start_level = 0 } }",
		"common/technologies/adm.txt": "technology = { year = 1400 }", "common/technologies/dip.txt": "technology = { year = 1400 }",
		"common/technologies/mil.txt": "technology = { year = 1400 enable = western_infantry enable = western_cavalry infantry_fire = 0.25 infantry_shock = 0.2 cavalry_shock = 0.8 land_morale = 2 }",
		"common/units/western_infantry.txt": "type = infantry\nmaneuver = 1\noffensive_morale = 0\ndefensive_morale = 1\noffensive_fire = 0\ndefensive_fire = 1\noffensive_shock = 1\ndefensive_shock = 1",
		"common/units/western_cavalry.txt": "type = cavalry\nmaneuver = 2\noffensive_morale = 0\ndefensive_morale = 0\noffensive_fire = 0\ndefensive_fire = 0\noffensive_shock = 0\ndefensive_shock = 0",
		"common/tradegoods/test.txt": "grain = {\nmodifier = { land_forcelimit_modifier = 0.20 }\nprovince = { land_forcelimit = 0.5 }\n}\nfish = {\nprovince = { local_sailors_modifier = 0.25 }\n}",
		"common/static_modifiers/test.txt": "base_values = {\nglobal_manpower = 1\n}\nall_nations = {\nglobal_tax_income = 12\nland_forcelimit = 6\n}\ndevelopment = {\nland_forcelimit = 0.1\n}",
		"common/defines.lua": "REGAIN_COST_BEFORE_PROGRESS = 0.1,\nINFANTRY_COST = 10,\nCAVALRY_COST = 25,\nINFANTRY_TIME = 60,\nCAVALRY_TIME = 90,\nLAND_MAINTENANCE_FACTOR = 0.25,\nMONTHLY_REINFORCE = 0.1,\nEXTRA_LAND_REINFORCE_COST = 2,\nLAND_FORCELIMIT_EXTRA_COST_FACTOR = 2,\nSUPPLYLIMIT_BASE_MULTIPLIER = 6,\nSTARTING_ARMY_SIZE = 0.75,\nSTARTING_ARMY_SIZE_AT_WAR = 1,\nINFANTRY_SPEED = 1,\nCAVALRY_SPEED = 2,\nBASE_COMBAT_WIDTH = 15,\nPS_ADVANCE_TECH = 600,\nTECH_AHEAD_OF_TIME = 0.1,\nTECH_TIME_COST = 0.3,\nMORALE_RECOVERY_SPEED = 0.15,\nMORALE_RECOVERY_SPEED_OWN_TERRITORY = 0.05,\nSHATTERED_RETREAT_SPEED_MODIFIER = 0.5,\nWAR_LENGTH_DAMAGE_MODIFIER = 0.01,\nBASE_MP_TO_MANPOWER = 0.25,\nMAX_MANPOWER = 10,\nMIN_MONTHLY_MANPOWER = 0.1,\nINF_REGIMENT_MANPOWER_COST = 1,\nCAV_REGIMENT_MANPOWER_COST = 1,",
	}
	for relative: String in files:
		var path := directory.path_join(relative)
		DirAccess.make_dir_recursive_absolute(path.get_base_dir())
		var file := FileAccess.open(path, FileAccess.WRITE)
		file.store_string(files[relative])
	for subdirectory: String in ["localisation", "common/advisortypes", "history/advisors"]:
		DirAccess.make_dir_recursive_absolute(directory.path_join(subdirectory))
	_write_bitmap(directory.path_join("map/provinces.bmp"), false)
	_write_bitmap(directory.path_join("map/rivers.bmp"), false)
	_write_bitmap(directory.path_join("map/terrain.bmp"), true)
	_write_bitmap(directory.path_join("map/trees.bmp"), true)
	return session.load_map(directory)

static func _write_bitmap(path: String, indexed: bool) -> void:
	var offset := 62 if indexed else 54
	var bytes := PackedByteArray()
	bytes.resize(offset + (16 if indexed else 48))
	bytes[0] = 66
	bytes[1] = 77
	bytes.encode_u32(2, bytes.size())
	bytes.encode_u32(10, offset)
	bytes.encode_u32(14, 40)
	bytes.encode_u32(18, 4)
	bytes.encode_u32(22, 4)
	bytes.encode_u16(26, 1)
	bytes.encode_u16(28, 8 if indexed else 24)
	if indexed:
		bytes.encode_u32(46, 2)
		for pos in range(offset, bytes.size()):
			bytes[pos] = 1
	else:
		for pos in range(offset + 2, bytes.size(), 3):
			bytes[pos] = 128
	var file := FileAccess.open(path, FileAccess.WRITE)
	file.store_buffer(bytes)

static func _remove_test_directory(directory: String) -> void:
	for file in DirAccess.get_files_at(directory):
		DirAccess.remove_absolute(directory.path_join(file))
	for child in DirAccess.get_directories_at(directory):
		_remove_test_directory(directory.path_join(child))
	DirAccess.remove_absolute(directory)
