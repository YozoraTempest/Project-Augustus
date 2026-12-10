# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var test := load("res://tests/m2b_naval_smoke.gd") as GDScript
	var failures: Array[String] = await test.new().run(self)
	for failure in failures:
		printerr(failure)
	if failures.is_empty():
		print("[M2B_NAVAL] PASS")
	quit(int(not failures.is_empty()))
