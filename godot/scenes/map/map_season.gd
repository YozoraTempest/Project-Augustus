# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const LAND := ["winter","spring","summer","autumn"]
const TREES := ["tree_winter","tree_winter2","tree_spring","tree_spring2","tree_summer","tree_summer2","tree_autumn","tree_autumn2"]
const MONTH_START := [0,31,59,90,120,151,181,212,243,273,304,334]

static func day_of_year(date: String) -> int:
	var d := date.split(".")
	return int(MONTH_START[int(d[1])-1])+int(d[2])-1

## 先停留在原版区间内，再连续过渡到下一区间，十二月和一月共享同一个冬季。
static func phase(config: Dictionary, names: Array, day: int) -> Vector3:
	for i in names.size():
		var next := (i+1)%names.size()
		var a := day_of_year(config[names[i]].start)
		var b := day_of_year(config[names[i]].end)
		var c := day_of_year(config[names[next]].start)
		if posmod(day-a,365) <= posmod(b-a,365):
			return Vector3(i,i,0.)
		if posmod(day-b,365) < posmod(c-b,365):
			return Vector3(i,next,float(posmod(day-b,365))/posmod(c-b,365))
	return Vector3.ZERO

static func parameters(config: Dictionary, day: int, summer: Texture2D) -> Dictionary:
	if not config.has_all(LAND):
		return {}
	var p := phase(config,LAND,day)
	var south := phase(config,LAND,posmod(day+182,365))
	var a: Dictionary = config[LAND[int(p.x)]]
	var b: Dictionary = config[LAND[int(p.y)]]
	var values := {
		"terrain_color": a.get("texture",summer), "terrain_color_next": b.get("texture",summer),
		"season_mix": p.z, "winter_strength": lerpf(float(p.x==0),float(p.y==0),p.z),
		"austral_winter_strength": lerpf(float(south.x==0),float(south.y==0),south.z),
	}
	for key in ["hsv_south","hsv_center","hsv_north","balance_south","balance_center","balance_north"]:
		values[key] = (a[key] as Vector3).lerp(b[key],p.z)
	if config.has_all(TREES):
		values["tree_phase"] = phase(config,TREES,day)
	return values
