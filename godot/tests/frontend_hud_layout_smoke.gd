# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree

# 设置 AUGUSTUS_TEST_EU4_DIR 和独立的 APPDATA，通过 --headless --script res://tests/frontend_hud_layout_smoke.gd 运行。
const MAIN_MENU := "res://scenes/main_menu/main_menu.tscn"
const COUNTRY_SELECT := "res://scenes/country_select/country_select.tscn"
const SETTINGS := "res://scenes/settings/settings_dialog.tscn"
const SAVE_DIALOG := "res://scenes/save/save_dialog.tscn"
const OPENING_LOAD := "res://scenes/launcher/opening_load.tscn"
const STOCK_DIALOG := "res://scenes/save/stock_dialog.gd"
const OUTLINER := "res://scenes/game/binders/eu4_outliner.gd"
const MESSAGES := "res://scenes/game/binders/eu4_message_feed.gd"

var _failures: Array[String] = []
var _session: Node


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var directory := OS.get_environment("AUGUSTUS_TEST_EU4_DIR")
	if directory.is_empty():
		printerr("Set AUGUSTUS_TEST_EU4_DIR to the installed EU4 directory.")
		quit(2)
		return
	_session = root.get_node("GameSession")
	_check_local_settings()
	_check_local_save()
	_session.game_directory = directory
	await _check_main_menu()
	_check_save_dialog()
	await _check_stock_dialog()
	_check_opening_overlay(directory)
	var variant := OS.get_environment("AUGUSTUS_TEST_EU4_LAYOUT_VARIANT")
	if not variant.is_empty():
		await _check_variant(variant)
		_session.game_directory = directory
	await _check_hud(directory)
	await _check_country_select(directory)
	if _failures.is_empty():
		await _check_escape_menu()
	for failure in _failures:
		printerr("[FRONTEND_HUD_LAYOUT] ", failure)
	if _failures.is_empty():
		print("[FRONTEND_HUD_LAYOUT] PASS")
	quit(int(not _failures.is_empty()))


func _check_local_settings() -> void:
	_session.game_directory = ProjectSettings.globalize_path("res://tests/fixtures/m15_world")
	var settings: Node = load(SETTINGS).instantiate()
	root.add_child(settings)
	settings.popup_centered()
	_expect(settings._gui == null and settings._initial_focus != null and settings._sliders.size() == 3,
		"settings without the EU4 source retains its local buttons and audio controls")
	settings.free()
	_expect(not paused, "closing the local settings restores processing")


func _check_local_save() -> void:
	var dialog: Window = load(SAVE_DIALOG).instantiate()
	root.add_child(dialog)
	var error: String = dialog.open_for_saving("Example")
	var picker := root.get_node_or_null("LocalSavePicker") as FileDialog
	_expect(error.is_empty() and picker != null and dialog.is_open() and paused,
		"saving without the original GUI retains independent file selection")
	if picker != null:
		_expect(picker.current_file == "Example.augustus", "local picker keeps the save filename and extension")
		picker.hide()
	_expect(not dialog.is_open() and not paused, "closing the local picker restores processing")
	dialog.free()


func _check_main_menu() -> void:
	var menu: Control = load(MAIN_MENU).instantiate()
	root.add_child(menu)
	root.size = Vector2i(1920, 1080)
	await create_timer(0.36).timeout
	if menu._gui == null:
		_expect(false, "main menu mounts interface/frontend.gui")
		menu.free()
		return
	var social: Control = menu._gui.find_named("PersistentSocialButtons")
	var background: Control = menu._gui.find_named("background", social) if social != null else null
	_expect(background != null, "main menu mounts the social strip and background")
	if background != null:
		_expect(social.offset_top == -60.0 and social.anchor_bottom == 1.0 and background.position.x == -100.0,
			"main menu entrance settles on frontend.gui's lower-center social anchor")
		root.size = Vector2i(1280, 720)
		await process_frame
		_expect(background.position.x == -173.0 and is_equal_approx(background.get_global_rect().end.y,
			menu.size.y + (social.offset_top + background.position.y + background.size.y) * menu._gui.scale.y),
			"main menu uses the compact social rule without leaving its bottom anchor")
	var settings_button: BaseButton = menu._gui.find_named("settings_button")
	_expect(settings_button != null and not settings_button.disabled, "main menu enables the original settings button")
	if settings_button != null:
		settings_button.pressed.emit()
		_check_stock_settings(menu.get_node_or_null("SettingsDialog"))
	menu.free()


func _check_stock_settings(settings: Node) -> void:
	_expect(settings != null and settings._gui != null, "settings button opens the original settings dialog")
	if settings == null or settings._gui == null:
		return
	_expect(settings._stock.anchor_left == 0.5 and settings._stock.offset_left == -145.0 and
		settings._stock.get_meta("eu4_name") == "menu_settings",
		"frontend settings uses its own authored center anchor and offsets")
	settings._tabs[1].pressed.emit()
	var list: ScrollContainer = settings._gui.find_named("settings_listbox", settings._pages[1])
	var items := list.get_node_or_null("Items") as VBoxContainer if list != null else null
	_expect(items != null and list.visible and items.get_child_count() == 5 and items.get_theme_constant("separation") == 2,
		"video settings rows use the original list host and spacing")
	settings.free()


func _check_save_dialog() -> void:
	var dialog: Window = load(SAVE_DIALOG).instantiate()
	root.add_child(dialog)
	for saving in [true, false]:
		root.size = Vector2i(721, 481) if saving else Vector2i(1280, 720)
		var error: String = dialog.open_for_saving("Example.augustus") if saving else dialog.open_for_loading()
		var mode := "save" if saving else "load"
		_expect(error.is_empty() and dialog.visible and paused, "%s opens its original popup and pauses the game: %s" % [mode, error])
		if not error.is_empty():
			continue
		var art: Control = dialog._runtime.view.get_control("save_load_game_bg")
		var factor: float = dialog._runtime.scale.x
		var origin := Vector2(root.size) / 2.0 + Vector2(-248, -268) * factor
		_expect(art != null and art.get_global_rect().position.is_equal_approx(Vector2.ZERO) and
			dialog.position == Vector2i(origin.round()) and dialog.size == Vector2i((art.size * factor).ceil()),
			"%s popup starts at the original center offset and crops to the artwork" % mode)
		if saving:
			_expect(dialog._filename != null and dialog._filename.text == "Example", "save field keeps the suggested basename")
		else:
			_expect(dialog._filename == null and dialog._action.disabled, "load requires a selected file")
		(dialog._runtime.view.get_control("cancel") as BaseButton).pressed.emit()
		_expect(not dialog.visible and not paused, "%s cancel closes the popup and restores processing" % mode)
	dialog.free()


func _check_stock_dialog() -> void:
	var steps := []
	var popup: Window = load(STOCK_DIALOG).open(root, "Save?", "Replace the existing save?", func() -> void: steps.append("agree"),
		func() -> void: steps.append("close"))
	_expect(popup != null, "save overwrite uses eu3dialog.gui's DefaultConfirm")
	if popup == null:
		return
	var chrome := popup.get_child(0) as UiRuntime
	var agree := chrome.view.get_control("AgreeButton") as BaseButton
	_expect(chrome.focus.offset_left == -250.0 and agree.position == Vector2(274, 270),
		"confirmation root and Agree button retain the original anchors and offsets")
	await process_frame
	var event := InputEventKey.new()
	event.keycode = KEY_C
	event.pressed = true
	popup.window_input.emit(event)
	_expect(steps == ["close", "agree"] and not popup.visible,
		"original confirmation shortcut closes the dialog before calling its action")
	if popup.visible:
		popup.hide()


func _check_opening_overlay(directory: String) -> void:
	var opening: Control = load(OPENING_LOAD).instantiate()
	root.add_child(opening)
	opening._directory = directory
	opening._build_overlay()
	var status: Control = opening._gui.find_named("bg_load_screen2")
	_expect(status != null and status.visible and opening._tip.size == Vector2(800, 200) and opening._tip.scale == Vector2.ONE,
		"loading status draws the declared art and tips keep authored text dimensions")
	opening.free()


func _check_variant(directory: String) -> void:
	_session.game_directory = directory
	var menu: Control = load(MAIN_MENU).instantiate()
	root.add_child(menu)
	root.size = Vector2i(1280, 720)
	await create_timer(0.36).timeout
	var button: BaseButton = menu._gui.find_named("settings_button")
	_expect(button.position.x == 526.0, "modified frontend.gui relocates the live settings button")
	var tip: UiTooltipManager = _session.ui_tooltip_manager
	var source := Control.new()
	menu.add_child(source)
	tip.set_text_tooltip(source, "Wide tooltip text ".repeat(12), "")
	tip._pointer_position = Vector2(100, 100)
	tip._begin_text_hover(source)
	_expect(tip._card.position == Vector2(131, 124) and tip._card.size.x == 235 and
		tip._label.position == Vector2(13, 18) and tip._label.get_line_count() > 1 and
		tip._normal_style is StyleBoxTexture and tip._normal_style.texture != null,
		"the visible tooltip uses the changed small offset, padding, width and stock art")
	root.size = Vector2i(2000, 1500)
	await process_frame
	_expect(tip._card.position == Vector2(153, 148), "the visible tooltip switches to the changed large offset")
	tip.end_hover(source)
	root.size = Vector2i(1280, 720)
	await process_frame
	var dip: Control = load("res://scenes/game/binders/eu4_diplomacy_page.gd").new()
	var war: Control = load("res://scenes/game/declare_war_dialog.gd").new()
	root.add_child(dip)
	root.add_child(war)
	dip.setup(directory)
	war.setup(directory)
	var frame: Control = dip.view.get_control("countrydiplomacyview")
	for name: String in ["topGold", "bottomGold"]:
		var bar := dip.view.get_control(name) as TextureRect
		var expected := Vector2(17, 83) if name == "topGold" else Vector2(-24, 280)
		_expect(bar.texture != null and bar.size == bar.texture.get_size() and
			(frame.get_global_transform().affine_inverse() * bar.global_position).is_equal_approx(expected),
			"the independent diplomacy ornament follows its changed GUI position: " + name)
	var war_bg: Control = war._view.get_control("Background")
	_expect(is_equal_approx(war_bg.global_position.x - frame.global_position.x, -31),
		"the declaration's mounted artwork follows its modified script inset")
	war.free()
	dip.free()
	if button.position.x == 526.0:
		var rect := button.get_global_rect()
		_click(root, rect.position + Vector2(3, rect.size.y * 0.5))
		var settings := menu.get_node_or_null("SettingsDialog")
		_expect(settings != null, "moved settings button responds outside its old left edge")
		if settings != null:
			settings._tabs[1].pressed.emit()
			var slider: HSlider = settings._gui.find_named("gamma_slider", settings._pages[1])
			_expect(slider.position.x == -49.0 and slider.size.x == 208.0,
				"modified settings.gui changes the mounted gamma slider rectangle")
	menu.free()


func _click(viewport: Viewport, point: Vector2) -> void:
	var motion := InputEventMouseMotion.new()
	motion.position = point
	viewport.push_input(motion, true)
	var event := InputEventMouseButton.new()
	event.button_index = MOUSE_BUTTON_LEFT
	event.position = point
	event.global_position = point
	event.pressed = true
	viewport.push_input(event, true)
	event.pressed = false
	viewport.push_input(event, true)


func _check_hud(directory: String) -> void:
	var outliner: Control = load(OUTLINER).new()
	root.add_child(outliner)
	outliner.setup(directory, null)
	_expect(outliner._panel != null and outliner._panel.anchor_left == 1.0 and outliner._panel.offset_left == -256.0
		and outliner._panel.offset_top == 80.0,
		"sidebar preserves the authored right anchor and top offset")
	outliner.free()
	var messages: Control = load(MESSAGES).new()
	root.add_child(messages)
	messages.setup(directory, null)
	var motion: Dictionary = messages._body.get_meta("ui_window_motion", {}) if messages._body != null else {}
	_expect(messages.dock_from_right == 241.0 and messages.dock_from_bottom == 428.0 and
		motion.get("offset") == Vector2(210.0, 0.0),
		"message feed keeps both bottom-right offsets and the authored horizontal transition")
	await _check_message_row(messages, directory)
	messages.free()


func _check_message_row(messages: Control, directory: String) -> void:
	var loaded: Dictionary = _session.assets.load_ui_document(directory, "interface/menubar.gui")
	var offsets := {}
	for child: Dictionary in loaded.document.templates.message_item.children:
		var pos: Dictionary = child.layout.mode.position
		offsets[child.name] = Vector2(pos.x, pos.y)
	var message := {"seq": 1, "bucket": 0, "event": {"type": "claim_fabricated"},
		"actor": "POL", "actor_name": "Poland", "target": "", "target_name": "",
		"province": "Danzig", "date": "1444.12.11"}
	messages._update_messages({"epoch": messages._epoch, "cursor": 1, "messages": [message]}, message.date)
	await process_frame
	await process_frame
	var items: Control = messages._list.get_node("Items")
	var row: Control = items.get_child(0)
	var flash: TextureRect = messages._view.get_control_in(row, "new_flash")
	var animation: Dictionary = _session.assets.resolve_eu4_sprite(flash.get_meta("eu4_sprite"))
	var fps: float = messages._flash_fps
	var frames: int = messages._flash_frames
	_expect(flash.visible and flash.texture is AtlasTexture and frames == int(animation.get("frames", 0)) and
		fps == float(animation.get("animation_rate_fps", 0.0)) and not messages._flash_looping,
		"a new claim starts the declared non-looping stock flash")
	var actor: RichTextLabel = messages._view.get_control_in(row, "flag")
	var other: RichTextLabel = messages._view.get_control_in(row, "other_flag")
	var title: RichTextLabel = messages._view.get_control_in(row, "title")
	var background: Control = messages._view.get_control_in(row, "background")
	var stock_flag: Texture2D = messages._flags.get_flag(directory, "POL", "GFX_flag_smallest")
	var source_size := Vector2(stock_flag.get_image().get_used_rect().size)
	var tip: String = row.get_meta("lobby_tip_text")
	_expect(title.get_parsed_text() == _session.assets.localisation_source("FABRICATECLAIMSTHEM_TITLE")
		and tip.contains("Poland") and tip.contains("Danzig") and other.get_content_width() == 0,
		"Fabricated Claim keeps the stock title, claimant and province; it has no target flag")
	for factor in [1.0, 1.25]:
		messages.layout_hud(Vector2(root.size), factor)
		await process_frame
		var flag_origin := actor.global_position
		var flag_bounds := Rect2(flag_origin, Vector2(actor.get_content_width(), actor.get_content_height()) * factor)
		_expect((flag_origin - background.global_position).is_equal_approx((offsets.flag - offsets.background) * factor)
			and (title.global_position - background.global_position).is_equal_approx((offsets.title - offsets.background) * factor)
			and (other.global_position - background.global_position).is_equal_approx((offsets.other_flag - offsets.background) * factor),
			"message flag and title follow their own loaded template offsets at ×%s" % factor)
		_expect(flag_bounds.size.is_equal_approx(source_size * factor)
			and background.get_global_rect().encloses(flag_bounds) and messages._list.get_global_rect().encloses(flag_bounds)
			and flag_bounds.end.x <= title.global_position.x and title.get_global_rect().end.x <= other.global_position.x,
			"the unscaled flag art fits the row and cannot drift into the title at ×%s" % factor)
		_click(root, flag_bounds.get_center())
		_expect(messages._tooltip._source == row, "the decorative flag passes input through to the message row at ×%s" % factor)
	var filter: Button = messages._view.get_control("msg_icons_filter_me")
	messages._paint_flashes(2.0 / fps)
	var flash_index := (flash.texture as AtlasTexture).region.position.x
	var flash_elapsed: float = messages._flash_elapsed[1]
	_click(root, filter.get_global_rect().get_center())
	_expect(items.get_child_count() == 0, "message category filter removes the claim only from the visible list")
	var toggle: Button = messages._view.get_control("ToggleMessageInterface")
	_click(root, toggle.get_global_rect().get_center())
	_expect(not UiRuntime.is_window_shown(messages._body), "message toggle requests the stock collapse")
	_click(root, toggle.get_global_rect().get_center())
	_expect(UiRuntime.is_window_shown(messages._body) and items.get_child_count() == 0,
		"message toggle reopens without resetting the category filter")
	messages._paint_flashes(2.0)
	_expect(messages._flash_elapsed[1] == flash_elapsed, "the hidden claim does not spend flash time")
	_click(root, filter.get_global_rect().get_center())
	_expect(items.get_child_count() == 1, "restoring the filter retrieves the original claim")
	flash = messages._view.get_control_in(items.get_child(0), "new_flash")
	_expect(flash.visible and (flash.texture as AtlasTexture).region.position.x == flash_index and flash_index > 0.0,
		"the same claim resumes its flash frame instead of starting again")
	messages._paint_flashes(float(frames) / fps)
	_expect(not flash.visible and not messages._flash_elapsed.has(1), "the flash stops after its last declared frame")
	messages._refresh_rows()
	_expect(not flash.visible, "refreshing a finished claim never replays its flash")
	var batch: Array[Dictionary] = []
	for seq in range(2, 66):
		var entry := message.duplicate()
		entry.seq = seq
		batch.append(entry)
	messages._update_messages({"epoch": messages._epoch, "cursor": 65, "messages": batch}, "1445.3.11")
	_expect(items.get_child_count() == 65, "all unexpired events still appear at exactly 90 game days")
	messages._update_messages({}, "1445.3.12")
	_expect(items.get_child_count() == 0 and batch.size() == 64 and not batch[0].has("retire_day") and messages._cursor == 65,
		"at 91 game days the HUD retires the rows without consuming the source log")


func _check_country_select(directory: String) -> void:
	var error: String = _session.load_game(directory)
	_expect(error.is_empty(), "the installed EU4 opening world loads: %s" % error)
	if not error.is_empty():
		return
	var scene_error := change_scene_to_file(COUNTRY_SELECT)
	_expect(scene_error == OK, "country select scene opens")
	if scene_error != OK:
		return
	await scene_changed
	await create_timer(0.36).timeout
	var lobby := current_scene
	_expect(lobby._ui != null and lobby._ui.focus.get_global_rect().size.is_equal_approx(Vector2(root.size)),
		"the original lobby fills the compact viewport")
	if lobby._ui == null:
		return
	var play: Control = lobby._view.get_control("play_button")
	_expect(play != null and root.get_visible_rect().encloses(play.get_global_rect()),
		"the original bottom-right Start button stays within the compact viewport")
	lobby._show_saves(true)
	var list: Control = lobby._view.get_control("save_games_list")
	_expect(list is ScrollContainer and list.is_visible_in_tree(), "country selection shows the original save list")
	lobby._show_saves(false)
	lobby.map_view.select_country("HUN")
	var host: Control = lobby._single.get_control("player_shield")
	var flag := host.get_node("CountryFlag") as TextureRect
	_expect(flag.is_visible_in_tree() and flag.texture != null and flag.size.is_equal_approx(flag.texture.get_size()),
		"Hungary's selected-country shield has its composed texture and full painted area")
	var marks: Array[Node] = lobby._shield_row.find_children("*", "TextureButton", true, false)
	_expect(not marks.is_empty(), "bookmark has country shield buttons")
	for mark: TextureButton in marks:
		_expect(mark.is_visible_in_tree() and mark.texture_normal != null and mark.get_global_rect().has_area()
			and mark.size.is_equal_approx(mark.texture_normal.get_size()), "bookmark country flag fills its clickable frame")
	lobby.map_view.select_country("FRA")
	lobby._open_mode_dialog()
	var overlay: UiRuntime = lobby._mode_dialog
	_expect(overlay != null, "selecting France opens the original start dialog")
	if overlay != null:
		_expect(overlay.focus.anchor_left == 0.5 and overlay.focus.anchor_top == 0.5 and
			overlay.focus.offset_left == -256.0 and overlay.focus.offset_top == -286.0,
			"the start dialog keeps its authored offsets from the viewport center")
		(overlay.view.get_control("cancel_button") as BaseButton).pressed.emit()
		_expect(not overlay.visible and lobby._ui.process_mode == Node.PROCESS_MODE_INHERIT,
			"canceling the mode dialog unlocks the original lobby")


func _check_escape_menu() -> void:
	var error: String = _session.start_game("FRA")
	_expect(error.is_empty(), "France enters the game: %s" % error)
	if not error.is_empty():
		return
	if change_scene_to_file("res://scenes/game/game.tscn") != OK:
		_expect(false, "game scene opens")
		return
	await scene_changed
	var game := current_scene
	game._show_in_game_menu()
	for window_size in [Vector2i(1280, 720), Vector2i(1920, 1080)]:
		root.size = window_size
		await process_frame
		var art: Control = game._menu_art
		var runtime: UiRuntime = game._menu_runtime
		var panel := runtime.find_named("menu_panel", runtime)
		var messages := runtime.find_named("menu_message_settings", runtime)
		var unsynced := runtime.find_named("menu_unsync", runtime)
		_expect(panel.is_visible_in_tree() and not messages.is_visible_in_tree() and not unsynced.is_visible_in_tree(),
			"Esc opens only the menu buttons, not Message Settings or the cloud-save prompt at %s" % window_size)
		var factor: float = game._menu_runtime.scale.x
		var expected := Vector2(root.size) * 0.5 + Vector2(-234, -268) * factor
		_expect(art is TextureRect and art.is_visible_in_tree() and art.get_global_rect().position.distance_to(expected) < 1.0,
			"Esc menu artwork uses the declared center, window and icon offsets at %s" % window_size)
	_click(root, game._menu_close.get_global_rect().get_center())
	_expect(not game.menu_layer.visible and not paused, "the stock Close button dismisses the Esc menu and resumes play")
	var directory: String = _session.game_directory
	await _check_save_popup(game, true)
	_session.game_directory = ProjectSettings.globalize_path("res://tests/fixtures/m15_world")
	await _check_save_popup(game, false)
	_session.game_directory = directory
	for original in [true, false]:
		if not original:
			_session.game_directory = ProjectSettings.globalize_path("res://tests/fixtures/m15_world")
		await _check_save_roundtrip(current_scene, original)
	_session.game_directory = directory
	_session.session.set_debug_enabled(true)
	var console: CanvasLayer = _session.mount_debug_console()
	var stock: UiRuntime = console._stock
	_expect(stock != null and stock.focus.position == Vector2(5, 150) and
		console._line_edit.position == Vector2(0, 360), "debug console uses core.gui's window and input offsets")
	if stock != null:
		var toggle := InputEventKey.new()
		toggle.keycode = KEY_F10
		toggle.pressed = true
		root.push_input(toggle, true)
		_expect(stock.visible and console._line_edit.has_focus(), "F10 displays and focuses the original console layout")
		console._line_edit.text = "help"
		console._line_edit.text_submitted.emit("help")
		await process_frame
		_expect(console._log.get_parsed_text().begins_with("> help"), "console edit sends commands to the output inside the original list")


func _check_save_popup(game: Node, stock: bool) -> void:
	var kind := "original" if stock else "local"
	for escape in [false, true]:
		paused = escape
		game._open_save_dialog()
		var dialog: Window = game.save_dialog
		var popup := dialog if stock else dialog._local_picker as Window
		var map: Control = game.map_view.flat_view
		_expect(popup != null and popup.visible and dialog.is_open() and paused and
			game._menu_modal_active() and map.material == game.menu_map_filter,
			"%s popup pauses play and applies the map filter" % kind)
		if popup == null:
			break
		await process_frame
		if escape:
			var event := InputEventKey.new()
			event.keycode = KEY_ESCAPE
			event.pressed = true
			root.push_input(event, true)
		else:
			var cancel: BaseButton = dialog._runtime.view.get_control("cancel") if stock else popup.get_cancel_button()
			_click(root, Vector2(popup.position) + cancel.get_global_rect().get_center())
		await process_frame
		_expect(not dialog.is_open() and (not is_instance_valid(popup) or not popup.visible) and not game.menu_layer.visible and
			paused == escape and map.material == null,
			"%s popup closes by %s and restores prior pause and map filter" % [kind, "Escape" if escape else "click"])
		if is_instance_valid(popup) and popup.visible:
			popup.hide()
	paused = false


func _check_save_roundtrip(game: Node, stock: bool) -> void:
	var kind := "original" if stock else "local"
	var filename := "frontend_%s.augustus" % kind
	var path := ProjectSettings.globalize_path("user://saves/" + filename)
	var dialog: Window = game.save_dialog
	var error: String = dialog.open_for_saving(filename)
	_expect(error.is_empty() and dialog.is_open(), "%s save opens: %s" % [kind, error])
	if not dialog.is_open():
		return
	await process_frame
	var popup := dialog if stock else dialog._local_picker as Window
	var submit: BaseButton = dialog._action if stock else popup.get_ok_button()
	_click(root, Vector2(popup.position) + submit.get_global_rect().get_center())
	var deadline := Time.get_ticks_msec() + 3000
	while game._notice_dialog == null and not game.save_error_dialog.visible and Time.get_ticks_msec() < deadline:
		await process_frame
	var info: Dictionary = _session.session.inspect_save(path)
	_expect(str(info.get("error", "")).is_empty() and info.get("country") == "FRA",
		"%s popup writes a valid France save: %s" % [kind, info.get("error", "")])
	if game._notice_dialog != null:
		game._notice_dialog.hide()
	if game.save_error_dialog.visible:
		game.save_error_dialog.hide()
	if info.get("country") != "FRA":
		return
	game._open_load_dialog()
	_expect(dialog.is_open(), "%s load popup opens" % kind)
	if not dialog.is_open():
		return
	await process_frame
	popup = dialog if stock else dialog._local_picker as Window
	if stock:
		var entries: Array[BaseButton] = dialog._browser._rows.get_buttons()
		_expect(entries.size() == 1, "original load popup lists the newly saved file")
		if entries.size() != 1:
			return
		_click(root, Vector2(popup.position) + entries[0].get_global_rect().get_center())
	else:
		popup.current_file = filename
	submit = dialog._action if stock else popup.get_ok_button()
	_click(root, Vector2(popup.position) + submit.get_global_rect().get_center())
	deadline = Time.get_ticks_msec() + 3000
	while (current_scene == null or current_scene == game) and Time.get_ticks_msec() < deadline:
		await process_frame
	_expect(current_scene != null and current_scene != game and _session.get_player_country() == "FRA" and
		_session.get_clock_state().date == info.date, "%s popup reloads the saved campaign" % kind)


func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures.append(message)
