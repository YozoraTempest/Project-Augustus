// SPDX-License-Identifier: GPL-3.0-only

//! 从地图配置读取地表、树冠的季节区间与各省冬季强度。
use crate::encoding::Eu4Tape;
use jomini::TextTape;
use std::collections::BTreeMap;

pub struct Season {
    pub name: String,
    pub start: String,
    pub end: String,
    pub hsv: [[f32; 3]; 3],
    pub balance: [[f32; 3]; 3],
}

/// 读取 seasons.txt 的日期与南、中、北三区的调色参数；树冠条目只使用日期。
pub fn palette(bytes: &[u8]) -> Result<Vec<Season>, String> {
    let tape = TextTape::from_slice(bytes).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for (key, _, block) in tape.eu4_reader().fields() {
        let mut s = Season {
            name: key.read_str().into_owned(),
            start: String::new(),
            end: String::new(),
            hsv: [[0., 1., 1.]; 3],
            balance: [[1.; 3]; 3],
        };
        for (k, _, v) in block.read_object().map_err(|e| e.to_string())?.fields() {
            let k = k.read_str();
            match k.as_ref() {
                "start_date" | "end_date" => {
                    let d = v.read_str().map_err(|e| e.to_string())?.into_owned();
                    if k == "start_date" {
                        s.start = d;
                    } else {
                        s.end = d;
                    }
                }
                _ => {
                    let Some((field, zone)) = k.split_once('_') else {
                        continue;
                    };
                    let Some(i) = ["south", "center", "north"].iter().position(|v| *v == zone)
                    else {
                        continue;
                    };
                    let target = match field {
                        "hsv" => &mut s.hsv[i],
                        "colorbalance" => &mut s.balance[i],
                        _ => continue,
                    };
                    let nums: Vec<f32> = v
                        .read_array()
                        .map_err(|e| e.to_string())?
                        .values()
                        .map(|n| {
                            n.read_str()
                                .map_err(|e| e.to_string())?
                                .parse::<f32>()
                                .map_err(|e| e.to_string())
                        })
                        .collect::<Result<_, _>>()?;
                    *target = nums.try_into().map_err(|_| format!("{k} 需要三个分量"))?;
                }
            }
        }
        if !s.start.is_empty() && !s.end.is_empty() {
            out.push(s);
        }
    }
    Ok(out)
}

/// 读取 climate.txt 的省份名单；强度依次对应 mild / normal / severe 三档。
pub fn winter(bytes: &[u8], strength: [u8; 3]) -> Result<BTreeMap<u32, u8>, String> {
    let tape = TextTape::from_slice(bytes).map_err(|e| e.to_string())?;
    let mut out = BTreeMap::new();
    for (k, _, v) in tape.eu4_reader().fields() {
        let intensity = match k.read_str().as_ref() {
            "mild_winter" => strength[0],
            "normal_winter" => strength[1],
            "severe_winter" => strength[2],
            _ => continue,
        };
        for n in v.read_array().map_err(|e| e.to_string())?.values() {
            let id = n
                .read_str()
                .map_err(|e| e.to_string())?
                .parse::<u32>()
                .map_err(|e| e.to_string())?;
            out.insert(id, intensity);
        }
    }
    Ok(out)
}

pub(crate) fn window(
    start: &str,
    end: &str,
) -> Result<augustus_core::climate::SeasonWindow, String> {
    fn month_day(raw: &str) -> Option<[u8; 2]> {
        let (_, md) = raw.split_once('.')?;
        let (month, day) = md.split_once('.')?;
        let date = augustus_core::GameDate::new(1, month.parse().ok()?, day.parse().ok()?)?;
        Some([date.month(), date.day()])
    }
    let parse = |raw: &str| month_day(raw).ok_or_else(|| format!("invalid season date {raw}"));
    Ok(augustus_core::climate::SeasonWindow {
        start: parse(start)?,
        end: parse(end)?,
    })
}
