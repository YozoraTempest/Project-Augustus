# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const EDGE_BAND := 8.0
const WHEEL_BURST := 0.30
const _RESPONSE := 6.5
const _LOOK_HEIGHT := 19.0
const _TILT_OFFSET := 30.0
const _FOV_SPAN := 2.0 * tan(0.785 * 0.5)
const _SCROLL_SPEED := 50.0
const _ZOOM_SPEED := 50.0
const DEFAULT_HEIGHT_LIMITS := Vector2(50.0, 3000.0)
# 原版省份标记裁剪（eu4.exe 0x1410a78c7）：垂直距离折半后计入距离平方。
const _PROVINCE_ICON_DISTANCE_SQUARED := 302100.0

var wheel_time := 0.0
var zoom_target := 0.0
var pan_velocity := Vector2.ZERO


static func height_for_span(span: float) -> float:
	var distance := span / _FOV_SPAN
	return _LOOK_HEIGHT + sqrt(maxf(0.0, distance * distance - _TILT_OFFSET * _TILT_OFFSET))


## 给定地图画幅高度，返回省份图标可见的水平半径平方；负数表示全部超距。
static func province_icon_radius_squared(span: float, distance_scale := 1.0) -> float:
	var vertical := (height_for_span(span) - _LOOK_HEIGHT) * 0.5
	return _PROVINCE_ICON_DISTANCE_SQUARED * distance_scale * distance_scale - vertical * vertical


static func ground_camera_position(target: Vector2) -> Vector2:
	return target + Vector2(0, _TILT_OFFSET)


static func span_for_height(height: float) -> float:
	return _FOV_SPAN * Vector2(height - _LOOK_HEIGHT, _TILT_OFFSET).length()


## 原版以固定的水平偏移设置观察点；画幅换算高度后保留该倾角关系。
static func pitch_at(height: float) -> float:
	return atan2(_TILT_OFFSET, maxf(_LOOK_HEIGHT + 1.0, height) - _LOOK_HEIGHT)


static func height_limits(span: float, content_limits: Vector2) -> Vector2:
	var maximum := maxf(_LOOK_HEIGHT + 1.0, minf(content_limits.y, height_for_span(span)))
	return Vector2(clampf(content_limits.x, _LOOK_HEIGHT + 1.0, maximum), maximum)


static func eye_offset(height: float) -> float:
	return height * tan(pitch_at(height))


static func edge_direction(position: Vector2, extent: Vector2) -> Vector2:
	if not Rect2(Vector2.ZERO, extent).has_point(position):
		return Vector2.ZERO
	return Vector2(
		float(position.x > extent.x - EDGE_BAND) - float(position.x < EDGE_BAND),
		float(position.y > extent.y - EDGE_BAND) - float(position.y < EDGE_BAND)
	).normalized()


## 四条边共享一套世界速度；相机追随持续移动的目标，离开边缘后走完剩余距离。
func pan_step(dt: float, direction: Vector2, height: float, min_height: float, response: float) -> Vector2:
	var speed := 2.5 * _SCROLL_SPEED * clampf(height / 150.0, 1.0, 10.0)
	if height < 150.0:
		speed *= lerpf(0.7, 1.0, clampf(inverse_lerp(min_height, 150.0, height), 0.0, 1.0))
	var goal := direction * speed
	var remaining := pan_velocity - goal
	pan_velocity = goal + remaining * (1.0 - response)
	if direction == Vector2.ZERO and pan_velocity.length_squared() < 0.01:
		pan_velocity = Vector2.ZERO
	return goal * dt + remaining * (response / _RESPONSE)


## 原版 0x14109ec30：放大朝首个刻度的世界目标移动，缩小垂直拉高。
func wheel_step(step: float, height: float, limits: Vector2, target_offset: Vector2) -> void:
	wheel_time = WHEEL_BURST
	var target := zoom_target if zoom_target > 0.0 else height
	var distance := absf(step) * _ZOOM_SPEED * clampf(absf(height - target) / 50.0, 1.0, 5.0)
	if step > 0.0:
		var toward := Vector3(target_offset.x, limits.x - target,
			target_offset.y + _TILT_OFFSET - eye_offset(target))
		target += toward.normalized().y * minf(toward.length(), distance)
	else:
		target += distance
	zoom_target = clampf(target, limits.x, limits.y)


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
