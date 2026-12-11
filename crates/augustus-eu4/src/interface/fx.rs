// SPDX-License-Identifier: GPL-3.0-only

//! 读取 Clausewitz 效果声明，按需交给渲染后端翻译。

mod arrows;
mod discovery;
mod legacy;
mod masked_flag;

use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
};

use crate::{Error, content::ContentStack};

pub use arrows::{ArrowSpec, load_map_arrows};
pub use discovery::{FxBinding, FxPlugin, FxTarget, discover_effects};
pub use legacy::LegacyFxError;

#[derive(Debug, thiserror::Error)]
pub enum FxLoadError {
    #[error("无效的 FX 路径：{0}")]
    Invalid(String),
    #[error("缺少 FX 源：{0}")]
    Missing(PathBuf),
    #[error(transparent)]
    LegacyLua(#[from] LegacyFxError),
    #[error("FX 包含链循环或过深：{0}")]
    IncludeChain(PathBuf),
    #[error("FX 绑定 {path}：{reason}")]
    Binding { path: PathBuf, reason: String },
    #[error(transparent)]
    Content(#[from] Error),
}

pub struct FxUnit {
    pub path: PathBuf,
    /// 现代源文本，或用相同格式表示的旧声明与旧 FXH 内容。
    pub text: String,
}

pub struct FxSource {
    pub path: PathBuf,
    /// 依赖在前，主文件在末尾；同一依赖只载入一次。
    pub units: Vec<FxUnit>,
}

pub struct FxEffect<'a> {
    pub vertex: Option<&'a str>,
    pub pixel: Option<&'a str>,
    pub defines: Vec<&'a str>,
}

impl FxSource {
    /// 从内容层读取 FX 主文件及依赖。`.lua` 引用优先使用同名现代
    /// `.shader`；没有现代源时，将旧声明和它的包含文件转换为同一格式。
    pub fn load(stack: &ContentStack, reference: &str) -> Result<Self, FxLoadError> {
        let mut path = fx_path(reference, Path::new("gfx/FX"))?;
        let legacy = has_ext(&path, "lua").then(|| path.clone());
        if legacy.is_some() || path.extension().is_none() {
            path.set_extension("shader");
        }
        if !has_ext(&path, "shader") && !has_ext(&path, "fxh") {
            return Err(FxLoadError::Invalid(reference.into()));
        }
        let main = match read_unit(stack, &path) {
            Err(error @ FxLoadError::Missing(_)) => {
                let Some(legacy) = legacy else {
                    return Err(error);
                };
                let old = Path::new("gfx/OldFX").join(legacy.strip_prefix("gfx/FX").unwrap());
                match read_unit(stack, &legacy) {
                    Err(FxLoadError::Missing(_)) => match read_unit(stack, &old) {
                        Err(FxLoadError::Missing(_)) => return Err(error),
                        result => result?,
                    },
                    result => result?,
                }
            }
            result => result?,
        };
        Self::with_dependencies(stack, normalize_main(main)?)
    }

    fn with_dependencies(stack: &ContentStack, main: FxUnit) -> Result<Self, FxLoadError> {
        let mut units = Vec::new();
        let path = main.path.clone();
        add_unit(
            stack,
            main,
            has_ext(&path, "lua"),
            &mut Vec::new(),
            &mut units,
        )?;
        Ok(Self { path, units })
    }

    /// 返回主文件定义的效果入口名，顺序与源声明一致。
    pub fn effect_names(&self) -> Vec<&str> {
        let Some(main) = self.units.last() else {
            return Vec::new();
        };
        let tokens = lex(&main.text);
        top(&tokens)
            .filter_map(|part| match part {
                [
                    Token::Atom("Effect"),
                    Token::Atom(name),
                    Token::Atom("{"),
                    ..,
                ] => Some(*name),
                _ => None,
            })
            .collect()
    }

    /// 按声明入口查找着色器代码和定义；未声明该入口时返回空。
    pub fn effect(&self, name: &str) -> Option<FxEffect<'_>> {
        let tokens = lex(&self.units.last()?.text);
        let (_, body) = block(named_entry(&tokens, "Effect", name)?)?;
        let program = |stage| {
            let binding = top(body).find_map(|part| match part {
                [Token::Atom(key), Token::Atom("="), Token::Quoted(value), ..] if *key == stage => {
                    Some(*value)
                }
                _ => None,
            })?;
            self.units.iter().rev().find_map(|unit| {
                let tokens = lex(&unit.text);
                sections(&tokens, stage).find_map(|stage_body| {
                    match named_entry(stage_body, "MainCode", binding)? {
                        [Token::Code(code), ..] => Some(*code),
                        _ => None,
                    }
                })
            })
        };
        Some(FxEffect {
            vertex: program("VertexShader"),
            pixel: program("PixelShader"),
            defines: sections(body, "Defines")
                .flatten()
                .filter_map(Token::quoted)
                .collect(),
        })
    }

    /// 返回无入口名的公共代码，包括依赖中的公共及着色阶段代码。
    pub fn shared_code(&self) -> impl Iterator<Item = &str> {
        self.units.iter().flat_map(|unit| {
            let tokens = lex(&unit.text);
            let mut code = Vec::new();
            collect_shared(&tokens, &mut code);
            for stage in ["VertexShader", "PixelShader"] {
                for body in sections(&tokens, stage) {
                    collect_shared(body, &mut code);
                }
            }
            code
        })
    }
}

/// Clausewitz sampler declarations, in dependency then source order.
pub struct SamplerSpec<'a> {
    pub name: &'a str,
    pub mag_filter: Option<&'a str>,
    pub min_filter: Option<&'a str>,
    pub mip_filter: Option<&'a str>,
    pub address_u: Option<&'a str>,
    pub address_v: Option<&'a str>,
}

impl FxSource {
    pub fn samplers(&self, unit: usize) -> Vec<Result<SamplerSpec<'_>, &str>> {
        let Some(unit) = self.units.get(unit) else {
            return Vec::new();
        };
        let tokens = lex(&unit.text);
        let mut result = Vec::new();
        for stage in sections(&tokens, "PixelShader") {
            for declarations in sections(stage, "Samplers") {
                for entry in top(declarations) {
                    let [Token::Atom(name), Token::Atom("="), tail @ ..] = entry else {
                        continue;
                    };
                    if let Some((_, members)) = block(tail) {
                        let value = |field| {
                            top(members).find_map(|part| match part {
                                [Token::Atom(key), Token::Atom("="), Token::Quoted(value), ..]
                                    if *key == field =>
                                {
                                    Some(*value)
                                }
                                _ => None,
                            })
                        };
                        result.push(Ok(SamplerSpec {
                            name,
                            mag_filter: value("MagFilter"),
                            min_filter: value("MinFilter"),
                            mip_filter: value("MipFilter"),
                            address_u: value("AddressU"),
                            address_v: value("AddressV"),
                        }));
                    } else {
                        result.push(Err(*name));
                    }
                }
            }
        }
        result
    }

    pub fn render_state(&self, effect: &str, section: &str, field: &str) -> Option<&str> {
        let tokens = lex(&self.units.last()?.text);
        let (_, declarations) = block(named_entry(&tokens, "Effect", effect)?)?;
        let state = declaration_value(declarations, section)?;
        let (_, members) = block(named_entry(&tokens, section, state)?)?;
        declaration_value(members, field)
    }

    pub fn vertex_members(&self, name: &str) -> Option<String> {
        self.units.iter().rev().find_map(|unit| {
            let tokens = lex(&unit.text);
            let (_, body) = block(named_entry(&tokens, "VertexStruct", name)?)?;
            body.iter()
                .map(|part| match part {
                    Token::Atom(member) => Some(*member),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()
                .map(|parts| parts.join(" "))
        })
    }
}

fn declaration_value<'a>(body: &[Token<'a>], field: &str) -> Option<&'a str> {
    top(body).find_map(|part| match part {
        [
            Token::Atom(key),
            Token::Atom("="),
            Token::Atom(value) | Token::Quoted(value),
            ..,
        ] if *key == field => Some(*value),
        _ => None,
    })
}

fn has_ext(path: &Path, ext: &str) -> bool {
    path.extension()
        .is_some_and(|value| value.eq_ignore_ascii_case(ext))
}

fn fx_path(reference: &str, directory: &Path) -> Result<PathBuf, FxLoadError> {
    let normalized = reference.replace('\\', "/");
    let mut parts = normalized
        .split('/')
        .filter(|part| !part.is_empty())
        .peekable();
    let mut directory = directory.to_path_buf();
    if parts
        .peek()
        .is_some_and(|part| part.eq_ignore_ascii_case("gfx"))
    {
        parts.next();
        if !parts
            .next()
            .is_some_and(|part| part.eq_ignore_ascii_case("fx"))
        {
            return Err(FxLoadError::Invalid(reference.into()));
        }
        directory = PathBuf::from("gfx/FX");
    }
    if normalized.starts_with('/') || parts.peek().is_none() {
        return Err(FxLoadError::Invalid(reference.into()));
    }
    for part in parts {
        if matches!(part, "." | "..")
            || !part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b" _-.".contains(&b))
        {
            return Err(FxLoadError::Invalid(reference.into()));
        }
        directory.push(part);
    }
    Ok(directory)
}

fn read_unit(stack: &ContentStack, path: &Path) -> Result<FxUnit, FxLoadError> {
    match stack.read(path) {
        Ok(file) => Ok(FxUnit {
            path: path.into(),
            text: String::from_utf8_lossy(&file.bytes).into_owned(),
        }),
        Err(Error::Read { source, .. }) if source.kind() == ErrorKind::NotFound => {
            Err(FxLoadError::Missing(path.into()))
        }
        Err(error) => Err(error.into()),
    }
}

fn normalize_main(mut unit: FxUnit) -> Result<FxUnit, FxLoadError> {
    if has_ext(&unit.path, "lua") {
        unit.text = legacy::convert(&unit.path, &unit.text)?;
    }
    Ok(unit)
}

fn add_unit(
    stack: &ContentStack,
    unit: FxUnit,
    legacy_include: bool,
    chain: &mut Vec<PathBuf>,
    units: &mut Vec<FxUnit>,
) -> Result<(), FxLoadError> {
    if chain.len() >= 32 || chain.contains(&unit.path) {
        return Err(FxLoadError::IncludeChain(unit.path));
    }
    chain.push(unit.path.clone());
    let tokens = lex(&unit.text);
    for include in sections(&tokens, "Includes")
        .flatten()
        .filter_map(Token::quoted)
    {
        let mut path = fx_path(include, unit.path.parent().unwrap())?;
        if !has_ext(&path, "fxh") {
            return Err(FxLoadError::Invalid(include.into()));
        }
        if legacy_include
            && unit.path.starts_with("gfx/OldFX")
            && let Ok(relative) = path.strip_prefix("gfx/FX")
        {
            path = Path::new("gfx/OldFX").join(relative);
        }
        if !units.iter().any(|unit| unit.path == path) {
            let mut dependency = read_unit(stack, &path)?;
            if legacy_include {
                dependency.text = legacy::convert_include(&dependency.path, &dependency.text)?;
            }
            add_unit(stack, dependency, legacy_include, chain, units)?;
        }
    }
    chain.pop();
    units.push(unit);
    Ok(())
}

#[derive(Clone, Copy)]
enum Token<'a> {
    Atom(&'a str),
    Quoted(&'a str),
    Code(&'a str),
}

impl<'a> Token<'a> {
    fn quoted(&self) -> Option<&'a str> {
        match self {
            Self::Quoted(text) => Some(text),
            _ => None,
        }
    }
}

fn collect_shared<'a>(tokens: &[Token<'a>], code: &mut Vec<&'a str>) {
    code.extend(top(tokens).filter_map(|part| match part {
        [Token::Atom("Code"), Token::Code(code), ..] => Some(*code),
        _ => None,
    }));
}

fn lex(mut rest: &str) -> Vec<Token<'_>> {
    rest = rest.trim_start_matches('\u{feff}');
    let mut out = Vec::new();
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            return out;
        }
        if rest.starts_with('#') || rest.starts_with("//") {
            rest = rest.split_once('\n').map_or("", |(_, tail)| tail);
        } else if let Some(comment) = rest.strip_prefix("/*") {
            rest = comment.split_once("*/").map_or("", |(_, tail)| tail);
        } else if let Some(code) = rest.strip_prefix("[[") {
            let (code, tail) = code.split_once("]]").unwrap_or((code, ""));
            out.push(Token::Code(code));
            rest = tail;
        } else if let Some(string) = rest.strip_prefix('"') {
            let (quoted, tail) = string.split_once('"').unwrap_or((string, ""));
            out.push(Token::Quoted(quoted));
            rest = tail;
        } else {
            let boundary = |c: char| c.is_whitespace() || "{}[]=,\"#".contains(c);
            let count = rest
                .find(boundary)
                .filter(|&index| index != 0)
                .unwrap_or_else(|| {
                    if rest.starts_with(boundary) {
                        rest.chars().next().unwrap().len_utf8()
                    } else {
                        rest.len()
                    }
                });
            let (word, tail) = rest.split_at(count);
            out.push(Token::Atom(word));
            rest = tail;
        }
    }
}

fn block<'t, 'a>(tokens: &'t [Token<'a>]) -> Option<(&'t [Token<'a>], &'t [Token<'a>])> {
    let [Token::Atom("{"), remaining @ ..] = tokens else {
        return None;
    };
    let mut depth = 1;
    for (index, token) in remaining.iter().enumerate() {
        match token {
            Token::Atom("{") => depth += 1,
            Token::Atom("}") => {
                depth -= 1;
                if depth == 0 {
                    return Some((&remaining[index + 1..], &remaining[..index]));
                }
            }
            _ => {}
        }
    }
    None
}

fn top<'t, 'a>(mut tokens: &'t [Token<'a>]) -> impl Iterator<Item = &'t [Token<'a>]> {
    std::iter::from_fn(move || {
        let (_, next) = tokens.split_first()?;
        let part = tokens;
        tokens = block(tokens).map_or(next, |(tail, _)| tail);
        Some(part)
    })
}

fn sections<'t, 'a>(
    tokens: &'t [Token<'a>],
    section: &'t str,
) -> impl Iterator<Item = &'t [Token<'a>]> {
    top(tokens).filter_map(move |part| match part {
        [Token::Atom(name), Token::Atom("="), tail @ ..] if *name == section => {
            Some(block(tail)?.1)
        }
        _ => None,
    })
}

fn named_entry<'t, 'a>(tokens: &'t [Token<'a>], kind: &str, name: &str) -> Option<&'t [Token<'a>]> {
    top(tokens).find_map(|part| match part {
        [Token::Atom(first), Token::Atom(second), tail @ ..]
            if *first == kind && *second == name =>
        {
            Some(tail)
        }
        _ => None,
    })
}
