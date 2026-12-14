# SPDX-License-Identifier: GPL-3.0-only
extends Node

const GUI := "interface/musicplayer.gui"

var _layer := 0
var _directory: String
var _mini: UiRuntime
var _window: UiRuntime
var _last_second := -1
var _extent: Vector2
var _scale := 1.0
@onready var _audio := GameSession.ui_feedback


func _ready() -> void:
	set_process(false)


func setup(directory: String, hud := false, layer := 0) -> void:
	_layer = layer
	_directory = directory
	_audio.playback_changed.connect(_refresh)
	if hud:
		_mini = _mount("musicminicontroller_window")
		if _mini != null:
			var view := _mini.view
			view.alias_control("open_music_player", ["musicplayer_button", "open_music_player"])
			view.bind_button("open_music_player", toggle)
			view.bind_button("music_pause_button", _audio.toggle_pause)
			view.bind_button("music_next_button", _audio.skip_track)
			view.set_tooltip("open_music_player", _loc("MUSICPLAYER_OPEN_PLAYER"))
			view.set_tooltip("music_next_button", _loc("MUSICPLAYER_NEXT"))
			_refresh()


func _mount(branch: String) -> UiRuntime:
	var ui := UiRuntime.new()
	ui.z_index = _layer
	ui.responsive = true
	add_child(ui)
	if not ui.open(_directory, GUI, GameSession.assets, null, branch):
		ui.queue_free()
		return null
	ui.show_window(branch)
	return ui


func layout(extent: Vector2, factor: float) -> void:
	_extent = extent
	_scale = factor
	if _mini != null:
		_mini.fit_window(extent, factor)
	if _window != null:
		var fit := extent / _window.focus.size
		_window.fit_window(extent, minf(factor, minf(fit.x, fit.y)))


func toggle() -> void:
	if close():
		return
	if _window == null:
		_window = _mount("musicplayer_window")
		if _window == null:
			return
		_window.focus.mouse_filter = Control.MOUSE_FILTER_STOP
		var view := _window.view
		view.bind_button("close_button", close)
		view.bind_button("prev_button", _audio.skip_track.bind(-1))
		view.bind_button("next_button", _audio.skip_track)
		view.bind_button("play_button", _audio.toggle_pause)
		view.bind_button("shuffle_button", _audio.toggle_shuffle)
		view.bind_button("weights_button", _audio.toggle_context)
		view.set_tooltip("prev_button", _loc("MUSICPLAYER_PREV"))
		view.set_tooltip("next_button", _loc("MUSICPLAYER_NEXT"))
		var slider := view.get_control("volume_slider") as Slider
		if slider != null:
			slider.value_changed.connect(_volume_changed.bind(slider))
			AppSettings.audio_changed.connect(_sync_volume.bind(slider))
			_sync_volume(slider)
		layout(_extent, _scale)
	_window.show()
	_refresh()
	set_process(true)


func close() -> bool:
	if _window == null or not _window.visible:
		return false
	_window.hide()
	set_process(false)
	return true


func _sync_volume(slider: Slider) -> void:
	slider.set_value_no_signal(lerpf(slider.min_value, slider.max_value, AppSettings.audio_levels.music / 100.0))


func _volume_changed(value: float, slider: Slider) -> void:
	var level := roundi(100 * inverse_lerp(slider.min_value, slider.max_value, value))
	AppSettings.save_and_apply(AppSettings.window_mode, AppSettings.vsync_enabled,
			AppSettings.game_resolution, {"music": level})


func _bind_row(row: Control, item: Dictionary, is_new: bool) -> void:
	var view := UiView.new(row, null, _window)
	if is_new:
		view.set_text("track_label", _audio.track_title(item.id))
		view.bind_button("Background", _audio.select_track.bind(item.id))
		view.bind_button("checkbox_active", _audio.toggle_track.bind(item.id))
		view.set_tooltip("Background", _loc("MUSICPLAYER_PLAY_TRACK"))
		for label in ["track_label", "track_length", "current_track"]:
			var control := view.get_control(label)
			if control != null:
				control.mouse_filter = Control.MOUSE_FILTER_IGNORE
	view.set_disabled("Background", not item.enabled)
	view.set_visible("current_track", item.current)
	view.set_sprite_frame("checkbox_active", 2 if item.enabled else 1)
	view.set_tooltip("checkbox_active", _loc("MUSICPLAYER_DISABLE_TRACK" if item.enabled else "MUSICPLAYER_ENABLE_TRACK"))
	view.set_text("track_length", _time(item.duration) if item.duration > 0 else "")


func _refresh() -> void:
	var playing := _audio.is_playing()
	var action := _loc("MUSICPLAYER_PAUSE" if playing else "MUSICPLAYER_PLAY")
	if _mini != null:
		_mini.view.set_sprite_frame("music_pause_button", 2 if playing else 1)
		_mini.view.set_tooltip("music_pause_button", action)
	if _window == null or not _window.visible:
		return
	var view := _window.view
	var key := _audio.current_track()
	view.set_sprite_frame("play_button", 2 if playing else 1)
	view.set_tooltip("play_button", action)
	view.set_visible("shuffle_active", _audio.shuffle)
	view.set_visible("weights_active", _audio.contextual)
	view.set_tooltip("shuffle_button", _loc("MUSICPLAYER_SHUFFLE_OFF" if _audio.shuffle else "MUSICPLAYER_SHUFFLE_ON"))
	view.set_tooltip("weights_button", _loc("MUSICPLAYER_SHUFFLE_WEIGHTS_OFF" if _audio.contextual else "MUSICPLAYER_SHUFFLE_WEIGHTS_ON"))
	view.set_text("track_name", _audio.track_title(key))
	view.set_text("track_duration", _time(_audio.track_duration(key)))
	_last_second = -1
	_update_elapsed()
	view.bind_keyed_list("music_player_components", "music_track_entry", _audio.playlist(), "id", _bind_row)


func _process(_delta: float) -> void:
	_update_elapsed()


func _update_elapsed() -> void:
	var second := int(_audio.elapsed())
	if _last_second != second:
		_last_second = second
		_window.view.set_text("track_elapsed", _time(second))


static func _time(seconds: float) -> String:
	return "%02d:%02d" % [floori(seconds / 60), int(seconds) % 60]


static func _loc(key: String) -> String:
	return GameSession.assets.localise_eu4(key)
