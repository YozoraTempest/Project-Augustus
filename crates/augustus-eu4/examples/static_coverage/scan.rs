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
    pub subject_types: Vec<String>,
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
    let refs = benefit_sources(stack)?;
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
                subject_types: refs
                    .iter()
                    .filter(|(_, sides)| sides[0].contains(&name))
                    .map(|(ty, _)| ty.clone())
                    .collect(),
                overlord_types: refs
                    .iter()
                    .filter(|(_, sides)| sides[1].contains(&name))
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

// 独立保留声明的接收侧，即便运行时表丢失，仍能检出缺项。触发器只由 World 判定。
type ReferencesByType = std::collections::BTreeMap<String, [Vec<String>; 2]>;
fn benefit_sources(stack: &ContentStack) -> Result<ReferencesByType, Box<dyn Error + Send + Sync>> {
    use std::collections::BTreeMap;
    #[derive(Default)]
    struct References {
        parent: Option<String>,
        local: Vec<String>,
    }
    let mut defs = BTreeMap::<String, [References; 2]>::new();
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
                let name = name.read_str();
                if name == "copy_from" {
                    *refs = std::array::from_fn(|_| References {
                        parent: v.read_string().ok(),
                        local: vec![],
                    });
                    continue;
                }
                if !equal(op) || !matches!(name.as_ref(), "modifier_subject" | "modifier_overlord")
                {
                    continue;
                }
                let owner = name == "modifier_overlord";
                let side = &mut refs[usize::from(owner)];
                if v.read_str().is_ok_and(|s| s == "clear") {
                    *side = References::default();
                    continue;
                }
                let Ok(obj) = v.read_object() else { continue };
                let mut id = None;
                let mut trigger = false;
                let valid = obj.fields().all(|(key, op, val)| {
                    equal(op)
                        && match key.read_str().as_ref() {
                            "modifier" if id.is_none() => {
                                id = val.read_string().ok();
                                id.is_some()
                            }
                            "trigger" if !trigger => {
                                trigger = true;
                                val.read_object().is_ok()
                            }
                            "expiration_message_subject" | "expiration_message_overlord" => {
                                val.read_str().is_ok()
                            }
                            _ => false,
                        }
                });
                if valid
                    && let Some(id) = id
                    && !id.is_empty()
                    && (owner || id != "subject_nation")
                {
                    side.local.push(id);
                }
            }
        }
    }
    let mut result = BTreeMap::new();
    for (id, refs) in &defs {
        result.insert(
            id.clone(),
            std::array::from_fn(|i| {
                let mut names = vec![];
                let mut current = Some(&refs[i]);
                for _ in 0..defs.len() {
                    let Some(side) = current else { break };
                    names.extend(side.local.iter().cloned());
                    current = side
                        .parent
                        .as_ref()
                        .and_then(|p| defs.get(p))
                        .map(|parent| &parent[i]);
                }
                names
            }),
        );
    }
    Ok(result)
}
