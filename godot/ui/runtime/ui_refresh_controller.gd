# SPDX-License-Identifier: GPL-3.0-only
class_name UiRefreshController
extends Node

const CHANGE_FLAGS := [&"reset", &"date_changed", &"clock_changed", &"month_ticked", &"manual_step"]
const CHANGE_LISTS := [&"countries", &"provinces", &"armies"]
const WINDOW_MOTION := preload("res://ui/runtime/ui_window_motion.gd")
const REOPEN_BUDGET_USEC := 1200

var reads := preload("res://ui/runtime/ui_read_scheduler.gd").new()
var _entries: Dictionary = {}
var _visible: Dictionary = {}
var _next_id := 0
var _change: Dictionary = {}
var _pending: Dictionary = {}
var _serial := 0
var _epoch: Variant = null
var _sleepers := 0
# 保存每个变化项最近出现的批次；隐藏订阅只保留自己的起点。
var _sleep_latest: Dictionary = {}
var _sleep_domains: Dictionary[int, int] = {}
var _sleep_flags: Dictionary[StringName, int] = {}
var _sleep_lists := {&"countries": {}, &"provinces": {}, &"armies": {}}
var _missing_lists: Dictionary[StringName, int] = {}


func register(owner: Node, anchors: Array[Control], matches: Callable,
		refresh: Callable, throttle_ms: int = 0) -> int:
	_next_id += 1
	var id := _next_id
	# Each subscription needs its own callable when several views share an anchor.
	var visibility := func() -> void: _visibility_changed(id)
	var remove_entry := func() -> void: remove(id)
	_entries[id] = {"owner": weakref(owner), "anchors": anchors, "matches": matches,
		"refresh": refresh, "enabled": true, "visibility": visibility, "remove": remove_entry,
		"throttle": throttle_ms, "last_at": -throttle_ms, "last_change": {},
		"waiting": {}, "sleep_at": -1, "seen": -1, "requested": false}
	owner.tree_exiting.connect(remove_entry, CONNECT_ONE_SHOT)
	if not owner.is_inside_tree():
		owner.tree_entered.connect(visibility, CONNECT_ONE_SHOT)
	for anchor: Control in anchors:
		anchor.visibility_changed.connect(visibility)
		if anchor != owner:
			anchor.tree_exiting.connect(remove_entry, CONNECT_ONE_SHOT)
			if not anchor.is_inside_tree():
				anchor.tree_entered.connect(visibility, CONNECT_ONE_SHOT)
	var entry: Dictionary = _entries[id]
	if _active(entry):
		_visible[id] = true
		request(id)
	else:
		_sleep(entry)
	return id


func remove(id: int) -> void:
	var entry: Dictionary = _entries.get(id, {})
	if entry.is_empty():
		return
	_entries.erase(id)
	_visible.erase(id)
	_pending.erase(id)
	reads.cancel_subscription(id)
	_end_sleep(entry)
	var owner: Node = entry.owner.get_ref()
	if is_instance_valid(owner) and owner.tree_exiting.is_connected(entry.remove):
		owner.tree_exiting.disconnect(entry.remove)
	if is_instance_valid(owner) and owner.tree_entered.is_connected(entry.visibility):
		owner.tree_entered.disconnect(entry.visibility)
	for anchor: Control in entry.anchors:
		if not is_instance_valid(anchor):
			continue
		if anchor.visibility_changed.is_connected(entry.visibility):
			anchor.visibility_changed.disconnect(entry.visibility)
		if anchor.tree_exiting.is_connected(entry.remove):
			anchor.tree_exiting.disconnect(entry.remove)
		if anchor.tree_entered.is_connected(entry.visibility):
			anchor.tree_entered.disconnect(entry.visibility)


func set_active(id: int, active: bool) -> void:
	if _entries.has(id) and _entries[id].enabled != active:
		_entries[id].enabled = active
		_visibility_changed(id)


func request(id: int, immediate: bool = true) -> void:
	var entry: Dictionary = _entries.get(id, {})
	if entry.is_empty():
		return
	entry.requested = true
	if not _active(entry):
		_visibility_changed(id)
		return
	if immediate:
		entry.seen = _serial
		_present(id, _change)
	else:
		_queue(id)


func describe(id: int) -> Dictionary:
	if not _entries.has(id):
		return {}
	var entry: Dictionary = _entries[id]
	return {"id": id, "active": _active(entry), "pending": _pending.has(id) or entry.requested
		or not entry.waiting.is_empty() or (entry.sleep_at >= 0 and entry.sleep_at < _serial),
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
	if change.is_empty():
		return
	var epoch: Variant = change.get("epoch")
	if _epoch != null and _epoch != epoch and not change.get("reset", false):
		change = change.duplicate()
		change.reset = true
	_epoch = epoch
	if change.get("reset", false):
		reads.clear()
	_serial += 1
	if _sleepers > 0:
		_collect_sleep_change(change)
	_change = _merge(_change, change)
	set_process(true)


func _ready() -> void:
	process_mode = Node.PROCESS_MODE_ALWAYS
	add_child(reads)
	add_to_group(&"ui_refresh_controllers")
	get_parent().world_committed.connect(commit)
	set_process(not _change.is_empty() or not _pending.is_empty())


func _process(_delta: float) -> void:
	var change := _change
	var serial := _serial
	_change = {}
	if not change.is_empty():
		for id: int in _visible.keys():
			if not _visible.has(id):
				continue
			var entry: Dictionary = _entries[id]
			if not _active(entry):
				_visibility_changed(id)
				entry.waiting = _merge(entry.waiting, change)
			elif entry.sleep_at < 0 and entry.seen != serial \
					and (change.get("reset", false) or entry.matches.call(change)):
				entry.waiting = _merge(entry.waiting, change)
				if _visible.has(id):
					_queue(id)
	var now := Time.get_ticks_msec()
	var spent := 0
	for id: int in _pending.keys():
		if not _pending.has(id):
			continue
		var entry: Dictionary = _entries[id]
		if entry.sleep_at >= 0:
			# 首批先显示，超出本帧预算的订阅继续合并变化；常驻顶栏不排在它们后面。
			if spent >= REOPEN_BUDGET_USEC:
				continue
			var start := Time.get_ticks_usec()
			_present(id, {})
			spent += Time.get_ticks_usec() - start
		elif entry.waiting.get("reset", false) or (
				now - entry.last_at >= entry.throttle and (entry.requested or not reads.loading(id))):
			_present(id, {})
	if _change.is_empty() and _pending.is_empty():
		set_process(false)


func _visibility_changed(id: int) -> void:
	var entry: Dictionary = _entries.get(id, {})
	if entry.is_empty():
		return
	if _active(entry):
		if not _visible.has(id):
			_visible[id] = true
			_queue(id)
	elif _visible.erase(id):
		_pending.erase(id)
		reads.cancel_subscription(id)
		_sleep(entry)


func _window_visibility_changed(window: Control) -> void:
	for id: int in _entries:
		for anchor: Control in _entries[id].anchors:
			if is_instance_valid(anchor) and (anchor == window or window.is_ancestor_of(anchor)):
				_visibility_changed(id)
				break


func _queue(id: int) -> void:
	_pending[id] = true
	set_process(true)


func _sleep(entry: Dictionary) -> void:
	if entry.sleep_at < 0:
		entry.sleep_at = _serial
		if entry.seen != _serial:
			entry.waiting = _merge(entry.waiting, _change)
		_sleepers += 1


func _end_sleep(entry: Dictionary) -> void:
	if entry.sleep_at < 0:
		return
	entry.sleep_at = -1
	_sleepers -= 1
	if _sleepers == 0:
		_clear_sleep_changes()


func _clear_sleep_changes() -> void:
	_sleep_latest = {}
	_sleep_domains.clear()
	_sleep_flags.clear()
	_missing_lists.clear()
	for key: StringName in CHANGE_LISTS:
		_sleep_lists[key].clear()


func _collect_sleep_change(change: Dictionary) -> void:
	if change.get("reset", false):
		_clear_sleep_changes()
	_sleep_latest = change
	var domains := int(change.get("domains", 0))
	while domains != 0:
		var bit := domains & -domains
		_sleep_domains[bit] = _serial
		domains ^= bit
	for key: StringName in CHANGE_FLAGS:
		if change.get(key, false):
			_sleep_flags[key] = _serial
	for key: StringName in CHANGE_LISTS:
		if change.has(key):
			var items: Dictionary = _sleep_lists[key]
			for value: Variant in change[key]:
				items[value] = _serial
		else:
			_missing_lists[key] = _serial


func _sleep_change_since(since: int) -> Dictionary:
	if since >= _serial or _sleep_latest.is_empty():
		return {}
	var result := _sleep_latest.duplicate()
	var domains := 0
	for bit: int in _sleep_domains:
		if _sleep_domains[bit] > since:
			domains |= bit
	result.domains = domains
	for key: StringName in CHANGE_FLAGS:
		result[key] = _sleep_flags.get(key, 0) > since
	for key: StringName in CHANGE_LISTS:
		if _missing_lists.get(key, 0) > since:
			result.erase(key)
		elif result.has(key):
			var items: Dictionary = _sleep_lists[key]
			var changed := []
			for value: Variant in items:
				if items[value] > since:
					changed.append(value)
			result[key] = _packed_changes(key, changed)
	return result


func _active(entry: Dictionary) -> bool:
	var owner: Node = entry.owner.get_ref()
	if not entry.enabled or not is_instance_valid(owner) or not owner.is_inside_tree() or owner.is_queued_for_deletion():
		return false
	for anchor: Control in entry.anchors:
		if not is_displayed(anchor):
			return false
	return true


static func is_displayed(anchor: Control) -> bool:
	if not is_instance_valid(anchor) or not anchor.is_visible_in_tree() or anchor.is_queued_for_deletion():
		return false
	var ancestor: Node = anchor
	while ancestor is CanvasItem:
		if ancestor is Control and not WINDOW_MOTION.is_shown(ancestor):
			return false
		ancestor = ancestor.get_parent()
	return true


func _present(id: int, change: Dictionary) -> void:
	var entry: Dictionary = _entries[id]
	if not _active(entry):
		_visibility_changed(id)
		return
	var waiting: Dictionary = entry.waiting
	if entry.sleep_at >= 0:
		waiting = _merge(waiting, _sleep_change_since(entry.sleep_at))
		_end_sleep(entry)
	change = _merge(waiting, change)
	_visible[id] = true
	_pending.erase(id)
	entry.waiting = {}
	entry.requested = false
	entry.last_at = Time.get_ticks_msec()
	entry.last_change = change
	# 同一订阅的首屏未完成时合并后续变化，手动切页与读档可直接替换它。
	var previous := reads.subscription
	reads.subscription = id
	entry.refresh.call(change)
	reads.subscription = previous


static func _merge(previous: Dictionary, next: Dictionary) -> Dictionary:
	if next.is_empty():
		return previous
	var result := next.duplicate()
	if previous.is_empty() or next.get("reset", false) or previous.get("epoch") != next.get("epoch"):
		return result
	result.domains = int(previous.get("domains", 0)) | int(next.get("domains", 0))
	for key: StringName in CHANGE_FLAGS:
		result[key] = previous.get(key, false) or next.get(key, false)
	for key: StringName in CHANGE_LISTS:
		if not previous.has(key) or not next.has(key):
			result.erase(key)
			continue
		if previous[key].is_empty():
			continue
		if next[key].is_empty():
			result[key] = previous[key]
			continue
		var seen := {}
		for value: Variant in previous[key]:
			seen[value] = true
		for value: Variant in next[key]:
			seen[value] = true
		result[key] = _packed_changes(key, seen.keys())
	return result


static func _packed_changes(key: StringName, values: Array) -> Variant:
	return PackedStringArray(values) if key == &"countries" else PackedInt64Array(values)
