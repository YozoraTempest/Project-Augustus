# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const CORE_METHODS := ["status", "execute_command", "debug_exec", "advance", "observe_summary",
	"query_state", "legal_actions", "poll_events"]
const CORE_MUTATIONS := ["execute_command", "debug_exec", "advance"]

static func run(host: Node, request: Dictionary) -> void:
	var scene := host.get_tree().current_scene as Node
	var method: String = request.method
	var reply: Dictionary
	if method in CORE_METHODS:
		var json_reply: String
		if method in CORE_MUTATIONS:
			json_reply = await host.dispatch_debug_ipc(method, request.params_json)
			host.publish_debug_change(method, JSON.parse_string(json_reply))
		else:
			json_reply = host.session.dispatch_ipc_core(method, request.params_json)
		host.session.respond_ipc_request(request.id, json_reply)
		return
	var args: Dictionary = JSON.parse_string(request.params_json)
	match method:
		"ui_inspect":
			_flush(scene)
			if args.get("panel_id") == null:
				reply = {"ok": true, "panels": UiInspector.ui_list_panels(scene)}
			else:
				reply = UiInspector.ui_inspect(scene, _string(args, "panel_id"), _string(args, "control_name"))
		"ui_action":
			_flush(scene)
			reply = UiDriver.ui_action(scene, _string(args, "panel_id"), _string(args, "control_name"), _string(args, "op"), args.get("value"))
		"map_action":
			var options: Variant = args.get("args", {})
			reply = UiDriver.map_action(scene, _string(args, "op"), options if options is Dictionary else {})
		"session_save", "session_load":
			reply = await _save_or_load(host, method, _string(args, "path"))
		"screenshot":
			reply = await _capture(host)
		_:
			reply = UiInspector.failure("ipc.unknown_method", method)
	if reply.ok:
		reply.erase("ok")
		reply = {"ok": true, "data": reply, "events_delta": []}
	host.session.respond_ipc_request(request.id, JSON.stringify(reply))

static func _string(args: Dictionary, key: String) -> String:
	var value: Variant = args.get(key)
	return value if value is String else ""

static func _flush(scene: Node) -> void:
	if is_instance_valid(scene) and scene.has_method("_flush_world_refresh"):
		scene._flush_world_refresh()

static func _capture(host: Node) -> Dictionary:
	if DisplayServer.get_name() == "headless":
		return UiInspector.failure("screenshot.unavailable", "Godot has no window")
	# Deferred UI and map changes settle before the next draw. Capture the displayed frame.
	await host.get_tree().process_frame
	_flush(host.get_tree().current_scene)
	await RenderingServer.frame_post_draw
	var image: Image = host.get_viewport().get_texture().get_image()
	if image == null or image.is_empty():
		return UiInspector.failure("screenshot.failed", "The viewport did not render an image")
	var png := image.save_png_to_buffer()
	if png.is_empty():
		return UiInspector.failure("screenshot.failed", "PNG encoding failed")
	return {"ok": true, "mime_type": "image/png", "png_base64": Marshalls.raw_to_base64(png)}

static func _save_or_load(host: Node, method: String, filename: String) -> Dictionary:
	var path: String = host.session.debug_save_path(filename)
	if path.is_empty():
		return UiInspector.failure("save.invalid_path", "Use a filename ending in .augustus or .json in the IPC saves directory")
	if not host.is_started():
		return UiInspector.failure("session.not_started", "Start a game session first")
	var error: String
	if method == "session_save":
		error = await host.save_game(path)
	else:
		error = host.load_saved_game(path)
	if not error.is_empty():
		return UiInspector.failure("save.failed" if method == "session_save" else "save.load_failed", error)
	var status: Dictionary = JSON.parse_string(host.session.query_debug_json("status", "{}"))
	status.data.ok = true
	return status.data
