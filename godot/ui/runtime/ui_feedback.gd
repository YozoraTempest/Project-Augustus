# SPDX-License-Identifier: GPL-3.0-only
extends Node

signal playback_changed

var shuffle := true
var contextual := true
var _disabled := {}
var _paused := false
var _durations := {}
var _playlist_times := {}
var _duration_job := 0
var _channels: Array[Dictionary] = []

const FX := preload("res://ui/runtime/fx_shader.gd")

const DEFAULT_BUTTON_EFFECT := "gfx/FX/buttonstate.lua"
const STATE_SHADER := preload("res://ui/runtime/ui_button_state.gdshader")
const TEXT_FX := preload("res://ui/runtime/ui_text_fx.gd")
var _states: Array[ShaderMaterial] = []
var _effect_materials := {}
var _button_plugins := {}
var _sounds := {}
var _tracks := {}
const MUSIC_DB := -14.0
const CUE_ALIASES := {
	"army_retreat": "navy_move",
	"bought_new_idea": "unlock_idea",
	"burn_colony": "burncolony",
	"alert_new": "new_alert",
	"attach_unit_ship": "attach_transport",
	"change_unit_type": "preferred_unit",
}
var _rng := RandomNumberGenerator.new()
var _in_game := false
var _at_war := false
var _fade: Tween
var _last_track := ""
var _theme_failed := false
var _menu_theme := true
var _cues: Dictionary[String, AudioStreamPlayer] = {}
var _directory := ""
var _assets: AugustusAssetBridge
var _text_fx: TEXT_FX
var _music := AudioStreamPlayer.new()

func _ready() -> void:
	process_mode = PROCESS_MODE_ALWAYS
	for mode in 3:
		var mat := ShaderMaterial.new()
		mat.shader = STATE_SHADER
		mat.set_shader_parameter("lift", [0.1, -0.1, 0.0][mode])
		mat.set_shader_parameter("disabled", mode == 2)
		_states.append(mat)
	_music.volume_db = MUSIC_DB
	_music.bus = AppSettings.AUDIO_BUSES.music
	add_child(_music)
	_music.finished.connect(_next_track)
	GameSession.ui_refresh.register(self, [], _music_changed, _refresh_music)

func disabled_material() -> ShaderMaterial:
	return _text_fx.material_for(_states[2]) if _text_fx != null else _states[2]

var _view_id := 0

func use_directory(directory: String, assets: AugustusAssetBridge) -> void:
	var view_id := assets.content_identity(directory) if assets != null else 0
	if directory == _directory and view_id == _view_id and (view_id != 0 or assets == _assets):
		_assets = assets
		return
	_view_id = view_id
	_directory = directory
	_assets = assets
	_text_fx = TEXT_FX.new(assets, directory)
	_effect_materials.clear()
	_button_plugins.clear()
	if assets != null and not directory.is_empty():
		var plugins := assets.discover_eu4_button_effects(directory)
		for slot: String in plugins:
			_button_plugins[slot] = _create_materials(plugins[slot])
	_cancel_fade()
	_music.stop()
	_music.stream = null
	for voice: AudioStreamPlayer in _cues.values():
		voice.stop()
		voice.queue_free()
	_cues.clear()
	_tracks.clear()
	_disabled.clear()
	_durations.clear()
	_playlist_times.clear()
	_duration_job = 0
	_channels.clear()
	_paused = false
	_music.stream_paused = false
	_sounds.clear()
	_last_track = ""
	_theme_failed = false
	_menu_theme = true
	if assets == null or directory.is_empty():
		return
	_sounds = assets.load_sound_catalog(directory)
	for track: Dictionary in assets.load_music_catalog(directory):
		_tracks[track.name] = track
	if not get_tree().node_added.is_connected(_attach):
		get_tree().node_added.connect(_attach)
	for button: BaseButton in get_tree().root.find_children("*", "BaseButton", true, false):
		_attach(button)
		if button.has_meta("eu4_effect"):
			button.queue_redraw()
	_next_track()


func _music_changed(change: Dictionary) -> bool:
	return bool(int(change.get("domains", 0)) & AugustusSession.DIRTY_DIPLOMACY)


func _refresh_music(_change: Dictionary) -> void:
	var started := GameSession.is_started()
	var war := started and not GameSession.session.get_player_wars().is_empty()
	if started != _in_game:
		_menu_theme = not started
		_next_track()
	elif war != _at_war:
		_at_war = war
		if _last_track.is_empty():
			_next_track()
		elif contextual and war and _tracks.has(_last_track) and _weight(_tracks[_last_track], war, _colonists()) == 0:
			_cancel_fade()
			_fade = create_tween()
			_fade.tween_property(_music, "volume_db", -60.0, 1.2)
			_fade.tween_callback(_next_track)
		elif not war:
			_cancel_fade()


func _cancel_fade() -> void:
	if _fade != null:
		_fade.kill()
		_fade = null
	_music.volume_db = MUSIC_DB


func _colonists() -> int:
	return GameSession.session.get_topbar_summary().get("colonists", {}).get("capacity", 0)


static func _weight(track: Dictionary, war: bool, colonists: int) -> float:
	var weight := 1.0
	for rule: Dictionary in track.modifiers:
		if rule.get("is_at_war", war) != war or colonists < rule.get("min_colonists", 0):
			continue
		weight *= rule.factor_milli / 1000.0
		if weight == 0:
			break
	return weight


func _play_track(key: String) -> bool:
	if not _tracks.has(key):
		return false
	var bytes := _assets.read_content_bytes(_directory, "music/" + str(_tracks[key].file))
	# Godot logs an engine error if given a non-Ogg file.
	if bytes.slice(0, 4) != "OggS".to_ascii_buffer():
		return false
	var song := AudioStreamOggVorbis.load_from_buffer(bytes)
	if song == null:
		return false
	song.loop = false
	_cancel_fade()
	_music.stream = song
	_music.play()
	_music.stream_paused = _paused
	_last_track = key
	_durations[key] = song.get_length()
	playback_changed.emit()
	return true

## 首次打开播放器时按本地化包名归组；同组曲序由 song 脚本决定。
func music_channels() -> Array[Dictionary]:
	if not _channels.is_empty():
		return _channels
	var groups := {}
	for track: Dictionary in _tracks.values():
		var id: String = track.channel
		if not groups.has(id):
			var title: String = _assets.localise_eu4(id)
			if title.is_empty() or title == id:
				title = track.channel_fallback
			groups[id] = {"id": id, "title": title, "songs": []}
			_channels.append(groups[id])
		groups[id].songs.append(track.name)
		track.title = track_title(track.name)
	_channels.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
		return a.title.naturalnocasecmp_to(b.title) < 0)
	var files := PackedStringArray()
	for channel in _channels:
		for key: String in channel.songs:
			files.append(_tracks[key].file)
	_duration_job = _assets.request_music_durations(_directory, files)
	return _channels


func poll_playlist_times() -> bool:
	if _duration_job == 0:
		return false
	var update := _assets.poll_music_durations(_duration_job)
	if update.done:
		_duration_job = 0
	_playlist_times.merge(update.durations, true)
	return not update.durations.is_empty()


func playlist_time(key: String) -> int:
	return int(_playlist_times.get(_tracks[key].file, 0.0))


func track_title(key: String) -> String:
	if not _tracks.has(key):
		return ""
	if _tracks[key].has("title"):
		return _tracks[key].title
	var title := str(_assets.localise_eu4(key))
	return str(_tracks[key].file).get_file().get_basename().capitalize() if title.is_empty() or title == key else title


func track_duration(key: String) -> float:
	var listed := playlist_time(key) if _tracks.has(key) else 0
	return float(listed) if listed > 0 else _durations.get(key, 0.0)


func current_track() -> String:
	return _last_track


func elapsed() -> float:
	return _music.get_playback_position()


func is_playing() -> bool:
	return not _paused and not _last_track.is_empty()


func track_enabled(key: String) -> bool:
	return _tracks.has(key) and not _disabled.has(key)


func toggle_track(key: String) -> void:
	toggle_tracks([key])


func toggle_tracks(keys: Array) -> void:
	var enable := not keys.all(track_enabled)
	for key: String in keys:
		if enable:
			_disabled.erase(key)
		else:
			_disabled[key] = true
	if not track_enabled(_last_track):
		_next_track()
	else:
		playback_changed.emit()


func toggle_pause() -> void:
	if _last_track.is_empty():
		_paused = false
		_next_track()
		return
	_paused = not _paused
	_music.stream_paused = _paused
	playback_changed.emit()


func toggle_shuffle() -> void:
	shuffle = not shuffle
	playback_changed.emit()


func toggle_context() -> void:
	contextual = not contextual
	if not contextual:
		_cancel_fade()
	playback_changed.emit()


## 原版完整播放器只有顺序、普通随机、情境随机三种模式。
func select_shuffle_mode(weighted: bool) -> void:
	shuffle = not (shuffle and contextual == weighted)
	contextual = shuffle and weighted
	if not contextual:
		_cancel_fade()
	playback_changed.emit()


func select_track(key: String) -> void:
	if not track_enabled(key):
		return
	var paused := _paused
	_paused = false
	if _play_track(key):
		_menu_theme = false
	else:
		_paused = paused


func skip_track(direction := 1) -> void:
	_menu_theme = false
	_advance(direction)


func _next_track() -> void:
	_advance(1)


func _advance(direction: int) -> void:
	_cancel_fade()
	_music.stop()
	_in_game = GameSession.is_started()
	_at_war = _in_game and not GameSession.session.get_player_wars().is_empty()
	if _menu_theme and not _in_game and track_enabled("maintheme") and not _theme_failed:
		if _play_track("maintheme"):
			return
		_theme_failed = true
		push_warning("Menu music: maintheme is unreadable. Trying a regular track.")
	var colonists := _colonists() if _in_game and contextual else 0
	var keys := _tracks.keys()
	if not shuffle and not _channels.is_empty():
		keys = []
		for channel in _channels:
			keys.append_array(channel.songs)
	var start := keys.find(_last_track)
	var choices: Array[String] = []
	var weights := PackedFloat32Array()
	for step in range(1, keys.size() + 1):
		var key: String = keys[posmod(start + direction * step, keys.size())]
		if not track_enabled(key) or (key == "maintheme" and ((_in_game and contextual) or _theme_failed)):
			continue
		var weight := _weight(_tracks[key], _at_war, colonists) if contextual else 1.0
		if weight <= 0:
			continue
		if not shuffle or direction < 0:
			if _play_track(key):
				return
		else:
			choices.append(key)
			weights.append(weight)
	# 仅剩当前曲目可播放时才重复。
	if choices.size() > 1 and choices.back() == _last_track:
		weights[weights.size() - 1] = 0
	while not choices.is_empty():
		var index := _rng.rand_weighted(weights) if choices.size() > 1 else 0
		if _play_track(choices[index]):
			return
		choices.remove_at(index)
		weights.remove_at(index)
	_last_track = ""
	_music.stream = null
	playback_changed.emit()


func _load_wave(key: String) -> AudioStreamWAV:
	if not _sounds.has(key):
		key = CUE_ALIASES.get(key, key)
	if not _sounds.has(key):
		return null
	var bytes := _assets.read_content_bytes(_directory, "sound/" + str(_sounds[key]))
	return AudioStreamWAV.load_from_buffer(bytes) if not bytes.is_empty() else null

func create_battle_ambience() -> AudioStreamPlayer:
	var wave := _load_wave("battle_background_shock")
	if wave == null:
		return null
	wave.loop_end = roundi(wave.get_length() * wave.mix_rate)
	wave.loop_mode = AudioStreamWAV.LOOP_FORWARD
	var voice := AudioStreamPlayer.new()
	voice.stream = wave
	voice.volume_db = -19
	voice.bus = AppSettings.AUDIO_BUSES.effects
	return voice

func play_cue(key: String) -> void:
	if key.is_empty():
		return
	if not _cues.has(key):
		var wave := _load_wave(key)
		if wave == null:
			return
		var voice := AudioStreamPlayer.new()
		voice.stream = wave
		voice.volume_db = -12
		voice.bus = AppSettings.AUDIO_BUSES.effects
		add_child(voice)
		_cues[key] = voice
	_cues[key].play()

func _attach(node: Node) -> void:
	if not (node is Button or node is TextureButton):
		return
	var button := node as BaseButton
	var activate := _activate.bind(button)
	if button.pressed.is_connected(activate):
		return
	button.pressed.connect(activate)
	if button.has_meta("eu4_effect"):
		button.draw.connect(_draw_state.bind(button))
		button.button_down.connect(_physical_press.bind(button, true))
		button.button_up.connect(_physical_press.bind(button, false))

func _activate(button: BaseButton) -> void:
	var cue := str(button.get_meta("eu4_clicksound", "click"))
	play_cue(cue)

func _physical_press(button: BaseButton, down: bool) -> void:
	button.set_meta("_eu4_down", down)
	button.queue_redraw()

## 提前试绘待滑入面板的文字和按钮。字形矩形和九宫格底图使用不同管线，首帧各提交一次。
func prepare_panel_pipelines(panel: Control) -> void:
	if DisplayServer.get_name() == "headless":
		return
	var prepared := {}
	for item: Control in panel.find_children("*", "Control", true, false):
		if item is Button and item.has_meta("eu4_effect"):
			_draw_state(item)
		elif not item is RichTextLabel:
			continue
		if item.material == null or prepared.has(item.material):
			continue
		var probe := ColorRect.new()
		probe.mouse_filter = Control.MOUSE_FILTER_IGNORE
		probe.z_index = RenderingServer.CANVAS_ITEM_Z_MIN
		probe.size = Vector2.ONE
		probe.scale = Vector2.ONE * 0.25
		probe.color = Color.TRANSPARENT
		probe.material = item.material
		if item is Button:
			var style := item.get_theme_stylebox("disabled" if item.disabled else "normal")
			probe.draw.connect(style.draw.bind(probe.get_canvas_item(), Rect2(Vector2.ZERO, Vector2.ONE)), CONNECT_ONE_SHOT)
		add_child(probe)
		RenderingServer.frame_post_draw.connect(probe.queue_free, CONNECT_ONE_SHOT)
		prepared[item.material] = true

func _draw_state(button: BaseButton) -> void:
	if button.get_meta("menu_local_visual", false) or button.get_meta("eu4_flag_states", false):
		return
	var effect := str(button.get_meta("eu4_effect"))
	var reference := str(button.get_meta("eu4_effect_file", effect))
	var override_program: Dictionary = {}
	if reference.is_empty():
		override_program = _button_plugins.get(button.get_meta("eu4_sprite", ""), {})
		var default_effect := DEFAULT_BUTTON_EFFECT if button.has_meta("eu4_sprite_sheet") else ""
		reference = str(button.get_meta("eu4_default_button_effect", default_effect))
		effect = reference.get_file().get_basename().to_lower()
	var program := _materials_for(reference)
	var variants: Dictionary = program.get("states", {})
	var overrides: Dictionary = override_program.get("states", {})
	var down := bool(button.get_meta("_eu4_down", false)) if button.toggle_mode else button.get_draw_mode() in [BaseButton.DRAW_PRESSED, BaseButton.DRAW_HOVER_PRESSED]
	var hovered := button.is_hovered()
	var state := "Up"
	var mode := -1
	if button.disabled:
		state = "GreyedOver" if hovered and (overrides.has("GreyedOver") or variants.has("GreyedOver")) else "Disable"
		mode = 2
	elif down:
		state = "Down"
		if effect not in ["buttonstate_nodowneffect", "buttonstate_onlydisable", "static_button"]:
			mode = 1
	elif hovered or (button.get_meta("eu4_focus_uses_over", false) and button.has_focus()):
		state = "Over"
		if effect not in ["buttonstate_onlydisable", "static_button"]:
			mode = 0
	if not button.disabled and button.get_meta("eu4_greyed", false):
		var grey := "Greyed" + state
		state = grey if overrides.has(grey) or variants.has(grey) else "Disable"
		mode = 2
	var mat: ShaderMaterial = overrides.get(state, variants.get(state, _states[mode] if mode >= 0 else null))
	if button.has_meta("eu4_text_material"):
		var text_material: ShaderMaterial = _text_fx.material_for(mat) if mat != null else null
		mat = text_material if text_material != null and text_material != mat else button.get_meta("eu4_text_material")
	var filter: int = CanvasItem.TEXTURE_FILTER_PARENT_NODE
	if overrides.has(state):
		filter = override_program.filter
	elif variants.has(state):
		filter = program.filter
	if filter != CanvasItem.TEXTURE_FILTER_PARENT_NODE:
		if not button.has_meta("_eu4_previous_filter"):
			button.set_meta("_eu4_previous_filter", button.texture_filter)
		if button.texture_filter != filter:
			button.texture_filter = filter
	elif button.has_meta("_eu4_previous_filter"):
		button.texture_filter = button.get_meta("_eu4_previous_filter")
		button.remove_meta("_eu4_previous_filter")
	if button.material != mat:
		button.material = mat

func _materials_for(reference: String) -> Dictionary:
	if reference.is_empty() or _assets == null:
		return {}
	if _effect_materials.has(reference):
		return _effect_materials[reference]
	var loaded: Dictionary = _assets.load_eu4_button_effect(_directory, reference)
	var error := str(loaded.get("error", ""))
	if not error.is_empty() and loaded.get("status") != "missing":
		push_warning(error)
	var program := _create_materials(loaded)
	_effect_materials[reference] = program
	return program

func _create_materials(loaded: Dictionary) -> Dictionary:
	var variants := {}
	var by_code := {}
	for state: String in loaded.get("states", {}):
		var code: String = loaded.states[state]
		if not by_code.has(code):
			var shader := FX.candidate(code, Shader.MODE_CANVAS_ITEM, "button " + state)
			var material: ShaderMaterial
			if shader != null:
				material = ShaderMaterial.new()
				material.shader = shader
			by_code[code] = material
		if by_code[code] != null:
			variants[state] = by_code[code]
	var filter := CanvasItem.TEXTURE_FILTER_PARENT_NODE
	match loaded.get("filter"):
		"point": filter = CanvasItem.TEXTURE_FILTER_NEAREST
		"linear": filter = CanvasItem.TEXTURE_FILTER_LINEAR
	return {"states": variants, "filter": filter}
