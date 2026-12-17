// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    GameDate, SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope, SavedGame, World,
    lockstep::content_fingerprint,
};
use augustus_eu4::{
    assets::{
        mods::{build_mod_layers, discover_mods, load_explicit_mod, resolve_selected_mods},
        playset::import_paradox_playset,
    },
    content::ContentStack,
    world::OpeningWorld,
};
use augustus_net::{
    Result,
    lobby::{Scenario, Source},
    v4::AuthorityRoom,
};
use clap::Args;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Args)]
pub struct Content {
    #[arg(long)]
    game_dir: PathBuf,
    #[arg(long)]
    user_dir: Option<PathBuf>,
    /// 逗号分隔的模组 ID 或 .mod 描述符路径
    #[arg(
        long,
        visible_alias = "mod",
        value_delimiter = ',',
        conflicts_with = "playset"
    )]
    mods: Vec<String>,
    /// 导入 Paradox 启动器当前启用的模组
    #[arg(long)]
    playset: bool,
    #[arg(long)]
    no_scripts: bool,
    /// 开局日期或书签名
    #[arg(long, conflicts_with = "save")]
    bookmark: Option<String>,
    /// 仅接受干净的 当前版本 EU4 JSON 存档
    #[arg(long)]
    save: Option<PathBuf>,
}

pub struct Assets {
    args: Content,
    stack: ContentStack,
    active_mods: Vec<String>,
}
pub struct Opening {
    pub world: World,
    pub scenario: Scenario,
    pub save: Option<SaveEnvelope>,
}

#[derive(Serialize)]
struct File<'a> {
    #[serde(flatten)]
    envelope: SaveEnvelope,
    active_mods: &'a [String],
}

#[derive(Deserialize)]
struct Selection {
    #[serde(default)]
    active_mods: Vec<String>,
}

impl Content {
    pub(crate) fn game_dir(&self) -> &Path {
        &self.game_dir
    }

    pub fn mount(self) -> Result<Assets> {
        let game = &self.game_dir;
        let mut layers = ContentStack::single_base(game).layers().to_vec();
        let mut active_mods = vec![];
        if self.playset || !self.mods.is_empty() {
            let profile = self.user_dir.as_deref();
            let mut catalog = discover_mods(game, profile);
            let mut issues = vec![];
            let mut ids = self.mods.clone();
            if self.playset {
                let selected = import_paradox_playset(game, profile, &catalog);
                if !selected.error.is_empty() || !selected.missing_ids.is_empty() {
                    return Err(format!(
                        "playset: {} missing {:?}",
                        selected.error, selected.missing_ids
                    )
                    .into());
                }
                ids = selected.enabled_mods;
            }
            for id in &mut ids {
                if Path::new(id).is_file() {
                    let descriptor = load_explicit_mod(game, Path::new(id), &mut issues)?;
                    *id = descriptor.id.clone();
                    catalog.entries.push(descriptor);
                }
            }
            let resolved = resolve_selected_mods(&catalog, &ids, &mut issues);
            for layer in build_mod_layers(&resolved, &mut issues) {
                active_mods.push(layer.id.trim_start_matches("mod:").to_owned());
                layers.push(layer);
            }
            if !issues.is_empty() || active_mods.len() != ids.len() {
                return Err(format!("invalid mods: {issues:?}").into());
            }
        }
        Ok(Assets {
            args: self,
            stack: ContentStack::from_layers(layers),
            active_mods,
        })
    }
}

impl Assets {
    pub fn initial(&self, ai: bool) -> Result<Opening> {
        if let Some(selection) = &self.args.bookmark {
            return self.load(false, selection, ai);
        }
        if self.args.save.is_some() {
            return self.load(true, "", ai);
        }
        let catalog = augustus_eu4::assets::load_bookmarks(&self.stack)?;
        let selection = catalog.default_bookmark().map_or("1444.11.11", |b| &b.name);
        self.load(false, selection, ai)
    }
    pub fn load(&self, from_save: bool, selection: &str, ai: bool) -> Result<Opening> {
        // Never take a filesystem path or a list of playable countries from a peer.
        let save = if from_save {
            let path = self.args.save.as_ref().ok_or("no server save configured")?;
            // SaveCodec::decode_json migrates old versions, which multiplayer disallows.
            let bytes = fs::read(path)?;
            // Deserialize integer-keyed province maps directly, without serde flatten.
            let e: SaveEnvelope = serde_json::from_slice(&bytes)?;
            let selection: Selection = serde_json::from_slice(&bytes)?;
            if e.schema_version != SAVE_SCHEMA_VERSION
                || e.debug_tainted
                || e.module_id != "eu4"
                || selection.active_mods != self.active_mods
            {
                return Err("expected clean current-schema EU4 save with matching mods".into());
            }
            Some(e)
        } else {
            None
        };
        let requested = save
            .as_ref()
            .map_or_else(|| selection.to_owned(), |e| e.opening_date.to_string());
        let (date, bookmark) =
            if serde_json::from_value::<GameDate>(requested.as_str().into()).is_ok() {
                (Some(requested.as_str()), None)
            } else {
                (None, Some(requested.as_str()))
            };
        let (opening, _) = OpeningWorld::load_requested_with_scripts(
            &self.stack,
            date,
            bookmark,
            None,
            !self.args.no_scripts,
        )?;
        let world = opening.state();
        let scenario = Scenario {
            source: if from_save {
                Source::CleanSave
            } else {
                Source::History
            },
            date: opening.start_date(),
            bookmark: bookmark
                .and_then(|query| opening.bookmark_catalog().resolve_date(query))
                .map(|b| b.name.clone()),
            ai,
            content_hint: format!(
                "scripts={} mods={}",
                !self.args.no_scripts,
                self.active_mods.join(",")
            ),
            scenario_rev: 1,
            content: content_fingerprint(world)?,
            countries: world
                .country_tags()
                .filter(|t| world.is_playable_country(t))
                .cloned()
                .collect(),
        };
        Ok(Opening {
            world: world.clone(),
            scenario,
            save,
        })
    }
    pub fn write(&self, room: &AuthorityRoom, path: &Path) -> Result<()> {
        let file = File {
            active_mods: &self.active_mods,
            envelope: SaveEnvelope {
                schema_version: SAVE_SCHEMA_VERSION,
                module_id: "eu4".into(),
                content_root: self.args.game_dir.to_string_lossy().into_owned(),
                opening_date: room.lobby.state.scenario.date,
                debug_tainted: false,
                game: SavedGame::capture_observing(room.world(), room.simulation()),
            },
        };
        SaveCodec::write_encoded_atomic(path, &serde_json::to_vec(&file)?)?;
        Ok(())
    }
}
