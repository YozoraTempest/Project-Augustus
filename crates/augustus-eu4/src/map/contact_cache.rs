// SPDX-License-Identifier: GPL-3.0-only

//! 只缓存像素共边；剧本、荒地投票与不可通行规则仍从当前内容产生。

use std::{
    collections::BTreeSet,
    fs,
    io::{self, Write},
    path::Path,
};
use tempfile::NamedTempFile;

type Contacts = BTreeSet<(u32, u32)>;
const FILE: &str = "province-contacts-v1.cache";

/// 省份锚点本来就要遍历每行连续的非零省份段。这些段与宽高完整描述编号图，空档即编号 0。
/// 同样大小、时间戳相同的模组替换也会按实际地块内容失效，无需再扫描位图。
pub(super) struct Signature(Vec<u8>);

impl Signature {
    pub(super) fn new(width: u32, height: u32) -> Self {
        let mut bytes = b"AUGCONTACT1".to_vec();
        bytes.extend(width.to_le_bytes());
        bytes.extend(height.to_le_bytes());
        Self(bytes)
    }

    pub(super) fn record(&mut self, id: u32, y: u32, start: u32, end: u32) {
        for v in [id, y, start, end] {
            self.0.extend_from_slice(&v.to_le_bytes());
        }
    }

    pub(super) fn contacts(&self, dir: &Path, calculate: impl FnOnce() -> Contacts) -> Contacts {
        let path = dir.join(FILE);
        if let Ok(bytes) = fs::read(&path)
            && let Some((size, body)) = bytes.split_first_chunk::<8>()
            && u64::from_le_bytes(*size) == self.0.len() as u64
            && let Some(json) = body.strip_prefix(self.0.as_slice())
            && let Ok(edges) = serde_json::from_slice(json)
        {
            return edges;
        }
        let edges = calculate();
        // 缓存目录只读或空间不足时，仍使用刚计算的真实接壤表。
        let _ = self.write(dir, &path, &edges);
        edges
    }

    fn write(&self, dir: &Path, path: &Path, edges: &Contacts) -> io::Result<()> {
        fs::create_dir_all(dir)?;
        let mut tmp = NamedTempFile::new_in(dir)?;
        tmp.write_all(&(self.0.len() as u64).to_le_bytes())?;
        tmp.write_all(&self.0)?;
        tmp.write_all(&serde_json::to_vec(edges)?)?;
        tmp.persist(path)?;
        Ok(())
    }
}
