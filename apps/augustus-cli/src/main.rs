// SPDX-License-Identifier: GPL-3.0-only

use std::{path::PathBuf, process::ExitCode};

mod attached;
mod debug;
mod mcp;
mod screenshot;
mod scripts_audit;
mod ui;

use augustus_cli::{HeadlessRun, HeadlessStart, read_headless_save};
use augustus_eu4::map::ProvinceMap;
use clap::{CommandFactory, Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "augustus",
    version,
    about = "Project Augustus — 独立实现 EU4 游戏引擎"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(clap::Args)]
struct OpeningArgs {
    #[arg(long, conflicts_with = "bookmark", value_name = "YYYY.M.D")]
    start_date: Option<String>,
    #[arg(long, value_name = "ID_OR_NAME")]
    bookmark: Option<String>,
    #[arg(long, help = "跳过 EU4 脚本目录加载")]
    no_scripts: bool,
}

#[derive(Subcommand)]
enum Commands {
    /// 运行给 AI 调用的调试服务。标准输入输出是 MCP，不是给人敲的命令。
    Mcp {
        #[command(flatten)]
        content: augustus_cli::content_args::ContentArgs,
        #[arg(long, help = "为所有 MCP 会话启用调试命令")]
        enable_debug: bool,
    },
    #[command(about = "读取 EU4 省份地图")]
    Map {
        #[arg(long, value_name = "DIRECTORY", help = "EU4 游戏安装目录")]
        game_dir: PathBuf,
        #[command(flatten)]
        content: augustus_cli::content_args::ContentArgs,
        #[arg(long, num_args = 2, value_names = ["X", "Y"], help = "查询像素坐标；左上角为 (0, 0)，向右、向下递增")]
        at: Option<Vec<u32>>,
    },
    /// 统计开局脚本的支持程度、三值求值结果和未识别语句。
    ScriptsAudit(scripts_audit::Args),
    /// 观察各国自动决策及最终模拟域指纹。
    Observe {
        #[arg(long)]
        game_dir: PathBuf,
        #[command(flatten)]
        content: augustus_cli::content_args::ContentArgs,
        #[arg(long)]
        days: u32,
        #[arg(long, value_delimiter = ',')]
        countries: Vec<String>,
        #[command(flatten)]
        opening: OpeningArgs,
    },
    /// 离线推进 EU4 开局并检查存档续算的一致性。
    HeadlessSim {
        #[arg(long, value_name = "DIR", help = "EU4 游戏安装目录")]
        game_dir: PathBuf,
        #[command(flatten)]
        content: augustus_cli::content_args::ContentArgs,
        #[arg(long, value_name = "N", help = "按游戏历法推进的年数")]
        years: u32,
        #[arg(long, value_name = "TAG", help = "玩家国家标签，例如 FRA")]
        player: String,
        #[arg(long, value_name = "K", help = "在第 K 年周年存档并读档，0 表示开局")]
        save_at_year: u32,
        #[arg(
            long,
            value_name = "PATH",
            help = "从此存档继续模拟，玩家须与 --player 一致"
        )]
        load_save: Option<PathBuf>,
        #[command(flatten)]
        opening: OpeningArgs,
        #[arg(long, requires = "load_save", help = "允许读取带有调试污染标记的存档")]
        allow_debug_save: bool,
    },
    /// 检查 EU4 界面定义。
    Ui {
        #[command(subcommand)]
        command: ui::UiCommand,
    },
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    match cli.command {
        None => Cli::command().print_help()?,
        Some(Commands::Mcp {
            enable_debug,
            content,
        }) => mcp::serve(enable_debug, content)?,
        Some(Commands::Ui { command }) => ui::run(command)?,
        Some(Commands::ScriptsAudit(args)) => scripts_audit::run(args)?,
        Some(Commands::Observe {
            game_dir,
            content,
            days,
            countries,
            opening,
        }) => {
            let mut game = content
                .rules(&game_dir, opening.no_scripts, None)?
                .opening(
                    opening.start_date.as_deref(),
                    opening.bookmark.as_deref(),
                    None,
                )?;
            game.state_mut().configure_campaign(content.campaign()?)?;
            debug::observe_campaign(game, days, &countries)?;
        }
        Some(Commands::HeadlessSim {
            game_dir,
            content,
            years,
            player,
            save_at_year,
            load_save,
            opening,
            allow_debug_save,
        }) => {
            let source = load_save
                .as_deref()
                .map(|path| read_headless_save(path, allow_debug_save))
                .transpose()?;
            run_headless_sim(
                game_dir,
                content,
                years,
                &player,
                save_at_year,
                source,
                opening,
            )?;
        }
        Some(Commands::Map {
            game_dir,
            content,
            at,
        }) => {
            let map = ProvinceMap::load_from_stack(&content.build_stack(&game_dir)?)?;
            // 先完成可选的坐标查询，成功后统一输出，避免失败时留下部分摘要。
            let province = at
                .as_ref()
                .map(|point| map.province_at(point[0], point[1]))
                .transpose()?;
            let summary = map.summary();
            println!("Map size: {} x {}", summary.width, summary.height);
            println!("Defined provinces: {}", summary.defined_provinces);
            println!("Mapped provinces: {}", summary.mapped_provinces);
            println!("Unassigned pixels: {}", summary.unassigned_pixels);
            if let Some(province) = province {
                match province {
                    Some(id) => println!("Province: {id}"),
                    None => println!("Province: none"),
                }
            }
        }
    }
    Ok(())
}

fn run_headless_sim(
    game_dir: PathBuf,
    content: augustus_cli::content_args::ContentArgs,
    years: u32,
    player: &str,
    save_at_year: u32,
    source: Option<augustus_core::SaveEnvelope>,
    selection: OpeningArgs,
) -> Result<(), Box<dyn std::error::Error>> {
    if save_at_year >= years {
        return Err("--save-at-year 必须小于 --years".into());
    }
    let started = std::time::Instant::now();
    let date = selection.start_date.or_else(|| {
        source
            .as_ref()
            .filter(|_| selection.bookmark.is_none())
            .map(|save| save.opening_date.to_string())
    });
    let mut opening = content
        .rules(
            &game_dir,
            selection.no_scripts,
            source.as_ref().map(|s| &s.rules_selection),
        )?
        .opening(date.as_deref(), selection.bookmark.as_deref(), None)?;
    if source
        .as_ref()
        .is_some_and(|save| save.opening_date != opening.start_date())
    {
        return Err("指定开局日期与存档不符".into());
    }
    if source.is_none() {
        opening
            .state_mut()
            .configure_campaign(content.campaign()?)?;
        opening.state_mut().set_local_control(Some(player));
    } else if content.difficulty.is_some()
        || content.lucky_nations.is_some()
        || content.luck_seed.is_some()
    {
        return Err("读档时无法覆盖开局选项".into());
    }
    debug::report_scripts(&opening);
    let source = source
        .map(|save| HeadlessStart::restore(save, opening.state()))
        .transpose()?;
    let start_date = source
        .as_ref()
        .map_or_else(|| opening.start_date(), HeadlessStart::date);
    let days_to_year = |year: u32| -> Result<u32, Box<dyn std::error::Error>> {
        let date = year
            .checked_mul(12)
            .and_then(|months| start_date.checked_add_months(months))
            .ok_or("目标年份超出游戏历法范围")?;
        Ok(u32::try_from(start_date.days_until(date))?)
    };
    let directory = tempfile::tempdir()?;
    let report = HeadlessRun {
        start_date,
        player,
        content_root: &game_dir.to_string_lossy(),
        checkpoint_day: days_to_year(save_at_year)?,
        compare_on_days: &[days_to_year(years)?],
    }
    .verify_from(
        opening.state(),
        &directory.path().join("checkpoint.json"),
        source,
        |_, _, _| {},
    )?;
    println!(
        "{start_date} → {}（{} 游戏日），在 {} 存读档",
        report.final_date, report.days, report.checkpoint_date
    );
    println!(
        "最终存档逐字节一致（{} 字节），共耗时 {:.3?}",
        report.bytes,
        started.elapsed()
    );
    let evolution = report.evolution;
    println!(
        "战争 {}，完成造核 {}，建成建筑 {}，破产 {} 次",
        evolution.wars,
        evolution.cores_completed,
        evolution.buildings_completed,
        evolution.bankruptcies
    );
    Ok(())
}
