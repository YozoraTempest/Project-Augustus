# SPDX-License-Identifier: GPL-3.0-only
extends Control

signal opening_hud_ready

const MAIN_MENU := "res://scenes/main_menu/main_menu.tscn"
const LAUNCHER := "res://scenes/launcher/launcher.tscn"
const COUNTRY_SELECT := "res://scenes/country_select/country_select.tscn"
const SETTINGS_SCENE := preload("res://scenes/settings/settings_dialog.tscn")
const STOCK_DIALOG := preload("res://scenes/save/stock_dialog.gd")
const LandCombat := preload("res://scenes/game/binders/eu4_land_combat.gd")
const MessageSettings := preload("res://scenes/game/binders/eu4_message_delivery_settings.gd")
const IN_GAME_MENU := "interface/menubar.gui"
const HudChanges := preload("res://scenes/game/hud_changes.gd")
const MENU_LABELS := {
	"menu_load_button": "MENU_BAR_LOAD_GAME", "menu_save_button": "MENU_BAR_SAVE_GAME", "menu_options_button": "MENU_BAR_GAME_OPTIONS",
	"menu_message_button": "MENU_BAR_MESSAGE_SETTINGS", "menu_ai_prefs_button": "PLAYER_AI_PREFS_HEADER", "menu_stats_button": "STATISTICS",
	"privacy_policy_button": "PRIVACY_POLICY", "menu_resign_button": "MENU_BAR_GAME_RESIGN", "menu_quit_button": "MENU_BAR_QUIT",
	"menu_close_button": "CLOSE",
}

@export var menu_map_filter: ShaderMaterial
@onready var map_view: ProvinceMapView = %MapView
@onready var province_view: ProvinceViewBinder = %ProvinceViewBinder
@onready var _siege = $SiegeView
@onready var _army = $ArmyView
@onready var _recruit = $RecruitmentView
@onready var menu_layer: Control = $InGameMenu
@onready var save_dialog: GameSaveDialog = $SaveDialog
@onready var save_error_dialog: AcceptDialog = $SaveError
@onready var disband_dialog: ConfirmationDialog = $DisbandArmyDialog
@onready var war_dialog: Control = $DeclareWarDialog
@onready var peace_dialog: Control = $PeaceDialog
@onready var _war_overview: Control = $WarOverview

var backend: AugustusSession
var _opening_map_adopted := false
var opening_hud_built := false
@onready var _topbar_binder: TopbarBinder = %TopbarBinder
@onready var _speed_controls: SpeedControlsBinder = %SpeedControlsBinder
@onready var _outliner = $RightHud/Outliner
@onready var _messages = $RightHud/CountryMessages
@onready var _minimap = $RightHud/Minimap
@onready var _pause_banner: UiRuntime = $PauseBanner
var _diplomacy: Control
const CommerceWindow := preload("res://scenes/game/binders/commerce_window.gd")
var _covert_fallback: CommerceWindow
@onready var _court = $CourtView
const MultiplayerHud := preload("res://scenes/game/binders/multiplayer_hud.gd")
var _multiplayer: MultiplayerHud
const MUSIC_PLAYER := preload("res://scenes/music_player.gd")
@onready var _music_player: MUSIC_PLAYER = $MusicPlayer
var _menu_runtime: UiRuntime
var _menu_art: Control
var _menu_panel: Control
var _menu_close: Button
var _message_settings: MessageSettings
var _settings_dialog: CanvasLayer
var _notice_dialog: Window
var _menu_was_paused := false
var _message_settings_from_menu := false
var _world_commits: Array[Dictionary] = []
var _selected_province_data := {}
var _selected_province_version: Array = []
var _show_province_during_siege := false
var _recruiting_province := 0
var _shipyard_province := 0
var _macrobuilder := preload("res://scenes/game/binders/eu4_macrobuilder.gd").new()
var _ledger := preload("res://scenes/game/binders/eu4_ledger.gd").new()
var _great_powers := preload("res://scenes/game/binders/eu4_great_powers.gd").new()
var _ages := preload("res://scenes/game/binders/eu4_ages_view.gd").new()
var _government_reforms := preload("res://scenes/game/binders/eu4_government_reforms_view.gd").new()
var _hre := preload("res://scenes/game/binders/eu4_hre_view.gd").new()
var _celestial := preload("res://scenes/game/binders/eu4_celestial_view.gd").new()
var _parliament := preload("res://scenes/game/binders/eu4_parliament_view.gd").new()
var _papacy := preload("res://scenes/game/binders/eu4_papacy_view.gd").new()
var _province_refresh_id := 0
var _shipyard: Control
var _fleet_view: Control
var _land_combat: LandCombat
var _peace_pending: Dictionary = {}
var _split_rounds := 0
var _splitting := false
var _selection_revision := 0
var _last_fleet_selection := PackedInt64Array()


## 用已绘制的选国地图替换场景占位节点；存档载入仍使用场景自带地图。
func adopt_opening_map(opening_map: ProvinceMapView) -> void:
	var placeholder := %MapView
	var index := placeholder.get_index()
	placeholder.free()
	opening_map.reparent(self, false)
	move_child(opening_map, index)
	opening_map.owner = self
	opening_map.unique_name_in_owner = true
	_opening_map_adopted = true


func _ready() -> void:
	# 从编辑器单独运行游戏场景时，回到启动器或选国家，不再打开旧载入页。
	if not GameSession.is_started():
		var target := COUNTRY_SELECT if GameSession.has_game() else LAUNCHER
		get_tree().change_scene_to_file.call_deferred(target)
		return
	AppSettings.apply_game_window()
	backend = GameSession.backend
	var staged := _opening_map_adopted
	var hud: Array[Control] = [_topbar_binder, _speed_controls, $RightHud, _pause_banner]
	if staged:
		for part in hud:
			part.modulate.a = 0.0
	map_view.movement_requested.connect(GameSession.move_armies)
	map_view.fleet_movement_requested.connect(_move_fleets)
	map_view.fleet_movement_cancel_requested.connect(_cancel_fleet_movement)
	map_view.diplomacy_requested.connect(_open_diplomacy)
	map_view.trade_requested.connect(_open_trade_map_icon)
	_army.fleet_requested.connect(_select_fleet.bind(true))
	_army.focus_requested.connect(map_view.focus_army)
	_army.close_requested.connect(map_view.clear_selection)
	_army.unit_selected.connect(map_view.select_army)
	_army.unit_deselected.connect(_deselect_army)
	_army.merge_requested.connect(_merge_armies)
	_army.split_requested.connect(_split_selected_units)
	_army.reorganize_requested.connect(_reorganize_army)
	_army.disband_requested.connect(_open_disband_dialog)
	_army.retreat_requested.connect(_retreat_army)
	disband_dialog.army_disband_requested.connect(_disband_army)
	peace_dialog.confirmed_peace.connect(_make_peace)
	peace_dialog.confirmed_mandate.connect(_demand_mandate)
	peace_dialog.confirmed_covert.connect(_conclude_covert_peace)
	_war_overview.opened.connect(_on_war_overview_opened)
	_war_overview.peace_requested.connect(_open_peace_dialog)
	save_dialog.file_selected.connect(_save_or_load_game)
	save_dialog.open_changed.connect(_sync_menu_map_filter)
	save_error_dialog.visibility_changed.connect(_sync_menu_map_filter)
	var migration_key := backend.take_save_migration_notice_key()
	if not migration_key.is_empty():
		_show_notice.call_deferred("MENU_BAR_LOAD_GAME", GameText.label(migration_key))
	if _opening_map_adopted:
		map_view.enter_game_from_lobby()
	else:
		map_view.show_map(backend, GameSession.renderer)
		map_view.set_mode(MapMode.Type.PROVINCE)
		map_view.enable_fleet_markers()
		map_view.enable_map_markers()
	map_view.prepare_model_pipelines()
	if staged:
		await get_tree().process_frame
	var directory := str(backend.get_game_directory())
	peace_dialog.setup(directory)
	peace_dialog.bind_map(map_view)
	_war_overview.setup(directory, backend, $RightHud/WarShields)
	_army.setup(directory)
	_diplomacy = preload("res://scenes/game/binders/eu4_diplomacy_page.gd").new()
	await _court.setup(directory, _diplomacy, war_dialog, staged)
	if _court.available:
		_diplomacy.war_requested.connect(_open_war_dialog)
		_diplomacy.peace_requested.connect(_open_peace_dialog)
		_diplomacy.capital_requested.connect(map_view.pan_to_province)
		_diplomacy.shield_hover_changed.connect(map_view.set_diplomacy_hover)
		_court.origin_requested.connect(map_view.pan_to_province)
		_court.institution_map_requested.connect(map_view.show_institution_detail)
		_court.mission_center_requested.connect(map_view.center_on_province)
		_court.highlight_provinces_changed.connect(map_view.set_area_highlight)
		_court.diplomacy_visibility_changed.connect(map_view.set_diplomacy_map_active)
		_court.minimum_size_changed.connect(_layout_hud)
	else:
		_diplomacy.free()
	_court.close_requested.connect(_court.set_shown.bind(false))
	if staged:
		await get_tree().process_frame
	_speed_controls.reparent(self, false)
	_speed_controls.setup_original(directory)
	var toggle_diplomacy := Callable()
	if _court.available and _diplomacy.available:
		toggle_diplomacy = _toggle_country_page.bind("diplomacy")
	var toggle_stability := Callable()
	if _court.available and _court.has_page("stability"):
		toggle_stability = _toggle_country_page.bind("stability")
	var toggle_religion := Callable()
	if _court.available and _court.has_page("religion"):
		toggle_religion = _toggle_country_page.bind("religion")
	var toggle_trade := _toggle_country_page.bind("trade")
	if not _court.has_page("trade"):
		var trade := preload("res://scenes/game/binders/eu4_trade_view.gd").new()
		add_child(trade)
		trade.hide()
		trade.setup(directory)
		trade.close_requested.connect(trade.hide)
		var open_trade := Button.new()
		open_trade.text = GameSession.assets.localise_eu4("HEADER_TRADE")
		$RightHud.add_child(open_trade)
		toggle_trade = func() -> void: trade.visible = not trade.visible
		open_trade.pressed.connect(toggle_trade)
		trade.set_anchors_and_offsets_preset(Control.PRESET_CENTER_LEFT)
	_topbar_binder.setup(directory, _toggle_economy if _court.available else Callable(),
		_toggle_court if _court.available else Callable(), toggle_diplomacy, toggle_stability,
		toggle_trade, toggle_religion)
	_topbar_binder.country_page_requested.connect(_open_country_page)
	if staged:
		await get_tree().process_frame
	province_view.setup(directory)
	_shipyard = preload("res://scenes/game/binders/eu4_shipyard.gd").new()
	add_child(_shipyard)
	var shipyard_host := province_view.runtime.view.get_control("province_window") if province_view.uses_eu4_window() else null
	_shipyard.setup(directory, shipyard_host)
	if _shipyard.get_parent() == self:
		_shipyard.set_anchors_and_offsets_preset(Control.PRESET_CENTER_LEFT)
	_shipyard.close_requested.connect(_set_shipyard.bind(0))
	province_view.shipyard_requested.connect(_set_shipyard)
	if staged:
		await get_tree().process_frame
	_fleet_view = preload("res://scenes/game/binders/eu4_fleet_view.gd").new()
	add_child(_fleet_view)
	_fleet_view.setup(directory)
	if _fleet_view._fallback != null:
		_fleet_view.set_anchors_and_offsets_preset(Control.PRESET_CENTER_LEFT)
	_fleet_view.close_requested.connect(map_view.clear_selection)
	_fleet_view.fleet_requested.connect(_select_fleet)
	_fleet_view.split_requested.connect(_split_selected_units)
	_fleet_view.focus_requested.connect(map_view.focus_fleet)
	_fleet_view.landing_changed.connect(func(active: bool) -> void: map_view.fleet_landing_target_active = active)
	province_view.close_requested.connect(map_view.clear_selection)
	_siege.setup(directory)
	_siege.close_requested.connect(map_view.clear_selection)
	_siege.province_requested.connect(_show_sieged_province)
	_siege.armies_requested.connect(map_view.select_armies)
	_siege.merge_requested.connect(_merge_armies)
	_siege.country_requested.connect(_open_diplomacy)
	if province_view.uses_eu4_window() and _recruit.setup(directory, province_view.runtime.view.get_control("province_window")):
		_recruit.close_requested.connect(_set_recruitment.bind(0))
		province_view.recruitment_requested.connect(_set_recruitment)
	province_view.province_requested.connect(map_view.select_province)
	province_view.owner_requested.connect(_open_diplomacy)
	province_view.area_highlight_changed.connect(map_view.set_area_highlight)
	_province_refresh_id = province_view.watch_selection(self, _matches_province_commit, _refresh_selected_province)
	_sync_province_refresh()
	var controls := %MapControls
	if staged:
		await get_tree().process_frame
	_outliner.setup(directory, map_view)
	var outliner_switch := _speed_controls.view.get_control("button_outliner") as Button
	if outliner_switch != null and _outliner.visible:
		outliner_switch.show()
		outliner_switch.tooltip_text = GameSession.assets.localise_eu4("BUTTON_OUTLINER_IRO")
		outliner_switch.pressed.connect(_outliner.toggle_panel)
	_messages.setup(directory, map_view, _blocks_message_popup)
	_messages.bottom_log_opened_changed.connect(_war_overview.set_message_log_open)
	_messages.delivery_settings_requested.connect(_open_message_settings)
	if _court.available and _diplomacy.available:
		_messages.diplomatic_offer_requested.connect(_answer_offer)
	_minimap.setup(directory, map_view)
	_macrobuilder.setup(directory, map_view, _court)
	_topbar_binder.macrobuilder_requested.connect(_macrobuilder.toggle)
	_ledger.setup(directory, self, map_view.pan_to_province, _open_diplomacy)
	add_child(_great_powers)
	move_child(_great_powers, menu_layer.get_index())
	_great_powers.hide()
	_topbar_binder.great_powers_requested.connect(_great_powers.toggle.bind(directory))
	add_child(_ages)
	move_child(_ages, menu_layer.get_index())
	_ages.setup(directory)
	_topbar_binder.ages_requested.connect(_ages.toggle)
	if _court.has_page("government"):
		_court.install_reforms(_government_reforms, directory)
		_topbar_binder.reforms_requested.connect(_toggle_reforms)
	else:
		add_child(_government_reforms)
		move_child(_government_reforms, menu_layer.get_index())
		_government_reforms.setup(directory)
		_topbar_binder.reforms_requested.connect(_government_reforms.toggle)
	add_child(_hre)
	move_child(_hre, menu_layer.get_index())
	_hre.setup(directory)
	add_child(_papacy)
	move_child(_papacy, menu_layer.get_index())
	_papacy.setup(directory)
	add_child(_parliament)
	move_child(_parliament, menu_layer.get_index())
	_parliament.entrance_changed.connect(_minimap.set_parliament)
	_minimap.parliament_requested.connect(_toggle_parliament)
	_parliament.setup(directory)
	add_child(_celestial)
	move_child(_celestial, menu_layer.get_index())
	_celestial.entrance_changed.connect(_minimap.set_celestial)
	_minimap.celestial_requested.connect(_toggle_celestial)
	_celestial.country_requested.connect(_open_diplomacy)
	_celestial.setup(directory)
	_macrobuilder.hre_requested.connect(_toggle_hre)
	_macrobuilder.papacy_requested.connect(_toggle_papacy)
	_minimap.hre_requested.connect(_toggle_hre)
	_minimap.papacy_requested.connect(_toggle_papacy)
	_minimap.ledger_requested.connect(_ledger.toggle)
	_minimap.bottom_log_toggled.connect(_messages.toggle_bottom_log)
	_messages.bottom_log_opened_changed.connect(_minimap.set_bottom_log_open)
	_minimap.menu_requested.connect(_show_in_game_menu)
	if not _minimap.visible:
		ProvinceMapView.add_surface_modes(controls, directory, map_view)
		_add_fallback_hud_buttons(controls)
	if staged:
		await get_tree().process_frame
	if backend.is_network_game():
		_multiplayer = MultiplayerHud.new()
		add_child(_multiplayer)
		move_child(_multiplayer, menu_layer.get_index())
		_multiplayer.setup(_open_save_dialog, _return_to_menu)
	_music_player.setup(directory, true, 0, _speed_controls.view)
	_mount_in_game_menu(directory)
	_land_combat = LandCombat.new()
	add_child(_land_combat)
	move_child(_land_combat, peace_dialog.get_index())
	_land_combat.setup(directory, backend, _blocks_message_popup)
	_land_combat.active_closed.connect(_refresh_army_and_combat)
	var events := preload("res://scenes/game/binders/eu4_event_window.gd").new()
	var event_host := Control.new()
	event_host.name = "EventHost"
	event_host.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(event_host)
	move_child(event_host, peace_dialog.get_index())
	event_host.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	event_host.add_child(events)
	events.province_requested.connect(map_view.pan_to_province)
	events.setup(directory, event_host)
	resized.connect(_layout_hud)
	AppSettings.gui_scale_changed.connect(_layout_hud)
	AppSettings.gui_scale_changed.connect(_layout_in_game_menu)
	_topbar_binder.minimum_size_changed.connect(_layout_hud)
	var fallback_bar := _topbar_binder.view.get_control("topbar_summary")
	if fallback_bar != null:
		if not _court.available:
			_court.install_fallback_decisions(_topbar_binder.view.get_control("actions"))
		fallback_bar.minimum_size_changed.connect(_layout_hud)
	_layout_hud()
	if staged:
		map_view.enable_opening_overlays()
		for part in hud:
			part.modulate.a = 1.0
	map_view.selection_changed.connect(_refresh_selection)
	GameSession.world_committed.connect(_queue_world_refresh)
	_topbar_binder.reveal_alerts()
	opening_hud_built = true
	opening_hud_ready.emit()


func _layout_hud() -> void:
	var bar := _topbar_binder.hud_width(size)
	var clock := _speed_controls.hud_width(size)
	var factor := minf(AppSettings.gui_scale, size.x / maxf(1.0, bar + clock))
	_topbar_binder.layout_hud(size, factor)
	_macrobuilder.layout(size, factor)
	_ledger.layout(size, factor)
	_ages.layout(size, factor)
	_government_reforms.layout(size, factor)
	_hre.layout(size, factor)
	_papacy.layout(size, factor)
	_parliament.layout(size, factor)
	_celestial.layout(size, factor)
	if _court.available:
		var court_top: float = _court.art_origin.y * factor
		var court_scale := minf(factor, minf(maxf(1.0, size.y - court_top) / _court.size.y,
			size.x / (_court.art_origin.x + _court.size.x)))
		_court.position = Vector2(_court.art_origin.x * court_scale, court_top)
		_court.scale = Vector2.ONE * court_scale
	_speed_controls.layout_hud(size, factor)
	_layout_right_hud(factor)
	_army.layout_hud(factor)
	_siege.fit_panel(size, factor)
	_pause_banner.fit_window(size, factor)
	_music_player.layout(size, factor)


func _layout_right_hud(top_scale: float) -> void:
	_minimap.layout_hud(size, top_scale)
	_messages.layout_hud(size, top_scale)
	var mini: Vector2 = _minimap.dock_size()
	var clearance := maxf(mini.y, _messages.dock_from_bottom)
	_outliner.layout_hud(size, top_scale, clearance)
	var rail_width := ceilf(maxf(mini.x, maxf(_messages.dock_from_right, _outliner.dock_from_right)) * top_scale)
	var tools_bar: HBoxContainer = %MapControls
	var tools_size := tools_bar.get_combined_minimum_size()
	tools_bar.scale = Vector2.ONE * minf(top_scale, maxf(1.0, size.x - rail_width - 20.0) / maxf(1.0, tools_size.x))
	tools_bar.pivot_offset = tools_size
	tools_bar.offset_right = -rail_width - 8.0
	tools_bar.offset_left = tools_bar.offset_right - tools_size.x
	var war_dock_right := size.x - mini.x * top_scale
	if not _minimap.visible:
		war_dock_right = size.x + tools_bar.offset_right - tools_size.x * tools_bar.scale.x - 8.0
	_war_overview.layout_hud(size, top_scale, war_dock_right)


func _toggle_court() -> void:
	_toggle_country_page("court")


func _add_fallback_hud_buttons(controls: Control) -> void:
	var hre_button := Button.new()
	hre_button.text = GameText.label("AUG_HUD_HRE")
	hre_button.pressed.connect(_toggle_hre)
	controls.add_child(hre_button)
	var papacy_button := Button.new()
	papacy_button.text = GameText.label("AUG_HUD_PAPACY")
	papacy_button.pressed.connect(_toggle_papacy)
	controls.add_child(papacy_button)


func _toggle_hre() -> void:
	if _hre == null:
		return
	if not _hre.is_open():
		_papacy.close()
		_parliament.close()
		_celestial.close()
	_hre.toggle()


func _toggle_papacy() -> void:
	if _papacy == null:
		return
	if not _papacy.is_open():
		_hre.close()
		_parliament.close()
		_celestial.close()
	_papacy.toggle()


func _toggle_parliament() -> void:
	_hre.close()
	_papacy.close()
	_celestial.close()
	_parliament.toggle()


func _toggle_celestial() -> void:
	_hre.close()
	_papacy.close()
	_parliament.close()
	_celestial.toggle()


func _toggle_economy() -> void:
	_toggle_country_page("economy")


func _toggle_country_page(page: String) -> void:
	if _court.is_shown() and _court.active_page == page:
		_court.set_shown(false)
	else:
		_open_country_page(page)


func _open_country_page(page: String) -> void:
	if _court.has_page(page):
		_close_war_pages()
		map_view.clear_selection()
		_court.open_page(page)


func _toggle_reforms() -> void:
	_close_war_pages()
	map_view.clear_selection()
	_court.toggle_reforms()


func _answer_offer(offer: Dictionary) -> void:
	if not GameSession.is_started() or offer.target != GameSession.get_player_country():
		return
	_open_diplomacy(offer.actor)
	_diplomacy.call("answer_offer", offer)


func _open_diplomacy(tag: String) -> void:
	if tag.is_empty():
		return
	if not _court.available or not is_instance_valid(_diplomacy) or not _diplomacy.available:
		if tag != GameSession.get_player_country():
			if is_instance_valid(_covert_fallback):
				_covert_fallback.dismiss()
			_covert_fallback = CommerceWindow.new()
			_covert_fallback.open_for(self, "", {"kind": "espionage_overview", "target": tag})
		return
	_close_war_pages()
	if not _court.is_shown() or _court.active_page != "diplomacy":
		map_view.clear_selection()
	_court.open_page("diplomacy", tag)


func _open_trade_map_icon(_node_id: String) -> void:
	if _court.is_shown() and _court.active_page == "trade":
		return
	_toggle_country_page("trade")


func _on_war_overview_opened() -> void:
	peace_dialog.dismiss()
	_close_country_and_selection()


func _close_war_pages() -> void:
	_war_overview.close()
	peace_dialog.dismiss()


func _close_country_and_selection() -> void:
	_court.set_shown(false)
	map_view.clear_selection()


func _select_fleet(fleet: int, after_order: bool) -> void:
	if after_order:
		map_view.refresh_fleets()
		_last_fleet_selection = PackedInt64Array([fleet])
	map_view.select_fleet(fleet)
	_last_fleet_selection = map_view.selected_fleets


func _select_fleets_after_order(fleets: PackedInt64Array) -> void:
	_last_fleet_selection = fleets
	map_view.select_fleets(fleets)
	_last_fleet_selection = map_view.selected_fleets


func _move_fleets(fleets: PackedInt64Array, destination: int) -> void:
	var army: int = _fleet_view.landing_army(fleets[0]) if fleets.size() == 1 and backend.get_province_kind(destination) == "land" else 0
	if army > 0:
		var fleet := fleets[0]
		var receipt := await GameSession.dispatch_command("land_army", {"fleet_id": fleet, "army_id": army, "destination": destination})
		if receipt.ok:
			GameSession.ui_feedback.play_cue("army_move")
			_fleet_view.finish_landing(fleet)
			if map_view.selected_fleet == fleet: map_view.select_army(army)
		else:
			GameSession.ui_feedback.play_cue("illegal_moveorder")
		return
	var accepted := false
	for fleet in fleets:
		var receipt := await GameSession.dispatch_command("move_fleet", {"fleet_id": fleet, "destination": destination})
		if receipt.ok and not accepted:
			accepted = true
			GameSession.ui_feedback.play_cue("navy_move")
	if not accepted:
		GameSession.ui_feedback.play_cue("illegal_moveorder")


func _cancel_fleet_movement(fleets: PackedInt64Array, origin: int) -> void:
	for fleet in fleets:
		await GameSession.dispatch_command("cancel_fleet_movement", {"fleet_id": fleet, "origin": origin})


func _set_shipyard(province_id: int) -> void:
	_shipyard_province = province_id
	if province_id > 0:
		province_view.close_building_picker()
		_set_recruitment(0)
	_shipyard.present(province_id)
	_sync_province_refresh()


func _set_recruitment(province_id: int) -> void:
	if province_id > 0 and _shipyard_province > 0: _set_shipyard(0)
	_recruiting_province = province_id
	if province_id > 0:
		province_view.close_building_picker()
	_recruit.present(province_id)
	_sync_province_refresh()


func _close_front_window() -> bool:
	if peace_dialog.visible:
		peace_dialog.cancel()
	elif is_instance_valid(_covert_fallback) and _covert_fallback.is_visible_in_tree():
		_covert_fallback.dismiss()
	elif _court.is_shown() and (_court.close_estate_picker() or _court.close_policy_picker() \
			or _court.close_advisor_picker() or _court.close_country_subview() or _court.close_war_sheet()):
		return true
	elif _court.is_shown() and _court.active_page == "estates":
		_court.set_shown(false)
	elif _fleet_view != null and _fleet_view.is_visible_in_tree():
		if _fleet_view.close_reorganization():
			return true
		var mission: Control = _fleet_view._mission_view
		if mission == null or not mission.is_open():
			return false
		mission._on_close()
	else:
		return false
	return true


func _input(event: InputEvent) -> void:
	if event.is_action_pressed("ui_cancel", true):
		if _menu_modal_active() or menu_layer.visible or disband_dialog.visible:
			return
		if event.is_echo() or _close_front_window():
			get_viewport().set_input_as_handled()
			return
	if _messages.handle_announcement_key(event):
		get_viewport().set_input_as_handled()
		return
	if _celestial.handle_key(event) or _parliament.handle_key(event):
		get_viewport().set_input_as_handled()
		return
	if _hre != null and _hre.handle_key(event):
		get_viewport().set_input_as_handled()
		return
	if _papacy != null and _papacy.handle_key(event):
		get_viewport().set_input_as_handled()
		return
	if _ages != null and _ages.handle_key(event):
		get_viewport().set_input_as_handled()
		return
	if _government_reforms != null and _government_reforms.handle_key(event):
		get_viewport().set_input_as_handled()
		return
	if event.is_action_pressed("ui_cancel") and not menu_layer.visible and _music_player.close():
		get_viewport().set_input_as_handled()
		return
	if _multiplayer and not _menu_modal_active() and not menu_layer.visible and _multiplayer.handle_key(event):
		return
	if not _blocks_message_popup() and _ledger.handle_key(event):
		return
	if not _blocks_message_popup() and _macrobuilder.handle_key(event):
		get_viewport().set_input_as_handled()
		return
	if _land_combat != null and not _blocks_message_popup() and _land_combat.close_from_key(event):
		get_viewport().set_input_as_handled()
		return
	if event.is_pressed() and not event.is_echo() and _messages.close_filters_from_event(event):
		get_viewport().set_input_as_handled()
		return
	if not event.is_action_pressed("ui_cancel") or event.is_echo():
		return
	if _great_powers.is_visible_in_tree():
		_great_powers.close()
	elif _war_overview.visible:
		_war_overview.close()
	elif _outliner.is_visible_in_tree() and _outliner.close_options():
		pass
	elif _army.close_reorganization():
		pass
	elif _shipyard_province > 0:
		_set_shipyard(0)
	elif _recruiting_province > 0:
		_set_recruitment(0)
	elif province_view.close_building_picker():
		pass
	elif _court.is_shown():
		_court.set_shown(false)
	elif _siege.visible or map_view.selected_army > 0 or map_view.selected_fleet > 0:
		map_view.clear_selection()
	else:
		return
	get_viewport().set_input_as_handled()


func _unhandled_key_input(event: InputEvent) -> void:
	if event is InputEventKey and event.pressed and not event.echo:
		var focus := get_viewport().gui_get_focus_owner()
		if not (focus is LineEdit or focus is TextEdit or _menu_modal_active() or menu_layer.visible or disband_dialog.visible or peace_dialog.visible or _war_overview.visible):
			var key: Key = event.get_keycode_with_modifiers()
			if _army.try_split_shortcut(key) or (_fleet_view != null and _fleet_view.try_split_shortcut(key)) \
					or (_siege.visible and _siege.try_shortcut(key)) \
					or _minimap.try_mode_shortcut(key) or _hre.try_shortcut(key) or _papacy.try_shortcut(key):
				get_viewport().set_input_as_handled()
				return
	if not event.is_action_pressed("ui_cancel") or event.is_echo():
		return
	if _menu_modal_active() or menu_layer.visible or disband_dialog.visible:
		return
	get_viewport().set_input_as_handled()
	if province_view.visible and map_view.selected_province > 0:
		map_view.clear_selection()
	else:
		_show_in_game_menu()


func _mount_in_game_menu(directory: String) -> void:
	_menu_runtime = UiRuntime.new()
	menu_layer.add_child(_menu_runtime)
	var loaded := GameSession.assets.load_ui_document(directory, IN_GAME_MENU)
	if loaded.ok and loaded.document.templates.has("menu"):
		var document: Dictionary = loaded.document.duplicate()
		document.coordinate_space = "baseline_1080"
		document.roots = [document.templates.menu]
		_menu_runtime.responsive = true
		_menu_runtime.open_spec(document, GameSession.ui_font_cache)
		_menu_runtime.show_window("menu")
		for child: Control in _menu_runtime.focus.get_children():
			if child is TextureRect and child.get_meta("eu4_name", "") == "menu":
				_menu_art = child
				break
		_menu_runtime.show_window("menu_panel")
		_menu_panel = _menu_runtime.focus
		if _menu_art != null:
			_menu_art.show()
	if not _menu_art is TextureRect or _menu_art.texture == null:
		var controls: Array = []
		for slot: String in MENU_LABELS:
			controls.append(UiSpec.button(slot, {"text": GameSession.assets.localise_eu4(MENU_LABELS[slot]), "min_size": Vector2(192, 30)}))
		_menu_runtime.responsive = false
		_menu_runtime.open_spec(UiSpec.document("m1.in_game_menu", [
			UiSpec.panel("menu_card", {"gap": 4, "padding": [16, 16, 16, 16], "theme_token": "panel.card"}, controls),
		]))
		_menu_art = _menu_runtime.view.get_control("menu_card")
		_menu_panel = _menu_art
		_menu_art.minimum_size_changed.connect(_layout_in_game_menu)
	_message_settings = MessageSettings.new()
	menu_layer.add_child(_message_settings)
	_message_settings.setup(_menu_runtime, _messages.has_delivery_log())
	_message_settings.closed.connect(_return_from_message_settings)
	_message_settings.save_failed.connect(func(error: Error) -> void:
		_show_notice("MENU_BAR_MESSAGE_SETTINGS", error_string(error)))
	var actions := {
		"menu_load_button": _open_load_dialog, "menu_save_button": _open_save_dialog,
		"menu_options_button": _open_settings, "menu_resign_button": _return_to_menu,
		"menu_quit_button": get_tree().quit, "menu_close_button": _hide_in_game_menu,
	}
	if _multiplayer:
		actions.menu_ai_prefs_button = _multiplayer.show_players
		actions.menu_resign_button = _multiplayer.confirm_exit
		actions.menu_quit_button = _multiplayer.confirm_exit.bind(_quit_multiplayer)
		_menu_runtime.view.set_button_text("menu_ai_prefs_button", GameSession.session.lobby_text("AUG_MP_PLAYERS"))
	for slot: String in MENU_LABELS:
		var button := _menu_runtime.view.get_control(slot) as Button
		if button == null:
			continue
		if slot == "menu_message_button":
			button.pressed.connect(_open_message_settings)
			continue
		if not actions.has(slot) or (slot == "menu_load_button" and backend.is_network_game()) or (slot == "menu_save_button" and not backend.can_save_game()):
			button.disabled = true
			button.self_modulate = Color(0.58, 0.58, 0.58)
			continue
		var action: Callable = actions[slot]
		button.pressed.connect(func() -> void:
			_hide_in_game_menu()
			action.call()
		)
		if slot == "menu_close_button":
			_menu_close = button
			var esc := InputEventKey.new()
			var key := OS.find_keycode_from_string(str(button.get_meta("eu4_shortcut", "")))
			esc.keycode = key if key != KEY_NONE else KEY_ESCAPE
			button.shortcut = Shortcut.new()
			button.shortcut.events = [esc]
	menu_layer.resized.connect(_layout_in_game_menu)
	menu_layer.visibility_changed.connect(_sync_menu_map_filter)
	_layout_in_game_menu()


func _sync_menu_map_filter() -> void:
	# 仅处理地图视口输出；兵牌、文字和菜单仍使用自己的颜色。
	var grade := menu_map_filter if menu_layer.visible or _menu_modal_active() else null
	map_view.flat_view.material = grade


func _menu_modal_active() -> bool:
	return _settings_dialog != null or is_instance_valid(_notice_dialog) or save_dialog.is_open() or save_error_dialog.visible


func _blocks_message_popup() -> bool:
	return menu_layer.visible or _menu_modal_active() or disband_dialog.visible or peace_dialog.visible


func _layout_in_game_menu() -> void:
	_menu_runtime.set_layout_resolution(menu_layer.size)
	var art_size := _menu_art.size.max(_menu_art.get_combined_minimum_size())
	art_size = art_size.max(_message_settings.art_size())
	var available := menu_layer.size.max(Vector2.ONE)
	var factor := minf(AppSettings.gui_scale, minf(available.x / art_size.x, available.y / art_size.y))
	if _menu_art is TextureRect:
		_menu_runtime.fit_window(menu_layer.size, factor)
		return
	var art_origin := _menu_art.position
	if _menu_art.get_parent_control() != _menu_runtime:
		art_origin += _menu_art.get_parent_control().position
	_menu_runtime.scale = Vector2.ONE * factor
	var origin := (menu_layer.size - art_size * factor) * 0.5 - art_origin * factor
	_menu_runtime.offset_left = roundf(origin.x)
	_menu_runtime.offset_top = roundf(origin.y)
	_menu_runtime.offset_right = _menu_runtime.offset_left
	_menu_runtime.offset_bottom = _menu_runtime.offset_top


func _show_in_game_menu() -> void:
	_messages.close_filters()
	if backend.is_network_game():
		process_mode = PROCESS_MODE_DISABLED
	else:
		_menu_was_paused = get_tree().paused
		get_tree().paused = true
	menu_layer.show()
	if _menu_close != null:
		_menu_close.grab_focus()


func _hide_in_game_menu() -> void:
	if menu_layer.visible:
		menu_layer.hide()
		if backend.is_network_game():
			process_mode = PROCESS_MODE_INHERIT
		else:
			get_tree().paused = _menu_was_paused


func _open_message_settings() -> void:
	_message_settings_from_menu = menu_layer.visible
	if not _message_settings_from_menu:
		_show_in_game_menu()
	_menu_panel.hide()
	_message_settings.open()
	_layout_in_game_menu()


func _return_from_message_settings() -> void:
	_menu_art.show()
	_menu_panel.show()
	if not _message_settings_from_menu:
		_hide_in_game_menu()
		return
	_layout_in_game_menu()
	var button := _menu_runtime.view.get_control("menu_message_button") as Button
	if button != null:
		button.grab_focus()


func _quit_multiplayer() -> void:
	# Let the room worker finish sending Done before unloading the extension.
	process_mode = PROCESS_MODE_DISABLED
	while not backend.poll_room_shutdown():
		await get_tree().process_frame
	GameSession.clear_game()
	get_tree().quit()


func _return_to_menu() -> void:
	GameSession.clear_game()
	get_tree().change_scene_to_file(MAIN_MENU)


func _open_settings() -> void:
	_settings_dialog = SETTINGS_SCENE.instantiate()
	add_child(_settings_dialog)
	_settings_dialog.tree_exited.connect(_settings_closed, CONNECT_ONE_SHOT)
	_settings_dialog.call("popup_centered")
	_sync_menu_map_filter()


func _settings_closed() -> void:
	_settings_dialog = null
	_sync_menu_map_filter()


func _open_save_dialog() -> void:
	if not backend.can_save_game():
		return
	var filename := "%s_%s.augustus" % [GameSession.get_player_country(), GameSession.get_clock_state().date]
	var error := save_dialog.open_for_saving(filename)
	if not error.is_empty():
		_show_notice("SAVEGAME_ERROR_WRITING", error)


func _open_load_dialog() -> void:
	if backend.is_network_game():
		return
	var error := save_dialog.open_for_loading()
	if not error.is_empty():
		_show_notice("SAVEGAME_ERROR_LOADING", error)


func _save_or_load_game(path: String) -> void:
	if save_dialog.file_mode == FileDialog.FILE_MODE_OPEN_FILE:
		var load_error := GameSession.load_saved_game(path)
		if load_error.is_empty():
			get_tree().reload_current_scene.call_deferred()
		else:
			_show_notice.call_deferred("SAVEGAME_ERROR_LOADING", load_error)
		return
	var error := await GameSession.save_game(path, save_dialog.compressed)
	if not error.is_empty():
		_show_notice.call_deferred("SAVEGAME_ERROR_WRITING", error)
		return
	_show_notice.call_deferred("MENU_BAR_SAVE_GAME", ProjectSettings.globalize_path(path))


func _show_notice(title_key: String, message: String) -> void:
	var title := GameSession.assets.localise_eu4(title_key)
	if is_instance_valid(_notice_dialog):
		_notice_dialog.hide()
	_notice_dialog = STOCK_DIALOG.open(self, title, message, Callable(), _notice_closed)
	if _notice_dialog != null:
		_sync_menu_map_filter()
		return
	save_error_dialog.title = title
	save_error_dialog.ok_button_text = GameSession.assets.localise_eu4("OK")
	save_error_dialog.dialog_text = message
	save_error_dialog.popup_centered()


func _notice_closed() -> void:
	_notice_dialog = null
	_sync_menu_map_filter()


func _queue_world_refresh(change: Dictionary) -> void:
	if _world_commits.is_empty():
		_flush_world_refresh.call_deferred()
	_world_commits.append(change)


func _flush_world_refresh() -> void:
	var commits := _world_commits
	_world_commits = []
	if commits.is_empty() or not is_inside_tree():
		return
	var reset := commits.any(func(change: Dictionary) -> bool: return change.get("reset", false))
	var date_changed := commits.any(func(change: Dictionary) -> bool: return change.date_changed)
	var armies_changed := commits.any(func(change: Dictionary) -> bool: return HudChanges.has_domain(change, HudChanges.ARMIES))
	var fleets_changed := commits.any(func(change: Dictionary) -> bool: return HudChanges.has_domain(change, HudChanges.FLEETS))
	_land_combat.poll()
	if reset or date_changed or armies_changed or fleets_changed:
		_war_overview.refresh(reset)
	var had_army := map_view.selected_army > 0
	var id := map_view.selected_province
	map_view.refresh_armies(armies_changed)
	if reset or date_changed or fleets_changed:
		map_view.refresh_fleets()
		_fleet_view.present(map_view.selected_fleet, map_view.fleet_markers.fleets, map_view.selected_fleets)
	if had_army and (date_changed or armies_changed):
		_refresh_army_and_combat()
	if id == 0:
		return
	var sight := map_view.province_visibility(id)
	if sight == 0:
		map_view.clear_selection()
		return


func _matches_province_commit(change: Dictionary) -> bool:
	return map_view.selected_province > 0 and (change.get("date_changed", false) \
		or HudChanges.has_domain(change, ProvinceViewBinder.DOMAINS))


func _siege_open() -> bool:
	return _siege.available and UiRuntime.is_window_shown(_siege.focus)


func _sync_province_refresh() -> void:
	var id := map_view.selected_province
	GameSession.ui_refresh.set_active(_province_refresh_id, id > 0 and (
		province_view.is_panel_open() or _siege_open() or id == _shipyard_province or id == _recruiting_province))


func _refresh_selected_province(change: Dictionary) -> void:
	# A controller callback can run before the deferred map update.
	_flush_world_refresh()
	var id := map_view.selected_province
	if id <= 0 or _shipyard == null:
		return
	if map_view.province_visibility(id) == 0:
		map_view.clear_selection()
		return
	var reset: bool = change.get("reset", false)
	_refresh_province(id, reset, province_view.is_panel_open() or _siege_open())
	if change.is_empty():
		return
	var commits: Array[Dictionary] = [change]
	var date_stamp := GameSession.date_stamp(str(change.get("date", ""))) if change.get("date_changed", false) else 0
	province_view.refresh_related(commits, date_stamp, GameSession.get_player_country(), reset)


func _refresh_selection() -> void:
	_selection_revision += 1
	_split_rounds = 0
	for fleet in map_view.selected_fleets:
		if fleet not in _last_fleet_selection:
			GameSession.ui_feedback.play_cue("boat_click")
			break
	_last_fleet_selection = map_view.selected_fleets
	var id := map_view.selected_province
	if id > 0 and GameSession.is_observer():
		var owner: Variant = backend.get_province_info(id).get("owner")
		if owner is String and not owner.is_empty():
			GameSession.observe_country(owner)
	_show_province_during_siege = false
	if id > 0 or map_view.selected_army > 0 or map_view.selected_fleet > 0:
		_close_war_pages()
		_court.set_shown(false)
	_refresh_army_and_combat(true)
	_fleet_view.present(map_view.selected_fleet, map_view.fleet_markers.fleets, map_view.selected_fleets)
	if _shipyard_province > 0 and _shipyard_province != id:
		_set_shipyard(0)
	if _recruiting_province > 0 and _recruiting_province != id:
		_set_recruitment(0)
	_refresh_province(id)


func _refresh_army_and_combat(selection_changed := false) -> void:
	if _land_combat != null:
		_land_combat.present_active(map_view.selected_army if map_view.selected_armies.size() == 1 else 0, selection_changed)
		if _land_combat.is_active_open():
			_army.hide()
			return
	_army.present(map_view.selected_army, map_view.selected_armies)


func _show_sieged_province() -> void:
	_show_province_during_siege = true
	_refresh_province(map_view.selected_province)


func _refresh_province(id: int, reset := false, show_panel := true) -> void:
	var version: Dictionary = backend.get_ui_read_version()
	var key := [version.epoch, version.revision, id]
	if key != _selected_province_version:
		_selected_province_version = key
		_selected_province_data = backend.get_province_info(id) if id > 0 else {}
	var province := _selected_province_data
	if not province.has("siege_panel"):
		_show_province_during_siege = false
	elif show_panel and _siege.available and not _show_province_during_siege:
		_set_recruitment(0)
		province_view.set_panel_open(false)
		province_view.hide()
		_siege.present(province)
		_sync_province_refresh()
		return
	_siege.dismiss()
	if id == 0:
		province_view.set_panel_open(false)
	var owner: Variant = province.get("owner")
	if _shipyard_province > 0 and (owner != GameSession.get_player_country() or province.get("controller") != owner):
		_set_shipyard(0)
	if _recruiting_province > 0 and (owner != GameSession.get_player_country() or province.get("controller") != owner):
		_set_recruitment(0)
	if show_panel or id == 0:
		province_view.show_info(province, province.get("owner_military_level"), reset)
	if show_panel and id > 0:
		province_view.set_panel_open(true)
	_sync_province_refresh()


func _retreat_army(army_id: int) -> void:
	_army.show_error(await GameSession.retreat_army(army_id))


func _deselect_army(id: int) -> void:
	var remaining := map_view.selected_armies.duplicate()
	var index := remaining.find(id)
	if index != -1:
		remaining.remove_at(index)
		map_view.select_armies(remaining)


func _merge_armies(target: int, sources: PackedInt64Array) -> void:
	var error := await GameSession.merge_armies(target, sources)
	_army.show_error(error)
	if error.is_empty():
		map_view.select_army(target)


func _split_selected_units() -> void:
	_split_rounds += 1
	if _splitting:
		return
	_splitting = true
	while _split_rounds > 0:
		_split_rounds -= 1
		_flush_world_refresh()
		var naval := not map_view.selected_fleets.is_empty()
		var was_multiple := (map_view.selected_fleets.size() if naval else map_view.selected_armies.size()) > 1
		var revision := _selection_revision
		var orders: Array[Dictionary] = _fleet_view.split_orders(map_view.fleet_markers.fleets) \
			if naval else _army.split_orders()
		if orders.is_empty():
			continue
		var children := await GameSession.split_units(orders, naval)
		if children.is_empty() or revision != _selection_revision:
			continue
		_flush_world_refresh()
		# 单选移交给新编组；批选保留两半以便继续分割整批。
		var remaining_rounds := _split_rounds
		var selected := children
		if was_multiple:
			selected.append_array(map_view.selected_fleets if naval else map_view.selected_armies)
		if naval:
			_select_fleets_after_order(selected)
		else:
			map_view.select_armies(selected)
		_split_rounds = remaining_rounds
	_splitting = false


func _reorganize_army(army_id: int, right_indices: PackedInt32Array, select_right: bool, target_id: int) -> void:
	var result := await GameSession.reorganize_army(army_id, right_indices, target_id)
	if not result.error.is_empty():
		_army.show_error(result.error)
		return
	_army.finish_reorganization()
	var left_id: int = result.left_army_id
	var right_id: int = result.army_id
	var selected_id := right_id if select_right else left_id
	if selected_id == 0:
		selected_id = left_id if select_right else right_id
	map_view.select_army(selected_id)


func _open_war_dialog(tag: String) -> void:
	var error: String = _court.open_war_sheet(backend, tag)
	if not error.is_empty():
		_diplomacy.show_action_error(error)


func _open_peace_dialog(tag: String, war_id := 0) -> void:
	if peace_dialog.visible:
		return
	var epoch: int = backend.get_ui_read_version().epoch
	# 外交入口不带战争编号；只在已有在途提案时解析，防止重开同一场。
	if war_id == 0 and not _peace_pending.is_empty():
		var negotiations: Dictionary = backend.get_peace_view(tag, 0, false)
		war_id = int(negotiations.get("war_id", 0))
	if _peace_pending.has([epoch, war_id]):
		return
	var error: String = peace_dialog.open_for_country(backend, tag, war_id)
	if not error.is_empty():
		if _court.is_shown() and _court.active_page == "diplomacy" and _diplomacy.tag == tag:
			_diplomacy.show_action_error(error)
		return
	_war_overview.close()
	_close_country_and_selection()


func _conclude_covert_peace(war_id: int, order: Dictionary) -> void:
	var epoch: int = backend.get_ui_read_version().epoch
	var key: Array = [epoch, war_id]
	if _peace_pending.has(key) or int(order.get("epoch", -1)) != epoch:
		return
	_peace_pending[key] = true
	var kind: String = "conclude_revolution_peace" if order.get("revolution", false) else "conclude_covert_peace"
	order.erase("revolution")
	var result: Dictionary = await GameSession.dispatch_command(kind, order)
	_peace_pending.erase(key)
	if epoch == int(backend.get_ui_read_version().epoch) and not bool(result.ok):
		_show_notice("PEACETITLE", str(result.message))


func _demand_mandate(war_id: int, order: Dictionary) -> void:
	var epoch: int = backend.get_ui_read_version().epoch
	var key := [epoch, war_id]
	if _peace_pending.has(key) or order.get("war_id") != war_id or order.get("epoch") != epoch:
		return
	_peace_pending[key] = true
	await GameSession.dispatch_command("demand_mandate", order)
	_peace_pending.erase(key)


func _make_peace(tag: String, provinces: PackedInt64Array, ducats_loans: int, war_id: int,
		offer: bool, annul_alliances: PackedStringArray, return_cores: Dictionary,
		special_terms: PackedStringArray) -> void:
	var epoch: int = backend.get_ui_read_version().epoch
	var key := [epoch, war_id]
	_peace_pending[key] = true
	await GameSession.make_peace(tag, provinces, ducats_loans, war_id, offer, annul_alliances, return_cores, special_terms)
	_peace_pending.erase(key)


func _open_disband_dialog(army_id: int) -> void:
	var error: String = disband_dialog.open_for_army(backend, army_id)
	if not error.is_empty():
		_army.show_error(error)


func _disband_army(army_id: int) -> void:
	var army := backend.get_army_counter(army_id)
	var error := await GameSession.disband_army(army_id)
	if not error.is_empty():
		map_view.refresh_armies()
		_army.present(map_view.selected_army, map_view.selected_armies)
		_army.show_error(error)
		return
	map_view.select_province(army.province)
