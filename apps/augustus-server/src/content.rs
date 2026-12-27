// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    GameDate, SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope, SavedGame, World,
    lockstep::content_fingerprint,
};
use augustus_eu4::assets::{
    dlc::{AssembledRules, RulesPreset, RulesSelection, assemble_rules, playset_rules, rule_packs},
    mods::{ModCatalog, discover_mods, load_explicit_mod},
    playset::import_paradox_playset,
};
use augustus_net::{
    Result,
    lobby::{RoomRules, RoomSave, RoomSelection, Scenario, Source},
    v4::AuthorityRoom,
};
use clap::Args;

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
    /// 使用 --list-rules-dlc 列出的规范 ID，可重复指定
    #[arg(long, conflicts_with_all = ["rules_dlc_from_playset", "no_scripts"])]
    rules_dlc: Vec<String>,
    /// 显式采用活动集 DLC 开关，与只导入 Mod 的 --playset 独立
    #[arg(long, conflicts_with = "no_scripts")]
    rules_dlc_from_playset: bool,
    /// 仅加载本体文件，不挂载规则 DLC
    #[arg(long, conflicts_with_all=["rules_dlc","rules_dlc_from_playset"])]
    pure_files: bool,
    /// 列出本机可用规则 DLC 的规范 ID 和名称并退出
    #[arg(long)]
    pub list_rules_dlc: bool,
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
    rules: AssembledRules,
    catalog: ModCatalog,
}
pub struct Opening {
    pub world: World,
    pub scenario: Scenario,
    pub save: Option<SaveEnvelope>,
}

impl Content {
    pub(crate) fn game_dir(&self) -> &Path {
        &self.game_dir
    }

    pub fn list(&self, mut output: impl std::io::Write) -> Result<()> {
        for pack in rule_packs(&self.game_dir)?
            .into_iter()
            .filter(|pack| pack.installed)
        {
            writeln!(output, "{}  {}", pack.id, pack.name)?;
        }
        Ok(())
    }
    pub fn mount(self) -> Result<Assets> {
        let game = &self.game_dir;
        let profile = self.user_dir.as_deref();
        let mut catalog = discover_mods(game, profile);
        let mut mods = self.mods.clone();
        if self.playset {
            let selected = import_paradox_playset(game, profile, &catalog);
            if !selected.error.is_empty() || !selected.missing_ids.is_empty() {
                return Err(format!(
                    "playset: {} missing {:?}",
                    selected.error, selected.missing_ids
                )
                .into());
            }
            mods = selected.enabled_mods;
        }
        for id in &mut mods {
            if Path::new(id).is_file() {
                let mut issues = vec![];
                let mut descriptor = load_explicit_mod(game, Path::new(id), &mut issues)?;
                if !issues.is_empty() {
                    return Err(format!("invalid mod: {issues:?}").into());
                }
                // A portable registry ID, even for a descriptor outside the game.
                *id = format!(
                    "mod/{}",
                    descriptor
                        .descriptor_path
                        .file_name()
                        .ok_or("invalid mod")?
                        .to_string_lossy()
                        .to_ascii_lowercase()
                );
                descriptor.id = id.clone();
                catalog.entries.retain(|entry| entry.id != *id);
                catalog.entries.push(descriptor);
            }
        }
        let mut dlcs = if self.rules_dlc_from_playset {
            playset_rules(game, profile)?
        } else if self.rules_dlc.is_empty()
            && !self.no_scripts
            && !self.pure_files
            && !self.playset
            && self.save.is_none()
        {
            RulesPreset::for_installation(game).selection().dlcs
        } else {
            self.rules_dlc.clone()
        };
        let mut scripts = !self.no_scripts;
        if let Some(path) = &self.save {
            let saved = save_selection(&fs::read(path)?)?;
            if let Some(rules) = saved.room_rules {
                rules.validate()?;
                if self.rules_dlc.is_empty() && !self.rules_dlc_from_playset && !self.pure_files {
                    dlcs = rules.dlcs;
                }
                if !self.no_scripts {
                    scripts = rules.scripts;
                }
                if mods.is_empty() && !self.playset {
                    mods = rules.mods;
                }
            }
        }
        let rules = assemble_rules(
            game,
            &catalog,
            RulesSelection {
                dlcs,
                mods,
                scripts,
            },
        )?;
        Ok(Assets {
            args: self,
            rules,
            catalog,
        })
    }
}

// Single-player saves have the same opening rules but no multiplayer header.
fn save_selection(bytes: &[u8]) -> Result<RoomSelection> {
    let mut selection: RoomSelection = serde_json::from_slice(bytes)?;
    if selection.room_rules.is_none() {
        #[derive(serde::Deserialize)]
        struct Header {
            #[serde(default)]
            rules_selection: RulesSelection,
        }
        let rules = serde_json::from_slice::<Header>(bytes)?.rules_selection;
        selection.room_rules = Some(RoomRules {
            dlcs: rules.dlcs,
            mods: selection.active_mods.clone(),
            scripts: rules.scripts,
        });
    }
    Ok(selection)
}

fn manifest(rules: &AssembledRules) -> RoomRules {
    RoomRules {
        dlcs: rules.selection.dlcs.clone(),
        mods: rules.selection.mods.clone(),
        scripts: rules.selection.scripts,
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
        let catalog = augustus_eu4::assets::load_bookmarks(&self.rules.stack)?;
        let selection = catalog.default_bookmark().map_or("1444.11.11", |b| &b.name);
        self.load(false, selection, ai)
    }
    pub fn load(&self, from_save: bool, selection: &str, ai: bool) -> Result<Opening> {
        self.load_rules(&self.rules, from_save, selection, ai)
    }
    pub fn requested(&self, scenario: &Scenario, ai: bool) -> Result<Opening> {
        let requested = scenario.rules()?;
        let allowed = &self.rules.selection;
        if requested.mods != allowed.mods
            || requested.scripts != allowed.scripts
            || !requested.dlcs.iter().all(|id| allowed.dlcs.contains(id))
        {
            return Err("rules_not_admitted".into());
        }
        let rules = assemble_rules(
            &self.args.game_dir,
            &self.catalog,
            RulesSelection {
                dlcs: requested.dlcs.clone(),
                mods: requested.mods.clone(),
                scripts: requested.scripts,
            },
        )?;
        requested.check(&manifest(&rules))?;
        let date = scenario.date.to_string();
        let selection = scenario
            .bookmark
            .as_deref()
            .filter(|b| !b.is_empty())
            .unwrap_or(&date);
        let mut opening =
            self.load_rules(&rules, scenario.source == Source::CleanSave, selection, ai)?;
        opening.scenario.scenario_rev = scenario.scenario_rev;
        Ok(opening)
    }
    fn load_rules(
        &self,
        rules: &AssembledRules,
        from_save: bool,
        selection: &str,
        ai: bool,
    ) -> Result<Opening> {
        let effective = manifest(rules);
        let mut saved_bookmark = None;
        // Never take a filesystem path or a list of playable countries from a peer.
        let save = if from_save {
            let path = self.args.save.as_ref().ok_or("no server save configured")?;
            // SaveCodec::decode_json migrates old versions, which multiplayer disallows.
            let bytes = fs::read(path)?;
            // Deserialize integer-keyed province maps directly, without serde flatten.
            let e = augustus_core::SaveCodec::decode_current_json(&bytes)?;
            let selection = save_selection(&bytes)?;
            if e.schema_version != SAVE_SCHEMA_VERSION
                || e.debug_tainted
                || e.module_id != "eu4"
                || selection.rules()? != effective
            {
                return Err(
                    "incompatible_save: expected clean current-schema EU4 save with matching rules"
                        .into(),
                );
            }
            saved_bookmark =
                (!selection.opening_bookmark.is_empty()).then_some(selection.opening_bookmark);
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
        let opening = rules.opening(date, bookmark, None)?;
        let world = opening.state();
        let mut scenario = Scenario {
            source: if from_save {
                Source::CleanSave
            } else {
                Source::History
            },
            date: opening.start_date(),
            bookmark: bookmark
                .and_then(|query| opening.bookmark_catalog().resolve_date(query))
                .map(|b| b.name.clone())
                .or(saved_bookmark),
            ai,
            content_hint: String::new(),
            scenario_rev: 1,
            content: content_fingerprint(world)?,
            countries: world
                .country_tags()
                .filter(|t| world.is_playable_country(t))
                .cloned()
                .collect(),
        };
        scenario.set_rules(&effective)?;
        Ok(Opening {
            world: world.clone(),
            scenario,
            save,
        })
    }
    pub fn write(&self, room: &AuthorityRoom, path: &Path) -> Result<()> {
        let scenario = &room.lobby.state.scenario;
        let rules = scenario.rules()?;
        let file = RoomSave {
            selection: RoomSelection {
                active_mods: rules.mods.clone(),
                room_rules: Some(rules),
                opening_bookmark: scenario.bookmark.clone().unwrap_or_default(),
                manual_opening_date: scenario.bookmark.is_none(),
            },
            envelope: SaveEnvelope {
                rules_selection: room.world().rules_selection().clone(),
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

#[cfg(test)]
#[path = "../../../crates/augustus-net/tests/support/rules_world.rs"]
mod rules_world;

#[cfg(test)]
mod tests {
    use super::{rules_world::*, *};
    use augustus_net::{
        lobby::{Action, Lobby},
        v4::room::RoomOptions,
    };
    use clap::Parser;
    #[derive(Parser)]
    struct Args {
        #[command(flatten)]
        content: Content,
    }

    #[test]
    fn rules_listing_ignores_missing_archives_and_room_capacity() {
        let dir = installation();
        fs::remove_file(dir.path().join(SPECIAL)).unwrap();
        let args = Args::try_parse_from([
            "server",
            "--game-dir",
            dir.path().to_str().unwrap(),
            "--list-rules-dlc",
        ])
        .unwrap();
        let mut output = Vec::new();
        args.content.list(&mut output).unwrap();
        let output = String::from_utf8(output).unwrap();
        assert!(output.contains(COURT) && output.contains("Mandate of Heaven"));
        assert!(!output.contains(SPECIAL));
        let list = |capacity: &str| {
            let cli = crate::Cli::try_parse_from([
                "server",
                "serve",
                "--game-dir",
                dir.path().to_str().unwrap(),
                "--list-rules-dlc",
                "--max-humans",
                capacity,
            ])
            .unwrap();
            let crate::Mode::Serve(opts) = cli.command else {
                unreachable!()
            };
            crate::serve::run(*opts)
        };
        list("2").unwrap();
        list("0").unwrap();
    }

    #[test]
    fn rules_descriptor_matches_script_gate_after_path_normalization() {
        let dir = installation();
        fs::write(
            dir.path().join("dlc/a/court.dlc"),
            r#"name = "Expansion - Mandate of Heaven" archive = "./dlc//a/./court.zip""#,
        )
        .unwrap();
        let args = Args::try_parse_from([
            "server",
            "--game-dir",
            dir.path().to_str().unwrap(),
            "--rules-dlc",
            COURT,
        ])
        .unwrap();
        let opening = args.content.mount().unwrap().initial(false).unwrap();
        assert_eq!(opening.scenario.rules().unwrap().dlcs, [COURT]);
        assert_eq!(opening.world.celestial_emperor(), Some("ENG"));
    }

    #[test]
    fn dedicated_rules_cli_playset_save_and_missing_archives() {
        let dir = installation();
        let root = dir.path();
        let parse = |args: &[&str]| {
            Args::try_parse_from(
                ["server", "--game-dir", root.to_str().unwrap()]
                    .into_iter()
                    .chain(args.iter().copied()),
            )
        };
        let mount = |args: &[&str]| parse(args).unwrap().content.mount();
        assert!(parse(&["--rules-dlc", COURT, "--no-scripts"]).is_err());
        assert!(parse(&["--rules-dlc", COURT, "--rules-dlc-from-playset"]).is_err());
        assert!(mount(&[]).is_err());
        assert!(
            mount(&["--pure-files"])
                .unwrap()
                .rules
                .selection
                .dlcs
                .is_empty()
        );
        let base = mount(&["--playset"]).unwrap().initial(false).unwrap();
        assert!(base.scenario.rules().unwrap().dlcs.is_empty());
        assert!(base.world.celestial_emperor().is_none());
        let imported = mount(&["--rules-dlc-from-playset"])
            .unwrap()
            .initial(false)
            .unwrap();
        assert_eq!(imported.scenario.rules().unwrap().dlcs, [COURT, COUNCIL]);
        let disabled = mount(&["--no-scripts"]).unwrap().initial(false).unwrap();
        assert!(!disabled.scenario.rules().unwrap().scripts);
        fs::create_dir_all(root.join("mod/blank")).unwrap();
        fs::write(
            root.join("mod/clear.mod"),
            r#"name="Reset" path="mod/blank" replace_path="common/government_reforms""#,
        )
        .unwrap();
        let replaced = mount(&["--rules-dlc", COUNCIL, "--mods", "mod/clear.mod"])
            .unwrap()
            .initial(false)
            .unwrap();
        assert!(
            replaced
                .world
                .ordinary_parliament_status("FRA", replaced.scenario.date, None)
                .is_err()
        );
        assert_eq!(replaced.scenario.rules().unwrap().mods, ["mod/clear.mod"]);
        let assets = mount(&[
            "--rules-dlc",
            COUNCIL,
            "--rules-dlc",
            COURT,
            "--rules-dlc",
            COURT,
        ])
        .unwrap();
        let opening = assets.initial(false).unwrap();
        assert_eq!(
            opening.scenario.rules().unwrap(),
            imported.scenario.rules().unwrap()
        );
        let lobby = Lobby::new_dedicated(opening.scenario, Default::default(), "Dedicated".into());
        let mut room = AuthorityRoom::new(
            lobby,
            &opening.world,
            None,
            RoomOptions {
                password: Some("orchid".into()),
                ..Default::default()
            },
        )
        .unwrap();
        let mut client = join(&mut room, &imported.world);
        for action in [Action::SelectCountry("ENG".into()), Action::Ready(true)] {
            client.action(action).unwrap();
            poll(&mut room, &mut client, |p| p.room_changed);
        }
        room.start().unwrap();
        poll(&mut room, &mut client, |p| p.baselines == 1);
        assert_eq!(room.world().celestial_emperor(), Some("ENG"));
        assert!(
            room.world()
                .ordinary_parliament_status("FRA", room.simulation().clock().date(), None)
                .is_ok()
        );
        let save = root.join("match.json");
        assets.write(&room, &save).unwrap();
        let path = save.to_str().unwrap();
        let restored = mount(&["--save", path]).unwrap().initial(false).unwrap();
        assert_eq!(
            restored.scenario.rules().unwrap(),
            room.lobby.state.scenario.rules().unwrap()
        );
        assert!(
            mount(&["--save", path, "--rules-dlc", COURT])
                .unwrap()
                .initial(false)
                .is_err()
        );
        assert!(mount(&["--rules-dlc", "missing"]).is_err());
        fs::write(root.join(COURT), b"broken").unwrap();
        assert!(
            mount(&["--rules-dlc", COURT])
                .err()
                .unwrap()
                .to_string()
                .contains("damaged DLC")
        );
        fs::remove_file(root.join(COURT)).unwrap();
        assert!(
            mount(&["--save", path])
                .err()
                .unwrap()
                .to_string()
                .contains("missing DLC")
        );
        assert!(mount(&["--rules-dlc", COUNCIL]).is_ok());
    }
}
