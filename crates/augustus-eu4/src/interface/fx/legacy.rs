// SPDX-License-Identifier: GPL-3.0-only

//! 读取 gfx/shader_upgrade.lua 接收的静态声明，并生成现有 FX 读取器使用的格式。

use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    path::{Path, PathBuf},
};

#[derive(Debug, thiserror::Error)]
#[error("旧版 FX {path}:{line}：{reason}")]
pub struct LegacyFxError {
    pub path: PathBuf,
    pub line: usize,
    pub reason: &'static str,
}

type Parsed<T> = Result<T, &'static str>;
type Fields<'a> = BTreeMap<&'a str, Value>;

enum Value {
    String(String),
    Scalar(String),
}

impl Value {
    fn quoted(&self) -> Parsed<&str> {
        match self {
            Self::String(value) => Ok(value),
            Self::Scalar(_) => Err("着色阶段名称必须是字符串"),
        }
    }

    fn write(&self, out: &mut String) -> Parsed<()> {
        match self {
            Self::String(value) => quote(out, value),
            Self::Scalar(value) => {
                out.push_str(value);
                Ok(())
            }
        }
    }
}

/// 把旧 Lua 文件中的字面量声明转换为现代 FX 读取器使用的文本。
/// 输入为文件路径和全文，动态 Lua、坏格式与无法保留的声明返回带行号的错误。
pub(super) fn convert(path: &Path, source: &str) -> Result<String, LegacyFxError> {
    let mut parser = Lua {
        rest: source.trim_start_matches('\u{feff}'),
    };
    parser.convert().map_err(|reason| LegacyFxError {
        path: path.into(),
        line: 1 + source[..source.len() - parser.rest.len()]
            .matches('\n')
            .count(),
        reason,
    })
}

/// 把旧版裸 FXH 着色器文本转换为公共代码和常量缓冲区。
pub(super) fn convert_include(path: &Path, source: &str) -> Result<String, LegacyFxError> {
    let mut output = String::new();
    write_shared(&mut output, source).map_err(|reason| LegacyFxError {
        path: path.into(),
        line: 1,
        reason,
    })?;
    Ok(output)
}

struct Lua<'a> {
    rest: &'a str,
}

impl<'a> Lua<'a> {
    // shortcut: gfx/shader_upgrade.lua reads literal declarations and permits dofile
    // through Lua. Dynamic statements need a separate supported source form.
    fn convert(&mut self) -> Parsed<String> {
        let mut includes = Vec::new();
        let mut samplers = BTreeMap::new();
        let mut globals = BTreeMap::new();
        let mut programs = BTreeMap::new();
        let mut output = String::new();
        loop {
            self.space()?;
            if self.rest.is_empty() {
                break;
            }
            if self.take(';')? {
                continue;
            }
            let name = self.name()?;
            match name {
                "DeclareShared" | "DeclareVertex" => {
                    let parenthesized = self.take('(')?;
                    let source = self.string()?;
                    if parenthesized {
                        self.expect(')')?;
                    }
                    if name == "DeclareShared" {
                        write_shared(&mut output, &source)?;
                    } else {
                        let mut source = source.replace("struct", "VertexStruct");
                        source = source.replace("COLOR;", "PDX_COLOR;");
                        if source.contains("OUTPUT") {
                            source = source.replace("POSITION", "PDX_POSITION");
                        }
                        writeln!(output, "{source}").unwrap();
                    }
                }
                "DeclareShader" => {
                    self.expect('(')?;
                    let program = self.string()?;
                    if !identifier(&program) {
                        return Err("DeclareShader 的名称必须是着色器标识符");
                    }
                    self.expect(',')?;
                    programs.insert(program, self.string()?);
                    self.expect(')')?;
                }
                _ if self.take('=')? => match name {
                    "Includes" => includes = self.table(Self::string)?,
                    "Samplers" => {
                        samplers = self
                            .table(|lua| {
                                let name = lua.key()?;
                                Ok((name, lua.fields()?))
                            })?
                            .into_iter()
                            .collect();
                    }
                    "Defines" => {
                        // shader_upgrade.lua initializes Defines but does not emit it.
                        self.table(Self::string)?;
                    }
                    "AugustusEffect" => {
                        let mut fields = BTreeMap::new();
                        for (key, value) in self.table(|lua| Ok((lua.key()?, lua.value()?)))? {
                            if fields.insert(key, value).is_some() {
                                return Err("AugustusEffect 字段重复");
                            }
                        }
                        write_fields(&mut output, "AugustusEffect =", &fields)?;
                    }
                    _ => {
                        globals.insert(name, self.fields()?);
                    }
                },
                _ => return Err("只支持声明调用和字面量表赋值"),
            }
        }

        output.push_str("Includes = {\n");
        for include in includes {
            quote(&mut output, &include)?;
            output.push('\n');
        }
        output.push_str("}\n");

        let mut output_programs = [BTreeSet::new(), BTreeSet::new()];
        let mut effects = 0;
        for (name, mut fields) in globals {
            let kind = if fields.contains_key("VertexShader") {
                for (keys, selected) in ["VertexShader", "PixelShader"]
                    .into_iter()
                    .zip(&mut output_programs)
                {
                    if let Some(value) = fields.get(keys) {
                        selected.insert(value.quoted()?.to_owned());
                    }
                }
                if let Some(value) = fields.remove("DepthStencil") {
                    fields.insert("DepthStencilState", value);
                }
                fields.remove("ShaderModel");
                effects += 1;
                "Effect"
            } else if fields.contains_key("BlendEnable") || fields.contains_key("SourceBlend") {
                "BlendState"
            } else if fields.contains_key("FillMode") {
                "RasterizerState"
            } else if ["DepthEnable", "StencilEnable", "DepthWriteMask"]
                .iter()
                .any(|key| fields.contains_key(key))
            {
                "DepthStencilState"
            } else {
                return Err("全局表缺少效果或渲染状态的识别字段");
            };
            write_fields(&mut output, &format!("{kind} {name}"), &fields)?;
        }
        if effects == 0 {
            return Err("未声明带 VertexShader 字段的效果");
        }

        for code in programs.values_mut() {
            *code = extract_buffers(&mut output, code)?;
        }
        for (stage, selected) in ["VertexShader", "PixelShader"]
            .into_iter()
            .zip(output_programs)
        {
            writeln!(output, "{stage} = {{").unwrap();
            for name in selected {
                if let Some(code) = programs.get(&name) {
                    let code = if stage == "PixelShader" {
                        Cow::Owned(code.replace(" : COLOR", " : PDX_COLOR"))
                    } else {
                        Cow::Borrowed(code.as_str())
                    };
                    write_code(&mut output, &format!("MainCode {name}"), &code)?;
                }
            }
            output.push_str("}\n");
        }

        if !samplers.is_empty() {
            output.push_str("PixelShader = {\nSamplers = {\n");
            for (name, fields) in samplers {
                write_fields(&mut output, &format!("{name} ="), &fields)?;
            }
            output.push_str("}\n}\n");
        }
        Ok(output)
    }

    fn fields(&mut self) -> Parsed<Fields<'a>> {
        Ok(self
            .table(|lua| Ok((lua.key()?, lua.value()?)))?
            .into_iter()
            .collect())
    }

    fn key(&mut self) -> Parsed<&'a str> {
        let key = self.name()?;
        self.expect('=')?;
        Ok(key)
    }

    fn table<T>(&mut self, mut element: impl FnMut(&mut Self) -> Parsed<T>) -> Parsed<Vec<T>> {
        self.expect('{')?;
        let mut values = Vec::new();
        while !self.take('}')? {
            values.push(element(self)?);
            if !self.take(',')? && !self.take(';')? {
                self.expect('}')?;
                break;
            }
        }
        Ok(values)
    }

    fn value(&mut self) -> Parsed<Value> {
        self.space()?;
        if self.rest.starts_with(['"', '\'']) || long_open(self.rest).is_some() {
            return self.string().map(Value::String);
        }
        let end = self
            .rest
            .find(|ch: char| ch.is_whitespace() || ",;}".contains(ch))
            .unwrap_or(self.rest.len());
        let end = self.rest[..end].find("--").unwrap_or(end);
        let (word, rest) = self.rest.split_at(end);
        let value = match word {
            "true" => "yes",
            "false" => "no",
            _ if word.parse::<f64>().is_ok_and(f64::is_finite) => word,
            _ => return Err("表字段必须是字符串、有限数字或布尔字面量"),
        };
        self.rest = rest;
        Ok(Value::Scalar(value.into()))
    }

    fn name(&mut self) -> Parsed<&'a str> {
        self.space()?;
        let end = self
            .rest
            .find(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
            .unwrap_or(self.rest.len());
        let (name, rest) = self.rest.split_at(end);
        if !identifier(name) {
            return Err("需要 Lua 标识符");
        }
        self.rest = rest;
        Ok(name)
    }

    fn string(&mut self) -> Parsed<String> {
        self.space()?;
        if let Some(value) = self.long_string()? {
            return Ok(value
                .strip_prefix("\r\n")
                .or_else(|| value.strip_prefix(['\n', '\r']))
                .unwrap_or(value)
                .into());
        }
        let mut chars = self.rest.chars();
        let delimiter = chars
            .next()
            .filter(|ch| ['"', '\''].contains(ch))
            .ok_or("需要字符串字面量")?;
        let mut value = String::new();
        while let Some(ch) = chars.next() {
            match ch {
                ch if ch == delimiter => {
                    self.rest = chars.as_str();
                    return Ok(value);
                }
                '\r' | '\n' => break,
                '\\' => value.push(match chars.next() {
                    Some(ch @ ('\\' | '"' | '\'')) => ch,
                    Some('n') => '\n',
                    Some('r') => '\r',
                    Some('t') => '\t',
                    _ => return Err("不支持该 Lua 字符串转义"),
                }),
                _ => value.push(ch),
            }
        }
        Err("字符串没有闭合")
    }

    fn long_string(&mut self) -> Parsed<Option<&'a str>> {
        let Some(level) = long_open(self.rest) else {
            return Ok(None);
        };
        let end = format!("]{}]", "=".repeat(level));
        let (value, rest) = self.rest[level + 2..]
            .split_once(&end)
            .ok_or("Lua 长字符串或注释没有闭合")?;
        self.rest = rest;
        Ok(Some(value))
    }

    fn space(&mut self) -> Parsed<()> {
        loop {
            self.rest = self.rest.trim_start();
            let Some(comment) = self.rest.strip_prefix("--") else {
                return Ok(());
            };
            self.rest = comment;
            if self.long_string()?.is_none() {
                self.rest = self.rest.split_once('\n').map_or("", |(_, rest)| rest);
            }
        }
    }

    fn take(&mut self, ch: char) -> Parsed<bool> {
        self.space()?;
        if let Some(rest) = self.rest.strip_prefix(ch) {
            self.rest = rest;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn expect(&mut self, ch: char) -> Parsed<()> {
        if self.take(ch)? {
            return Ok(());
        }
        Err(match ch {
            '(' => "需要左圆括号",
            ')' => "需要右圆括号",
            '{' => "需要字面量表",
            '}' => "需要表结尾或字段分隔符",
            '=' => "需要赋值号",
            _ => "需要声明参数分隔符",
        })
    }
}

fn long_open(source: &str) -> Option<usize> {
    let rest = source.strip_prefix('[')?;
    let level = rest.bytes().take_while(|&byte| byte == b'=').count();
    rest[level..].starts_with('[').then_some(level)
}

fn identifier(value: &str) -> bool {
    value.starts_with(|ch: char| ch.is_ascii_alphabetic() || ch == '_')
        && value
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == b'_')
}

fn write_fields(out: &mut String, header: &str, fields: &Fields<'_>) -> Parsed<()> {
    writeln!(out, "{header} {{").unwrap();
    for (key, value) in fields {
        write!(out, "{key} = ").unwrap();
        value.write(out)?;
        out.push('\n');
    }
    out.push_str("}\n");
    Ok(())
}

fn quote(out: &mut String, value: &str) -> Parsed<()> {
    if value.contains(['"', '\n', '\r']) {
        return Err("此字符串无法写入现代 FX 声明");
    }
    write!(out, "\"{value}\"").unwrap();
    Ok(())
}

fn write_code(out: &mut String, header: &str, code: &str) -> Parsed<()> {
    if code.contains("]]") {
        return Err("着色器代码含有现代 FX 代码块结束符 ]]");
    }
    writeln!(out, "{header} [[\n{code}\n]]").unwrap();
    Ok(())
}

fn write_shared(out: &mut String, source: &str) -> Parsed<()> {
    let source = extract_buffers(out, source)?;
    if !source.trim().is_empty() {
        write_code(out, "Code", &source)?;
    }
    Ok(())
}

fn extract_buffers(out: &mut String, mut source: &str) -> Parsed<String> {
    let mut code = String::new();
    while let Some((before, tail)) = source.split_once("CONSTANT_BUFFER") {
        code.push_str(before);
        let (header, tail) = tail.split_once('{').ok_or("常量缓冲区缺少左花括号")?;
        let (buffer, tail) = tail.split_once('}').ok_or("常量缓冲区缺少右花括号")?;
        writeln!(out, "ConstantBuffer{header}{{{buffer}}}").unwrap();
        source = tail.strip_prefix(';').unwrap_or(tail);
    }
    code.push_str(source);
    Ok(code)
}
