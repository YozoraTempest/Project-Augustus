// SPDX-License-Identifier: GPL-3.0-only

//! Declarative Lua only. Tables have stable indices so aliases share writes,
//! and even cyclic values never require recursive cloning or destruction.

use crate::{Error, content::ContentStack};
use augustus_core::Money;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

// Every parse step consumes a token. Cap generated text separately because
// repeated concatenation can grow exponentially in a handful of assignments.
const TOKEN_LIMIT: usize = 100_000;
const CONCAT_LIMIT: usize = 8 * 1024 * 1024;
const DEPTH: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Name(Arc<str>),
    Index(i64),
}

#[derive(Clone, Debug)]
enum Value {
    Nil,
    Bool(bool),
    Num(Number),
    Text(Arc<str>),
    Table(usize),
}

#[derive(Clone, Copy, Debug)]
enum Number {
    Exact(Money),
    Float(f64),
}

impl Number {
    fn parse(s: &str) -> Option<Self> {
        if s.starts_with("0x") || s.starts_with("0X") {
            let mut n = Self::Exact(Money::ZERO);
            for c in s[2..].chars() {
                n = n
                    .binary("*", Self::Exact(Money::from(16)))
                    .ok()?
                    .binary("+", Self::Exact(Money::from(c.to_digit(16)?)))
                    .ok()?;
            }
            return (s.len() > 2).then_some(n);
        }
        let n = if s.contains(['e', 'E']) {
            Money::from_scientific(s)
        } else {
            Money::from_str_exact(s)
        };
        n.ok()
            .map(Self::Exact)
            .or_else(|| Self::float(s.parse().ok()?))
    }

    fn float(v: f64) -> Option<Self> {
        v.is_finite().then_some(Self::Float(v))
    }

    fn real(self) -> f64 {
        match self {
            Self::Exact(n) => f64::try_from(n).expect("Decimal fits f64"),
            Self::Float(n) => n,
        }
    }

    fn money(self) -> Option<Money> {
        match self {
            Self::Exact(n) => Some(n),
            Self::Float(n) => Money::try_from(n).ok().filter(|v| !v.is_zero() || n == 0.),
        }
    }

    fn integer(self) -> Option<i64> {
        match self {
            Self::Exact(n) if n.is_integer() => i64::try_from(n).ok(),
            Self::Float(n) if n.fract() == 0. && n >= i64::MIN as f64 && n < -(i64::MIN as f64) => {
                Some(n as i64)
            }
            _ => None,
        }
    }

    fn power(mut base: Money, exp: i64) -> Option<Money> {
        let mut n = exp.unsigned_abs();
        let mut result = Money::ONE;
        while n > 0 {
            if n % 2 == 1 {
                result = result.checked_mul(base)?;
            }
            n /= 2;
            if n > 0 {
                base = base.checked_mul(base)?;
            }
        }
        if exp < 0 {
            Money::ONE.checked_div(result)
        } else {
            Some(result)
        }
    }

    fn binary(self, op: &str, rhs: Self) -> Result<Self, &'static str> {
        use Number::Exact;
        if matches!(op, "/" | "%") && rhs.real() == 0. {
            return Err("division or modulo by zero");
        }
        if op == "^" && rhs.real().abs() > 100_000. {
            return Err("exponent out of range");
        }
        if let (Exact(a), Exact(b)) = (self, rhs) {
            let result = match op {
                "+" => a.checked_add(b),
                "-" => a.checked_sub(b),
                "*" => a.checked_mul(b),
                "/" => a.checked_div(b),
                "%" => a.checked_rem(b).and_then(|r| {
                    if !r.is_zero() && r.is_sign_negative() != b.is_sign_negative() {
                        r.checked_add(b)
                    } else {
                        Some(r)
                    }
                }),
                "^" => rhs.integer().and_then(|n| Self::power(a, n)),
                "min" => Some(a.min(b)),
                "max" => Some(a.max(b)),
                _ => return Err("unknown operator"),
            };
            if let Some(n) = result
                && !(n.is_zero() && !a.is_zero() && !b.is_zero() && matches!(op, "*" | "/" | "^"))
            {
                return Ok(Exact(n));
            }
        }
        let (a, b) = (self.real(), rhs.real());
        Self::float(match op {
            "+" => a + b,
            "-" => a - b,
            "*" => a * b,
            "/" => a / b,
            "%" => a - b * (a / b).floor(),
            "^" => a.powf(b),
            "min" => a.min(b),
            "max" => a.max(b),
            _ => return Err("unknown operator"),
        })
        .ok_or("non-finite arithmetic result")
    }
}

// Store provenance alongside each field so replacing a whole section also
// replaces its origins and writing through a local alias keeps them current.
#[derive(Debug, Clone)]
struct Field {
    value: Value,
    file: usize,
}
type Table = BTreeMap<Key, Field>;

/// Typed EU4 settings. Missing and nil values return None, while a value
/// of the wrong type reports the source file and fully qualified key.
#[derive(Debug, Clone)]
pub struct Defines {
    tables: Vec<Table>,
    paths: Vec<PathBuf>,
}

impl Defines {
    /// Evaluate the winning base file, then the stack's sorted, deduplicated patches.
    pub fn load(stack: &ContentStack) -> Result<Self, Error> {
        let base = stack.read("common/defines.lua")?;
        let mut result = Self::parse_base_and_patches((&base.path, &base.bytes), &[])?;
        for path in stack.list_files("common/defines", "lua", false)? {
            let patch = stack.read(path)?;
            result.eval(&patch.path, &patch.bytes)?;
        }
        Ok(result)
    }

    /// Evaluate in caller-supplied order. Each file has its own local scope.
    pub fn parse_base_and_patches(
        base: (&Path, &[u8]),
        patches: &[(&Path, &[u8])],
    ) -> Result<Self, Error> {
        let mut result = Self {
            tables: vec![Table::new()],
            paths: vec![],
        };
        for &(path, bytes) in std::iter::once(&base).chain(patches) {
            result.eval(path, bytes)?;
        }
        Ok(result)
    }

    fn eval(&mut self, path: &Path, bytes: &[u8]) -> Result<(), Error> {
        let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
        let text = std::str::from_utf8(bytes)
            .map(std::borrow::Cow::Borrowed)
            .unwrap_or_else(|_| jomini::Windows1252Encoding::decode(bytes));
        let tokens = lex(path, &text)?;
        let file = self.paths.len();
        self.paths.push(path.into());
        let locals = self.tables.len();
        self.tables.push(Table::new());
        Parser {
            tokens: &tokens,
            db: self,
            file,
            locals,
            path,
            allocated: 0,
        }
        .run()?;
        self.tables[locals].clear();
        Ok(())
    }

    fn lookup(&self, section: &str, key: &str) -> Option<&Field> {
        let get = |id: usize, name: &str| self.tables[id].get(&Key::Name(name.into()));
        if let Some(Value::Table(root)) = get(0, "NDefines").map(|f| &f.value) {
            let Value::Table(id) = get(*root, section)?.value else {
                return None;
            };
            get(id, key)
        } else {
            get(0, key)
        }
    }

    /// Last writer of this field, or the base file for a missing key.
    pub fn source_path(&self, section: &str, key: &str) -> &Path {
        &self.paths[self.lookup(section, key).map_or(0, |f| f.file)]
    }

    fn error(&self, section: &str, key: &str, reason: &str) -> Error {
        Error::invalid(
            self.source_path(section, key),
            format!("{section}.{key}: {reason}"),
        )
    }

    fn typed<'a, T>(
        &'a self,
        section: &str,
        key: &str,
        expected: &str,
        convert: impl FnOnce(&'a Value) -> Option<T>,
    ) -> Result<Option<T>, Error> {
        match self.lookup(section, key).map(|f| &f.value) {
            None | Some(Value::Nil) => Ok(None),
            Some(v) => convert(v)
                .map(Some)
                .ok_or_else(|| self.error(section, key, expected)),
        }
    }

    pub fn money(&self, section: &str, key: &str) -> Result<Option<Money>, Error> {
        self.typed(section, key, "expected decimal", |v| v.num()?.money())
    }

    pub fn required_money(&self, section: &str, key: &str) -> Result<Money, Error> {
        self.money(section, key)?
            .ok_or_else(|| self.error(section, key, "missing value"))
    }

    pub fn f64(&self, section: &str, key: &str) -> Result<Option<f64>, Error> {
        self.typed(section, key, "expected number", |v| Some(v.num()?.real()))
    }

    pub fn f32(&self, section: &str, key: &str) -> Result<Option<f32>, Error> {
        self.typed(section, key, "expected finite f32", |v| {
            let n = v.num()?.real() as f32;
            n.is_finite().then_some(n)
        })
    }

    pub fn i64(&self, section: &str, key: &str) -> Result<Option<i64>, Error> {
        self.typed(section, key, "expected integer", |v| v.num()?.integer())
    }

    pub fn u32(&self, section: &str, key: &str) -> Result<Option<u32>, Error> {
        self.typed(section, key, "expected unsigned integer", |v| {
            u32::try_from(v.num()?.integer()?).ok()
        })
    }

    pub(crate) fn required_u32(&self, section: &str, key: &str) -> Result<u32, Error> {
        self.u32(section, key)?
            .ok_or_else(|| self.error(section, key, "missing value"))
    }

    pub fn bool(&self, section: &str, key: &str) -> Result<Option<bool>, Error> {
        self.typed(section, key, "expected boolean", |v| {
            if let Value::Bool(b) = v {
                Some(*b)
            } else {
                None
            }
        })
    }

    pub fn str(&self, section: &str, key: &str) -> Result<Option<&str>, Error> {
        self.typed(section, key, "expected string", |v| {
            if let Value::Text(t) = v {
                Some(t.as_ref())
            } else {
                None
            }
        })
    }
}

impl Value {
    fn num(&self) -> Option<Number> {
        if let Self::Num(n) = self {
            Some(*n)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy)]
struct Token<'a> {
    raw: &'a str,
    line: usize,
}

fn identifier(s: &str) -> bool {
    s.as_bytes()
        .first()
        .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_')
        && !matches!(
            s,
            "function"
                | "while"
                | "for"
                | "repeat"
                | "if"
                | "return"
                | "local"
                | "not"
                | "true"
                | "false"
                | "nil"
                | "end"
                | "do"
                | "then"
                | "until"
                | "break"
                | "else"
                | "elseif"
                | "and"
                | "or"
                | "in"
                | "goto"
        )
}

fn long_open(s: &str) -> Option<usize> {
    let rest = s.strip_prefix('[')?.trim_start_matches('=');
    rest.starts_with('[').then_some(s.len() - rest.len() + 1)
}

fn number_len(s: &str) -> usize {
    let rest = if s.starts_with("0x") || s.starts_with("0X") {
        s[2..].trim_start_matches(|c: char| c.is_ascii_hexdigit())
    } else {
        let digits = |c: char| c.is_ascii_digit();
        let mut rest = s.trim_start_matches(digits);
        if rest.starts_with('.') && !rest.starts_with("..") {
            rest = rest[1..].trim_start_matches(digits);
        }
        if rest.starts_with(['e', 'E']) {
            rest = &rest[1..];
            if rest.starts_with(['+', '-']) {
                rest = &rest[1..];
            }
            rest = rest.trim_start_matches(digits);
        }
        rest
    };
    s.len() - rest.len()
}

fn lex<'a>(path: &Path, mut s: &'a str) -> Result<Vec<Token<'a>>, Error> {
    let mut tokens = Vec::new();
    let mut line = 1;
    while !s.is_empty() {
        let error = |msg: &str| Error::invalid(path, format!("{line}: {msg}"));
        if tokens.len() >= TOKEN_LIMIT {
            return Err(error("Lua step limit exceeded"));
        }
        let comment = s.starts_with("--");
        if comment {
            s = &s[2..];
        }
        let whitespace = s.starts_with(char::is_whitespace);
        let len = if let Some(open) = long_open(s) {
            let close = format!("]{}]", &s[1..open - 1]);
            open + s[open..]
                .find(&close)
                .ok_or_else(|| error("unclosed long bracket"))?
                + open
        } else if comment {
            s.find(['\n', '\r']).unwrap_or(s.len())
        } else if whitespace {
            s.len() - s.trim_start().len()
        } else {
            let first = s.as_bytes()[0];
            match first {
                b'\'' | b'"' => {
                    let mut iter = s.bytes().enumerate().skip(1);
                    loop {
                        match iter.next() {
                            Some((i, c)) if c == first => break i + 1,
                            Some((_, b'\\')) => {
                                iter.next();
                            }
                            None | Some((_, b'\n' | b'\r')) => {
                                return Err(error("unclosed string"));
                            }
                            _ => {}
                        }
                    }
                }
                b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                    s.len()
                        - s.trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '_')
                            .len()
                }
                b'.' if s.starts_with("..") => 2,
                b'.' if !s.as_bytes().get(1).is_some_and(u8::is_ascii_digit) => 1,
                b'.' | b'0'..=b'9' => number_len(s),
                _ if b",;={}()[]+-*/%^".contains(&first) => 1,
                _ => return Err(error("unsupported Lua character")),
            }
        };
        let raw = &s[..len];
        if !comment && !whitespace {
            tokens.push(Token { raw, line });
        }
        line += raw.matches('\n').count();
        s = &s[len..];
    }
    tokens.push(Token { raw: "", line });
    Ok(tokens)
}

fn string(s: &str) -> Option<Arc<str>> {
    if let Some(n) = long_open(s) {
        let body = &s[n..s.len() - n];
        return Some(
            body.strip_prefix("\r\n")
                .or_else(|| body.strip_prefix('\n'))
                .unwrap_or(body)
                .into(),
        );
    }
    let mut chars = s[1..s.len() - 1].chars();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        out.push(if c == '\\' {
            match chars.next()? {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                q @ ('"' | '\'' | '\\') => q,
                _ => return None,
            }
        } else {
            c
        });
    }
    Some(out.into())
}

struct Parser<'a> {
    tokens: &'a [Token<'a>],
    db: &'a mut Defines,
    path: &'a Path,
    file: usize,
    locals: usize,
    allocated: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> &'a str {
        self.tokens[0].raw
    }

    fn take(&mut self) -> &'a str {
        let s = self.peek();
        if !s.is_empty() {
            self.tokens = &self.tokens[1..];
        }
        s
    }

    fn eat(&mut self, s: &str) -> bool {
        if self.peek() == s {
            self.take();
            true
        } else {
            false
        }
    }

    fn error(&self, msg: impl std::fmt::Display) -> Error {
        Error::invalid(
            self.path,
            format!("{}: {msg} near {:?}", self.tokens[0].line, self.peek()),
        )
    }

    fn expect(&mut self, s: &str) -> Result<(), Error> {
        if self.eat(s) {
            Ok(())
        } else {
            Err(self.error(format!("expected {s}")))
        }
    }

    fn name(&mut self) -> Result<Key, Error> {
        if !identifier(self.peek()) {
            return Err(self.error("expected identifier or unsupported Lua keyword"));
        }
        Ok(Key::Name(self.take().into()))
    }

    fn index(&mut self, depth: usize) -> Result<Key, Error> {
        let v = self.expr(depth + 1, 0)?;
        self.expect("]")?;
        match v {
            Value::Text(t) => Ok(Key::Name(t)),
            Value::Num(n) if let Some(i) = n.integer() => Ok(Key::Index(i)),
            _ => Err(self.error("expected string or integer index")),
        }
    }

    fn table(&mut self) -> usize {
        self.db.tables.push(Table::new());
        self.db.tables.len() - 1
    }

    fn set(&mut self, id: usize, key: Key, value: Value) {
        self.db.tables[id].insert(
            key,
            Field {
                value,
                file: self.file,
            },
        );
    }

    fn get(&self, id: usize, key: &Key) -> Value {
        self.db.tables[id]
            .get(key)
            .map_or(Value::Nil, |f| f.value.clone())
    }

    fn path(&mut self, depth: usize, write: bool) -> Result<(usize, Key), Error> {
        let mut key = self.name()?;
        let mut id = if self.db.tables[self.locals].contains_key(&key) {
            self.locals
        } else {
            0
        };
        let mut level = depth;
        while matches!(self.peek(), "." | "[") {
            level += 1;
            if level > DEPTH {
                return Err(self.error("path too deep"));
            }
            id = match self.get(id, &key) {
                Value::Table(t) => t,
                Value::Nil if write => {
                    let t = self.table();
                    self.set(id, key, Value::Table(t));
                    t
                }
                _ => return Err(self.error("cannot index non-table")),
            };
            key = if self.take() == "." {
                self.name()?
            } else {
                self.index(depth)?
            };
        }
        Ok((id, key))
    }

    fn run(&mut self) -> Result<(), Error> {
        while !self.peek().is_empty() {
            if self.eat(";") {
                continue;
            }
            let (id, key) = if self.eat("local") {
                (self.locals, self.name()?)
            } else {
                self.path(0, true)?
            };
            self.expect("=")?;
            let value = self.expr(0, 0)?;
            self.set(id, key, value);
        }
        Ok(())
    }

    fn constructor(&mut self, depth: usize) -> Result<Value, Error> {
        let id = self.table();
        let mut next = 0;
        while !self.eat("}") {
            let key = if self.eat("[") {
                let k = self.index(depth)?;
                self.expect("=")?;
                k
            } else if identifier(self.peek()) && self.tokens[1].raw == "=" {
                let k = self.name()?;
                self.take();
                k
            } else {
                next += 1;
                Key::Index(next)
            };
            let v = self.expr(depth + 1, 0)?;
            self.set(id, key, v);
            if !self.eat(",") && !self.eat(";") {
                self.expect("}")?;
                break;
            }
        }
        Ok(Value::Table(id))
    }

    fn math(&mut self, depth: usize) -> Result<Value, Error> {
        self.take();
        self.expect(".")?;
        let op = self.peek();
        if !matches!(op, "min" | "max" | "abs" | "floor" | "ceil") {
            return Err(self.error("unsupported math function"));
        }
        self.take();
        self.expect("(")?;
        let mut n = self
            .expr(depth + 1, 0)?
            .num()
            .ok_or_else(|| self.error("expected number"))?;
        if matches!(op, "min" | "max") {
            while self.eat(",") {
                let arg = self
                    .expr(depth + 1, 0)?
                    .num()
                    .ok_or_else(|| self.error("expected number"))?;
                n = n.binary(op, arg).map_err(|e| self.error(e))?;
            }
        } else {
            n = match n {
                Number::Exact(v) => Number::Exact(match op {
                    "abs" => v.abs(),
                    "floor" => v.floor(),
                    _ => v.ceil(),
                }),
                Number::Float(v) => Number::Float(match op {
                    "abs" => v.abs(),
                    "floor" => v.floor(),
                    _ => v.ceil(),
                }),
            };
        }
        self.expect(")")?;
        Ok(Value::Num(n))
    }

    fn atom(&mut self, depth: usize) -> Result<Value, Error> {
        let token = self.peek();
        if self.eat("(") {
            let v = self.expr(depth + 1, 0)?;
            self.expect(")")?;
            return Ok(v);
        }
        if self.eat("{") {
            return self.constructor(depth);
        }
        if self.eat("not") {
            return Ok(Value::Bool(matches!(
                self.expr(depth + 1, 4)?,
                Value::Nil | Value::Bool(false)
            )));
        }
        if self.eat("-") || self.eat("+") {
            let n = self
                .expr(depth + 1, 4)?
                .num()
                .ok_or_else(|| self.error("expected number"))?;
            return Ok(Value::Num(if token == "-" {
                match n {
                    Number::Exact(v) => Number::Exact(-v),
                    Number::Float(v) => Number::Float(-v),
                }
            } else {
                n
            }));
        }
        if token == "math"
            && self.tokens[1].raw == "."
            && self.tokens.get(3).is_some_and(|t| t.raw == "(")
        {
            return self.math(depth);
        }
        if identifier(token) {
            let (id, k) = self.path(depth, false)?;
            return Ok(self.get(id, &k));
        }
        let v = match token {
            "nil" => Value::Nil,
            "true" | "false" => Value::Bool(token == "true"),
            s if s.starts_with(['\'', '"']) || long_open(s).is_some() => {
                Value::Text(string(s).ok_or_else(|| self.error("invalid escape"))?)
            }
            s if s.starts_with(|c: char| c.is_ascii_digit() || c == '.') => {
                Value::Num(Number::parse(s).ok_or_else(|| self.error("invalid number"))?)
            }
            _ => return Err(self.error("unsupported expression")),
        };
        self.take();
        Ok(v)
    }

    // Lua binding powers: unary binds below exponentiation. Both ^ and ..
    // associate to the right, all other binary operators to the left.
    fn expr(&mut self, depth: usize, min: u8) -> Result<Value, Error> {
        if depth > DEPTH {
            return Err(self.error("Lua nesting limit exceeded"));
        }
        let mut left = self.atom(depth)?;
        loop {
            let op = self.peek();
            let (power, right) = match op {
                ".." => (1, 1),
                "+" | "-" => (2, 3),
                "*" | "/" | "%" => (3, 4),
                "^" => (5, 5),
                _ => break,
            };
            if power < min {
                break;
            }
            let line = self.tokens[0].line;
            self.take();
            let rhs = self.expr(depth + 1, right)?;
            left = match (left, rhs) {
                (Value::Text(a), Value::Text(b)) if op == ".." => {
                    self.allocated += a.len() + b.len();
                    if self.allocated > CONCAT_LIMIT {
                        return Err(self.error("string budget exceeded"));
                    }
                    Value::Text(format!("{a}{b}").into())
                }
                (Value::Num(a), Value::Num(b)) => Value::Num(
                    a.binary(op, b)
                        .map_err(|e| Error::invalid(self.path, format!("{line}: {e}")))?,
                ),
                _ => {
                    return Err(Error::invalid(
                        self.path,
                        format!("{line}: invalid operands for {op}"),
                    ));
                }
            };
        }
        Ok(left)
    }
}
