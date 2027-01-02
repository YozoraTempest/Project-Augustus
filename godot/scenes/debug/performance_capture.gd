# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const FRAME_LIMIT := 2048
const STAGES := ["script", "domestic", "war", "peace", "prepare", "other", "publish"]

var received := ""
var refreshed := ""
var _previous_us := -1
var _intervals := PackedInt64Array()
var _next := 0


func frame(now_us: int) -> void:
	if _previous_us >= 0:
		var gap := now_us - _previous_us
		if _intervals.size() < FRAME_LIMIT:
			_intervals.append(gap)
		else:
			_intervals[_next] = gap
			_next = (_next + 1) % FRAME_LIMIT
	_previous_us = now_us


func frame_stats() -> Dictionary:
	if _intervals.is_empty():
		return {"count": 0}
	var sorted := _intervals.duplicate()
	sorted.sort()
	var n := sorted.size()
	return {"count": n, "p95_ms": sorted[ceili(n * 0.95) - 1] / 1000.0,
		"p99_ms": sorted[ceili(n * 0.99) - 1] / 1000.0}


# A successful mkdir reserves this export even when two clients share user://.
func export_csv(data: Dictionary) -> Dictionary:
	var root := DirAccess.open("user://")
	if root == null or root.is_link("performance"):
		return {"error": ERR_CANT_CREATE}
	var error := DirAccess.make_dir_recursive_absolute("user://performance")
	if error != OK:
		return {"error": error}
	var path := "user://performance/%s-%d" % [Time.get_datetime_string_from_system().replace(":", "-"), Time.get_ticks_usec()]
	error = DirAccess.make_dir_absolute(path)
	if error != OK:
		return {"error": error}
	var file_name := path.path_join("metrics.csv")
	var file := FileAccess.open(file_name, FileAccess.WRITE)
	if file == null:
		error = FileAccess.get_open_error()
	else:
		for row: PackedStringArray in table(data):
			if not file.store_csv_line(row):
				error = ERR_FILE_CANT_WRITE
				break
		file.flush()
		if error == OK:
			error = file.get_error()
		file.close()
		if error == OK:
			return {"error": OK, "path": ProjectSettings.globalize_path(file_name)}
		DirAccess.remove_absolute(file_name)
	DirAccess.remove_absolute(path)
	return {"error": error}


func table(data: Dictionary) -> Array[PackedStringArray]:
	var header := PackedStringArray(["scope", "start_date", "end_date", "days", "elapsed_ms",
		"paused_ms", "total_ms"])
	for stage: String in STAGES:
		header.append(stage + "_ms")
	header.append_array(["dispatch_ms", "frame_intervals", "frame_p95_ms", "frame_p99_ms",
		"received_date", "refreshed_date"])
	var rows: Array[PackedStringArray] = [header]
	rows.append(_times(["window", data.start_date, data.end_date, str(data.days),
		str(data.elapsed_ms), str(data.paused_ms), str(data.simulation_ms)], data.all, header.size()))
	for sample: Dictionary in data.samples:
		rows.append(_times(["day", "", sample.date, "1", "", "", str(sample.total_ms)], sample, header.size()))
	var stats := frame_stats()
	var tail := PackedStringArray(["frontend"])
	tail.resize(header.size() - 5)
	tail.append_array([str(stats.count), str(stats.get("p95_ms", "")), str(stats.get("p99_ms", "")),
		received, refreshed])
	rows.append(tail)
	return rows


static func _times(row: PackedStringArray, group: Dictionary, width: int) -> PackedStringArray:
	for stage: String in STAGES:
		row.append(str(group.stages_ms[stage]))
	row.append(str(group.dispatch_ms))
	row.resize(width)
	return row
