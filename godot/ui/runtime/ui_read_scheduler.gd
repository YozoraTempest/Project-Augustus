# SPDX-License-Identifier: GPL-3.0-only
extends Node

## 数据量和控件量共用一份帧预算。线程池只读快照，装配和整批发布都留在主线程。
const INLINE := 8
const HEAVY_CONTROLS := 48
const CHUNK := 32
const BUDGET_USEC := 2800
const MAX_GROUPS := 2

var _jobs: Dictionary[int, Dictionary] = {}
var _retired: Array[int] = []
var _groups := 0
var subscription := 0


func _ready() -> void:
	set_process(not _jobs.is_empty())


func pending(owner: Object) -> bool:
	return _jobs.has(owner.get_instance_id())


func loading(id: int) -> bool:
	for key in _jobs:
		if _jobs[key].subscription == id:
			return true
	return false


## 同一窗口正在装首屏时，新的脚本字段批次留到装完后再取最新值。
func _assembling_in(window: Control) -> bool:
	for key in _jobs:
		var job := _jobs[key]
		if job.get("prepared", 0) > 0 and is_instance_valid(job.anchor) and window.is_ancestor_of(job.anchor):
			return true
	return false


static func should_batch(items: int, controls: int) -> bool:
	return items > INLINE or controls >= HEAVY_CONTROLS


## 空控件预备排在可见请求之后。只用剩余的装配预算，开窗、换局和关闭时沿用正常取消流程。
func prepare(owner: Object, anchor: Control, count: int, step: Callable) -> void:
	if count <= 0 or pending(owner) or not UiRefreshController.is_displayed(anchor):
		return
	_jobs[owner.get_instance_id()] = {"anchor": anchor, "publish": step, "task": -1,
		"subscription": 0, "remaining": count, "queued_at": Engine.get_process_frames()}
	set_process(true)


## 原生数据源命中缓存时直接返回结果，否则返回领取结果的回调。空值表示仍在计算。
func read_source(owner: Object, anchor: Control, source: Callable, publish: Callable, prefetch := false) -> void:
	cancel(owner)
	if not UiRefreshController.is_displayed(anchor):
		return
	var value: Variant = source.call()
	if value is Callable:
		_jobs[owner.get_instance_id()] = {"anchor": anchor, "publish": publish,
			"source": source, "poll": value, "task": -1, "subscription": 0 if prefetch else subscription}
		set_process(true)
	else:
		publish.call(value)


## 多个控件共用同一份缓存时，等已提交的数据源写回后再读。没有在途任务时直接读取。
func after_source(owner: Object, anchor: Control, source: Callable, refresh: Callable) -> void:
	cancel(owner)
	if not UiRefreshController.is_displayed(anchor):
		return
	for id in _jobs:
		if _jobs[id].get("source") == source:
			_jobs[owner.get_instance_id()] = {"anchor": anchor, "after": id, "task": -1,
				"publish": refresh, "subscription": subscription}
			return
	refresh.call()


## 每个调用方只保留最新请求。snapshot 在主线程提取一段数据，read 在工作线程逐项读取。
## 已取得的数据不传 read，由 stage 在主线程分批装配。
## stage 按帧准备尚未显示的行，publish 在本次结果完整时一次显示。
func submit(owner: Object, anchor: Control, items: Array, read: Callable, publish: Callable,
		snapshot := Callable(), stage := Callable()) -> void:
	cancel(owner)
	if not UiRefreshController.is_displayed(anchor):
		return
	if items.size() <= INLINE and not stage.is_valid():
		var inputs: Array = snapshot.call(items) if snapshot.is_valid() else items
		publish.call(inputs.map(read) if read.is_valid() else inputs)
		return
	var result := [] if read.is_valid() else items
	if read.is_valid():
		result.resize(items.size())
	_jobs[owner.get_instance_id()] = {"anchor": anchor, "items": items, "snapshot": snapshot,
		"read": read, "publish": publish, "stage": stage, "prepared": 0, "result": result,
		"cursor": 0 if read.is_valid() else items.size(), "task": -1, "subscription": subscription}
	set_process(true)


func cancel(owner: Object) -> void:
	if pending(owner):
		_drop(owner.get_instance_id())


func cancel_subscription(subscription_id: int) -> void:
	if _jobs.is_empty():
		return
	for id: int in _jobs.keys():
		if _jobs[id].subscription == subscription_id:
			_drop(id)


func _drop(id: int) -> void:
	var job := _jobs[id]
	if job.task >= 0:
		_retired.append(job.task)
	_jobs.erase(id)


func clear() -> void:
	for id: int in _jobs.keys():
		_drop(id)


func _exit_tree() -> void:
	clear()
	for task in _retired:
		WorkerThreadPool.wait_for_group_task_completion(task)
	_retired.clear()
	_groups = 0


static func _read_one(i: int, inputs: Array, read: Callable, output: Array, offset: int) -> void:
	output[offset + i] = read.call(inputs[i])


func _publish(id: int, job: Dictionary, value: Variant) -> void:
	_jobs.erase(id)
	# 数据源返回后创建的列表仍属于同次开窗，下一次日结只合并变化。
	var previous := subscription
	subscription = job.subscription
	job.publish.call(value)
	subscription = previous


func _process(_delta: float) -> void:
	var deadline := Time.get_ticks_usec() + BUDGET_USEC
	var spare := 0
	for i in range(_retired.size() - 1, -1, -1):
		if WorkerThreadPool.is_group_task_completed(_retired[i]):
			WorkerThreadPool.wait_for_group_task_completion(_retired[i])
			_retired.remove_at(i)
			_groups -= 1
	for id: int in _jobs.keys():
		if not _jobs.has(id):
			continue
		var job := _jobs[id]
		if not job.publish.is_valid() or not is_instance_valid(job.anchor) or not UiRefreshController.is_displayed(job.anchor):
			_drop(id)
			continue
		if job.task >= 0 and WorkerThreadPool.is_group_task_completed(job.task):
			WorkerThreadPool.wait_for_group_task_completion(job.task)
			job.task = -1
			_groups -= 1
		if Time.get_ticks_usec() >= deadline:
			continue
		if job.has("remaining"):
			if spare == 0 and job.queued_at != Engine.get_process_frames():
				spare = id
			continue
		if job.has("after"):
			if not _jobs.has(job.after):
				_jobs.erase(id)
				job.publish.call()
			continue
		if job.has("poll"):
			var value: Variant = job.poll.call()
			# 原生通道用空字典标记作废的快照；正常的空列表仍带有字段名。
			if value is Dictionary and value.is_empty() and job.subscription != 0:
				_jobs.erase(id)
				get_parent().request(job.subscription, false)
			elif value != null:
				_publish(id, job, value)
			continue
		if job.task < 0 and job.cursor < job.items.size() and _groups < MAX_GROUPS:
			if job.cursor == 0 and job.snapshot.is_valid() and _assembling_in(job.anchor):
				continue
			var inputs: Array = job.items.slice(job.cursor, job.cursor + CHUNK)
			if job.snapshot.is_valid():
				inputs = job.snapshot.call(inputs)
			job.task = WorkerThreadPool.add_group_task(
				_read_one.bind(inputs, job.read, job.result, job.cursor), inputs.size(), 2)
			job.cursor += inputs.size()
			_groups += 1
		if job.task >= 0 or job.cursor < job.items.size():
			continue
		if job.stage.is_valid():
			while job.prepared < job.cursor and Time.get_ticks_usec() < deadline:
				job.stage.call(job.result[job.prepared])
				job.prepared += 1
				if not is_same(_jobs.get(id), job):
					break
			if not is_same(_jobs.get(id), job):
				continue
		if not job.stage.is_valid() or job.prepared == job.cursor:
			_publish(id, job, job.result)
		else:
			# 同时打开几张表时轮流准备，避免单张长表占满每帧。
			_jobs.erase(id)
			_jobs[id] = job
	if spare != 0 and _jobs.has(spare) and Time.get_ticks_usec() < deadline:
		var job := _jobs[spare]
		if job.publish.is_valid() and is_instance_valid(job.anchor) and UiRefreshController.is_displayed(job.anchor):
			job.remaining -= 1
			if job.remaining == 0:
				_jobs.erase(spare)
			job.publish.call()
	if _jobs.is_empty() and _retired.is_empty():
		set_process(false)
