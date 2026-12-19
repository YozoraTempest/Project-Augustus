// SPDX-License-Identifier: GPL-3.0-only

//! Nested serde records use a tagged binary value stream. A frame-local
//! symbol table amortizes repeated keys (including internally tagged enums).
//! Using the serde value model keeps skip/default/alias semantics intact.
use super::*;
use serde_json::Value;
use std::collections::HashMap;

pub(super) struct Writer<'a> {
    pub bytes: Vec<u8>,
    pub(super) dict: &'a WireDictionary,
    symbols: HashMap<String, u16>,
    pub shared: Option<&'a mut PublicTickDelta>,
    pub dynamic_names: usize,
}
impl<'a> Writer<'a> {
    pub fn new(dict: &'a WireDictionary) -> Self {
        Self {
            bytes: vec![],
            dict,
            symbols: HashMap::new(),
            shared: None,
            dynamic_names: 0,
        }
    }
    pub fn short(&mut self, n: usize) -> Result<()> {
        self.bytes
            .extend(u16::try_from(n).map_err(|_| invalid())?.to_le_bytes());
        Ok(())
    }
    pub fn var(&mut self, mut n: u64) {
        while n >= 128 {
            self.bytes.push(n as u8 | 128);
            n >>= 7;
        }
        self.bytes.push(n as u8)
    }
    pub fn name(&mut self, s: &str) {
        if let Some(id) = self.dict.index.get(s) {
            self.bytes.extend(id.to_le_bytes());
            return;
        }
        self.dynamic_names += 1;
        if let Some(id) = self.symbols.get(s) {
            self.bytes.extend(id.to_le_bytes());
            return;
        }
        self.bytes.extend(u16::MAX.to_le_bytes());
        let id = self.dict.names.len() + self.symbols.len();
        if id < u16::MAX as usize {
            self.symbols.insert(s.to_owned(), id as u16);
        }
        self.var(s.len() as u64);
        self.bytes.extend(s.as_bytes());
    }
    pub fn field<T: serde::Serialize>(&mut self, v: &T) -> Result<()> {
        self.value(&serde_json::to_value(v)?)
    }
    fn value(&mut self, v: &Value) -> Result<()> {
        match v {
            Value::Null => self.bytes.push(0),
            Value::Bool(b) => self.bytes.push(1 + u8::from(*b)),
            Value::Number(n) => {
                if let Some(i) = n.as_u64() {
                    self.bytes.push(3);
                    self.var(i)
                } else {
                    self.bytes.push(4);
                    self.var(!n.as_i64().ok_or_else(invalid)? as u64)
                }
            }
            Value::String(s) => {
                self.bytes.push(5);
                self.name(s)
            }
            Value::Array(a) => {
                self.bytes.push(6);
                self.var(a.len() as u64);
                for v in a {
                    self.value(v)?
                }
            }
            Value::Object(m) => {
                self.bytes.push(7);
                self.var(m.len() as u64);
                for (k, v) in m {
                    self.name(k);
                    self.value(v)?
                }
            }
        }
        Ok(())
    }
}

pub(super) struct Reader<'a> {
    pub bytes: &'a [u8],
    pub(super) dict: &'a WireDictionary,
    symbols: Vec<&'a str>,
    remaining: usize,
}
impl<'a> Reader<'a> {
    pub fn new(dict: &'a WireDictionary, bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            dict,
            symbols: vec![],
            remaining: MAX_BASELINE,
        }
    }
    pub fn take(&mut self, len: usize) -> Result<&'a [u8]> {
        let (a, b) = self.bytes.split_at_checked(len).ok_or_else(invalid)?;
        self.bytes = b;
        Ok(a)
    }
    pub fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        Ok(self.take(N)?.try_into().unwrap())
    }
    pub fn byte(&mut self) -> Result<u8> {
        Ok(self.array::<1>()?[0])
    }
    pub fn short(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.array()?))
    }
    pub fn var(&mut self) -> Result<u64> {
        let mut n = 0;
        for i in (0..64).step_by(7) {
            let b = self.byte()?;
            if i == 63 && b > 1 {
                return Err(invalid());
            }
            n |= u64::from(b & 127) << i;
            if b < 128 {
                return Ok(n);
            }
        }
        Err(invalid())
    }
    pub fn count(&mut self) -> Result<usize> {
        let n = usize::try_from(self.var()?).map_err(|_| invalid())?;
        if n > self.bytes.len() {
            return Err(invalid());
        }
        Ok(n)
    }
    pub fn name(&mut self) -> Result<String> {
        self.read_name(true)
    }

    pub fn dictionary_name(&mut self) -> Result<String> {
        self.read_name(false)
    }

    fn read_name(&mut self, dynamic: bool) -> Result<String> {
        let id = self.short()? as usize;
        if !dynamic && id >= self.dict.names.len() {
            return Err(invalid());
        }
        let s = if id == u16::MAX as usize {
            let len = self.count()?;
            let s = std::str::from_utf8(self.take(len)?).map_err(|_| invalid())?;
            if self.dict.names.len() + self.symbols.len() < id {
                self.symbols.push(s)
            }
            s
        } else if id < self.dict.names.len() {
            &self.dict.names[id]
        } else {
            *self
                .symbols
                .get(id - self.dict.names.len())
                .ok_or_else(invalid)?
        };
        self.remaining = self.remaining.checked_sub(s.len()).ok_or_else(invalid)?;
        Ok(s.to_owned())
    }
    pub fn field<T: serde::de::DeserializeOwned>(&mut self) -> Result<T> {
        Ok(serde_json::from_value(self.value(0)?)?)
    }
    fn value(&mut self, depth: u8) -> Result<Value> {
        if depth > 48 {
            return Err(invalid());
        }
        self.remaining = self.remaining.checked_sub(32).ok_or_else(invalid)?;
        Ok(match self.byte()? {
            0 => Value::Null,
            1 => false.into(),
            2 => true.into(),
            3 => self.var()?.into(),
            4 => (!i64::try_from(self.var()?).map_err(|_| invalid())?).into(),
            5 => self.name()?.into(),
            6 => {
                let mut a = Vec::new();
                for _ in 0..self.count()? {
                    a.push(self.value(depth + 1)?)
                }
                Value::Array(a)
            }
            7 => {
                let mut m = serde_json::Map::new();
                for _ in 0..self.count()? {
                    let k = self.name()?;
                    m.insert(k, self.value(depth + 1)?);
                }
                Value::Object(m)
            }
            _ => return Err(invalid()),
        })
    }
}
