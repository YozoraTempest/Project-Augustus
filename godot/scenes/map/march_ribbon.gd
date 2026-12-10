# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const HALF_WIDTH := 2.5
var points := PackedVector2Array()
var distances := PackedFloat32Array()
var widths := PackedFloat32Array()
var ends := PackedInt32Array([0])
var half_width := HALF_WIDTH


## 从当前路段开始展开经线坐标。points 与 distances 同索引，以地图像素记录弧长。
func build(route: Array, width: float) -> void:
	var nodes := PackedVector2Array([route[0].from_position])
	for i in range(route.size()):
		var next: Vector2 = route[i].to_position
		next.x = nodes[-1].x + wrapf(next.x-nodes[-1].x,-width*.5,width*.5)
		nodes.append(next)
	var enter := nodes.duplicate()
	var leave := nodes.duplicate()
	var directions := PackedVector2Array()
	var turns := PackedVector2Array()
	var node_widths := PackedFloat32Array()
	directions.resize(nodes.size())
	turns.resize(nodes.size())
	node_widths.resize(nodes.size())
	node_widths.fill(half_width)
	directions[0] = nodes[0].direction_to(nodes[1])
	directions[-1] = nodes[-2].direction_to(nodes[-1])
	for i in range(1,nodes.size()-1):
		var incoming := nodes[i-1].direction_to(nodes[i])
		var outgoing := nodes[i].direction_to(nodes[i+1])
		if incoming.dot(outgoing) > -.82:
			directions[i] = (incoming+outgoing).normalized()
			continue
		# 回头弯在省份锚点处到达弧顶；进出两道分别接到半圆的两端。
		var axis := (incoming-outgoing).normalized()
		var side := axis.orthogonal()
		if side.dot(outgoing)<0.: side = -side
		var span := minf(nodes[i].distance_to(nodes[i-1]),nodes[i].distance_to(nodes[i+1]))
		var radius := minf(span*.30,clampf(span*.23,3.4,9.))
		var center := nodes[i]-axis*radius
		enter[i] = center-side*radius
		leave[i] = center+side*radius
		directions[i] = axis
		turns[i] = side*radius
		node_widths[i] = minf(half_width,radius*.79)
		if i==1: directions[0]=(axis-side*.95).normalized()
		if i==nodes.size()-2: directions[-1]=(-axis-side*.95).normalized()
	_append(leave[0],node_widths[0])
	for i in nodes.size()-1:
		var j := i+1
		if turns[i]!=Vector2.ZERO:
			var k := turns[i].length()*.552285
			_curve(nodes[i],nodes[i]+turns[i].normalized()*k,leave[i]+directions[i]*k,leave[i],node_widths[i],node_widths[i])
		var a := leave[i]
		var b := enter[j]
		var arm := a.distance_to(b)/3.
		var start_dir := directions[i] if turns[i]==Vector2.ZERO else -directions[i]
		_curve(a,a+start_dir*arm,b-directions[j]*arm,b,node_widths[i],node_widths[j])
		if turns[j]!=Vector2.ZERO:
			var k := turns[j].length()*.552285
			_curve(b,b+directions[j]*k,nodes[j]-turns[j].normalized()*k,nodes[j],node_widths[j],node_widths[j])
		ends.append(points.size()-1)


func _curve(a: Vector2,b: Vector2,c: Vector2,d: Vector2,aw: float,bw: float) -> void:
	var steps := clampi(ceili((a.distance_to(b)+b.distance_to(c)+c.distance_to(d))/1.1),4,600)
	for j in range(1,steps+1):
		var t := float(j)/steps
		_append(a.bezier_interpolate(b,c,d,t),lerpf(aw,bw,t*t*(3.-2.*t)))


func _append(p: Vector2, width: float) -> void:
	if points.is_empty():
		distances.append(0.)
	else:
		var step := points[-1].distance_to(p)
		if step<.0001: return
		distances.append(distances[-1]+step)
	points.append(p)
	widths.append(width)


## 根据弧长取中心线坐标。
func point_at(distance: float) -> Vector2:
	var j := clampi(distances.bsearch(distance),1,points.size()-1)
	return points[j-1].lerp(points[j],clampf(inverse_lerp(distances[j-1],distances[j],distance),0.,1.))


## 将另一条路线已显示的共同路段按段内进度映射到本路线的弧长。
func distance_from(previous: RefCounted, distance: float, shared: int) -> float:
	for leg in shared:
		var a: float = previous.distances[previous.ends[leg]]
		var b: float = previous.distances[previous.ends[leg+1]]
		if distance<=b:
			return lerpf(distances[ends[leg]],distances[ends[leg+1]],clampf(inverse_lerp(a,b,distance),0.,1.))
	return distances[ends[shared]]


## 在当前段上找进入目标省的那一刻。变色与贴图共用这一个弧长坐标。
func next_province_mark(backend: Object, target: int, width: float, leg: int) -> float:
	for i in range(ends[leg]+1,ends[leg+1]+1):
		var p := points[i]
		if backend.province_at(Vector2i(floori(fposmod(p.x,width)),floori(p.y)))!=target: continue
		var lo := 0.
		var hi := 1.
		for step in 6:
			var t := (lo+hi)*.5
			p = points[i-1].lerp(points[i],t)
			if backend.province_at(Vector2i(floori(fposmod(p.x,width)),floori(p.y)))==target: hi=t
			else: lo=t
		return lerpf(distances[i-1],distances[i],hi)
	return distances[ends[leg+1]]
