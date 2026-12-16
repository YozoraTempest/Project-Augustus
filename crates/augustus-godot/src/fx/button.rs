// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;

use super::Programs;

const BUTTON_STATES: &[&str] = &[
    "Up",
    "Over",
    "Down",
    "Disable",
    "GreyedUp",
    "GreyedOver",
    "GreyedDown",
];

const CANVAS_SHADER: &str = "shader_type canvas_item;
render_mode unshaded;
varying vec4 eu4_tint;
void vertex() { eu4_tint = COLOR; }
";

impl Programs<'_> {
    /// 返回能渲染的按钮状态和已声明但无法转译的状态名。
    pub fn button_programs(&self) -> (BTreeMap<&'static str, String>, Vec<&'static str>) {
        // The existing static and render-target buttons do not use state materials.
        if self.path.file_stem().is_some_and(|name| {
            [
                "static_button",
                "gui_rendertarget",
                "buttonstate_rendertarget",
            ]
            .iter()
            .any(|reserved| name.eq_ignore_ascii_case(reserved))
        }) {
            return (BTreeMap::new(), Vec::new());
        }
        let constants: BTreeMap<_, _> = self
            .shared_code()
            .flat_map(str::lines)
            .filter_map(|line| {
                let (name, expression) = line
                    .trim()
                    .strip_prefix("#define ")?
                    .trim()
                    .split_once(char::is_whitespace)?;
                let expression = expression.split("//").next()?.trim();
                if identifier(name) && !expression.is_empty() {
                    Some((name, expression))
                } else {
                    None
                }
            })
            .collect();
        let mut states = BTreeMap::new();
        let mut rejected = Vec::new();
        for &name in BUTTON_STATES {
            let Some(effect) = self.effect(name) else {
                continue;
            };
            let code = effect
                .vertex
                .and_then(|_| translate_pixel(effect.pixel?, &effect.defines, &constants));
            if let Some(code) = code {
                states.insert(
                    name,
                    format!("{CANVAS_SHADER}void fragment() {{\n{code}}}\n"),
                );
            } else {
                rejected.push(name);
            }
        }
        (states, rejected)
    }

    /// 返回按钮贴图的原版采样方式；没有声明时沿用画布设置。
    pub fn button_filter(&self) -> Option<&'static str> {
        (0..self.units.len()).rev().find_map(|index| {
            match self
                .samplers(index)
                .into_iter()
                .filter_map(Result::ok)
                .find(|item| item.name == "MapTexture")?
                .mag_filter?
            {
                "Point" => Some("point"),
                "Linear" => Some("linear"),
                _ => None,
            }
        })
    }
}

// shortcut: Only the default single-texture straight-line pixel stage is translated.
// Animated masks, separate text effects and other stages need their own host bindings.
fn translate_pixel(
    code: &str,
    defines: &[&str],
    constants: &BTreeMap<&str, &str>,
) -> Option<String> {
    let code = preprocess(code, defines)?;
    let (signature, body) = code.split_once('{')?;
    let (body, tail) = body.rsplit_once('}')?;
    if !tail.trim().is_empty() || body.contains(['{', '}']) {
        return None;
    }
    let (header, args) = signature.split_once('(')?;
    let (args, suffix) = args.split_once(')')?;
    let mut args = args.split_whitespace();
    if header.split_whitespace().collect::<Vec<_>>() != ["float4", "main"]
        || suffix.split_whitespace().collect::<Vec<_>>() != [":", "PDX_COLOR"]
        || args.next()? != "VS_OUTPUT"
    {
        return None;
    }
    let input = args.next()?;
    if !identifier(input) || args.next().is_some() {
        return None;
    }
    // The Godot control already selects the atlas frame; its UVs match the source sample.
    let mut values = BTreeMap::from([
        (format!("{input}.vTexCoord"), "UV".to_owned()),
        ("MapTexture".into(), "TEXTURE".into()),
        ("Color".into(), "eu4_tint".into()),
    ]);
    for (name, expression) in constants {
        if let Some(value) = translate_expression(expression, &[]) {
            values.insert((*name).into(), format!("({value})"));
        }
    }
    let mut output = String::new();
    let mut returned = false;
    for statement in body.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        if returned {
            return None;
        }
        let vars = values
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect::<Vec<_>>();
        if let Some(expression) = statement
            .strip_prefix("return")
            .filter(|s| s.starts_with(char::is_whitespace))
        {
            output.push_str(&format!(
                "\tCOLOR = {};\n",
                translate_expression(expression, &vars)?
            ));
            returned = true;
            continue;
        }
        let (left, right) = statement.split_once('=')?;
        let right = translate_expression(right, &vars)?;
        let left = left.trim();
        if let Some((ty, name)) = left.split_once(char::is_whitespace) {
            let name = name.trim();
            if let Some(ty) =
                value_type(ty).filter(|_| identifier(name) && !values.contains_key(name))
            {
                output.push_str(&format!("\t{ty} eu4_{name} = {right};\n"));
                values.insert(name.to_owned(), format!("eu4_{name}"));
                continue;
            }
        }
        let (target, operator) = match left.strip_suffix(['+', '-', '*', '/']) {
            Some(target) => (target.trim(), &left[left.len() - 1..]),
            None => (left, ""),
        };
        let variable = target.split('.').next()?;
        if !values.get(variable)?.starts_with("eu4_") || variable == "Color" {
            return None;
        }
        output.push_str(&format!(
            "\t{} {operator}= {right};\n",
            translate_expression(target, &vars)?
        ));
    }
    returned.then_some(output)
}

fn preprocess(code: &str, defines: &[&str]) -> Option<String> {
    let mut output = String::new();
    let mut active = vec![true];
    for line in code.lines() {
        let line = line.split("//").next()?.trim();
        if let Some(directive) = line.strip_prefix('#') {
            let mut directive = directive.split_whitespace();
            match directive.next()? {
                kind @ ("ifdef" | "ifndef") => {
                    let present = defines.contains(&directive.next()?);
                    active.push(*active.last()? && (present == (kind == "ifdef")));
                }
                "else" if active.len() > 1 => {
                    let previous = active.pop()?;
                    active.push(*active.last()? && !previous);
                }
                "endif" if active.len() > 1 => {
                    active.pop();
                }
                _ => return None,
            }
        } else if *active.last()? {
            output.push_str(line);
            output.push('\n');
        }
    }
    (active.len() == 1).then_some(output)
}

fn identifier(value: &str) -> bool {
    let mut bytes = value.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn value_type(name: &str) -> Option<&str> {
    match name {
        "float" => Some("float"),
        "float2" | "vec2" => Some("vec2"),
        "float3" | "vec3" => Some("vec3"),
        "float4" | "vec4" => Some("vec4"),
        _ => None,
    }
}

/// 将标量／向量算术表达式转换为 Godot shader 语法。变量表绑定源表达式到
/// 调用方提供的着色器输入；未知运算、变量或函数返回空。
pub fn translate_expression(source: &str, variables: &[(&str, &str)]) -> Option<String> {
    let mut parser = Expression {
        rest: source,
        variables,
        depth: 0,
    };
    let value = parser.sum()?;
    parser.rest.trim().is_empty().then_some(value)
}

struct Expression<'s, 'v> {
    rest: &'s str,
    variables: &'v [(&'v str, &'v str)],
    depth: u8,
}

impl<'s> Expression<'s, '_> {
    fn take(&mut self, tokens: &[char]) -> Option<char> {
        self.rest = self.rest.trim_start();
        let c = self.rest.chars().next()?;
        if !tokens.contains(&c) {
            return None;
        }
        self.rest = &self.rest[c.len_utf8()..];
        Some(c)
    }

    fn sum(&mut self) -> Option<String> {
        let mut value = self.product()?;
        while let Some(operator) = self.take(&['+', '-']) {
            value.push_str(&format!(" {operator} {}", self.product()?));
        }
        Some(value)
    }

    fn product(&mut self) -> Option<String> {
        let mut value = self.term()?;
        while let Some(operator) = self.take(&['*', '/']) {
            value.push_str(&format!(" {operator} {}", self.term()?));
        }
        Some(value)
    }

    fn term(&mut self) -> Option<String> {
        if self.depth >= 32 {
            return None;
        }
        self.depth += 1;
        let result = self.atom();
        self.depth -= 1;
        result
    }

    fn atom(&mut self) -> Option<String> {
        if let Some(operator) = self.take(&['+', '-']) {
            return Some(format!("{operator}({})", self.term()?));
        }
        let value = if self.take(&['(']).is_some() {
            let value = self.sum()?;
            self.take(&[')'])?;
            format!("({value})")
        } else if self
            .rest
            .starts_with(|c: char| c.is_ascii_digit() || c == '.')
        {
            self.number()?
        } else {
            let name = self.word()?;
            let mut value = if self.take(&['(']).is_some() {
                let (function, arity) = match name {
                    "float" => ("float", 1),
                    "float2" | "vec2" => ("vec2", 0),
                    "float3" | "vec3" => ("vec3", 0),
                    "float4" | "vec4" => ("vec4", 0),
                    "int" => ("int", 1),
                    "int2" | "ivec2" => ("ivec2", 0),
                    "int3" | "ivec3" => ("ivec3", 0),
                    "int4" | "ivec4" => ("ivec4", 0),
                    "frac" | "fract" => ("fract", 1),
                    "lerp" | "mix" => ("mix", 3),
                    "sin" | "cos" | "abs" | "sqrt" | "floor" | "ceil" | "normalize" => (name, 1),
                    "dot" | "min" | "max" | "pow" | "step" => (name, 2),
                    "mul" => ("mul", 2),
                    "clamp" | "smoothstep" => (name, 3),
                    "tex2D" => ("texture", 2),
                    "saturate" => ("clamp", 1),
                    _ => return None,
                };
                let mut args = vec![self.sum()?];
                while self.take(&[',']).is_some() {
                    args.push(self.sum()?);
                }
                self.take(&[')'])?;
                if arity != 0 && args.len() != arity {
                    return None;
                }
                if name == "saturate" {
                    args.extend(["0.0".into(), "1.0".into()]);
                }
                if function == "int" || function.starts_with("ivec") {
                    let converted = args
                        .iter()
                        .map(|argument| format!("int({argument})"))
                        .collect::<Vec<_>>();
                    format!("{function}({})", converted.join(", "))
                } else {
                    format!("{function}({})", args.join(", "))
                }
            } else if let Some(value) = self.binding(name) {
                value.to_owned()
            } else {
                self.take(&['.'])?;
                let field = self.word()?;
                self.binding(&format!("{name}.{field}"))?.to_owned()
            };
            while self.take(&['[']).is_some() {
                let index = self.sum()?;
                self.take(&[']'])?;
                value.push_str(&format!("[{index}]"));
            }
            if self.take(&['.']).is_some() {
                let swizzle = self.word()?;
                if swizzle.len() > 4
                    || ![b"rgba", b"xyzw"]
                        .iter()
                        .any(|axes| swizzle.bytes().all(|b| axes.contains(&b)))
                {
                    return None;
                }
                value.push_str(&format!(".{swizzle}"));
            }
            return Some(value);
        };
        if self.take(&['.']).is_some() {
            let swizzle = self.word()?;
            if swizzle.len() > 4
                || ![b"rgba", b"xyzw"]
                    .iter()
                    .any(|axes| swizzle.bytes().all(|b| axes.contains(&b)))
            {
                return None;
            }
            Some(format!("{value}.{swizzle}"))
        } else {
            Some(value)
        }
    }

    fn binding(&self, name: &str) -> Option<&str> {
        self.variables
            .iter()
            .find_map(|&(key, value)| (key == name).then_some(value))
    }

    fn word(&mut self) -> Option<&'s str> {
        let end = self
            .rest
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .unwrap_or(self.rest.len());
        let (word, tail) = self.rest.split_at(end);
        self.rest = tail;
        identifier(word).then_some(word)
    }

    fn number(&mut self) -> Option<String> {
        let mut end = 0;
        let mut previous = b' ';
        for byte in self.rest.bytes() {
            if !(byte.is_ascii_digit()
                || b".eE".contains(&byte)
                || (b"+-".contains(&byte) && b"eE".contains(&previous)))
            {
                break;
            }
            end += 1;
            previous = byte;
        }
        let number = &self.rest[..end];
        if !number.parse::<f32>().ok()?.is_finite() {
            return None;
        }
        self.rest = self.rest[end..]
            .strip_prefix(['f', 'F'])
            .unwrap_or(&self.rest[end..]);
        let pre = if number.starts_with('.') { "0" } else { "" };
        let post = if number.ends_with('.') {
            "0"
        } else if !number.contains(['.', 'e', 'E']) {
            ".0"
        } else {
            ""
        };
        Some(format!("{pre}{number}{post}"))
    }
}
