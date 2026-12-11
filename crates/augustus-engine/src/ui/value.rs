// SPDX-License-Identifier: GPL-3.0-only

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiOperator {
    Equal,
    LessThan,
    GreaterThan,
    Unknown(String),
}

impl UiOperator {
    pub fn symbol(&self) -> &str {
        match self {
            Self::Equal => "=",
            Self::LessThan => "<",
            Self::GreaterThan => ">",
            Self::Unknown(symbol) => symbol,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum UiValue {
    Atom(String),
    String(String),
    Bool(bool),
    Integer(i64),
    /// 保留小数的原始写法，避免提前变成浮点。
    Decimal(String),
    Object(Vec<UiField>),
    Array(Vec<UiValue>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct UiField {
    pub key: String,
    pub operator: UiOperator,
    pub value: UiValue,
}

/// 坐标和尺寸里的标量。`@` 宏第一版保持 Atom，不做替换。
#[derive(Debug, Clone, PartialEq)]
pub enum UiScalar {
    Integer(i64),
    Decimal(String),
    Atom(String),
    String(String),
}

impl UiScalar {
    pub fn from_value(value: &UiValue) -> Option<Self> {
        match value {
            UiValue::Integer(value) => Some(Self::Integer(*value)),
            UiValue::Decimal(value) => Some(Self::Decimal(value.clone())),
            UiValue::Atom(value) => Some(Self::Atom(value.clone())),
            UiValue::String(value) => Some(Self::String(value.clone())),
            _ => None,
        }
    }

    pub fn to_text(&self) -> String {
        match self {
            Self::Integer(value) => value.to_string(),
            Self::Decimal(value) | Self::Atom(value) | Self::String(value) => value.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct UiVec2 {
    pub x: UiScalar,
    pub y: UiScalar,
    pub properties: Vec<UiField>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiOrientation {
    UpperLeft,
    Center,
    LowerLeft,
    UpperRight,
    LowerRight,
    CenterUp,
    CenterDown,
    CenterLeft,
    CenterRight,
    Unknown(String),
}

impl UiOrientation {
    /// 关键字比较前会转成小写，`UPPER_LEFT` 和 `upper_left` 是同一个方向。
    pub fn parse(text: &str) -> Self {
        match text.to_ascii_lowercase().as_str() {
            "upper_left" => Self::UpperLeft,
            "center" => Self::Center,
            "lower_left" => Self::LowerLeft,
            "upper_right" => Self::UpperRight,
            "lower_right" => Self::LowerRight,
            "center_up" => Self::CenterUp,
            "center_down" => Self::CenterDown,
            "center_left" => Self::CenterLeft,
            "center_right" => Self::CenterRight,
            _ => Self::Unknown(text.to_owned()),
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            Self::UpperLeft => "UPPER_LEFT",
            Self::Center => "CENTER",
            Self::LowerLeft => "LOWER_LEFT",
            Self::UpperRight => "UPPER_RIGHT",
            Self::LowerRight => "LOWER_RIGHT",
            Self::CenterUp => "CENTER_UP",
            Self::CenterDown => "CENTER_DOWN",
            Self::CenterLeft => "CENTER_LEFT",
            Self::CenterRight => "CENTER_RIGHT",
            Self::Unknown(text) => text,
        }
    }
}
