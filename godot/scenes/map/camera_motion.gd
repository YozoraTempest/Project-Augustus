# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const EDGE_BAND := 8.0
const WHEEL_BURST := 0.30
const _RESPONSE := 6.5
const _CAMERA_MIN_HEIGHT := 50.0
const _LOOK_HEIGHT := 19.0
const _TILT_OFFSET := 30.0
const _FOV_SPAN := 2.0 * tan(0.785 * 0.5)
const _SCROLL_SPEED := 50.0
const _ZOOM_SPEED := 50.0

var wheel_time := 0.0
var wheel_cursor := Vector2.ZERO
var zoom_target := 0.0
var pan_velocity := Vector2.ZERO


static func height_for_span(span: float) -> float:
	var distance := span / _FOV_SPAN
	return _LOOK_HEIGHT + sqrt(maxf(0.0, distance * distance - _TILT_OFFSET * _TILT_OFFSET))


static func span_for_height(height: float) -> float:
	return _FOV_SPAN * Vector2(height - _LOOK_HEIGHT, _TILT_OFFSET).length()


## 原版以固定的水平偏移设置观察点；画幅换算高度后保留该倾角关系。
static func pitch_at(height: float) -> float:
	return atan2(_TILT_OFFSET, maxf(_CAMERA_MIN_HEIGHT, height) - _LOOK_HEIGHT)


static func edge_direction(position: Vector2, extent: Vector2) -> Vector2:
	if not Rect2(Vector2.ZERO, extent).has_point(position):
		return Vector2.ZERO
	return Vector2(
		float(position.x > extent.x - EDGE_BAND) - float(position.x < EDGE_BAND),
		float(position.y > extent.y - EDGE_BAND) - float(position.y < EDGE_BAND)
	).normalized()


## 四条边共享一套世界速度；相机追随持续移动的目标，离开边缘后走完剩余距离。
func pan_step(dt: float, direction: Vector2, height: float, response: float) -> Vector2:
	var speed := 2.5 * _SCROLL_SPEED * clampf(height / 150.0, 1.0, 10.0)
	if height < 150.0:
		speed *= lerpf(0.7, 1.0, clampf(inverse_lerp(_CAMERA_MIN_HEIGHT, 150.0, height), 0.0, 1.0))
	var goal := direction * speed
	var remaining := pan_velocity - goal
	pan_velocity = goal + remaining * (1.0 - response)
	if direction == Vector2.ZERO and pan_velocity.length_squared() < 0.01:
		pan_velocity = Vector2.ZERO
	return goal * dt + remaining * (response / _RESPONSE)


## 正滚轮朝本次滚动的初始鼠标位置前进，负滚轮沿竖直方向拉高。
func wheel_step(local: Vector2, extent: Vector2, steps: float, height: float, min_height: float, max_height: float) -> Vector2:
	if wheel_time == 0.0:
		wheel_cursor = local
	wheel_time = WHEEL_BURST
	var anchor := extent * 0.5
	var vertical := 1.0
	if steps > 0.0:
		anchor = wheel_cursor
		var screen := (anchor - extent * 0.5) * _FOV_SPAN / extent.y
		var pitch := pitch_at(height)
		vertical = (cos(pitch) + screen.y * sin(pitch)) / Vector3(screen.x, screen.y, 1.0).length()
	var target := zoom_target if zoom_target > 0.0 else height
	var pace := _ZOOM_SPEED * clampf(absf(height - target) / 50.0, 1.0, 5.0)
	zoom_target = clampf(target - steps * pace * vertical, min_height, max_height)
	return anchor


func zoom_step(height: float, response: float) -> float:
	var next := lerpf(height, zoom_target, response)
	if absf(next - zoom_target) < 0.14:
		next = zoom_target
		zoom_target = 0.0
	return next


## 定位镜头使用原版逐帧线性追踪。图形设置的默认灵敏度为 50。
static func focus_response_at(dt: float) -> float:
	return clampf(_RESPONSE * dt, 0.0, 1.0)


static func response_at(dt: float) -> float:
	return 1.0 - exp(-_RESPONSE * dt)


func stop() -> void:
	zoom_target = 0.0
	wheel_time = 0.0
	pan_velocity = Vector2.ZERO
