// SPDX-License-Identifier: GPL-3.0-only

use std::{path::PathBuf, process::ExitCode};

mod debug;
mod mcp;
mod screenshot;
mod ui;

use augustus_cli::HeadlessRun;
use augustus_eu4::{map::ProvinceMap, world::OpeningWorld};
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

#[derive(Subcommand)]
enum Commands {
    /// 运行给 AI 调用的调试服务。标准输入输出是 MCP，不是给人敲的命令。
    Mcp,
    #[command(about = "读取 EU4 省份地图")]
    Map {
        #[arg(long, value_name = "DIRECTORY", help = "EU4 游戏安装目录")]
        game_dir: PathBuf,
        #[arg(long, num_args = 2, value_names = ["X", "Y"], help = "查询像素坐标；左上角为 (0, 0)，向右、向下递增")]
        at: Option<Vec<u32>>,
    },
    /// 离线推进 EU4 开局并检查存档续算的一致性。
    HeadlessSim {
        #[arg(long, value_name = "DIR", help = "EU4 游戏安装目录")]
        game_dir: PathBuf,
        #[arg(long, value_name = "N", help = "按游戏历法推进的年数")]
        years: u32,
        #[arg(long, value_name = "TAG", help = "玩家国家标签，例如 FRA")]
        player: String,
        #[arg(long, value_name = "K", help = "在第 K 年周年存档并读档，0 表示开局")]
        save_at_year: u32,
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
        Some(Commands::Mcp) => mcp::serve()?,
        Some(Commands::Ui { command }) => ui::run(command)?,
        Some(Commands::HeadlessSim {
            game_dir,
            years,
            player,
            save_at_year,
        }) => {
            run_headless_sim(game_dir, years, &player, save_at_year)?;
        }
        Some(Commands::Map { game_dir, at }) => {
            let map = ProvinceMap::load(game_dir)?;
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
    years: u32,
    player: &str,
    save_at_year: u32,
) -> Result<(), Box<dyn std::error::Error>> {
    if save_at_year >= years {
        return Err("--save-at-year 必须小于 --years".into());
    }
    let started = std::time::Instant::now();
    let opening = OpeningWorld::load(&game_dir)?;
    let start_date = opening.start_date();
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
    .verify(
        opening.state(),
        &directory.path().join("checkpoint.json"),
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
