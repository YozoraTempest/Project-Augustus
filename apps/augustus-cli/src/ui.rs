// SPDX-License-Identifier: GPL-3.0-only

//! 只读检查 EU4 界面。不把游戏文件写回仓库。

use std::path::PathBuf;

use augustus_eu4::interface::{
    GuiDocument, UiNode, apply_overlay_patches, lower_gui_document, ui_node_json,
};
use augustus_eu4::interface::{
    InterfaceSource, document_json, inspect_gfx, inspect_gui, inspect_window, window_json,
};
use clap::Subcommand;

#[derive(Subcommand)]
pub enum UiCommand {
    /// 读取一个 `.gui` 或 `.gfx`，输出窗口、精灵和未知项。
    Inspect {
        #[arg(long, value_name = "DIRECTORY")]
        game_dir: PathBuf,
        #[command(flatten)]
        content: augustus_cli::content_args::ContentArgs,
        #[arg(long, value_name = "FILE")]
        file: PathBuf,
        /// 输出 JSON，而不是缩进文本。
        #[arg(long)]
        json: bool,
    },
    /// 只输出指定名称的窗口。
    Window {
        #[arg(long, value_name = "DIRECTORY")]
        game_dir: PathBuf,
        #[command(flatten)]
        content: augustus_cli::content_args::ContentArgs,
        #[arg(long, value_name = "FILE")]
        file: PathBuf,
        #[arg(long)]
        name: String,
        #[arg(long)]
        json: bool,
    },
}

pub fn run(command: UiCommand) -> Result<(), Box<dyn std::error::Error>> {
    match command {
        UiCommand::Inspect {
            game_dir,
            content,
            file,
            json,
        } => inspect(
            InterfaceSource::from_stack(std::sync::Arc::new(content.build_stack(&game_dir)?)),
            file,
            json,
        ),
        UiCommand::Window {
            game_dir,
            content,
            file,
            name,
            json,
        } => window(
            InterfaceSource::from_stack(std::sync::Arc::new(content.build_stack(&game_dir)?)),
            file,
            &name,
            json,
        ),
    }
}

fn inspect(
    source: InterfaceSource,
    file: PathBuf,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    if is_gfx(&file) {
        let catalog = source.load_gfx(&file)?;
        if json {
            println!("{}", serde_json::to_string(&gfx_json(&catalog))?);
        } else {
            println!("{}", inspect_gfx(&catalog));
        }
        return Ok(());
    }
    let document = source.load_gui(&file)?;
    if inspect_overlays(&source, &document, &file, None, json)? {
        return Ok(());
    }
    let sprites = source.load_gfx_catalog()?;
    let localisation = source.load_localisation()?;
    if json {
        println!("{}", document_json(&document));
    } else {
        println!(
            "{}",
            inspect_gui(&document, Some(&sprites), Some(&localisation))
        );
    }
    Ok(())
}

fn window(
    source: InterfaceSource,
    file: PathBuf,
    name: &str,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let document = source.load_gui(&file)?;
    if inspect_overlays(&source, &document, &file, Some(name), json)? {
        return Ok(());
    }
    let localisation = source.load_localisation()?;
    if json {
        let Some(json) = window_json(&document, name) else {
            return Err(format!(
                "{}: window `{name}` was not found",
                document.source.path.display()
            )
            .into());
        };
        println!("{json}");
        return Ok(());
    }
    println!("{}", inspect_window(&document, name, Some(&localisation))?);
    Ok(())
}

fn inspect_overlays(
    source: &InterfaceSource,
    document: &GuiDocument,
    file: &std::path::Path,
    name: Option<&str>,
    json: bool,
) -> Result<bool, Box<dyn std::error::Error>> {
    fn find<'a>(nodes: &'a [UiNode], name: &str) -> Option<&'a UiNode> {
        nodes.iter().find_map(|node| {
            if node.name.as_deref() == Some(name) {
                Some(node)
            } else {
                find(&node.children, name)
            }
        })
    }
    fn print_tree(node: &UiNode, depth: usize) {
        println!(
            "{}{:?} {} visible={} sprite={:?} actions={:?} bindings={:?}",
            "  ".repeat(depth),
            node.kind,
            node.name.as_deref().unwrap_or_default(),
            node.layout.visible,
            node.style.sprite,
            node.actions,
            node.bindings
        );
        for child in &node.children {
            print_tree(child, depth + 1)
        }
    }
    let (patches, mut warnings) = source.overlay_patches();
    let layer = source.content_stack().resolve(file)?.layer_id;
    let mut ir = lower_gui_document(document, &file.to_string_lossy(), &layer);
    warnings.extend(apply_overlay_patches(&mut ir, &patches));
    for w in &warnings {
        eprintln!("overlay: {w}")
    }
    // Keep legacy reports (including localisation and sprite diagnostics) for unpatched documents.
    fn has_actions(node: &UiNode) -> bool {
        !node.actions.is_empty() || node.children.iter().any(has_actions)
    }
    if !patches.iter().any(|p| p.target_document == ir.id)
        && warnings.is_empty()
        && !ir.roots.iter().any(has_actions)
    {
        return Ok(false);
    }
    let roots = if let Some(name) = name {
        std::slice::from_ref(
            find(&ir.roots, name)
                .ok_or_else(|| format!("{}: window '{name}' was not found", ir.id))?,
        )
    } else {
        &ir.roots
    };
    if json {
        let mut out = if name.is_some() {
            ui_node_json(&roots[0])
        } else {
            serde_json::json!({"source":ir.id,"roots":roots.iter().map(ui_node_json).collect::<Vec<_>>()})
        };
        out["overlay_warnings"] = serde_json::json!(warnings);
        println!("{out}");
    } else {
        for node in roots {
            print_tree(node, 0)
        }
    }
    Ok(true)
}

fn is_gfx(path: &std::path::Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("gfx"))
}

fn gfx_json(catalog: &augustus_eu4::interface::GfxCatalog) -> serde_json::Value {
    serde_json::json!({
        "sprites": catalog.sprites.iter().map(|sprite| {
            serde_json::json!({
                "kind": sprite.kind,
                "name": sprite.name,
                "texture_file": sprite.texture_file,
                "frames": sprite.frames,
                "frame_duration": sprite.frame_duration,
            })
        }).collect::<Vec<_>>(),
        "errors": catalog.errors,
    })
}
