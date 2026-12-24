# SPDX-License-Identifier: GPL-3.0-only
extends Node

const Playlist := preload("res://scenes/music_playlist.gd")
const Drag := preload("res://ui/runtime/ui_window_drag.gd")
const GUI := "interface/musicplayer.gui"
const MINI_TOGGLE := "button_nextsong"

var _layer := 0
var _directory: String
var _mini: UiRuntime
var _window: UiRuntime
var _playlist: Playlist
var _glows: Array[Dictionary] = []
var _last_second := -1
var _time_poll := 0.0
var _extent: Vector2
var _scale := 1.0
@onready var _audio := GameSession.ui_feedback


func _ready() -> void:
	set_process(false)


func setup(directory: String, hud := false, layer := 0, speed_controls: UiView = null) -> void:
	_layer = layer
	_directory = directory
	_audio.playback_changed.connect(_refresh)
	if hud:
		_mini = _mount("musicminicontroller_window")
		if _mini != null:
			if speed_controls != null and speed_controls.get_control(MINI_TOGGLE) is BaseButton:
				_mini.focus.hide()
				speed_controls.bind_button(MINI_TOGGLE, _toggle_mini)
				speed_controls.set_tooltip(MINI_TOGGLE, _loc("MUSICPLAYER_TOGGLE_CONTROLLER"))
				speed_controls.set_visible(MINI_TOGGLE, true)
			var view := _mini.view
			view.alias_control("open_music_player", ["musicplayer_button", "open_music_player"])
			view.bind_button("open_music_player", toggle)
			view.bind_button("music_pause_button", _audio.toggle_pause)
			view.bind_button("music_next_button", _audio.skip_track)
			view.set_tooltip("open_music_player", _loc("MUSICPLAYER_OPEN_PLAYER"))
			view.set_tooltip("music_next_button", _loc("MUSICPLAYER_NEXT"))
			_refresh()


func _toggle_mini() -> void:
	var panel := _mini.focus
	UiRuntime.set_window_shown(panel, not UiRuntime.is_window_shown(panel))


func _mount(branch: String) -> UiRuntime:
	var ui := UiRuntime.new()
	ui.z_index = _layer
	ui.responsive = true
	add_child(ui)
	if not ui.open(_directory, GUI, GameSession.assets, null, branch):
		ui.queue_free()
		return null
	ui.show_window(branch)
	ui.mount_declared_background(ui.focus)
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
		Drag.attach(_window.focus, view.get_control("window_title"))
		for pair in [["shuffle_button", "shuffle_active"], ["weights_button", "weights_active"]]:
			var glow := view.get_control(pair[1]) as TextureRect
			var weighted: bool = pair[0] == "weights_button"
			if glow == null:
				view.bind_button(pair[0], _audio.toggle_context if weighted else _audio.toggle_shuffle)
				continue
			view.bind_button(pair[0], _audio.select_shuffle_mode.bind(weighted))
			var info := GameSession.assets.resolve_eu4_sprite(glow.get_meta("eu4_sprite", ""))
			glow.mouse_filter = Control.MOUSE_FILTER_IGNORE
			_glows.append({"icon": glow, "weighted": weighted, "fps": float(info.get("animation_rate_fps", 0)),
				"frames": int(glow.get_meta("eu4_sprite_frames", 1)), "loop": info.get("looping", false), "time": 0.0})
		var slot := view.get_control("music_player_components") as ScrollContainer
		if slot != null:
			_playlist = Playlist.new()
			_playlist.setup(_directory, _window, slot)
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
	var level: int = AppSettings.audio_levels.music
	slider.set_value_no_signal(lerpf(slider.min_value, slider.max_value, level / 100.0))
	slider.tooltip_text = "%s: %d%%" % [_loc("MUSICPLAYER_ADJUST_VOL"), level]


func _volume_changed(value: float, slider: Slider) -> void:
	AppSettings.set_music_level(roundi(100 * inverse_lerp(slider.min_value, slider.max_value, value)))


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
	for glow in _glows:
		var active: bool = _audio.shuffle and glow.weighted == _audio.contextual
		if active and not glow.icon.visible:
			glow.time = 0.0
		glow.icon.visible = active
	view.set_tooltip("shuffle_button", _loc("MUSICPLAYER_SHUFFLE_OFF" if _audio.shuffle and not _audio.contextual else "MUSICPLAYER_SHUFFLE_ON"))
	view.set_tooltip("weights_button", _loc("MUSICPLAYER_SHUFFLE_WEIGHTS_OFF" if _audio.contextual else "MUSICPLAYER_SHUFFLE_WEIGHTS_ON"))
	view.set_text("track_name", _audio.track_title(key))
	view.set_text("track_duration", _time(_audio.track_duration(key)))
	_last_second = -1
	_update_elapsed()
	if _playlist != null:
		_playlist.refresh()


func _process(delta: float) -> void:
	_update_elapsed()
	_time_poll -= delta
	if _playlist != null and _time_poll <= 0:
		_time_poll = 0.2
		if _audio.poll_playlist_times():
			_window.view.set_text("track_duration", _time(_audio.track_duration(_audio.current_track())))
			_playlist.refresh()
	for glow in _glows:
		if not glow.icon.visible or glow.fps <= 0 or glow.frames <= 1:
			continue
		glow.time += delta
		var index := floori(glow.time * glow.fps)
		index = index % glow.frames if glow.loop else mini(index, glow.frames - 1)
		_window.view.set_control_frame(glow.icon, index + 1)


func _update_elapsed() -> void:
	var second := int(_audio.elapsed())
	if _last_second != second:
		_last_second = second
		var duration := int(_audio.track_duration(_audio.current_track()))
		_window.view.set_text("track_elapsed", _time(mini(second, duration) if duration > 0 else second))


static func _time(seconds: float) -> String:
	return "%02d:%02d" % [floori(seconds / 60), int(seconds) % 60]


static func _loc(key: String) -> String:
	return GameSession.assets.localise_eu4(key)
