// SPDX-License-Identifier: GPL-3.0-only

//! 读取本地化词条，并按 EU4 声明替换变量、格式化数值。

use std::{collections::BTreeMap, path::Path};

use augustus_core::Money;

use crate::{Error, content::ContentStack};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalisationCatalog {
    pub language: String,
    pub values: BTreeMap<String, String>,
    pub errors: Vec<String>,
}

impl LocalisationCatalog {
    pub fn english() -> Self {
        Self {
            language: "l_english".to_owned(),
            values: BTreeMap::new(),
            errors: Vec::new(),
        }
    }

    pub fn raw(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.raw(key)
    }

    /// 用键值对填充模板。键可写成 `VAL` 或 `$VAL$`，值应为原始文本或十进制数值。
    /// 结果保留 `§` 颜色标签，供富文本编译器按当前字体和资源着色。
    /// 已排版的值可通过完整占位符（如 `$VAL|Y2$`）传入；没有值的占位符保留原样。
    pub fn substitute(template: &str, fields: &[(&str, &str)]) -> String {
        Self::substitute_with(template, |name| {
            fields
                .iter()
                .find_map(|(key, value)| (key.trim_matches('$') == name).then_some(*value))
        })
    }

    /// 用查询函数解析模板中 `$` 变量；先查询完整变量名（含格式），再查询未修饰的名。
    /// 查询返回 `None` 时保留原文，返回值中的标记不再当成同一模板的变量查找。
    pub fn substitute_with<S: AsRef<str>>(
        template: &str,
        mut lookup: impl FnMut(&str) -> Option<S>,
    ) -> String {
        let mut output = String::with_capacity(template.len());
        let mut rest = template;
        while let Some(start) = rest.find(['$', '§']) {
            output.push_str(&rest[..start]);
            rest = &rest[start..];
            if let Some((outer, token, after)) = variable(rest) {
                if let Some((name, spec)) = token.split_once('|') {
                    if let Some(value) = lookup(token) {
                        outer.write(value.as_ref(), &mut output);
                    } else if let Some(value) = lookup(name) {
                        outer.with(spec).write(value.as_ref(), &mut output);
                    } else {
                        output.push_str(&rest[..rest.len() - after.len()]);
                    }
                } else if let Some(value) = lookup(token) {
                    outer.write(value.as_ref(), &mut output);
                } else {
                    output.push_str(&rest[..rest.len() - after.len()]);
                }
                rest = after;
            } else {
                let marker = rest.chars().next().unwrap();
                output.push(marker);
                rest = &rest[marker.len_utf8()..];
            }
        }
        output.push_str(rest);
        output
    }

    /// 将已解析的字段值应用到 `|` 后的格式，用于命名空间等非 `$` 占位符。
    pub fn format_value(value: &str, spec: &str) -> String {
        let mut output = String::with_capacity(value.len());
        ValueFormat::default().with(spec).write(value, &mut output);
        output
    }

    pub fn format_key(&self, key: &str) -> Option<String> {
        self.get(key).map(format_eu4_text)
    }

    pub fn formatted(&self, key: &str) -> Option<String> {
        self.format_key(key)
    }

    pub fn format_key_with(
        &self,
        key: &str,
        colors: &super::colors::InterfaceColors,
    ) -> Option<String> {
        self.get(key)
            .map(|text| format_eu4_text_with(text, |code| colors.resolve(&code.to_string())))
    }
}

#[derive(Default)]
struct ValueFormat {
    precision: Option<u32>,
    percent: Option<char>,
    si: bool,
    sign: bool,
    sign_color: Option<char>,
    color: Option<char>,
}

impl ValueFormat {
    fn with(mut self, spec: &str) -> Self {
        for code in spec.chars() {
            match code {
                '0'..='9' => self.precision = code.to_digit(10),
                '%' | '&' => self.percent = Some(code),
                '*' => self.si = true,
                '=' => self.sign = true,
                '+' | '-' => self.sign_color = Some(code),
                code if fallback_color(code).is_some() => self.color = Some(code),
                _ => {}
            }
        }
        self
    }

    fn changes_number(&self) -> bool {
        self.precision.is_some() || self.percent.is_some() || self.si || self.sign
    }

    fn write(&self, value: &str, output: &mut String) {
        use std::fmt::Write;

        if value.is_empty() || (value.starts_with('§') && value.ends_with("§!")) {
            output.push_str(value);
            return;
        }
        let number = (self.changes_number() || self.sign_color.is_some())
            .then(|| value.trim().parse::<Money>().ok())
            .flatten();
        let color = match (self.sign_color, number) {
            (Some(_), Some(number)) if number.is_zero() => Some('Y'),
            (Some(code), Some(number)) => Some(if (code == '+') == (number > Money::ZERO) {
                'G'
            } else {
                'R'
            }),
            _ => self.color,
        };
        if let Some(code) = color {
            output.push('§');
            output.push(code);
        }
        let scaled = number.filter(|_| self.changes_number()).and_then(|number| {
            if self.percent == Some('%') {
                number.checked_mul(Money::from(100))
            } else {
                Some(number)
            }
        });
        if let Some(mut number) = scaled {
            let mut suffix = "";
            if self.si {
                let thousand = Money::from(1000);
                for unit in ["K", "M", "G", "T", "P", "E", "Z", "Y"] {
                    if number.abs() < thousand {
                        break;
                    }
                    number /= thousand;
                    suffix = unit;
                }
            }
            if self.sign && number > Money::ZERO {
                output.push('+');
            }
            if let Some(precision) = self
                .precision
                .or((self.percent.is_some() || self.si).then_some(2))
            {
                number = number.round_dp(precision);
                number.rescale(precision);
            }
            let _ = write!(output, "{number}{suffix}");
            if self.percent.is_some() {
                output.push('%');
            }
        } else {
            output.push_str(value);
        }
        if color.is_some() {
            output.push_str("§!");
        }
    }
}

fn variable(input: &str) -> Option<(ValueFormat, &str, &str)> {
    let (outer, inner, span) = if let Some(inner) = input.strip_prefix('$') {
        (ValueFormat::default(), inner, false)
    } else {
        let (spec, inner) = input.strip_prefix('§')?.split_once('$')?;
        if !format_codes(spec) {
            return None;
        }
        let outer = ValueFormat::default().with(spec);
        if !(outer.changes_number() || outer.sign_color.is_some()) {
            return None;
        }
        (outer, inner, true)
    };
    let (token, after) = inner.split_once('$')?;
    let (name, spec) = token.split_once('|').unwrap_or((token, ""));
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        || !format_codes(spec)
    {
        return None;
    }
    Some((
        outer,
        token,
        if span {
            after.strip_prefix("§!")?
        } else {
            after
        },
    ))
}

fn format_codes(spec: &str) -> bool {
    spec.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"%&*=+-.".contains(&b))
}

pub fn format_eu4_text(text: &str) -> String {
    format_eu4_text_with(text, |_| None)
}

pub fn format_eu4_text_with(
    text: &str,
    named: impl Fn(char) -> Option<super::colors::Rgb>,
) -> String {
    let mut formatted = String::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    let mut open_colors = 0;
    while let Some(character) = characters.next() {
        if character != '§' {
            formatted.push(character);
            continue;
        }
        match characters.next() {
            Some('!') => {
                if open_colors > 0 {
                    formatted.push_str("[/color]");
                    open_colors -= 1;
                }
            }
            Some(code) => {
                let from_name = named(code).map(|color| color.hex());
                let color = from_name.or_else(|| fallback_color(code).map(|color| color.hex()));
                if let Some(color) = color {
                    formatted.push_str("[color=");
                    formatted.push_str(&color);
                    formatted.push(']');
                    open_colors += 1;
                }
            }
            None => formatted.push('§'),
        }
    }
    for _ in 0..open_colors {
        formatted.push_str("[/color]");
    }
    formatted
}

pub(super) fn fallback_color(code: char) -> Option<super::colors::Rgb> {
    let (r, g, b) = match code {
        'Y' | 'y' => (0xd4, 0xaf, 0x37),
        'R' => (0xc4, 0x45, 0x36),
        'G' => (0x6f, 0xbf, 0x73),
        'B' => (0x6a, 0xa8, 0xd6),
        'W' => (0xff, 0xff, 0xff),
        'g' => (0xa0, 0xa7, 0xb0),
        'b' => (0x1c, 0x1a, 0x17),
        'M' => (0x23, 0xce, 0xff),
        'T' => (0x00, 0xff, 0xef),
        'O' => (0xff, 0xa0, 0x00),
        'l' => (0x9a, 0xc1, 0x4b),
        'J' => (0x00, 0xa8, 0x6b),
        'P' => (0x70, 0x29, 0x63),
        'V' => (0xfa, 0xb6, 0xff),
        _ => return None,
    };
    Some(super::colors::Rgb { r, g, b })
}

pub fn from_content_stack(content: &ContentStack) -> Result<LocalisationCatalog, Error> {
    let mut catalog = LocalisationCatalog::english();
    for path in content.list_files("localisation", "yml", true)? {
        if !path.to_string_lossy().ends_with("_l_english.yml") {
            continue;
        }
        let file = content.read(&path)?;
        if let Err(error) = parse_localisation_bytes(&file.path, &file.bytes, &mut catalog) {
            catalog.errors.push(error.to_string());
        }
    }
    Ok(catalog)
}

pub fn parse_localisation_bytes(
    path: &Path,
    bytes: &[u8],
    catalog: &mut LocalisationCatalog,
) -> Result<(), Error> {
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    let text =
        std::str::from_utf8(bytes).map_err(|error| Error::invalid(path, error.to_string()))?;
    let mut active_language = false;
    for (line_number, line) in text.lines().enumerate() {
        let line = line.trim_start();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim();
        if key.starts_with("l_") && (rest.trim().is_empty() || rest.trim_start().starts_with('#')) {
            active_language = key == catalog.language;
            continue;
        }
        if !active_language || key.is_empty() {
            continue;
        }
        // EU4 把第一个引号到行尾注释前的最后一个引号当成本地化值，引号里还可以再写引号。
        match quoted_localisation_value(rest) {
            Some(value) => {
                catalog.values.insert(key.to_owned(), decode_escapes(value));
            }
            None => catalog.errors.push(
                Error::invalid(
                    path,
                    format!(
                        "line {}: {key}: expected a quoted localisation value",
                        line_number + 1
                    ),
                )
                .to_string(),
            ),
        }
    }
    Ok(())
}

fn quoted_localisation_value(text: &str) -> Option<&str> {
    let start = text.find('"')?;
    let body = &text[start + 1..];
    let mut characters = body.char_indices();
    while let Some((index, character)) = characters.next() {
        if character == '\\' {
            characters.next();
            continue;
        }
        if character != '"' {
            continue;
        }
        let after = body[index + 1..].trim_start();
        if after.is_empty() || after.starts_with('#') {
            return Some(&body[..index]);
        }
    }
    None
}

fn decode_escapes(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut characters = text.chars();
    while let Some(character) = characters.next() {
        if character != '\\' {
            result.push(character);
            continue;
        }
        match characters.next() {
            Some('"') => result.push('"'),
            Some('\\') => result.push('\\'),
            Some('n') => result.push('\n'),
            Some('r') => result.push('\r'),
            Some('t') => result.push('\t'),
            Some(other) => {
                result.push('\\');
                result.push(other);
            }
            None => result.push('\\'),
        }
    }
    result
}

#[cfg(test)]
#[path = "../../tests/unit/interface/localisation.rs"]
mod tests;
