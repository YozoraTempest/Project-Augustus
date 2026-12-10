# SPDX-License-Identifier: GPL-3.0-only
extends UiRuntime


func _ready() -> void:
	hide()
	if not GameSession.is_started():
		return
	var directory := str(GameSession.backend.get_game_directory())
	var loaded := GameSession.assets.load_ui_document(directory, "interface/topbar.gui")
	if not loaded.ok or not loaded.document.templates.has("topbar"):
		return
	var document: Dictionary = loaded.document.duplicate()
	var topbar: Dictionary = document.templates.topbar.duplicate()
	# 保留原版全屏父窗口，让 CENTER_UP 始终相对屏幕上沿居中。
	topbar.children = topbar.children.filter(func(child: Dictionary) -> bool: return child.name == "pause_window")
	document.roots = [topbar]
	responsive = true
	GameSession.ui_font_cache.use_directory(directory)
	open_spec(document, GameSession.ui_font_cache)
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	GameSession.clock_changed.connect(_sync_clock_visibility)
	_sync_clock_visibility()


func _sync_clock_visibility() -> void:
	visible = GameSession.get_clock_state().get("paused", false)
