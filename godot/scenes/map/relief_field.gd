# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const STEP := 6.0
const HEIGHT := 0.30
const SEA_LEVEL := 93.7
var dimensions: Vector2
var cells: Vector2i
var heights := PackedFloat32Array()
var fog_heights := PackedFloat32Array()
var _data: PackedByteArray
var _width: int
var _height: int


## 按 PlaneMesh 的顶点顺序采样原始高度场；树根、军标和拾取使用同一组三角面。
func build(image: Image, map_size: Vector2) -> void:
	dimensions = map_size
	cells = Vector2i((dimensions / STEP).ceil())
	_width = image.get_width()
	_height = image.get_height()
	_data = image.get_data().slice(0, _width * _height * 4)
	heights.resize((cells.x + 1) * (cells.y + 1))
	for y in cells.y + 1:
		for x in cells.x + 1:
			var p := Vector2(x, y) * dimensions / Vector2(cells) - Vector2(0.5, 0.5)
			var a := Vector2i(p.floor())
			var f := p - p.floor()
			var h := _sample(a).lerp(_sample(a + Vector2i.RIGHT), f.x).lerp(
				_sample(a + Vector2i.DOWN).lerp(_sample(a + Vector2i.ONE), f.x), f.y)
			heights[y * (cells.x + 1) + x] = maxf(h.x - SEA_LEVEL, 0.0) * HEIGHT


func _sample(p: Vector2i) -> Vector2:
	var i := 4 * (clampi(p.y, 0, _height - 1) * _width + clampi(p.x, 0, _width - 1))
	return Vector2(_data[i+3], _data[i+1])


func is_water(p: Vector2) -> bool:
	return _sample(Vector2i(p)).y > 127.0


## 返回点所在海面或湖面的高度；干地（含水域编号内高于水面的像素）返回 -1。
func water_level_at(p: Vector2i) -> float:
	if p.x < 0 or p.x >= _width or p.y < 0 or p.y >= _height:
		return -1.0
	var i := 4 * (p.y * _width + p.x)
	var ground := int(_data[i])
	var level := int(_data[i + 3])
	# 高度图的 R 是地表，A 是含水面的高度；海平面以整数 94 写入 A。
	if _data[i + 1] == 0 or ground > level or (ground == level and level != ceili(SEA_LEVEL)):
		return -1.0
	return maxf(level - SEA_LEVEL, 0.0) * HEIGHT


func altitude(p: Vector2, base_surface := false) -> float:
	var grid := (p * Vector2(cells) / dimensions).clamp(Vector2.ZERO, Vector2(cells))
	var a := Vector2i(grid.floor()).min(cells - Vector2i.ONE)
	var f := grid - Vector2(a)
	var stride := cells.x + 1
	var i := a.y * stride + a.x
	var surface := heights if base_surface or fog_heights.is_empty() else fog_heights
	var h00 := surface[i]
	var h11 := surface[i + stride + 1]
	if f.x + f.y <= 1.0:
		return h00 + (surface[i+1] - h00) * f.x + (surface[i+stride] - h00) * f.y
	return h11 + (surface[i+stride] - h11) * (1.0-f.x) + (surface[i+1] - h11) * (1.0-f.y)


## 坡地地基移动顶点后，分块包围盒按所覆盖的地表三角形高度差扩展。
func elevation_span(rect: Rect2) -> float:
	var per_unit := Vector2(cells)/dimensions
	var first := Vector2i((rect.position*per_unit).floor()).clamp(Vector2i.ZERO,cells)
	var last := Vector2i((rect.end*per_unit).ceil()).clamp(Vector2i.ZERO,cells)
	var low := INF
	var high := -INF
	var surface := heights if fog_heights.is_empty() else fog_heights
	for y in range(first.y,last.y+1):
		for x in range(first.x,last.x+1):
			var h := surface[y*(cells.x+1)+x]
			low = minf(low,h)
			high = maxf(high,h)
	return high-low


func project(p: Vector2, incline: float) -> Vector2:
	return p - Vector2(0.0, altitude(p) * incline)


func pick(p: Vector2, incline: float) -> Vector2:
	# 沿视线从最近处往下穿过三角形边界，取第一个交点，包括被前坡遮住的谷地。
	var cell := dimensions / Vector2(cells)
	var q := p + Vector2(0, 162.0 * HEIGHT * incline)
	var gap := project(q, incline).y - p.y
	var fx := fposmod(p.x / cell.x, 1.0)
	for row in range(floori(q.y / cell.y), floori(p.y / cell.y) - 1, -1):
		for edge in [(row + 1.0 - fx) * cell.y, row * cell.y]:
			var next := Vector2(p.x, maxf(float(edge), p.y))
			if next.y >= q.y:
				continue
			var next_gap := project(next, incline).y - p.y
			if next_gap <= 0.0:
				return q.lerp(next, gap / maxf(gap - next_gap, 0.00001))
			q = next
			gap = next_gap
	return p
