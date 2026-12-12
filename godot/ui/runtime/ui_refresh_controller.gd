# SPDX-License-Identifier: GPL-3.0-only
class_name UiRefreshController
extends Node

var _entries: Dictionary = {}
var _next_id := 0
var _change: Dictionary = {}
var _pending: Dictionary = {}


func register(owner: Node, anchors: Array[Control], matches: Callable,
		refresh: Callable, throttle_ms: int = 0) -> int:
	_next_id += 1
	var id := _next_id
	# Each subscription needs its own callable when several views share an anchor.
	var visibility := func() -> void: _visibility_changed(id)
	var remove_entry := func() -> void: remove(id)
	_entries[id] = {"owner": weakref(owner), "anchors": anchors, "matches": matches,
		"refresh": refresh, "enabled": true, "visibility": visibility, "remove": remove_entry,
		"throttle": throttle_ms, "last_at": -throttle_ms, "last_change": {}, "was_active": false}
	owner.tree_exiting.connect(remove_entry, CONNECT_ONE_SHOT)
	for anchor: Control in anchors:
		anchor.visibility_changed.connect(visibility)
		if anchor != owner:
			anchor.tree_exiting.connect(remove_entry, CONNECT_ONE_SHOT)
	request(id)
	if _entries.has(id):
		_entries[id].was_active = _active(_entries[id])
	return id


func remove(id: int) -> void:
	var entry: Dictionary = _entries.get(id, {})
	if entry.is_empty():
		return
	_entries.erase(id)
	_pending.erase(id)
	var owner: Node = entry.owner.get_ref()
	if is_instance_valid(owner) and owner.tree_exiting.is_connected(entry.remove):
		owner.tree_exiting.disconnect(entry.remove)
	for anchor: Control in entry.anchors:
		if not is_instance_valid(anchor):
			continue
		if anchor.visibility_changed.is_connected(entry.visibility):
			anchor.visibility_changed.disconnect(entry.visibility)
		if anchor.tree_exiting.is_connected(entry.remove):
			anchor.tree_exiting.disconnect(entry.remove)


func set_active(id: int, active: bool) -> void:
	if _entries.has(id) and _entries[id].enabled != active:
		_entries[id].enabled = active
		_visibility_changed(id)


func request(id: int, immediate: bool = true) -> void:
	if not _entries.has(id) or not _active(_entries[id]):
		return
	if immediate:
		_present(id, {})
	else:
		_pending[id] = {}


func describe(id: int) -> Dictionary:
	if not _entries.has(id):
		return {}
	var entry: Dictionary = _entries[id]
	return {"id": id, "active": _active(entry), "pending": _pending.has(id),
		"epoch": entry.last_change.get("epoch"), "revision": entry.last_change.get("revision")}


func describe_view(owner: Node, root: Control) -> Array[Dictionary]:
	var result: Array[Dictionary] = []
	for id: int in _entries:
		var entry: Dictionary = _entries[id]
		for anchor: Control in entry.anchors:
			if is_instance_valid(anchor) and (
					anchor == root or root.is_ancestor_of(anchor)
					or (anchor == owner and entry.owner.get_ref() == owner)):
				result.append(describe(id))
				break
	return result


func commit(change: Dictionary) -> void:
	if change.get("reset", false):
		_pending.clear()
	_change = _merge(_change, change)


func _ready() -> void:
	process_mode = Node.PROCESS_MODE_ALWAYS
	get_parent().world_committed.connect(commit)


func _process(_delta: float) -> void:
	var change := _change
	_change = {}
	for id: int in _entries:
		var entry: Dictionary = _entries[id]
		var active := _active(entry)
		if active != entry.was_active:
			entry.was_active = active
			if active:
				_pending[id] = {}
			else:
				_pending.erase(id)
		if active and not change.is_empty() and (change.get("reset", false) or entry.matches.call(change)):
			_pending[id] = _merge(_pending.get(id, {}), change)
	var now := Time.get_ticks_msec()
	for id: int in _pending.keys():
		if not _entries.has(id) or not _pending.has(id):
			continue
		var entry: Dictionary = _entries[id]
		var waiting: Dictionary = _pending[id]
		if waiting.get("reset", false) or now - entry.last_at >= entry.throttle:
			_present(id, waiting)


func _visibility_changed(id: int) -> void:
	_pending.erase(id)
	request(id, false)


func _active(entry: Dictionary) -> bool:
	var owner: Node = entry.owner.get_ref()
	if not entry.enabled or not is_instance_valid(owner) or not owner.is_inside_tree() or owner.is_queued_for_deletion():
		return false
	for anchor: Control in entry.anchors:
		if not is_instance_valid(anchor) or not anchor.is_visible_in_tree() or anchor.is_queued_for_deletion():
			return false
		var ancestor: Node = anchor
		while ancestor is CanvasItem:
			if ancestor is Control and not UiRuntime.is_window_shown(ancestor):
				return false
			ancestor = ancestor.get_parent()
	return true


func _present(id: int, change: Dictionary) -> void:
	_pending.erase(id)
	var entry: Dictionary = _entries[id]
	if _active(entry):
		entry.was_active = true
		entry.last_at = Time.get_ticks_msec()
		entry.last_change = change
		entry.refresh.call(change)


static func _merge(previous: Dictionary, next: Dictionary) -> Dictionary:
	var result := next.duplicate()
	if previous.is_empty() or previous.get("epoch") != next.get("epoch"):
		return result
	result.domains = int(previous.get("domains", 0)) | int(next.get("domains", 0))
	for key: String in ["reset", "date_changed", "clock_changed", "month_ticked", "manual_step"]:
		result[key] = previous.get(key, false) or next.get(key, false)
	for key: String in ["countries", "provinces", "armies"]:
		if not previous.has(key) or not next.has(key):
			result.erase(key)
			continue
		if previous[key].is_empty() or next[key].is_empty():
			result[key] = PackedStringArray() if key == "countries" else PackedInt64Array()
			continue
		var seen := {}
		for value: Variant in previous[key]:
			seen[value] = true
		for value: Variant in next[key]:
			seen[value] = true
		result[key] = PackedStringArray(seen.keys()) if key == "countries" else PackedInt64Array(seen.keys())
	return result
