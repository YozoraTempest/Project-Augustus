# SPDX-License-Identifier: GPL-3.0-only
extends SceneTree


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var changes = load("res://scenes/game/hud_changes.gd")
	var province := {"id": 7, "kind": "land", "owner": "BYZ", "autonomy_cooldown_until": "1444.12.1"}
	var commit := {"date_changed": true, "domains": 1, "provinces": PackedInt64Array(), "countries": PackedStringArray()}
	if not _expect(not changes.affects_province(commit, province, "BYZ"), "换日不重取静态省份数据"): return
	commit.domains |= changes.MILITARY
	commit.provinces = PackedInt64Array([9])
	if not _expect(not changes.affects_province(commit, province, "BYZ"), "其他省份的围城不重取所选省"): return
	commit.provinces = PackedInt64Array([7])
	if not _expect(changes.affects_province(commit, province, "BYZ"), "本省围城、占领及驻军变化即时刷新"): return
	commit.provinces = PackedInt64Array()
	commit.domains = changes.MODIFIERS
	commit.countries = PackedStringArray(["BYZ"])
	if not _expect(changes.affects_province(commit, province, "TUR"), "省份所有者的修正到账后重取省份数据"): return
	commit.domains = changes.MAP_CONTROL
	if not _expect(changes.affects_province(commit, province, "TUR"), "控制权变化可改变外国邻省的宣称资格"): return
	commit.domains = 1023
	commit.date_changed = false
	commit.countries = PackedStringArray()
	commit.reset = true
	if not _expect(changes.affects_province(commit, province, "BYZ"), "同日切换到省份所属国家时，空实体集合仍刷新选中省"): return
	commit.reset = false
	if not _expect(not changes.affects_province(commit, province, "BYZ"), "普通提交仍按实体过滤"): return
	if not _expect(not changes.autonomy_expires(province, 14441130), "自治度冷却到期前，日常换日不必重取省份数据"): return
	if not _expect(changes.autonomy_expires(province, 14441202), "合并提交跨过自治度冷却到期日后仍刷新"): return
	var game := load("res://scenes/game/game.gd") as GDScript
	if not _expect(game != null and game.can_instantiate(), "对局场景和省份面板的重置参数接线可编译"): return
	print("selected_province_commit_smoke: PASS")
	quit()


func _expect(condition: bool, label: String) -> bool:
	if not condition:
		printerr(label)
		quit(1)
	return condition
