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
    #[serde(skip)]
    pub overlord_types: Vec<String>,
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
    let refs = overlord_sources(stack)?;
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
            let name = block.read_str().into_owned();
            blocks.push(Block {
                overlord_types: refs
                    .iter()
                    .filter(|(_, names)| names.contains(&name))
                    .map(|(ty, _)| ty.clone())
                    .collect(),
                event_collision: events.contains(&name),
                layer,
                layer_id: file.layer_id.clone(),
                path: file.virtual_path.to_string_lossy().replace('\\', "/"),
                line: line(block.read_scalar().as_bytes()),
                ordinal: i + 1,
                name,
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

// 生产表只保留扁平值。另取引用名用于归因，实际数值仍查开局表。
// 按层、路径拼接同名类型，最后一次 copy_from 或 clear 之前的引用均失效。
fn overlord_sources(
    stack: &ContentStack,
) -> Result<std::collections::BTreeMap<String, Vec<String>>, Box<dyn Error + Send + Sync>> {
    use std::collections::BTreeMap;
    #[derive(Default)]
    struct References {
        parent: Option<String>,
        local: Vec<String>,
    }
    let mut defs = BTreeMap::<String, References>::new();
    let mut files = stack
        .list_files("common/subject_types", "txt", false)?
        .into_iter()
        .map(|p| stack.read(p))
        .collect::<Result<Vec<_>, _>>()?;
    files.sort_by_key(|f| stack.layers().iter().position(|l| l.id == f.layer_id));
    let equal =
        |op: Option<jomini::text::Operator>| op.is_none_or(|x| x == jomini::text::Operator::Equal);
    for file in files {
        let tape = TextTape::from_slice(&file.bytes)?;
        for (key, _, body) in ObjectReader::new(&tape, ScriptEncoding).fields() {
            let Ok(body) = body.read_object() else {
                continue;
            };
            let refs = defs.entry(key.read_str().into_owned()).or_default();
            for (name, op, v) in body.fields() {
                match name.read_str().as_ref() {
                    "copy_from" => {
                        *refs = References {
                            parent: v.read_string().ok(),
                            local: vec![],
                        }
                    }
                    "modifier_overlord" if v.read_str().is_ok_and(|s| s == "clear") => {
                        *refs = References::default()
                    }
                    "modifier_overlord" if equal(op) => {
                        let Ok(obj) = v.read_object() else { continue };
                        let mut fields = obj.fields();
                        if let Some((k, op, val)) = fields.next()
                            && k.read_str() == "modifier"
                            && equal(op)
                            && fields.next().is_none()
                            && let Ok(id) = val.read_string()
                        {
                            refs.local.push(id);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    let mut result = BTreeMap::new();
    for (id, refs) in &defs {
        let mut chain = vec![refs];
        let mut current = refs;
        while let Some(parent) = current.parent.as_ref().and_then(|p| defs.get(p)) {
            if chain.len() >= defs.len() {
                break;
            } // 循环由开局加载器诊断
            chain.push(parent);
            current = parent;
        }
        result.insert(
            id.clone(),
            chain
                .into_iter()
                .rev()
                .flat_map(|r| r.local.iter().cloned())
                .collect(),
        );
    }
    Ok(result)
}
