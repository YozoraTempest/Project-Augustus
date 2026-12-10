# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const WORLD := "res://tests/fixtures/m15_world"
const PARTIAL_MOD := "res://tests/fixtures/economy_missing_control"

var _tree: SceneTree
var _game: Node
var _session: AugustusSession
var _failures: Array[String] = []


func run(tree: SceneTree) -> Array[String]:
	_tree = tree
	_game = tree.root.get_node("GameSession")
	_session = _game.session
	await _check_virtual_ui()
	var installed := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
	if not installed.is_empty():
		_game.assets.load_ui_document(installed, "interface/topbar.gui")
	var error := _session.load_opening(ProjectSettings.globalize_path(WORLD))
	if error.is_empty():
		error = _session.start_game("FRA")
	_expect(error.is_empty(), "two-province acceptance world starts: %s" % error)
	if error.is_empty():
		await _check_hidden_economy()
		error = _session.start_simulation_runtime(_tree.paused)
		_expect(error.is_empty(), "live binder runtime starts: %s" % error)
		if error.is_empty():
			# Direct session setup bypasses the game's button feedback setup.
			_game.ui_feedback.use_directory(ProjectSettings.globalize_path(WORLD), _game.assets)
			await _check_binders("")
			await _check_binders(ProjectSettings.globalize_path(PARTIAL_MOD))
			if not installed.is_empty():
				var topbar := TopbarBinder.new()
				_tree.root.add_child(topbar)
				topbar.setup(installed)
				_check_topbar_counts(topbar, "text_gold", "text_manpower")
				_check_topbar_gold_trend(topbar)
				topbar.free()
			await _check_original_economy()
		_session.return_to_opening()
	return _failures


func _check_virtual_ui() -> void:
	var orphan_count := Node.get_orphan_node_ids().size()
	var runtime := UiRuntime.new()
	_tree.root.add_child(runtime)
	var document := UiSpec.document("native://ledger", [UiSpec.list("ledger", {"min_size": Vector2(300, 560)}),
		UiSpec.text("plain", {"text": "[url=hack]"})],
		{"line": UiSpec.button("line", {"text": "row"})})
	_expect(runtime.open_spec(document), "virtual list mounts from the native specification")
	runtime.fit_window(Vector2(300, 560), 1.0)
	var view := runtime.view
	var plain := view.get_control("plain") as RichTextLabel
	_expect(plain.get_parsed_text() == "[url=hack]" and plain.text == "[lb]url=hack]",
		"without the asset bridge RichTextLabel uses the escaped plain-text path")
	plain.hide()
	var scroll := view.get_control("ledger") as ScrollContainer
	var requests: Array[Vector2i] = []
	var swap_first_visible := [false]
	var fetch := func(start: int, count: int) -> Array:
		requests.append(Vector2i(start, count))
		var items: Array = []
		for index in range(start, start + count):
			var id := index
			if swap_first_visible[0] and index in [3980, 3981]:
				id = 7961 - index
			items.append({"id": id, "_ver": 0})
		return items
	var bind := func(row: Control, item: Dictionary, index: int) -> void:
		(row as Button).text = "%d:%d" % [index, item.id]
	view.bind_virtual_list("ledger", "line", 4000, 28.0, fetch, bind)
	await _tree.process_frame
	await _tree.process_frame
	var controller := view.list_controller("ledger")
	var host := scroll.get_node("Items") as VBoxContainer
	_expect(controller.pool_stats().active <= 35 and host.get_child_count() == controller.pool_stats().active + 2,
		"4000-row list mounts only its window plus two spacer controls")
	_expect(host.get_child(0).name == "TopSpacer" and host.get_child(-1).name == "BottomSpacer", "virtual spacers surround the rendered rows")
	for index in [2000, 3980]:
		scroll.scroll_vertical = index * 28
		await _tree.process_frame
		_expect(controller.first_visible_index() == index and requests.back().x == index - 3, "virtual scrolling to %d fetches from the correct overscan boundary" % index)
		_expect((host.get_child(4) as Button).text == "%d:%d" % [index, index], "virtual scrolling to %d rebinds the first visible row" % index)
		_expect(controller.pool_stats().active <= 35 and controller.pool_stats().total_created <= 35,
			"virtual scrolling to %d stays within the physical row budget" % index)
	var old_first_visible := host.get_child(4) as Button
	swap_first_visible[0] = true
	view.bind_virtual_list("ledger", "line", 4000, 28.0, fetch, bind)
	_expect(host.get_child(5) == old_first_visible and old_first_visible.text == "3981:3980",
		"reordered virtual data preserves the keyed row and rebinds its changed index")
	_expect(controller.pool_stats().reused > 0, "virtual list reuses rows across disjoint windows")
	runtime.free()
	_expect(Node.get_orphan_node_ids().size() == orphan_count, "destroying the virtual list frees its pool and templates")


func _check_hidden_economy() -> void:
	var orphans := Node.get_orphan_node_ids().size()
	var economy := EconomyViewBinder.new()
	_tree.root.add_child(economy)
	economy.setup("")
	await _tree.create_timer(0.0).timeout
	var treasury := _text(economy.view, "treasury")
	_expect(not treasury.is_empty(), "economy displays the initial treasury")
	economy.hide()
	var before := _session.ui_bridge_stats()
	_expect(before.active_subscriptions == 0 and before.inactive_subscriptions == 1,
		"the hidden economy subscription is the only registered slice")
	_expect(_session.dispatch_command("take_loan", {}).ok, "taking a loan while the panel is hidden succeeds")
	var start: String = _session.get_clock_state().date
	var crossed_month := false
	_session.set_game_speed(4)
	for day in 30:
		_session.set_game_paused(false)
		var tick := _session.advance_time(1_000_000)
		_session.set_game_paused(true)
		_expect(tick.advanced, "hidden economy test advances day %d" % (day + 1))
		crossed_month = crossed_month or str(_session.get_clock_state().date).ends_with(".1")
		await _tree.create_timer(0.0).timeout
	_expect(start == "1444.11.11" and _session.get_clock_state().date == "1444.12.11" and crossed_month,
		"Level 4 advances exactly 30 days across the December settlement")
	_expect(_session.ui_bridge_stats().total_projections == before.total_projections,
		"30 hidden days including month end project exactly zero economy slices")
	var latest := _session.get_country_economy_info("FRA")
	var host := economy.view.get_control("loans_list").get_node("Items")
	_expect(_text(economy.view, "treasury") == treasury and host.get_child_count() == 0,
		"hidden economy controls retain their prior values until shown")
	economy.toggle()
	await _tree.create_timer(0.0).timeout
	_expect(_text(economy.view, "treasury") == latest.treasury and latest.treasury != treasury,
		"showing economy renders the latest treasury on its first processed frame")
	_expect(host.get_child_count() == 1, "showing economy renders the loan on its first processed frame")
	_expect(_session.ui_bridge_stats().total_projections == before.total_projections + 1,
		"showing economy projects its slice once")
	economy.free()
	_expect(Node.get_orphan_node_ids().size() == orphans, "hidden and shown economy clean up without orphan nodes")


func _check_binders(directory: String) -> void:
	var orphans := Node.get_orphan_node_ids().size()
	var parent := Control.new()
	_tree.root.add_child(parent)
	var topbar := TopbarBinder.new()
	var speed := SpeedControlsBinder.new()
	speed.name = "SpeedControlsBinder"
	parent.add_child(topbar)
	topbar.add_child(speed)
	var province := ProvinceViewBinder.new()
	parent.add_child(province)
	var economy := EconomyViewBinder.new()
	parent.add_child(economy)
	topbar.setup(directory, economy.toggle)
	province.setup(directory)
	economy.setup(directory)
	province.show_info(_session.get_province_info(1))
	await _tree.create_timer(0.0).timeout
	var native := directory.is_empty()
	var label := "native" if native else "partial Mod"
	_expect(topbar.runtime.source_file == ("m1.topbar" if native else "interface/topbar.gui"), label + " topbar loads its document")
	_expect(speed.runtime.source_file == "m1.speed_controls", label + " clock uses the native shell")
	_expect(province.runtime.source_file == ("m1.province" if native else "interface/province.gui"), label + " province loads its document")
	_expect(economy.runtime.source_file == "m1.economy", label + " economy uses the complete native shell")
	if native:
		var fort_button := province.view.get_control("toggle_fort_mothball") as BaseButton
		_expect(fort_button != null and fort_button.is_visible_in_tree() and fort_button.disabled,
			"the capital with only an inherent fort shows a disabled mothball button")
	else:
		_expect(not topbar.view.diagnostics.missing_controls().has("topbar")
			and not province.view.diagnostics.missing_controls().has("provinceview"),
			"alternate Mod window names do not report missing windows")
	var treasury_name := "treasury" if native else "text_gold"
	var treasury: String = _session.get_country_finances("FRA").treasury
	_expect(_text(topbar.view, treasury_name) == str(roundi(treasury.to_float())),
		label + " topbar receives treasury patches")
	var manpower: int = _session.get_country_manpower("FRA").available
	_expect(_text(topbar.view, "manpower") == "%dk" % roundi(manpower / 1000.0),
		label + " topbar receives manpower patches")
	(topbar.view.get_control("open_economy") as BaseButton).pressed.emit()
	_expect(not economy.visible, label + " topbar action toggles economy visibility")
	(topbar.view.get_control("open_economy") as BaseButton).pressed.emit()
	(speed.view.get_control("speed_3") as BaseButton).pressed.emit()
	await _wait_until(func() -> bool: return _session.get_clock_state().speed == 3)
	_expect(_session.get_clock_state().speed == 3,
		label + " the third fallback level reaches the clock")
	(speed.view.get_control("speed_4") as BaseButton).pressed.emit()
	(speed.view.get_control("pause") as BaseButton).pressed.emit()
	await _wait_until(func() -> bool: return _session.get_clock_state().speed == 4 and not _session.get_clock_state().paused)
	_expect(_session.get_clock_state().speed == 4 and not _session.get_clock_state().paused, label + " speed and pause actions reach the clock")
	(speed.view.get_control("pause") as BaseButton).pressed.emit()
	await _wait_until(func() -> bool: return _text(speed.view, "speed_state") == _game.assets.localise_eu4("CORE_PAUSED"))
	_expect(_text(speed.view, "date").ends_with(_session.get_clock_state().date)
		and _text(speed.view, "speed_state") == _game.assets.localise_eu4("CORE_PAUSED"), label + " clock displays the latest state")
	var autonomy_name := "local_autonomy" if native else "local_autonomy_value"
	var autonomy := province.view.get_control(autonomy_name)
	var prior_autonomy := _text(province.view, autonomy_name)
	var subscriptions: Dictionary = province._context.debug_snapshot().subscriptions
	province.show_info(_session.get_province_info(2))
	await _tree.create_timer(0.0).timeout
	var rebound: Dictionary = province._context.debug_snapshot().subscriptions
	for slice in ["province.core", "province.politics"]:
		_expect(subscriptions[slice].id == rebound[slice].id and rebound[slice].scope == "province:2", label + " rebind keeps the %s subscription" % slice)
	_expect(autonomy == province.view.get_control(autonomy_name) and _text(province.view, autonomy_name) != prior_autonomy,
		label + " province switch refreshes the same control")
	_expect(autonomy.get_meta("ui_tooltip_ref").scope_args.scope == "province:2", label + " province tooltip tracks the rebound scope")
	var slider := economy.view.get_control("maintenance_slider") as Slider
	var maintenance := 620 if native else 730
	slider.value = maintenance
	await _wait_until(func() -> bool: return _session.get_country_economy_info("FRA").army_maintenance_permille == maintenance)
	_expect(_session.get_country_economy_info("FRA").army_maintenance_permille == maintenance,
		label + " slider dispatches integer permille")
	var expenses := economy.view.get_control("expense_rows").get_node("Items")
	var reinforcement_label: String = _game.assets.localise_eu4("MODIFIER_REINFORCE_COST")
	economy._context.apply_patch("economy", {"army_reinforcement": "1.23"})
	_expect(expenses.get_children().any(func(row: Control) -> bool:
		var caption := economy.view.get_control_in(row, "name") as RichTextLabel
		var amount := economy.view.get_control_in(row, "value") as RichTextLabel
		return caption.get_parsed_text() == reinforcement_label and amount.get_parsed_text() == "1.23"),
		label + " reinforcement forecast renders its own expense in the native ledger")
	var host := economy.view.get_control("loans_list").get_node("Items")
	if host.get_child_count() == 0:
		(economy.view.get_control("take_loan") as Button).pressed.emit()
		await _wait_until(func() -> bool: return host.get_child_count() > 0)
	var old_row := host.get_child(0) as Control if host.get_child_count() > 0 else null
	_expect(old_row != null, label + " loan action produces a row")
	if old_row != null:
		var old_id: int = (old_row.get_meta("loan_context") as UiDataContext).resolve("loan.loan_id")
		var repay := economy.view.get_control_in(old_row, "repay") as Button
		repay.pressed.emit()
		await _wait_until(func() -> bool: return host.get_child_count() == 0)
		_expect(host.get_child_count() == 0 and _text(economy.view, "command_error").is_empty(),
			label + " a single repayment removes the loan row without an error")
		(economy.view.get_control("take_loan") as Button).pressed.emit()
		await _wait_until(func() -> bool: return host.get_child_count() > 0)
		var gameplay_handlers := 0
		var sound_handlers := 0
		for connection in repay.pressed.get_connections():
			if connection.callable == _tree.root.get_node("GameSession").ui_feedback._activate.bind(repay):
				sound_handlers += 1
			else:
				gameplay_handlers += 1
		_expect(host.get_child_count() == 1 and host.get_child(0) == old_row and gameplay_handlers == 1 and sound_handlers == 1
			and old_row.has_meta("loan_context") and old_row.get_meta("loan_context").resolve("loan.loan_id") != old_id,
			label + " loan row reuse connects exactly one action to the new loan")
		var errors: Array[Array] = []
		var on_error := func(channel: String, code: String, message: String) -> void:
			if channel == "economy":
				errors.append([code, message])
		_game.ui_feedback_bus.feedback_emitted.connect(on_error)
		repay.pressed.emit()
		repay.pressed.emit()
		await _wait_until(func() -> bool: return host.get_child_count() == 0 and not errors.is_empty())
		_game.ui_feedback_bus.feedback_emitted.disconnect(on_error)
		var error_text := _text(economy.view, "command_error")
		_expect(host.get_child_count() == 0 and not error_text.is_empty() and errors == [["economy.unknown_loan", error_text]],
			label + " one failed repayment remains visible after the loan row is recycled")
	if not native:
		for pair in [[topbar.view, "manpower"], [speed.view, "pause"], [province.view, "start_coring"], [economy.view, "pay_button"]]:
			_expect(pair[0].diagnostics.missing_controls().has(pair[1]), "partial Mod records missing %s" % pair[1])
			pair[0].diagnostics.missing_control(pair[1])
			_expect(pair[0].diagnostics.missing_controls().count(pair[1]) == 1, "partial Mod deduplicates missing %s" % pair[1])
	_check_topbar_counts(topbar, treasury_name, "manpower")
	parent.free()
	_expect(Node.get_orphan_node_ids().size() == orphans, label + " binders release all controls and pooled nodes")


func _check_topbar_counts(topbar: TopbarBinder, gold: String, manpower: String) -> void:
	var context := topbar.runtime._context
	for sample in [["5000.000", 5000, "5k"], ["999.499", 999, "999"],
			["999.500", 1000, "1k"], ["1499.999", 1499, "1k"],
			["1500.000", 1500, "2k"], ["-1500.000", -1500, "-2k"], ["-0.499", 0, "0"]]:
		context.apply_patch("finances", {"treasury": sample[0]})
		context.apply_patch("manpower", {"available": sample[1]})
		_expect(_text(topbar.view, gold) == sample[2] and _text(topbar.view, manpower) == sample[2],
			"topbar %s abbreviates treasury %s and manpower %d" % [gold, sample[0], sample[1]])
	for pair in [[gold, "finance.treasury"], [manpower, "country.manpower"]]:
		var reference: Dictionary = topbar.view.get_control(pair[0]).get_meta("ui_tooltip_ref", {})
		_expect(reference.get("tooltip_id") == pair[1] and reference.get("scope_args") == {"scope": "player"},
			"topbar %s still binds its exact player tooltip" % pair[0])


func _check_topbar_gold_trend(topbar: TopbarBinder) -> void:
	var icon := topbar.view.get_control("icon_gold") as TextureRect
	_expect(icon != null and icon.get_meta("eu4_sprite", "") == "GFX_icon_gold_strip",
		"installed topbar uses the original two-frame gold sprite")
	if icon == null:
		return
	var sheet := icon.get_meta("eu4_sprite_sheet", null) as Texture2D
	_expect(sheet != null and icon.get_meta("eu4_sprite_frames", 0) == 2,
		"installed gold sprite has a loaded two-frame texture")
	if sheet == null:
		return
	var frame_size := Vector2(sheet.get_width() / 2.0, sheet.get_height())
	var context := topbar.runtime._context
	for sample in [[5000, "-1.000", 1], [-1500, "+1.000", 0], [-1500, "+0.000", 0]]:
		context.apply_patch("finances", {"treasury": "%.3f" % sample[0], "treasury_negative": sample[0] < 0,
			"monthly_balance": sample[1], "balance_negative": sample[1].to_float() < 0})
		var frame := icon.texture as AtlasTexture
		_expect(frame != null and frame.atlas == sheet
			and frame.region == Rect2(Vector2(sample[2] * frame_size.x, 0), frame_size),
			"gold sprite follows the monthly balance %s with treasury %d" % [sample[1], sample[0]])
	var reference: Dictionary = icon.get_meta("ui_tooltip_ref", {})
	_expect(reference.get("tooltip_id") == "finance.treasury" and reference.get("scope_args") == {"scope": "player"},
		"gold sprite still binds the player treasury tooltip")


func _check_original_economy() -> void:
	var directory := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
	if directory.is_empty():
		return
	var orphans := Node.get_orphan_node_ids().size()
	var economy := EconomyViewBinder.new()
	_tree.root.add_child(economy)
	economy.setup(directory)
	_expect(economy.runtime.source_file == "interface/countryeconomyview.gui",
		"installed EU4 economy window binds directly")
	(economy.view.get_control("take_loan") as BaseButton).pressed.emit()
	var list := economy.view.get_control("loans_listbox")
	if list != null:
		await _wait_until(func() -> bool: return list.get_node("Items").get_child_count() > 0)
	var slider := economy.view.get_control("slider") as HSlider
	_expect(slider != null and is_equal_approx(slider.value, 730.0),
		"installed EU4 army slider stays horizontal and receives the economy slice")
	if list != null and list.get_node("Items").get_child_count() > 0:
		var row := list.get_node("Items").get_child(0) as Control
		_expect(economy.view.get_control_in(row, "pay_button") is BaseButton,
			"installed EU4 loan template exposes a repayment button")
	else:
		_expect(false, "installed EU4 loans mount into the imported scroll container")
	economy.free()
	_expect(Node.get_orphan_node_ids().size() == orphans, "installed EU4 economy releases all controls")

func _wait_until(condition: Callable) -> void:
	var deadline := Time.get_ticks_msec() + 2000
	while not condition.call() and Time.get_ticks_msec() < deadline:
		await _tree.process_frame

static func _text(view: UiView, name: String) -> String:
	var control := view.get_control(name)
	return control.get_parsed_text() if control is RichTextLabel else control.text


func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures.append("M1.5: " + message)
