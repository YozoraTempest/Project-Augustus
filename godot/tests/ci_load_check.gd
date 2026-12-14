# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree


func _initialize() -> void:
	call_deferred("_run")


func _run() -> void:
	for name in ["GameText", "AppSettings", "GameSession"]:
		var node := root.get_node_or_null(NodePath(name))
		if node == null or not node.is_node_ready():
			_fail("Autoload not ready: " + name)
			return
	var game := root.get_node("GameSession")
	if not (game.session is AugustusSession and game.assets is AugustusAssetBridge
			and game.renderer is AugustusMapRenderer):
		_fail("Missing native GameSession instances")
		return
	print("Autoloads and GDExtension ready")

	var scripts := 0
	var scenes := 0
	for path in OS.get_cmdline_user_args():
		var resource := ResourceLoader.load(path)
		if path.ends_with(".gd") and resource is GDScript and resource.can_instantiate():
			scripts += 1
		elif path.ends_with(".tscn") and resource is PackedScene:
			scenes += 1
		else:
			_fail("Invalid resource: " + path)
			return
	print("Loaded %d scripts and %d scenes" % [scripts, scenes])
	print("AUGUSTUS_CI_LOAD_CHECK_OK")
	quit(0)


func _fail(message: String) -> void:
	push_error(message)
	quit(1)
