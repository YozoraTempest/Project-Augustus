// SPDX-License-Identifier: GPL-3.0-only

use augustus_eu4::assets::{
    dlc::{AssembledRules, RulesPreset, RulesSelection, assemble_rules},
    mods::discover_mods,
};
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
    /// 新局难度 very_easy、easy、normal、hard 或 very_hard
    #[arg(long)]
    pub difficulty: Option<String>,
    /// 新局幸运国家 off、historical 或 random
    #[arg(long)]
    pub lucky_nations: Option<String>,
    /// 随机幸运国家独立种子
    #[arg(long)]
    pub luck_seed: Option<u64>,
    /// 新开局仅使用本体文件，不挂载规则 DLC
    #[arg(long)]
    pub pure_files: bool,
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
    pub fn campaign(&self) -> Result<augustus_core::campaign::CampaignOptions, &'static str> {
        augustus_core::campaign::CampaignOptions::parse(
            self.difficulty.as_deref().unwrap_or("normal"),
            self.lucky_nations.as_deref().unwrap_or("off"),
            self.luck_seed,
        )
    }
    pub fn rules(
        &self,
        game: &Path,
        no_scripts: bool,
        saved: Option<&RulesSelection>,
    ) -> Result<AssembledRules, Box<dyn Error>> {
        let mut selection = saved.cloned().unwrap_or_else(|| {
            if self.pure_files || no_scripts || self.overlays.is_some() {
                RulesSelection {
                    scripts: !no_scripts,
                    ..Default::default()
                }
            } else {
                RulesPreset::for_installation(game).selection()
            }
        });
        // An explicit overlay manifest supplies its own ordered DLC and mod stack.
        if self.overlays.is_some() {
            if !selection.dlcs.is_empty() || !selection.mods.is_empty() {
                return Err("explicit overlays conflict with saved rules".into());
            }
            return Ok(AssembledRules {
                stack: self.build_stack(game)?,
                selection,
                features: vec![],
            });
        }
        let mut catalog = discover_mods(game, None);
        for path in &self.mods {
            let mut warnings = vec![];
            let mut descriptor = load_explicit_mod(game, path, &mut warnings)?;
            if !warnings.is_empty() {
                return Err(format!("invalid mod: {warnings:?}").into());
            }
            let file = path
                .file_name()
                .ok_or("missing mod filename")?
                .to_string_lossy()
                .to_ascii_lowercase();
            descriptor.id = format!("mod/{file}");
            if saved.is_none() {
                selection.mods.push(descriptor.id.clone());
            }
            catalog.entries.retain(|m| m.id != descriptor.id);
            catalog.entries.push(descriptor);
        }
        Ok(assemble_rules(game, &catalog, selection)?)
    }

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
