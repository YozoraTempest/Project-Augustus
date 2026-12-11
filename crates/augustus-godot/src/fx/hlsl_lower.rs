// SPDX-License-Identifier: GPL-3.0-only

use std::ops::Range;

fn word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn spans(code: &str) -> Vec<Range<usize>> {
    let bytes = code.as_bytes();
    let mut spans = Vec::new();
    let mut end = 0;
    while end < bytes.len() {
        let start = end;
        match bytes[start] {
            b if b.is_ascii_whitespace() => end += 1,
            b'/' if bytes.get(start + 1) == Some(&b'/') => {
                end = code[start..].find('\n').map_or(bytes.len(), |n| start + n);
            }
            b'/' if bytes.get(start + 1) == Some(&b'*') => {
                end = code[start + 2..]
                    .find("*/")
                    .map_or(bytes.len(), |n| start + n + 4);
            }
            quote @ (b'"' | b'\'') => {
                end += 1;
                while let Some(&byte) = bytes.get(end) {
                    end += 1;
                    if byte == quote {
                        break;
                    }
                    if byte == b'\\' {
                        end = (end + 1).min(bytes.len());
                    }
                }
                spans.push(start..end);
            }
            b if b.is_ascii_digit()
                || (b == b'.' && bytes.get(start + 1).is_some_and(u8::is_ascii_digit)) =>
            {
                end += 1;
                while let Some(&byte) = bytes.get(end) {
                    if word(byte)
                        || byte == b'.'
                        || (matches!(byte, b'+' | b'-') && matches!(bytes[end - 1], b'e' | b'E'))
                    {
                        end += 1;
                    } else {
                        break;
                    }
                }
                spans.push(start..end);
            }
            b if word(b) => {
                end += 1;
                while bytes.get(end).is_some_and(|&b| word(b)) {
                    end += 1;
                }
                spans.push(start..end);
            }
            _ => {
                end += code[start..]
                    .chars()
                    .next()
                    .expect("nonempty token")
                    .len_utf8();
                spans.push(start..end);
            }
        }
    }
    spans
}

pub(super) fn replace_tokens(code: &str, pattern: &str, replacement: &str) -> String {
    let tokens = spans(code);
    let pattern = spans(pattern)
        .into_iter()
        .map(|span| &pattern[span])
        .collect::<Vec<_>>();
    let mut output = String::new();
    let mut cursor = 0;
    for window in tokens.windows(pattern.len()) {
        let start = window[0].start;
        if start >= cursor
            && window
                .iter()
                .map(|span| &code[span.clone()])
                .eq(pattern.iter().copied())
        {
            output.push_str(&code[cursor..start]);
            output.push_str(replacement);
            cursor = window.last().expect("nonempty pattern").end;
        }
    }
    output.push_str(&code[cursor..]);
    output
}

pub(super) fn without_comments(code: &str) -> Option<String> {
    let mut output = String::new();
    let mut cursor = 0;
    let push_gap = |gap: &str| {
        let mut rest = gap;
        let mut cleaned = String::new();
        while !rest.is_empty() {
            if let Some(comment) = rest.strip_prefix("//") {
                rest = comment.find('\n').map_or("", |end| &comment[end..]);
            } else if let Some(comment) = rest.strip_prefix("/*") {
                let end = comment.find("*/")?;
                cleaned.push(' ');
                cleaned.extend(comment[..end].chars().filter(|&ch| ch == '\n'));
                rest = &comment[end + 2..];
            } else {
                let ch = rest.chars().next()?;
                cleaned.push(ch);
                rest = &rest[ch.len_utf8()..];
            }
        }
        Some(cleaned)
    };
    for span in spans(code) {
        output.push_str(&push_gap(&code[cursor..span.start])?);
        output.push_str(&code[span.clone()]);
        cursor = span.end;
    }
    output.push_str(&push_gap(&code[cursor..])?);
    Some(output)
}

pub(super) fn lower_tokens(
    code: &str,
    decimal_suffix: bool,
    map: impl Fn(&str) -> Option<&'static str>,
) -> String {
    let mut output = String::new();
    let mut cursor = 0;
    for span in spans(code) {
        output.push_str(&code[cursor..span.start]);
        let token = &code[span.clone()];
        if let Some(mapped) = map(token).or(match token {
            "float2" => Some("vec2"),
            "float3" => Some("vec3"),
            "float4" => Some("vec4"),
            "tex2D" => Some("texture"),
            "lerp" => Some("mix"),
            _ => None,
        }) {
            output.push_str(mapped);
        } else if let Some(number) = token
            .strip_suffix('f')
            .filter(|bare| bare.parse::<f32>().is_ok())
        {
            output.push_str(number);
            if decimal_suffix && !number.contains(['.', 'e', 'E']) {
                output.push_str(".0");
            }
        } else {
            output.push_str(token);
        }
        cursor = span.end;
    }
    output.push_str(&code[cursor..]);
    output
}

pub(super) fn arity(args: &str) -> usize {
    let tokens = spans(args);
    if tokens.is_empty() {
        return 0;
    }
    let mut count = 1;
    let mut depth = 0;
    for span in tokens {
        match &args[span] {
            "(" | "[" => depth += 1,
            ")" | "]" => depth -= 1,
            "," if depth == 0 => count += 1,
            _ => {}
        }
    }
    count
}

pub(super) struct Function<'a> {
    pub declaration: &'a str,
    pub args: &'a str,
    pub body: &'a str,
}

fn close(
    tokens: &[Range<usize>],
    code: &str,
    open: usize,
    left: &str,
    right: &str,
) -> Option<usize> {
    let mut depth = 0;
    for (index, token) in tokens.iter().enumerate().skip(open) {
        let text = &code[token.clone()];
        if text == left {
            depth += 1;
        } else if text == right {
            depth -= 1;
            if depth == 0 {
                return Some(index);
            }
        }
    }
    None
}

pub(super) fn functions<'a>(code: &'a str, ty: &str, name: &str) -> Vec<Function<'a>> {
    let tokens = spans(code);
    let mut entries = Vec::new();
    let mut depth = 0;
    for (i, token) in tokens.iter().enumerate() {
        match &code[token.clone()] {
            "{" => depth += 1,
            "}" => depth -= 1,
            declared if depth == 0 && (ty.is_empty() || declared == ty) => {
                let Some([ident, open]) = tokens.get(i + 1..i + 3) else {
                    continue;
                };
                if &code[ident.clone()] != name || &code[open.clone()] != "(" {
                    continue;
                }
                let Some(end) = close(&tokens, code, i + 2, "(", ")") else {
                    continue;
                };
                let Some(body) = (end + 1..tokens.len())
                    .find(|&index| matches!(&code[tokens[index].clone()], "{" | ";" | "#" | "="))
                else {
                    continue;
                };
                if &code[tokens[body].clone()] != "{" {
                    continue;
                }
                let Some(stop) = close(&tokens, code, body, "{", "}") else {
                    continue;
                };
                entries.push(Function {
                    declaration: &code[token.start..tokens[stop].end],
                    args: &code[open.end..tokens[end].start],
                    body: &code[tokens[body].end..tokens[stop].start],
                });
            }
            _ => {}
        }
    }
    entries
}

pub(super) fn function_body<'a>(code: &'a str, signature: &str) -> Option<&'a str> {
    let (ty, name) = signature.trim_end_matches('(').split_once(' ')?;
    functions(code, ty, name).first().map(|entry| entry.body)
}

pub(super) fn assigned<'a>(body: &'a str, target: &str) -> Option<&'a str> {
    body.split(';').find_map(|statement| {
        let (left, right) = statement.split_once('=')?;
        left.split_whitespace()
            .eq(target.split_whitespace())
            .then_some(right)
    })
}

pub(super) fn returned(body: &str) -> Option<&str> {
    body.split(';')
        .find_map(|statement| statement.trim().strip_prefix("return "))
}
