# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

# 原版可建、缺将领和异教提示按帧时间线性变化，达到上下限后反向。
static func linear(owner: Node, paint: Callable, minimum: float, rate: float) -> Tween:
	var half_period := (1.0 - minimum) / rate
	paint.call(minimum)
	var tween := owner.create_tween().set_loops().set_trans(Tween.TRANS_LINEAR)
	tween.tween_method(paint, minimum, 1.0, half_period)
	tween.tween_method(paint, 1.0, minimum, half_period)
	return tween

# 顶栏和外交共用原版大国盾牌曲线，外交增加四分之一周相位差。
static func shield(control: Control, glow_range: float, phase := 0.0) -> Tween:
	var paint := func(radians: float) -> void:
		control.self_modulate.a = clampf(1.0 - glow_range * (1.0 - sin(radians + phase)) * 0.5, 0.0, 1.0)
	paint.call(0.0)
	if glow_range == 0.0:
		return null
	var tween := control.create_tween().set_loops().set_trans(Tween.TRANS_LINEAR)
	tween.tween_method(paint, 0.0, TAU, TAU / 1.3)
	return tween
