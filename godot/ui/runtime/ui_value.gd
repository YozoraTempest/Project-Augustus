# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted


## 数值和非数据文字共用原版字色。基准值参与比较，展示文本不反解析。
static func styled(text: String, rule: String, value: float = 0.0, baseline: float = 0.0) -> String:
	return AugustusAssetBridge.styled_text(text, rule, value, baseline)


## 普通控件没有富文本标记，直接使用同一规则选出的字体颜色。
static func palette(control: Control, rule: String, value: float = 0.0, baseline: float = 0.0) -> Color:
	return UiType.palette_color(control, AugustusAssetBridge.text_role_code(rule, value, baseline))


static func compare(text: String, value: float, baseline: float = 0.0, inverse: bool = false, plain_equal: bool = false) -> String:
	var rule := "inverse" if inverse else "change"
	return styled(text, rule + "_plain" if plain_equal else rule, value, baseline)


static func status(text: String, enabled: bool) -> String:
	return styled(text, "threshold", float(enabled), 1.0)


static func positive(text: String) -> String:
	return styled(text, "positive")


static func negative(text: String) -> String:
	return styled(text, "negative")


static func highlight(text: String) -> String:
	return styled(text, "highlight")
