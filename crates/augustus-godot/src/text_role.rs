// SPDX-License-Identifier: GPL-3.0-only

//! 数据绑定时按字段含义选字色。原版字体和本地化仍决定实际颜色。

use std::cmp::Ordering;
use std::fmt::Display;

#[derive(Clone, Copy)]
pub(crate) enum Role {
    Plain,
    White,
    Highlight,
    Positive,
    Negative,
    Muted,
}

impl Role {
    /// 比较未格式化的原值和基准；逆向指标越小越好，等值色由字段指定。
    pub(crate) fn compare<T: PartialOrd>(value: T, base: T, inverse: bool, equal: Self) -> Self {
        match value.partial_cmp(&base) {
            Some(Ordering::Equal) => equal,
            Some(order) => Self::status(order.is_gt() != inverse),
            None => Self::Plain,
        }
    }

    pub(crate) fn status(ok: bool) -> Self {
        if ok { Self::Positive } else { Self::Negative }
    }

    /// 收口界面语义名称；没有赋予颜色含义的字段保留字体原色。
    pub(crate) fn resolve(rule: &str, value: f64, base: f64) -> Self {
        match rule {
            "neutral" | "white" => Self::White,
            "highlight" => Self::Highlight,
            "positive" => Self::Positive,
            "negative" => Self::Negative,
            "muted" => Self::Muted,
            "change" => Self::compare(value, base, false, Self::Highlight),
            "inverse" => Self::compare(value, base, true, Self::Highlight),
            "change_plain" => Self::compare(value, base, false, Self::Plain),
            "change_white" => Self::compare(value, base, false, Self::White),
            "inverse_plain" => Self::compare(value, base, true, Self::Plain),
            "threshold" => Self::status(value >= base),
            "threshold_white" if value < base => Self::Negative,
            "equal_positive_white" if value == base => Self::Positive,
            "threshold_white" | "equal_positive_white" => Self::White,
            "limit" if value > base => Self::Negative,
            "limit" => Self::Highlight,
            "balance" if value < base => Self::Negative,
            "available" if value > base => Self::Positive,
            "available" => Self::Muted,
            "coverage" if value >= base => Self::Positive,
            "coverage" if value <= 0.0 => Self::Negative,
            "coverage" => Self::Highlight,
            "tolerance" if value < -1.0 => Self::Negative,
            "tolerance" if value < 2.0 => Self::Highlight,
            "tolerance" => Self::Positive,
            _ => Self::Plain,
        }
    }

    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::Plain => "",
            Self::White => "W",
            Self::Highlight => "Y",
            Self::Positive => "G",
            Self::Negative => "R",
            Self::Muted => "g",
        }
    }

    /// 空值、占位线和已有本地化色码原样返回，避免嵌套标记改变后续颜色。
    pub(crate) fn paint(self, value: impl Display) -> String {
        let text = value.to_string();
        let code = self.code();
        if code.is_empty()
            || matches!(text.trim(), "" | "—" | "---")
            || text.contains('§')
            || text.contains("[color=")
        {
            text
        } else {
            format!("§{code}{text}§!")
        }
    }
}
