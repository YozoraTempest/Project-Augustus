// SPDX-License-Identifier: GPL-3.0-only

use augustus_eu4::content::ContentStack;
use jomini::{Encoding, TextTape, text::ObjectReader};
use serde::Serialize;
use std::{borrow::Cow, error::Error};

#[derive(Debug, Serialize)]
pub struct Field {
    pub line: usize,
    pub ordinal: usize,
    pub raw_key: String,
    pub raw: Option<String>,
    pub assignment: bool,
}

#[derive(Serialize)]
pub struct Block {
    #[serde(skip)]
    pub event_collision: bool,
    pub layer: usize,
    pub layer_id: String,
    pub path: String,
    pub line: usize,
    pub ordinal: usize,
    pub name: String,
    pub fields: Vec<Field>,
}

pub fn scan(stack: &ContentStack) -> Result<Vec<Block>, Box<dyn Error + Send + Sync>> {
    // 历史链接先查事件目录。即使最终目录里同名同值，也不能倒推来自静态文件。
    let mut events = std::collections::BTreeSet::new();
    for path in stack.list_files("common/event_modifiers", "txt", false)? {
        let file = stack.read(path)?;
        let tape = TextTape::from_slice(&file.bytes)?;
        for (key, _, _) in ObjectReader::new(&tape, ScriptEncoding).fields() {
            events.insert(key.read_str().into_owned());
        }
    }
    let mut blocks = Vec::new();
    for path in stack.list_files("common/static_modifiers", "txt", false)? {
        let file = stack.read(path)?;
        let layer = stack
            .layers()
            .iter()
            .position(|l| l.id == file.layer_id)
            .unwrap();
        let bytes = &file.bytes;
        let newlines: Vec<_> = bytes
            .iter()
            .enumerate()
            .filter_map(|(i, &b)| (b == b'\n').then_some(i))
            .collect();
        // Jomini 的标量直接借用原文件。按字节定位，避免注释、引号或多字节文本移动行号。
        let line = |s: &[u8]| {
            let offset = s.as_ptr() as usize - bytes.as_ptr() as usize;
            1 + newlines.partition_point(|&i| i < offset)
        };
        let tape =
            TextTape::from_slice(bytes).map_err(|e| format!("{}: {e}", file.path.display()))?;
        for (i, (block, _, body)) in ObjectReader::new(&tape, ScriptEncoding)
            .fields()
            .enumerate()
        {
            let Ok(body) = body.read_object() else {
                continue;
            };
            let fields = body
                .fields()
                .enumerate()
                .map(|(i, (key, op, value))| Field {
                    assignment: op.is_none_or(|op| op == jomini::text::Operator::Equal),
                    line: line(key.read_scalar().as_bytes()),
                    ordinal: i + 1,
                    raw_key: key.read_str().into_owned(),
                    raw: value.read_string().ok(),
                })
                .collect();
            blocks.push(Block {
                event_collision: events.contains(block.read_str().as_ref()),
                layer,
                layer_id: file.layer_id.clone(),
                path: file.virtual_path.to_string_lossy().replace('\\', "/"),
                line: line(block.read_scalar().as_bytes()),
                ordinal: i + 1,
                name: block.read_str().into_owned(),
                fields,
            });
        }
    }
    Ok(blocks)
}

// 与 EU4 的私有 Eu4Tape 逐标量解码规则一致。
#[derive(Clone, Copy)]
struct ScriptEncoding;
impl Encoding for ScriptEncoding {
    fn decode<'a>(&self, bytes: &'a [u8]) -> Cow<'a, str> {
        if std::str::from_utf8(bytes).is_ok() {
            jomini::Utf8Encoding::decode(bytes)
        } else {
            jomini::Windows1252Encoding::decode(bytes)
        }
    }
}
