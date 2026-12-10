# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const WORLD := "res://tests/fixtures/m15_world"
const DIPLOMACY := preload("res://scenes/game/binders/eu4_diplomacy_page.gd")
const COURT := preload("res://scenes/game/binders/eu4_court_view.gd")
const PEACE := preload("res://scenes/game/peace_dialog.gd")

var _failures: Array[String] = []


func run(tree: SceneTree) -> Array[String]:
	var game := tree.root.get_node("GameSession")
	var session: AugustusSession = game.session
	var error := session.load_opening(ProjectSettings.globalize_path(WORLD))
	if error.is_empty():
		error = session.start_game("FRA")
	_expect(error.is_empty(), "diplomacy fixture starts: %s" % error)
	if not error.is_empty():
		return _failures
	var baseline: int = session.ui_bridge_stats().active_subscriptions
	var context: UiDataContext = game.ui_root_context.create_child("diplomacy_smoke")
	var country := context.subscribe(DIPLOMACY.COUNTRY_SLICE, "player", "immediate", {"target": "FRA"})
	var peace := context.subscribe(PEACE.PEACE_SLICE, "country:FRA", "immediate", {
		"war_id": 1, "offer": true, "summary_only": true})
	await tree.process_frame
	await tree.process_frame
	var data: Dictionary = context.resolve(DIPLOMACY.COUNTRY_SLICE, {})
	_expect(not country.is_empty() and data.get("tag") == "FRA" and data.has("diplomats_available"),
		"country scope delivers the player and the available diplomat count")
	data = context.resolve(PEACE.PEACE_SLICE, {})
	_expect(not peace.is_empty() and data.get("target") == "FRA" and data.get("war_id") == null
		and data.get("offer") == true and data.has("state_revision") and not data.has("provinces"),
		"peace refresh scope tracks the requested direction and does not project the treaty catalog")
	context.set_active(false)
	_expect(session.ui_bridge_stats().active_subscriptions == baseline, "hidden UI deactivates both subscriptions")
	context.rebind_entity(PEACE.PEACE_SLICE, "country:ENG", {"war_id": 2})
	var rebound: Dictionary = context.debug_snapshot().subscriptions.get(PEACE.PEACE_SLICE, {})
	_expect(rebound.get("id") == peace and rebound.get("scope") == "country:ENG",
		"target and war changes reuse the peace subscription")
	context.dispose()
	_expect(session.ui_bridge_stats().active_subscriptions == baseline, "closed UI releases both subscriptions")

	var commands := {
		"offer_alliance": {"target": "FRA"},
		"fabricate_claim": {"target": "FRA", "province_id": 1},
		"join_coalition": {"target": "FRA"},
		"leave_coalition": {"target": "FRA"},
		"declare_war_options": {"defender": "FRA", "cb": "no_cb", "call_allies": PackedStringArray()},
		"make_peace": {"target": "FRA", "provinces": PackedInt64Array(), "ducats_loans": 0},
		"make_peace_treaty": {"target": "FRA", "provinces": PackedInt64Array(), "ducats_loans": 1,
			"annul_alliances": PackedStringArray(["ENG"]), "return_cores": PackedStringArray(["1|ENG"])},
	}
	for command: String in commands:
		var result := session.dispatch_command(command, commands[command])
		_expect(not result.ok and result.code != "command.unknown_kind", "%s reaches its native validator" % command)
	var directory := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
	if not directory.is_empty():
		await _check_native(tree, session, directory)
	session.return_to_opening()
	if not directory.is_empty():
		await _check_foreign_actions(tree, session, directory)
	return _failures


func _check_native(tree: SceneTree, session: AugustusSession, directory: String) -> void:
	var orphans := Node.get_orphan_node_ids().size()
	var topbar := TopbarBinder.new()
	var opened: Array[bool] = [false]
	tree.root.add_child(topbar)
	topbar.setup(directory, Callable(), Callable(), func() -> void: opened[0] = true)
	var entry := topbar.view.get_control("open_diplomacy") as BaseButton
	_expect(entry != null, "native diplomat slot is a diplomacy entry")
	if entry != null:
		entry.pressed.emit()
		_expect(opened[0], "native diplomat slot triggers the diplomacy entry")
	topbar.free()

	var diplomacy := DIPLOMACY.new()
	diplomacy.hide()
	tree.root.add_child(diplomacy)
	diplomacy.setup(directory)
	_expect(diplomacy.available, "installed EU4 diplomacy mounts the native country page")
	if diplomacy.available:
		diplomacy.show()
		diplomacy.present("FRA")
		await tree.process_frame
		await tree.process_frame
		_expect(diplomacy._context.resolve(DIPLOMACY.COUNTRY_SLICE + ".tag") == "FRA",
			"native diplomacy page displays a real player subscription")
		diplomacy._on_world_committed({"reset": false, "domains": 2, "month_ticked": false,
			"date_changed": false, "countries": PackedStringArray(["FRA"])})
		_expect(diplomacy._pending_refresh == 0, "treasury-only changes do not refresh diplomacy")
		diplomacy.hide()
		_expect(not diplomacy._context.debug_snapshot().active, "native diplomacy tab hides its subscription")
	diplomacy.free()

	var peace := PEACE.new()
	peace.hide()
	tree.root.add_child(peace)
	peace.setup(directory)
	_expect(peace.available, "installed EU4 peace mounts the native peace sheet")
	if peace.available:
		_expect(not peace.open_for_country(session, "FRA").is_empty() and not peace.visible,
			"native peace sheet stays closed when no treaty can be negotiated")
	peace.free()
	_expect(Node.get_orphan_node_ids().size() == orphans, "native diplomacy and peace leave zero orphan nodes")


func _check_foreign_actions(tree: SceneTree, session: AugustusSession, directory: String) -> void:
	var world := ProjectSettings.globalize_path("res://../target/tmp/m2a-diplomacy-%d" % OS.get_process_id())
	var error := _prepare_foreign_world(world)
	var debug_was_enabled := session.is_debug_enabled()
	session.set_debug_enabled(true)
	_expect(error == OK, "four-province diplomacy fixture with a foreign subject created")
	if error == OK:
		var message := session.load_opening(world)
		if message.is_empty():
			message = session.start_game("FRA")
		if message.is_empty():
			message = session.start_simulation_runtime(tree.paused)
		_expect(message.is_empty(), "foreign diplomacy fixture starts: %s" % message)
		if message.is_empty():
			var claims: Array = session.get_country_diplomacy("ENG", true).get("claim_targets", [])
			_expect(claims.size() == 2, "the two English provinces both adjoin France")
			var previous_size := tree.root.size
			var heights: Array[float] = []
			for extent: Vector2i in [Vector2i(1280, 720), Vector2i(1920, 1080)]:
				tree.root.size = extent
				await tree.process_frame
				heights.append(await _check_action_page(tree, session, directory, claims, extent.y == 1080))
			_expect(heights[0] > 0.0 and heights[1] > heights[0], "large native diplomacy layout exposes more list space")
			tree.root.size = previous_size
		session.return_to_opening()
	session.set_debug_enabled(debug_was_enabled)
	_remove_fixture(world)


func _check_action_page(tree: SceneTree, session: AugustusSession, directory: String, claims: Array, submit: bool) -> float:
	var orphans := Node.get_orphan_node_ids().size()
	var court := COURT.new()
	tree.root.add_child(court)
	var diplomacy := DIPLOMACY.new()
	court.setup(directory, diplomacy)
	court.close_requested.connect(court.set_shown.bind(false))
	court.open_page("diplomacy", "ENG")
	# 与 game._layout_hud 相同，外层使用美术原点，窗口内容随大小整体缩放。
	var factor := 1.2 if submit else 0.8
	var place := func() -> void:
		var top: float = court.art_origin.y * factor
		var scale_factor := minf(factor, minf((tree.root.size.y - top) / court.size.y,
			tree.root.size.x / (court.art_origin.x + court.size.x)))
		court.position = Vector2(court.art_origin.x * scale_factor, top)
		court.scale = Vector2.ONE * scale_factor
	court.minimum_size_changed.connect(place)
	place.call()
	await tree.create_timer(0.35).timeout
	await tree.process_frame
	_expect(court.available and court.is_shown() and diplomacy.is_visible_in_tree(), "court opens the real diplomacy subtree")
	var header := _visible_control(diplomacy, "domesticpanel_bg_top")
	var title := _visible_control(diplomacy, "window_title")
	var close := _visible_control(diplomacy, "close_button")
	_check_chrome(tree, court, header, title, close)
	var list := _visible_control(diplomacy, "diploaction_list") as ScrollContainer
	var background := _visible_control(diplomacy, "domesticpanel_bg_bottom") as TextureRect
	_expect(list != null and background != null and background.get_global_rect().encloses(list.get_global_rect()),
		"native diplomatic actions fit their layout band")
	var height := list.size.y if list != null else 0.0
	if list != null and claims.size() == 2:
		var receipts: Array = []
		var record := func(_id: int, result: Dictionary) -> void: receipts.append(result)
		GameSession._runtime_replied.connect(record)
		var initial := session.get_world_revision()
		if _press_action(list, "DIPLOMACYACTION_CATEGORY_covert") and _press_action(list, "FABRICATECLAIMTITLE"):
			var claim_sheet := _visible_control(diplomacy, "FabricateClaimDialog")
			_expect(claim_sheet != null,
				"two available claim provinces open one native claim action")
			if claim_sheet != null:
				_check_action_chrome(tree, court, claim_sheet, header, title, close)
				var provinces := _visible_control(claim_sheet, "provincelist")
				var choices := _named_buttons(provinces, "sell_prov_button")
				var confirm := _visible_control(claim_sheet, "AgreeButton") as BaseButton
				_expect(choices.size() == 2, "native claim sheet lists both possible provinces")
				_expect(confirm != null and confirm.disabled, "claim requires an explicit province selection")
				if choices.size() == 2:
					choices[1].pressed.emit()
					_expect(choices[1].button_pressed and not choices[0].button_pressed,
						"choosing the second province selects only that row")
					_expect(session.get_world_revision() == initial and receipts.is_empty(), "choosing a claim province does not send a diplomat")
					if submit and _press_named(claim_sheet, "AgreeButton"):
						await tree.create_timer(0.25).timeout
						var remaining: Array = session.get_country_diplomacy("ENG", true).get("claim_targets", [])
						_expect(receipts.size() == 1 and receipts[0].ok and remaining.size() == 1 and remaining[0].id == claims[0].id,
							"claim confirms once for the selected second province")
					else:
						_press_named(claim_sheet, "DeclineButton")
						_expect(session.get_world_revision() == initial and receipts.is_empty(), "cancelling a claim leaves world state intact")
			diplomacy.close_action_sheet()
		receipts.clear()
		var alliance_before := session.get_world_revision()
		if _press_action(list, "DIPLOMACYACTION_CATEGORY_alliance") and _press_action(list, "ALLIANCETITLE"):
			var alliance_sheet := _visible_control(diplomacy, "DefaultDiplomacyDialog")
			var chance := _visible_control(alliance_sheet, "chance_string") as RichTextLabel
			var quote := session.get_diplomatic_quote("offer_alliance", "ENG")
			_expect(alliance_sheet != null and _visible_control(alliance_sheet, "diplo_chance_reasons") != null
				and chance != null and chance.get_parsed_text() == GameSession.assets.localisation_source("YES" if quote.accepted else "NO"),
				"opening an alliance presents the native acceptance bar")
			_check_action_chrome(tree, court, alliance_sheet, header, title, close)
			if chance != null:
				_expect(not chance.get_meta("ui_rich_segments", []).any(func(part: Dictionary) -> bool:
					return part.kind == "push_color"), "acceptance text uses its native white font, without green or red colouring")
			await tree.create_timer(0.1).timeout
			_expect(session.get_world_revision() == alliance_before and receipts.is_empty(), "opening an alliance does not submit a command")
			_press_named(alliance_sheet, "DeclineButton")
			diplomacy.close_action_sheet()
		await tree.process_frame
		await _check_alliance_rows(tree, list, session, diplomacy)
		receipts.clear()
		var opinion_before: float = session.get_country_diplomacy("ENG", true).target_opinion
		if _press_action(list, "DIPLOMACYACTION_CATEGORY_relation") and _press_action(list, "INSULTTITLE"):
			var insult_sheet := _visible_control(diplomacy, "SendInsultDiplomacyDialog")
			_expect(insult_sheet != null, "insult opens its native confirmation sheet")
			_check_action_chrome(tree, court, insult_sheet, header, title, close)
			_press_named(insult_sheet, "DeclineButton")
			_expect(_visible_control(diplomacy, "SendInsultDiplomacyDialog") == null and receipts.is_empty()
				and session.get_country_diplomacy("ENG", true).target_opinion == opinion_before,
				"cancelling insult closes the sheet with no opinion effect")
			if submit and _press_action(list, "INSULTTITLE"):
				insult_sheet = _visible_control(diplomacy, "SendInsultDiplomacyDialog")
				var send := _visible_control(insult_sheet, "AgreeButton") as BaseButton
				if _press_named(insult_sheet, "AgreeButton"):
					send.pressed.emit()
					await tree.create_timer(0.25).timeout
					_expect(receipts.size() == 1 and receipts[0].ok
						and session.get_country_diplomacy("ENG", true).target_opinion == opinion_before - 50.0,
						"confirming a normal insult submits exactly once and drops opinion by 50")
		GameSession._runtime_replied.disconnect(record)
		await _check_special_rows(tree, court, diplomacy)
	if close != null:
		(close as BaseButton).pressed.emit()
		await tree.create_timer(0.35).timeout
		_expect(not court.is_shown() and not court.is_visible_in_tree(), "the shared close button closes the country window")
	court.free()
	await tree.process_frame
	_expect(Node.get_orphan_node_ids().size() == orphans, "native action dialogs leave zero orphan nodes")
	return height


func _check_chrome(tree: SceneTree, court: Control, header: Control, title: Control, close: Control) -> void:
	var tabs := _visible_control(court, "countryview_tabs")
	if header == null or title == null or close == null or tabs == null:
		_expect(false, "public diplomacy header, title, close and tabs remain mounted")
		return
	var root_rect := tree.root.get_visible_rect().grow(1.0)
	var head := header.get_global_rect()
	var title_rect := title.get_global_rect()
	title_rect.size.y = minf(title_rect.size.y, (title as RichTextLabel).get_content_height() * court.scale.y)
	var close_rect := close.get_global_rect()
	_expect(header.is_visible_in_tree() and title.is_visible_in_tree() and close.is_visible_in_tree()
		and root_rect.encloses(title_rect) and root_rect.encloses(close_rect) and head.grow(1.0).encloses(title_rect)
		and head.grow(1.0).encloses(close_rect), "native green title and close icon stay fully inside the viewport header")
	_expect((title as RichTextLabel).get_parsed_text() == GameSession.assets.localisation_source("HEADER_DIPLOMACY")
		and (title as RichTextLabel).get_content_height() <= title.size.y, "full diplomacy title fits its green title band")
	for tab: BaseButton in tabs.find_children("*", "BaseButton", true, false):
		if str(tab.get_meta("eu4_name", "")).begins_with("tab_"):
			_expect(tab.is_visible_in_tree() and head.grow(2.0).encloses(tab.get_global_rect())
				and tab.get_global_rect().end.y <= title_rect.position.y + 2.0,
				"%s is visible inside the common country header above its title" % tab.get_meta("eu4_name"))


func _check_action_chrome(tree: SceneTree, court: Control, sheet: Control, header: Control, title: Control, close: Control) -> void:
	if sheet == null:
		return
	_check_chrome(tree, court, header, title, close)
	var body := _visible_control(sheet, "Background")
	var agree := _visible_control(sheet, "AgreeButton") as Button
	_expect(body != null and agree != null, "action sheet retains its native body and confirm button")
	if body == null or agree == null or header == null:
		return
	var head := header.get_global_rect()
	var panel := body.get_global_rect()
	var bounds := tree.root.get_visible_rect().grow(1.0)
	bounds = bounds.grow_individual(maxf(0.0, -court.position.x), 0.0, 0.0, 0.0)
	# 原版页眉582px，动作底图573px，共享左边缘，右边缘相差9px。
	var inset := (head.end.x - panel.end.x) / court.scale.x
	_expect(absf(head.position.x - panel.position.x) <= 2.0 and absf(inset - 9.0) <= 1.0
		and panel.position.y >= head.position.y - 2.0 and panel.position.y < head.end.y
		and bounds.encloses(panel), "action body shares both edges of the header and its frame stays inside the viewport")
	var confirm_key := "OK" if sheet.get_meta("eu4_name", "") == "FabricateClaimDialog" else "CONFIRM"
	_expect(panel.encloses(agree.get_global_rect()) and agree.text == GameSession.assets.localisation_source(confirm_key),
		"action sheet fits its localized Confirm button inside the shared frame")


func _check_alliance_rows(tree: SceneTree, list: ScrollContainer, session: AugustusSession, diplomacy: Control) -> void:
	var quote := session.get_diplomatic_quote("offer_alliance", "ENG")
	_check_acceptance_marker(list, "ALLIANCETITLE", quote.accepted)
	# 改变真实报价，另一种接受图标也必须贴合相同的按钮纹理。
	var command := "add_opinion ENG FRA -200" if quote.accepted else "yesman on"
	var changed: Dictionary = await GameSession.exec_debug_line(command)
	_expect(changed.ok, "diplomacy fixture changes the alliance quote: %s" % changed)
	if changed.ok:
		diplomacy.present("ENG")
		await tree.process_frame
		await tree.process_frame
		var opposite := session.get_diplomatic_quote("offer_alliance", "ENG")
		_expect(opposite.accepted != quote.accepted, "real alliance quote changes between acceptance and refusal")
		_check_acceptance_marker(list, "ALLIANCETITLE", opposite.accepted)
		await GameSession.exec_debug_line("add_opinion ENG FRA 200" if quote.accepted else "yesman off")
		await tree.process_frame
	if _press_action(list, "DIPLOMACYACTION_CATEGORY_economy"):
		var loans := _action_buttons(list, "OFFERLOANTITLE")
		_expect(loans.size() == 1 and loans[0].disabled, "ordinary unavailable diplomacy remains visible and disabled")
		if loans.size() == 1 and loans[0].disabled:
			var button := loans[0]
			await tree.process_frame
			await tree.process_frame
			list.ensure_control_visible(button)
			await tree.process_frame
			await tree.process_frame
			var motion := InputEventMouseMotion.new()
			motion.position = button.get_global_rect().get_center()
			motion.global_position = motion.position
			tree.root.push_input(motion, true)
			await tree.process_frame
			var tip := GameSession.ui_tooltip_manager
			_expect(tree.root.gui_get_hovered_control() == button and tip._source == button
				and not tip.inspect().is_empty() and not tip._text.is_empty(), "mouse motion over a disabled diplomacy row displays its tooltip: %s vs %s, %s, button=%s, list=%s" % [tree.root.gui_get_hovered_control(), button, tip._source, button.get_global_rect(), list.get_global_rect()])
			var cjk := RegEx.new()
			cjk.compile("[\\x{4E00}-\\x{9FFF}]")
			_expect(cjk.search(tip._text) == null and not tip._text.contains("OFFERLOAN"), "English diplomacy tooltip contains localized text, not a Chinese fallback or localization key")
			motion.position = Vector2(tree.root.size) - Vector2(2, 2)
			tree.root.push_input(motion, true)
			await tree.process_frame
		_press_action(list, "DIPLOMACYACTION_CATEGORY_economy")


func _check_acceptance_marker(list: Control, action: String, accepted: bool) -> void:
	var buttons := _action_buttons(list, action)
	_expect(buttons.size() == 1, "%s has one acceptance row" % action)
	if buttons.size() != 1:
		return
	var button := buttons[0] as Button
	var icon := _visible_control(button.get_parent(), "ai_accept") as TextureRect
	if icon == null:
		_expect(false, "%s has visible acceptance art" % action)
		return
	var frame := GameSession.ui_font_cache.inline_icon("GFX_diplomacy_arrowupdown", 2 if accepted else 1)
	var art := button.get_theme_stylebox("normal") as StyleBoxTexture
	# 原版按钮在 (15,-2)，19px 勾叉在 (188,3)；图3/4需要右缘3px、上缘5px。
	var relative: Vector2 = button.get_global_transform().affine_inverse() * icon.get_global_rect().position
	var extent: Vector2 = icon.get_global_rect().size / button.get_global_transform().get_scale()
	_expect(frame != null and icon.texture == frame and art != null and art.texture != null
		and extent.is_equal_approx(frame.get_size() * 0.5)
		and absf(button.size.x - relative.x - extent.x - 3.0) <= 1.0
		and absf(relative.y - 5.0) <= 1.0, "native %s aligns inside the textured button" % ("green tick" if accepted else "red cross"))


func _check_special_rows(tree: SceneTree, court: Control, diplomacy: Control) -> void:
	var list := _visible_control(diplomacy, "diploaction_list")
	_expect(_action_buttons(list, "OFFERSUPPORTINDEPENDENCETITLE").is_empty(),
		"independent England does not show the Support Independence action")
	court.open_page("diplomacy", "POR")
	await tree.process_frame
	await tree.process_frame
	list = _visible_control(diplomacy, "diploaction_list")
	_expect(_action_buttons(list, "OFFERSUPPORTINDEPENDENCETITLE").size() == 1,
		"Portugal, a subject of England, exposes the special Support Independence action")
	court.open_page("diplomacy", "ENG")
	await tree.process_frame
	await tree.process_frame


func _press_action(list: Control, title: String) -> bool:
	var buttons := _action_buttons(list, title)
	_expect(buttons.size() == 1 and not buttons[0].disabled, "%s appears exactly once and is actionable" % title)
	if buttons.size() != 1 or buttons[0].disabled:
		return false
	buttons[0].pressed.emit()
	return true


func _action_buttons(list: Control, title: String) -> Array[BaseButton]:
	var caption := GameSession.assets.localisation_source(title)
	return _named_buttons(list, "button_diploaction").filter(func(button: BaseButton) -> bool: return button.text == caption)


func _named_buttons(root: Control, name: String) -> Array[BaseButton]:
	var result: Array[BaseButton] = []
	if root != null:
		for button: BaseButton in root.find_children("*", "BaseButton", true, false):
			if button.get_meta("eu4_name", "") == name and button.is_visible_in_tree():
				result.append(button)
	return result


func _visible_control(root: Control, name: String) -> Control:
	if root != null:
		for control: Control in root.find_children("*", "Control", true, false):
			if control.get_meta("eu4_name", "") == name and control.is_visible_in_tree():
				return control
	return null


func _press_named(root: Control, name: String) -> bool:
	var buttons := _named_buttons(root, name)
	_expect(buttons.size() == 1 and not buttons[0].disabled, "%s is visible and enabled" % name)
	if buttons.size() != 1 or buttons[0].disabled:
		return false
	buttons[0].pressed.emit()
	return true


func _prepare_foreign_world(world: String) -> Error:
	var error := _copy_fixture(ProjectSettings.globalize_path(WORLD), world)
	if error != OK:
		return error
	var history := world.path_join("history")
	var frontier := history.path_join("provinces/2 - Frontier.txt")
	var foreign_province := FileAccess.get_file_as_string(frontier).replace("FRA", "ENG")
	var tags := world.path_join("common/country_tags/00_m15.txt")
	var files := {tags: FileAccess.get_file_as_string(tags) + "\nENG = \"countries/Acceptance.txt\"\nPOR = \"countries/Acceptance.txt\"\n",
		frontier: foreign_province, history.path_join("provinces/3 - Coast.txt"): foreign_province,
		history.path_join("provinces/4 - Portugal.txt"): foreign_province.replace("ENG", "POR"),
		history.path_join("countries/ENG - Acceptance.txt"): "capital = 2\ntechnology_group = western\n",
		history.path_join("countries/POR - Acceptance.txt"): "capital = 4\ntechnology_group = western\n",
		world.path_join("map/default.map"): FileAccess.get_file_as_string(world.path_join("map/default.map")).replace("max_provinces = 3", "max_provinces = 5"),
		world.path_join("map/definition.csv"): FileAccess.get_file_as_string(world.path_join("map/definition.csv")) + "\n3;0;0;255;Coast;x\n4;255;255;0;Portugal;x\n"}
	DirAccess.make_dir_recursive_absolute(history.path_join("diplomacy"))
	files[history.path_join("diplomacy/00_subject.txt")] = "vassal = { first = ENG second = POR start_date = 1444.1.1 }\n"
	for path: String in files:
		var file := FileAccess.open(path, FileAccess.WRITE)
		if file == null:
			return FileAccess.get_open_error()
		file.store_string(files[path])
	# 原 8x4、24-bit BMP 的右半边为绿色；将其中两行改成蓝色，创建另一个接壤省份。
	var map := world.path_join("map/provinces.bmp")
	var pixels := FileAccess.get_file_as_bytes(map)
	for y in range(2):
		for x in range(4, 8):
			var offset := 54 + y * 24 + x * 3
			pixels[offset] = 255
			pixels[offset + 1] = 0
	# 左上角的一小块单独归葡萄牙，保留英格兰两省均接法国。
	pixels[54 + 2 * 24 + 1] = 255
	var file := FileAccess.open(map, FileAccess.WRITE)
	if file == null:
		return FileAccess.get_open_error()
	file.store_buffer(pixels)
	return OK


func _copy_fixture(source: String, destination: String) -> Error:
	var error := DirAccess.make_dir_recursive_absolute(destination)
	if error != OK:
		return error
	for file: String in DirAccess.get_files_at(source):
		error = DirAccess.copy_absolute(source.path_join(file), destination.path_join(file))
		if error != OK:
			return error
	for folder: String in DirAccess.get_directories_at(source):
		error = _copy_fixture(source.path_join(folder), destination.path_join(folder))
		if error != OK:
			return error
	return OK


func _remove_fixture(path: String) -> void:
	for file: String in DirAccess.get_files_at(path):
		DirAccess.remove_absolute(path.path_join(file))
	for folder: String in DirAccess.get_directories_at(path):
		_remove_fixture(path.path_join(folder))
	DirAccess.remove_absolute(path)


func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures.append("M2A: " + message)
