# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const STEP := 6.0
const HEIGHT := 0.30
var dimensions: Vector2
var cells: Vector2i
var heights := PackedFloat32Array()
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
			heights[y * (cells.x + 1) + x] = maxf(h.x - 93.7, 0.0) * HEIGHT


func _sample(p: Vector2i) -> Vector2:
	var i := 4 * (clampi(p.y, 0, _height - 1) * _width + clampi(p.x, 0, _width - 1))
	return Vector2(_data[i+3], _data[i+1])


func is_water(p: Vector2) -> bool:
	return _sample(Vector2i(p)).y > 127.0


func altitude(p: Vector2) -> float:
	var grid := (p * Vector2(cells) / dimensions).clamp(Vector2.ZERO, Vector2(cells))
	var a := Vector2i(grid.floor()).min(cells - Vector2i.ONE)
	var f := grid - Vector2(a)
	var stride := cells.x + 1
	var i := a.y * stride + a.x
	var h00 := heights[i]
	var h11 := heights[i + stride + 1]
	if f.x + f.y <= 1.0:
		return h00 + (heights[i+1] - h00) * f.x + (heights[i+stride] - h00) * f.y
	return h11 + (heights[i+stride] - h11) * (1.0-f.x) + (heights[i+1] - h11) * (1.0-f.y)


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
