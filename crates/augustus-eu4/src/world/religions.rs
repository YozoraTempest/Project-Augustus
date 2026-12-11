// SPDX-License-Identifier: GPL-3.0-only

//! 宗教名到 GFX_icon_religion 帧号。帧从 1 起，catholic 是第 1 帧。

use std::collections::BTreeMap;

use jomini::Windows1252Encoding;
use jomini::text::{ObjectReader, ValueReader};

use super::economy::{IncomeRates, income_rates};
use crate::{
    Error,
    content::{ContentFile, ContentRoot},
    script,
};

#[derive(Default)]
pub(super) struct Religions {
    pub icons: BTreeMap<String, u32>,
    pub income: BTreeMap<String, IncomeRates>,
    pub rules: augustus_core::ReligionRules,
}

pub(super) fn load(content: &ContentRoot) -> Result<Religions, Error> {
    let files = match content.text_files("common/religions") {
        Ok(files) => files,
        Err(Error::Read { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Religions::default());
        }
        Err(error) => return Err(error),
    };
    let mut religions = Religions::default();
    load_static_rules(content, &mut religions.rules)?;
    for path in files {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (key, operator, value) in tape.windows1252_reader().fields() {
            let name = key.read_str();
            script::equal(&file, operator, &name)?;
            let Ok(object) = value.read_object() else {
                continue;
            };
            read_religion(&file, &name, &object, &mut religions)?;
        }
    }
    Ok(religions)
}

fn load_static_rules(
    content: &ContentRoot,
    rules: &mut augustus_core::ReligionRules,
) -> Result<(), Error> {
    // These are the ordinary country/province modifiers, not religious mechanics
    // such as councils, secondary faith, monuments or religious schools.
    for path in content.text_files("common/static_modifiers")? {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (key, _, value) in tape.windows1252_reader().fields() {
            let section = key.read_str();
            if !matches!(
                section.as_ref(),
                "base_values" | "development" | "intolerance" | "inverse_religious_unity"
            ) {
                continue;
            }
            if let Ok(body) = value.read_object() {
                for (key, _, value) in body.fields() {
                    let key = key.read_str();
                    let Some(n) = value.read_scalar().ok().and_then(|s| s.to_f64().ok()) else {
                        continue;
                    };
                    let permille = (n * 1000.0).round();
                    match (section.as_ref(), key.as_ref()) {
                        ("base_values", "missionaries") => rules.base_missionaries = n as i32,
                        ("base_values", "tolerance_own") => rules.base_tolerance[0] = n as i32,
                        ("base_values", "tolerance_heretic") => rules.base_tolerance[1] = n as i32,
                        ("base_values", "tolerance_heathen") => rules.base_tolerance[2] = n as i32,
                        ("base_values", "global_missionary_strength") => {
                            rules.base_strength_permille = permille as i32
                        }
                        ("development", "local_missionary_strength") => {
                            rules.strength_penalty_per_dev = -permille as i32
                        }
                        ("intolerance", "local_tax_modifier") => {
                            rules.intolerance_tax_permille = permille as i64
                        }
                        ("inverse_religious_unity", "stability_cost_modifier") => {
                            rules.disunity_stability_permille = permille as u32
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    Ok(())
}

fn read_religion(
    file: &ContentFile,
    name: &str,
    object: &ObjectReader<'_, '_, Windows1252Encoding>,
    religions: &mut Religions,
) -> Result<(), Error> {
    // 组本身没有 icon。有 icon 的是宗教；组下面再扫一层，不把流派和修正当成宗教。
    if let Some(frame) = direct_icon(file, object)? {
        return insert(file, religions, name, name, frame, object);
    }
    for (key, operator, value) in object.fields() {
        let child = key.read_str();
        let Ok(body) = value.read_object() else {
            continue;
        };
        script::equal(file, operator, &child)?;
        if let Some(frame) = direct_icon(file, &body)? {
            insert(file, religions, name, &child, frame, &body)?;
        }
    }
    Ok(())
}

fn direct_icon(
    file: &ContentFile,
    object: &ObjectReader<'_, '_, Windows1252Encoding>,
) -> Result<Option<u32>, Error> {
    let mut frame = None;
    for (key, operator, value) in object.fields() {
        if key.read_str() != "icon" {
            continue;
        }
        script::equal(file, operator, "icon")?;
        let parsed = icon_frame(file, &value)?;
        if frame.replace(parsed).is_some() {
            return Err(Error::invalid(
                &file.path,
                "religion icon is specified twice",
            ));
        }
    }
    Ok(frame)
}

fn icon_frame(
    file: &ContentFile,
    value: &ValueReader<'_, '_, Windows1252Encoding>,
) -> Result<u32, Error> {
    let scalar = value
        .read_scalar()
        .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
    let frame = scalar
        .to_u64()
        .ok()
        .and_then(|frame| u32::try_from(frame).ok())
        .filter(|frame| *frame >= 1)
        .ok_or_else(|| Error::invalid(&file.path, "religion icon must be a frame number from 1"))?;
    Ok(frame)
}

fn insert(
    file: &ContentFile,
    religions: &mut Religions,
    group: &str,
    name: &str,
    frame: u32,
    object: &ObjectReader<'_, '_, Windows1252Encoding>,
) -> Result<(), Error> {
    if let Some(previous) = religions.icons.insert(name.to_owned(), frame)
        && previous != frame
    {
        return Err(Error::invalid(
            &file.path,
            format!("{name}: conflicting religion icon"),
        ));
    }
    let mut faith = augustus_core::Faith {
        group: group.to_owned(),
        ..Default::default()
    };
    if let Some((_, operator, value)) = object
        .fields()
        .find(|(key, _, _)| key.read_str() == "country")
    {
        script::equal(file, operator, "country")?;
        let modifiers = value
            .read_object()
            .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
        for (key, operator, value) in modifiers.fields() {
            let name = key.read_str();
            let (out, factor) = match name.as_ref() {
                "tolerance_own" => (&mut faith.tolerance[0], 1.0),
                "tolerance_heretic" => (&mut faith.tolerance[1], 1.0),
                "tolerance_heathen" => (&mut faith.tolerance[2], 1.0),
                "missionaries" => (&mut faith.missionaries, 1.0),
                "global_missionary_strength" => (&mut faith.strength_permille, 1000.0),
                "global_heretic_missionary_strength" => {
                    (&mut faith.other_strength_permille[0], 1000.0)
                }
                "global_heathen_missionary_strength" => {
                    (&mut faith.other_strength_permille[1], 1000.0)
                }
                "missionary_maintenance_cost" => (&mut faith.maintenance_permille, 1000.0),
                "religious_unity" => (&mut faith.unity_permille, 1000.0),
                _ => continue,
            };
            script::equal(file, operator, &name)?;
            let number = value
                .read_scalar()
                .ok()
                .and_then(|s| s.to_f64().ok())
                .ok_or_else(|| Error::invalid(&file.path, format!("{name}: expected number")))?;
            *out = (number * factor).round() as i32;
        }
        religions
            .income
            .insert(name.to_owned(), income_rates(file, &modifiers)?);
    }
    if let Some((_, _, value)) = object
        .fields()
        .find(|(key, _, _)| key.read_str() == "province")
        && let Ok(province) = value.read_object()
        && let Some((_, _, strength)) = province
            .fields()
            .find(|(key, _, _)| key.read_str() == "local_missionary_strength")
        && let Some(rate) = strength.read_scalar().ok().and_then(|s| s.to_f64().ok())
    {
        faith.resistance_permille = (-rate * 1000.0).round() as i32;
    }
    religions.rules.faiths.insert(name.to_owned(), faith);
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    use crate::content::ContentRoot;

    use super::load;

    #[test]
    fn icon_numbers_belong_to_religions_not_groups() {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "augustus-religions-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("common/religions")).unwrap();
        fs::write(
            root.join("common/religions/00_religion.txt"),
            r#"
                christian = {
                    defender_of_faith = yes
                    catholic = {
                        color = { 204 204 0 }
                        icon = 1
                        country = { tolerance_own = 1 }
                    }
                    protestant = { icon = 2 }
                }
                muslim = {
                    sunni = { icon = 5 }
                    religious_schools = {
                        hanafi_school = { potential = { religion = sunni } }
                    }
                }
            "#,
        )
        .unwrap();
        let icons = load(&ContentRoot::new(&root)).unwrap().icons;
        let _ = fs::remove_dir_all(&root);
        assert_eq!(icons.get("catholic"), Some(&1));
        assert_eq!(icons.get("protestant"), Some(&2));
        assert_eq!(icons.get("sunni"), Some(&5));
        assert!(!icons.contains_key("christian"));
        assert!(!icons.contains_key("muslim"));
        assert!(!icons.contains_key("religious_schools"));
        assert!(!icons.contains_key("hanafi_school"));
    }

    #[test]
    fn vanilla_frames_when_the_game_directory_is_set() {
        let Ok(dir) = std::env::var("AUGUSTUS_EU4_DIR") else {
            return;
        };
        let religions = load(&ContentRoot::new(dir)).expect("religions");
        assert_eq!(religions.rules.base_tolerance, [3, -2, -3]);
        assert_eq!(religions.rules.base_strength_permille, 20);
        assert_eq!(religions.rules.strength_penalty_per_dev, 1);
        assert_eq!(religions.rules.intolerance_tax_permille, 100);
        assert_eq!(religions.rules.faiths["catholic"].group, "christian");
        assert_eq!(
            religions.rules.faiths["catholic"].other_strength_permille,
            [0, 10]
        );
        assert_eq!(religions.rules.faiths["sunni"].group, "muslim");
        let icons = religions.icons;
        assert_eq!(icons.get("catholic"), Some(&1));
        assert_eq!(icons.get("sunni"), Some(&5));
        assert_eq!(icons.get("confucianism"), Some(&9));
        assert_eq!(icons.get("anglican"), Some(&28));
        assert_eq!(icons.get("dreamtime"), Some(&29));
        assert!(!icons.contains_key("christian"));
    }
}
