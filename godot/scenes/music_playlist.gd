# SPDX-License-Identifier: GPL-3.0-only
extends UiRuntime

const COMPONENT := "music_player_component_tracks"
const TRACK := "music_track_entry"
const CHANNEL := "music_channel_entry"
const ROW := "playlist_row"

var _audio := GameSession.ui_feedback
var _collapsed := {}
var _rows: Array[Dictionary] = []
var _stride := 0.0
var _tracks: ScrollContainer


func setup(directory: String, window: UiRuntime, slot: ScrollContainer) -> void:
	responsive = true
	slot.get_node("Items").add_child(self)
	if not open(directory, window.source_file, GameSession.assets, window.font_cache, COMPONENT):
		return
	show_window(COMPONENT)
	_tracks = view.get_control("tracks") as ScrollContainer
	if _tracks == null:
		return
	# 原版组件高度为零，表示使用组件列表的剩余高度。
	var fit := func() -> void:
		custom_minimum_size.y = slot.size.y
		focus.size.y = slot.size.y - focus.position.y
		_tracks.size.y = focus.size.y - _tracks.position.y
	slot.resized.connect(fit)
	fit.call()
	# 共用一组可回收的行；两种内容各自保留原版模板的宽度和右对齐参照。
	var template := Control.new()
	template.mouse_filter = Control.MOUSE_FILTER_IGNORE
	template.hide()
	add_child(template, false, Node.INTERNAL_MODE_BACK)
	for kind in [CHANNEL, TRACK]:
		var entry := instance_template(kind, template)
		if entry != null:
			_stride = maxf(_stride, entry.size.y)
	view.alias_template(ROW, template)


func refresh() -> void:
	if _stride <= 0:
		return
	_rows.clear()
	var current := _audio.current_track()
	for group in _audio.music_channels():
		var total := 0
		var complete := true
		var all_enabled := true
		var header := {"id": group.id, "title": group.title, "songs": group.songs,
			"current": current in group.songs}
		_rows.append(header)
		var expanded := not _collapsed.has(group.id)
		for key: String in group.songs:
			var enabled := _audio.track_enabled(key)
			var seconds := _audio.playlist_time(key)
			total += seconds
			complete = complete and seconds > 0
			all_enabled = all_enabled and enabled
			if expanded:
				_rows.append({"id": key, "title": _audio.track_title(key),
					"current": current == key, "enabled": enabled, "seconds": seconds})
		header.enabled = all_enabled
		header.seconds = total if complete else 0
	view.bind_virtual_list("tracks", ROW, _rows.size(), _stride, _range, _bind_row)


func _range(start: int, count: int) -> Array:
	var visible_rows := _rows.slice(start, start + count)
	for item: Dictionary in visible_rows:
		item._ver = [item.enabled, item.current, item.seconds, item.title]
	return visible_rows


func _toggle_group(id: String) -> void:
	if not _collapsed.erase(id):
		_collapsed[id] = true
	refresh()


func _bind_row(row: Control, item: Dictionary) -> void:
	var channel := item.has("songs")
	var header := view.get_control_in(row, CHANNEL)
	var song := view.get_control_in(row, TRACK)
	header.visible = channel
	song.visible = not channel
	var entry := UiView.new(header if channel else song, null, self)
	var background := entry.get_control("Background") as BaseButton
	background.mouse_filter = Control.MOUSE_FILTER_STOP
	if channel:
		entry.bind_button("Background", _toggle_group.bind(item.id))
		entry.bind_button("checkbox_active", _audio.toggle_tracks.bind(item.songs))
	else:
		entry.bind_button("Background", _audio.select_track.bind(item.id))
		entry.bind_button("checkbox_active", _audio.toggle_track.bind(item.id))
		entry.set_tooltip("Background", GameText.label("MUSICPLAYER_PLAY_TRACK"))
		entry.set_disabled("Background", not item.enabled)
	entry.set_text("track_label", item.title)
	entry.set_text("track_length", time_label(item.seconds))
	entry.set_visible("current_track", item.current)
	entry.set_sprite_frame("checkbox_active", 2 if item.enabled else 1)
	entry.set_tooltip("checkbox_active", GameText.label("MUSICPLAYER_DISABLE_TRACK" if item.enabled else "MUSICPLAYER_ENABLE_TRACK"))


static func time_label(seconds: int) -> String:
	return "%02d:%02d" % [floori(seconds / 60.0), seconds % 60] if seconds > 0 else ""
