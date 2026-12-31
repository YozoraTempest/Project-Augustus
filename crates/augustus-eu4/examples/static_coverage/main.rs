// SPDX-License-Identifier: GPL-3.0-only

mod audit;
mod scan;

use augustus_eu4::assets::{
    dlc::{RulesPreset, assemble_rules},
    mods::{ModCatalog, load_explicit_mod},
};
use std::{env, error::Error, fs::File, io::BufWriter, path::PathBuf};

fn main() -> Result<(), Box<dyn Error + Send + Sync>> {
    // Windows 调试构建装配完整开局所需栈空间超过主线程默认值。
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(export)?
        .join()
        .unwrap()
}

fn export() -> Result<(), Box<dyn Error + Send + Sync>> {
    let mut args = env::args_os().skip(1).map(PathBuf::from);
    let root = args.next().ok_or("expected game directory")?;
    let output = args.next().ok_or("expected new report file")?;
    let mut timings = false;
    let mut selection = RulesPreset::for_installation(&root).selection();
    let mut catalog = ModCatalog::default();
    for path in args {
        if path.as_os_str() == "--timings" {
            timings = true;
        } else if path.as_os_str() == "--pure" {
            selection.dlcs.clear();
        } else if let Some(id) = path.to_str().and_then(|s| s.strip_prefix("--dlc=")) {
            selection.dlcs.push(id.into());
        } else {
            let entry = load_explicit_mod(&root, &path, &mut catalog.warnings)?;
            selection.mods.push(entry.id.clone());
            catalog.entries.push(entry);
        }
    }
    for warning in &catalog.warnings {
        eprintln!("{warning:?}");
    }
    let mut start = std::time::Instant::now();
    let mut elapsed = |step: &str| {
        if timings {
            eprintln!("{step} {:?}", start.elapsed());
            start = std::time::Instant::now();
        }
    };
    let rules = assemble_rules(&root, &catalog, selection)?;
    elapsed("mount");
    let blocks = scan::scan(&rules.stack)?;
    elapsed("scan");
    let opening = rules.opening(None, None, None);
    elapsed("opening");
    let error = opening.as_ref().err().map(ToString::to_string);
    let game = opening.as_ref().ok();
    let records = audit::report_at(
        &blocks,
        game.map(|o| o.state()),
        game.map(|o| o.start_date()),
    );
    elapsed("readers");
    let mut report = BufWriter::new(File::create_new(output)?);
    serde_json::to_writer_pretty(
        &mut report,
        &serde_json::json!({
            "selection": rules.selection,
            "date": opening.as_ref().ok().map(|game| game.start_date().to_string()),
            "opening_error": error,
            "counts":counts(&records),
            "blocks": records,
        }),
    )?;
    std::io::Write::flush(&mut report)?;
    elapsed("json");
    opening?;
    Ok(())
}

// 同一组合可有多份声明。各维度的去重数独立计算，不能横向相加。
fn counts(rows: &[serde_json::Value]) -> serde_json::Value {
    use std::collections::{BTreeMap, BTreeSet};
    let mut bins = BTreeMap::new();
    for b in rows {
        for f in b["fields"].as_array().unwrap() {
            let t = &f["trace"];
            let pair = (b["name"].as_str().unwrap(), f["raw_key"].as_str().unwrap());
            for (key, include) in [
                ("visible", true),
                ("power_defined", f["power_id"].is_string()),
                (
                    "power_assembled",
                    t["kind"].is_string() && t["assembly"] == "一致",
                ),
                ("country_power", t["country_power"] == true),
                (
                    "country_power_blocked",
                    t["country_power"] == true && f["power_supported"] == false,
                ),
                (
                    "country_power_suppressed",
                    t["country_power"] == true
                        && f["power_supported"] == true
                        && t["suppressed"] == true,
                ),
                (
                    "country_power_available",
                    t["country_power"] == true
                        && f["power_supported"] == true
                        && t["suppressed"] == false,
                ),
                ("power_preview", t["observation"] == "月度预览"),
                ("power_gain", t["observation"] == "主动增益系数"),
                ("power_frozen", t["sample"]["frozen"] == true),
                ("last_layer_block", b["last_layer_block"] == true),
                ("legacy_effective", f["effective"] == true),
                ("selected", t["selection"] == "保留"),
                ("assembled", t["assembly"] == "一致"),
                ("blocked", !t["blocker"].is_null()),
                (
                    "reader",
                    t["consumer"].is_string() && t["blocker"].is_null(),
                ),
                (
                    "gameplay_reader",
                    t["reader_origin"] == "玩法接入" && t["blocker"].is_null(),
                ),
                (
                    "recognized_reader",
                    t["reader_origin"] == "工具识别" && t["blocker"].is_null(),
                ),
                (
                    "state_reader",
                    t["reader_origin"] == "当前状态" && t["blocker"].is_null(),
                ),
                ("related_quote", t["related_quote"] == true),
                ("gain_reader", t["consumption"] == "主动正增系数"),
                ("permit_reader", t["consumption"] == "许可条件"),
                ("aggregate_only", t["consumption"] == "仅汇总"),
                ("preview", t["consumption"] == "预览"),
                ("sample", !t["sample"].is_null() || !f["sample"].is_null()),
                ("aggregate_detail", t["aggregate"] == "已见明细"),
                ("endpoint_query", t["consumption"] == "终点已查询"),
                ("unsupported", t["consumption"] == "明确未支持"),
                ("not_consumed", t["consumption"] == "未消费"),
                ("unknown", t["assembly"] == "未知"),
            ] {
                let (n, pairs) = bins.entry(key).or_insert((0, BTreeSet::new()));
                if include {
                    *n += 1;
                    pairs.insert(pair);
                }
            }
        }
    }
    serde_json::to_value(
        bins.into_iter()
            .map(|(k, (n, pairs))| (k, serde_json::json!({"fields":n,"pairs":pairs.len()})))
            .collect::<BTreeMap<_, _>>(),
    )
    .unwrap()
}
