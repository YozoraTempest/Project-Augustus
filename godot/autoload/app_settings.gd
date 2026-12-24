# SPDX-License-Identifier: GPL-3.0-only
extends Node

signal gui_scale_changed
signal reflections_changed
signal audio_changed

# 显示偏好和 EU4 安装目录共用 user://settings.cfg，不另建文件。
# 返回主菜单或重新开局不会清除设置。
const LAUNCHER_SIZE := Vector2i(960, 600)
# 日常游戏窗口和界面调试都按这个尺寸。没单独保存分辨率时用它，不跟屏幕走。
const GAME_SIZE := Vector2i(1920, 1080)
const AUDIO_BUSES := {"master": &"Master", "music": &"Music", "effects": &"Effects"}
const GUI_SCALE_MIN := 0.8
const GUI_SCALE_MAX := 1.4

var config_path := "user://settings.cfg"
var window_mode: Window.Mode = Window.MODE_WINDOWED
var vsync_enabled := true
var draw_reflections := true
var has_custom_resolution := false
var game_resolution := Vector2i.ZERO
var audio_levels := {"master": 100, "music": 100, "effects": 100}
var gui_scale := 1.0
var enabled_mods: PackedStringArray = PackedStringArray()
var eu4_directory := ""
var message_delivery := {}
var _config_error := OK
var _game_window_active := false
var _music_save := Timer.new()


func _ready() -> void:
	_music_save.one_shot = true
	_music_save.timeout.connect(_save_music_level)
	add_child(_music_save)
	var error := load_settings()
	if error != OK and error != ERR_FILE_NOT_FOUND:
		push_warning("无法读取设置：" + error_string(error))
	# 启动器自己决定窗口大小。这里只恢复垂直同步，避免一启动就铺成游戏分辨率。
	_apply_vsync()
	_apply_audio()


func load_settings() -> Error:
	var config := ConfigFile.new()
	var error := config.load(config_path)
	if error != OK:
		return error
	window_mode = int(config.get_value("display", "window_mode", Window.MODE_WINDOWED)) as Window.Mode
	vsync_enabled = bool(config.get_value("display", "vsync", true))
	_set_draw_reflections(bool(config.get_value("display", "draw_reflections", true)))
	var width := int(config.get_value("display", "width", 0))
	var height := int(config.get_value("display", "height", 0))
	has_custom_resolution = width > 0 and height > 0
	game_resolution = Vector2i(width, height) if has_custom_resolution else Vector2i.ZERO
	for channel: String in AUDIO_BUSES:
		audio_levels[channel] = clampi(int(config.get_value("audio", channel, 100)), 0, 100)
	eu4_directory = _normalize_directory(str(config.get_value("game", "eu4_directory", "")))
	var ids: Variant = config.get_value("mods", "enabled", PackedStringArray())
	enabled_mods = normalize_mods(PackedStringArray(ids)) if ids is PackedStringArray or ids is Array else PackedStringArray()
	var delivery: Variant = config.get_value("messages", "delivery", {})
	message_delivery = delivery if delivery is Dictionary else {}
	_set_gui_scale(_read_gui_scale(config))
	return OK


func save_message_delivery(delivery: Dictionary) -> Error:
	var config := _load_config()
	if config == null:
		return _config_error
	config.set_value("messages", "delivery", delivery)
	var error := config.save(config_path)
	if error == OK:
		message_delivery = delivery
	return error


func save_and_apply(mode: Window.Mode, enable_vsync: bool, resolution: Vector2i, levels: Dictionary = {},
		new_gui_scale := 0.0, new_draw_reflections: Variant = null) -> Error:
	var config := _load_config()
	if config == null:
		return _config_error
	config.set_value("display", "window_mode", mode)
	config.set_value("display", "vsync", enable_vsync)
	if new_draw_reflections != null:
		config.set_value("display", "draw_reflections", new_draw_reflections)
	if resolution.x > 0 and resolution.y > 0:
		config.set_value("display", "width", resolution.x)
		config.set_value("display", "height", resolution.y)
	else:
		for key in ["width", "height"]:
			if config.has_section_key("display", key):
				config.erase_section_key("display", key)
	for channel: String in AUDIO_BUSES:
		if levels.has(channel):
			config.set_value("audio", channel, clampi(int(levels[channel]), 0, 100))
	if new_gui_scale > 0.0:
		config.set_value("display", "gui_scale", snappedf(clampf(new_gui_scale, GUI_SCALE_MIN, GUI_SCALE_MAX), 0.1))
	var display_changed := window_mode != mode or vsync_enabled != enable_vsync or game_resolution != resolution
	var error := config.save(config_path)
	if error != OK:
		return error
	# 保存成功后再应用到游戏窗口，写入失败时仍保留当前显示状态。
	window_mode = mode
	vsync_enabled = enable_vsync
	has_custom_resolution = resolution.x > 0 and resolution.y > 0
	game_resolution = resolution if has_custom_resolution else Vector2i.ZERO
	for channel: String in AUDIO_BUSES:
		if levels.has(channel):
			audio_levels[channel] = int(config.get_value("audio", channel))
	_apply_audio()
	if display_changed and _game_window_active:
		apply_game_window(true)
	else:
		_apply_vsync()
	_set_gui_scale(_read_gui_scale(config))
	_set_draw_reflections(bool(config.get_value("display", "draw_reflections", true)))
	return OK


func _read_gui_scale(config: ConfigFile) -> float:
	return snappedf(clampf(float(config.get_value("display", "gui_scale", 1.0)), GUI_SCALE_MIN, GUI_SCALE_MAX), 0.1)


func _set_gui_scale(value: float) -> void:
	if not is_equal_approx(gui_scale, value):
		gui_scale = value
		gui_scale_changed.emit()


func _set_draw_reflections(value: bool) -> void:
	if draw_reflections != value:
		draw_reflections = value
		reflections_changed.emit()


func _apply_audio() -> void:
	for channel: String in AUDIO_BUSES:
		var bus := AudioServer.get_bus_index(AUDIO_BUSES[channel])
		if bus == -1:
			AudioServer.add_bus()
			bus = AudioServer.bus_count - 1
			AudioServer.set_bus_name(bus, AUDIO_BUSES[channel])
			if AUDIO_BUSES[channel] != &"Master":
				AudioServer.set_bus_send(bus, &"Master")
		_apply_audio_level(channel)
	audio_changed.emit()


func _apply_audio_level(channel: String) -> void:
	var bus := AudioServer.get_bus_index(AUDIO_BUSES[channel])
	var level: int = audio_levels[channel]
	AudioServer.set_bus_volume_linear(bus, float(level) / 100.0)
	AudioServer.set_bus_mute(bus, level == 0)


## 播放器实时调整音乐总线。连续输入仅保存最终值，不重新应用显示设置。
func set_music_level(level: int) -> void:
	level = clampi(level, 0, 100)
	if level == audio_levels.music:
		return
	audio_levels.music = level
	_apply_audio_level("music")
	audio_changed.emit()
	_music_save.start(0.25)


func _save_music_level() -> void:
	var config := _load_config()
	if config == null:
		push_warning(error_string(_config_error))
		return
	config.set_value("audio", "music", audio_levels.music)
	var error := config.save(config_path)
	if error != OK:
		push_warning(error_string(error))


func _exit_tree() -> void:
	if not _music_save.is_stopped():
		_save_music_level()


func set_eu4_directory(path: String) -> Error:
	var config := _load_config()
	if config == null:
		return _config_error
	var cleaned := _normalize_directory(path)
	if cleaned.is_empty():
		config.erase_section_key("game", "eu4_directory")
	else:
		config.set_value("game", "eu4_directory", cleaned)
	var error := config.save(config_path)
	if error != OK:
		return error
	eu4_directory = cleaned
	# 开局页读取会话里的目录。没有正在进行的对局时，让它跟上刚保存的路径。
	if not GameSession.has_game():
		GameSession.game_directory = cleaned
	return OK


func _load_config() -> ConfigFile:
	var config := ConfigFile.new()
	var error := config.load(config_path)
	if error != OK and error != ERR_FILE_NOT_FOUND:
		_config_error = error
		return null
	_config_error = OK
	return config


func _normalize_directory(path: String) -> String:
	var cleaned := path.strip_edges().replace("\\", "/")
	while cleaned.ends_with("/"):
		cleaned = cleaned.trim_suffix("/")
	return cleaned


func current_screen_size() -> Vector2i:
	var window := get_window()
	var screen := window.current_screen if window != null else DisplayServer.window_get_current_screen()
	return DisplayServer.screen_get_size(screen)


func resolved_game_size() -> Vector2i:
	return game_resolution if has_custom_resolution else GAME_SIZE


func apply_launcher_window() -> void:
	_game_window_active = false
	var window := get_window()
	if window == null:
		return
	_apply_vsync()
	window.mode = Window.MODE_WINDOWED
	window.size = LAUNCHER_SIZE
	_center_on_current_screen(window, LAUNCHER_SIZE)


func apply_game_window(force := false) -> void:
	if _game_window_active and not force:
		return
	_game_window_active = true
	var window := get_window()
	if window == null:
		return
	_apply_vsync()
	if window_mode == Window.MODE_FULLSCREEN:
		window.mode = Window.MODE_FULLSCREEN
		return
	window.mode = Window.MODE_WINDOWED
	var resolution := resolved_game_size()
	window.size = resolution
	_center_on_current_screen(window, resolution)


func _apply_vsync() -> void:
	var window := get_window()
	if window == null:
		return
	var sync := DisplayServer.VSYNC_ENABLED if vsync_enabled else DisplayServer.VSYNC_DISABLED
	DisplayServer.window_set_vsync_mode(sync, window.get_window_id())


func _center_on_current_screen(window: Window, resolution: Vector2i) -> void:
	var screen := window.current_screen
	var origin := DisplayServer.screen_get_position(screen)
	var screen_size := DisplayServer.screen_get_size(screen)
	window.position = origin + (screen_size - resolution) / 2


func normalize_mods(ids: PackedStringArray) -> PackedStringArray:
	var result := PackedStringArray()
	for raw in ids:
		var id := raw.strip_edges().replace("\\", "/").to_lower()
		if not id.is_empty() and not result.has(id):
			result.append(id)
	return result


func set_enabled_mods(ids: PackedStringArray) -> Error:
	var config := _load_config()
	if config == null:
		return _config_error
	var cleaned := normalize_mods(ids)
	config.set_value("mods", "enabled", cleaned)
	var error := config.save(config_path)
	if error == OK:
		enabled_mods = cleaned
	return error
