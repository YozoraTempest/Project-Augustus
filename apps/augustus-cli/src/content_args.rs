// SPDX-License-Identifier: GPL-3.0-only

use augustus_eu4::{
    assets::mods::{ModCatalog, build_mod_layers, load_explicit_mod, resolve_selected_mods},
    content::{ContentLayer, ContentStack, LayerKind, MountSource, ZipLayer},
};
use clap::Args;
use serde::Deserialize;
use std::{
    error::Error,
    path::{Path, PathBuf},
};

#[derive(Args, Clone, Debug, Default)]
pub struct ContentArgs {
    /// 可重复指定 .mod 描述符，按传入顺序加载并满足依赖关系
    #[arg(long = "mod", value_name = "MOD_FILE")]
    pub mods: Vec<PathBuf>,
    /// JSON 列表，按启用顺序填写 id、kind（dlc 或 mod）、root、replace_paths
    #[arg(long, value_name = "JSON")]
    pub overlays: Option<PathBuf>,
}

#[derive(Deserialize)]
struct Overlay {
    id: String,
    kind: OverlayKind,
    root: PathBuf,
    #[serde(default)]
    replace_paths: Vec<PathBuf>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum OverlayKind {
    Dlc,
    Mod,
}

impl ContentArgs {
    pub fn build_stack(&self, game_dir: &Path) -> Result<ContentStack, Box<dyn Error>> {
        self.build_with_overlays(game_dir, self.overlays.iter())
    }

    pub fn build_with_overlays<'a>(
        &self,
        game_dir: &Path,
        manifests: impl IntoIterator<Item = &'a PathBuf>,
    ) -> Result<ContentStack, Box<dyn Error>> {
        let mut layers = ContentStack::single_base(game_dir).layers().to_vec();
        for path in manifests {
            let from = path.parent().unwrap_or(Path::new(""));
            for overlay in serde_json::from_slice::<Vec<Overlay>>(&std::fs::read(path)?)? {
                let root = from.join(overlay.root);
                let source = if root
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
                    && !root.is_dir()
                {
                    MountSource::Zip(std::sync::Arc::new(ZipLayer::open(root)?))
                } else {
                    MountSource::Directory(root)
                };
                layers.push(ContentLayer {
                    id: overlay.id,
                    kind: match overlay.kind {
                        OverlayKind::Dlc => LayerKind::Dlc,
                        OverlayKind::Mod => LayerKind::Mod,
                    },
                    source,
                    replace_paths: overlay.replace_paths,
                });
            }
        }

        let mut catalog = ModCatalog::default();
        let mut ids = Vec::new();
        let mut warnings = Vec::new();
        for path in &self.mods {
            let descriptor = load_explicit_mod(game_dir, path, &mut warnings)?;
            ids.push(descriptor.id.clone());
            catalog.entries.push(descriptor);
        }
        let resolved = resolve_selected_mods(&catalog, &ids, &mut warnings);
        layers.extend(build_mod_layers(&resolved, &mut warnings));
        for warning in warnings {
            eprintln!("warning: {warning:?}");
        }
        Ok(ContentStack::from_layers(layers))
    }
}
