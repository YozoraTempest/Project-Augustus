# SPDX-License-Identifier: GPL-3.0-only
class_name UiFeedbackBus
extends RefCounted

signal feedback_emitted(channel: String, code: String, message: String)

var _consumers: Dictionary[String, Dictionary] = {}
var _next_consumer_id := 0

# Register on the empty channel for feedback with no named consumer.
func register_consumer(channel: String, consumer: Callable) -> int:
	_next_consumer_id += 1
	if not _consumers.has(channel):
		_consumers[channel] = {}
	_consumers[channel][_next_consumer_id] = consumer
	return _next_consumer_id

func unregister_consumer(channel: String, consumer_id: int) -> void:
	if _consumers.has(channel):
		_consumers[channel].erase(consumer_id)

func emit_feedback(channel: String, code: String, message: String) -> void:
	var consumers: Dictionary = _consumers.get(channel, {})
	if consumers.is_empty():
		consumers = _consumers.get("", {})
	for id: int in consumers.keys():
		var consumer: Callable = consumers.get(id, Callable())
		if consumer.is_valid():
			consumer.call(code, message)
	feedback_emitted.emit(channel, code, message)

func report_command_result(channel: String, result: Dictionary) -> void:
	if not result.get("ok", false):
		emit_feedback(channel, str(result.get("code", "")), str(result.get("message", "")))
