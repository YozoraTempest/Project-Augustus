# SPDX-License-Identifier: GPL-3.0-only
class_name UiDataContext
extends RefCounted

const _MISSING := []

static var _next_subscription_id := 0

var scope_name: String
var _backend: Object
var _parent: WeakRef
var _children: Array[UiDataContext] = []
var _subscriptions: Dictionary[String, Dictionary] = {}
var _routes: Dictionary[String, Dictionary] = {}
var _values: Dictionary[String, Dictionary] = {}
var _watchers: Dictionary[String, Dictionary] = {}
var _watch_paths: Dictionary[int, String] = {}
var _next_watcher_id := 0
var _requested_active := true
var _active := true
var _disposed := false

func _init(backend: Object = null, scope: String = "root") -> void:
	_backend = backend
	scope_name = scope
	if _backend == null:
		var tree := Engine.get_main_loop() as SceneTree
		var game := tree.root.get_node_or_null("GameSession") if tree != null else null
		if game != null:
			_backend = game.session

func create_child(scope: String) -> UiDataContext:
	var child := UiDataContext.new(_backend, scope)
	child._parent = weakref(self)
	child._routes = _routes
	child._active = _active
	_children.append(child)
	return child

func resolve(path: String, default_value: Variant = null) -> Variant:
	# Slice names can themselves contain dots (for example, province.core).
	var separator := path.length()
	while separator > 0:
		var slice_key := path.left(separator)
		if _values.has(slice_key):
			var value: Variant = _values[slice_key]
			if separator < path.length():
				value = _resolve_fields(value, path.substr(separator + 1), _MISSING)
			if not is_same(value, _MISSING):
				return value
		separator = path.rfind(".", separator - 1)
	var parent := _parent_context()
	return parent.resolve(path, default_value) if parent != null else default_value

static func _resolve_fields(value: Variant, fields: String, default_value: Variant) -> Variant:
	for field in fields.split("."):
		if not value is Dictionary or not value.has(field):
			return default_value
		value = value[field]
	return value

func subscribe(slice_key: String, scope: String, policy: String = "immediate", query: Dictionary = {}) -> String:
	if _disposed or _backend == null:
		return ""
	if _subscriptions.has(slice_key):
		rebind_entity(slice_key, scope, query)
		return _subscriptions[slice_key].id
	_next_subscription_id += 1
	var id := "ui:%d" % _next_subscription_id
	if not _backend.subscribe_slice(id, scope, slice_key, policy, query):
		return ""
	_subscriptions[slice_key] = {"id": id, "scope": scope}
	_routes[id] = {"owner": weakref(self), "slice": slice_key}
	if not _active:
		_backend.set_subscription_active(id, false)
	return id

func rebind_entity(slice_key: String, new_scope: String, query: Dictionary = {}) -> void:
	if _subscriptions.has(slice_key):
		var subscription := _subscriptions[slice_key]
		if _backend.rebind_subscription(subscription.id, new_scope, query):
			subscription.scope = new_scope

func set_active(active: bool) -> void:
	_requested_active = active
	var parent := _parent_context()
	_update_active(parent == null or parent._active)

func _update_active(parent_active: bool) -> void:
	var active := _requested_active and parent_active and not _disposed
	if _active == active:
		return
	_active = active
	for subscription in _subscriptions.values():
		_backend.set_subscription_active(subscription.id, active)
	for child in _children:
		child._update_active(active)

func apply_patch(slice_key: String, delta: Dictionary) -> int:
	if _disposed:
		return 0
	var fields: Dictionary = _values.get(slice_key, {})
	var next: Dictionary
	var changed: Array[String] = []
	for field: String in delta:
		if not fields.has(field) or not _equal(fields[field], delta[field]):
			if changed.is_empty():
				next = fields.duplicate()
			next[field] = delta[field]
			changed.append("%s.%s" % [slice_key, field])
	if changed.is_empty():
		return 0
	var affected: Array[Dictionary] = []
	_collect_watchers(changed, affected)
	_values[slice_key] = next
	for entry in affected:
		var context: UiDataContext = entry.context
		if context._watch_paths.has(entry.id):
			var value: Variant = context.resolve(entry.path)
			if not _equal(entry.previous, value):
				var callback: Callable = entry.callback
				if callback.is_valid():
					callback.call(value)
	return changed.size()

func watch(path: String, callback: Callable) -> int:
	if _disposed or path.is_empty() or not callback.is_valid():
		return -1
	_next_watcher_id += 1
	var bucket := path.get_slice(".", 0)
	if not _watchers.has(bucket):
		_watchers[bucket] = {}
	_watch_paths[_next_watcher_id] = bucket
	_watchers[bucket][_next_watcher_id] = {"path": path, "callback": callback}
	return _next_watcher_id

func unwatch(watcher_id: int) -> void:
	if _watch_paths.has(watcher_id):
		_watchers[_watch_paths[watcher_id]].erase(watcher_id)
		_watch_paths.erase(watcher_id)

func _collect_watchers(changed: Array[String], affected: Array[Dictionary]) -> void:
	var bucket: Dictionary = _watchers.get(changed[0].get_slice(".", 0), {})
	for id: int in bucket:
		var entry: Dictionary = bucket[id]
		var path: String = entry.path
		for field in changed:
			if field == path or field.begins_with(path + ".") or path.begins_with(field + "."):
				affected.append({"context": self, "id": id, "path": path,
					"callback": entry.callback, "previous": resolve(path)})
				break
	for child in _children:
		child._collect_watchers(changed, affected)

func route_patches(patches: Dictionary, revision: int = -1) -> void:
	for id: String in patches:
		if not _routes.has(id):
			continue
		var route := _routes[id]
		var owner := route.owner.get_ref() as UiDataContext
		if owner != null and owner._active:
			if revision >= 0:
				owner._subscriptions[route.slice].revision = revision
			owner.apply_patch(route.slice, patches[id])

func dispose() -> void:
	if _disposed:
		return
	_disposed = true
	_active = false
	for child in _children.duplicate():
		child.dispose()
	var parent := _parent_context()
	if parent != null:
		parent._children.erase(self)
	for subscription in _subscriptions.values():
		_backend.unsubscribe_slice(subscription.id)
		_routes.erase(subscription.id)
	_subscriptions.clear()
	_watchers.clear()
	_watch_paths.clear()
	_values.clear()
	_parent = null

func debug_binding(path: String) -> Dictionary:
	var binding := {"path": path, "slice": "", "revision": null}
	var context := self
	while context != null:
		var end := path.length()
		while end > 0:
			var slice := path.left(end)
			if context._values.has(slice) and (end == path.length() or not is_same(
					_resolve_fields(context._values[slice], path.substr(end + 1), _MISSING), _MISSING)):
				binding.slice = slice
				binding.revision = context._subscriptions.get(slice, {}).get("revision")
				return binding
			end = path.rfind(".", end - 1)
		context = context._parent_context()
	return binding

func debug_snapshot() -> Dictionary:
	return {"scope": scope_name, "active": _active,
		"subscriptions": _subscriptions.duplicate(true), "values": _values.duplicate(true)}

func _parent_context() -> UiDataContext:
	return _parent.get_ref() as UiDataContext if _parent != null else null

static func _equal(left: Variant, right: Variant) -> bool:
	return typeof(left) == typeof(right) and left == right
