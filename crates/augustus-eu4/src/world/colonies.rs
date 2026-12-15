// SPDX-License-Identifier: GPL-3.0-only

use super::{ScenarioGeography, province_view::Catalog};
use crate::{
    Error, ScriptDiagnostic,
    content::ContentRoot,
    encoding::Eu4Tape,
    script::{self, Compiler, Field, Macros, scaled_define_or},
};
use augustus_core::{ColonialNameRule, ColonialRegionDef, ColonyRules};
use std::path::PathBuf;

/// 书签装配时才有完整的脚本宏和地理作用域，命名条件保留到那时编译。
pub(super) struct Region {
    path: PathBuf,
    provinces: Vec<u32>,
    fields: Vec<Field>,
}

impl std::fmt::Debug for Region {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Region")
            .field("path", &self.path)
            .field("provinces", &self.provinces)
            .finish_non_exhaustive()
    }
}

pub(super) fn load_regions(content: &ContentRoot, catalog: &mut Catalog) -> Result<(), Error> {
    for path in content.text_files("common/colonial_regions")? {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (key, op, value) in tape.eu4_reader().fields() {
            let id = key.read_string();
            script::equal(&file, op, &id)?;
            let body = value
                .read_object()
                .map_err(|err| Error::invalid(&file.path, err.to_string()))?;
            let mut provinces = Vec::new();
            for (field, op, members) in body.fields() {
                if field.read_str() == "provinces" {
                    script::equal(&file, op, "provinces")?;
                    provinces.extend(script::province_list(&members, &file)?);
                }
            }
            let fields = Field::read(body, 0).map_err(|err| Error::invalid(&file.path, err))?;
            // 同名声明由后加载的文件替换。跨区重复的省份也按加载顺序归属。
            catalog.colonial_declarations.retain(|(old, _)| old != &id);
            catalog.colonial_declarations.push((
                id,
                Region {
                    path: file.path.clone(),
                    provinces,
                    fields,
                },
            ));
        }
    }
    for (id, region) in &catalog.colonial_declarations {
        for &province in &region.provinces {
            catalog.colonial_regions.insert(province, id.clone());
        }
    }
    catalog.colonial_declarations.retain_mut(|(id, region)| {
        region
            .provinces
            .retain(|province| catalog.colonial_regions[province] == *id);
        !region.provinces.is_empty()
    });
    Ok(())
}

impl Region {
    fn field(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.key == name)
    }

    fn number<T: TryFrom<i64>>(&self, name: &str) -> Result<Option<T>, Error> {
        self.field(name)
            .map(|f| {
                f.number(1)
                    .ok_or_else(|| Error::invalid(&self.path, format!("invalid {name}")))
            })
            .transpose()
    }

    fn weights(&self, name: &str) -> Result<Vec<(String, u32)>, Error> {
        self.field(name)
            .into_iter()
            .flat_map(|f| &f.fields)
            .map(|item| {
                let weight = item
                    .number(1)
                    .ok_or_else(|| Error::invalid(&self.path, format!("invalid {name} weight")))?;
                Ok((item.key.clone(), weight))
            })
            .collect()
    }

    fn compile(
        &self,
        id: &str,
        macros: &Macros,
        diagnostics: &mut Vec<ScriptDiagnostic>,
    ) -> Result<Option<ColonialRegionDef>, Error> {
        // 无配色的纯地理声明仍可参与省份条件判断。
        let Some(color) = self.field("color") else {
            return Ok(None);
        };
        let color_rgb = color
            .items
            .iter()
            .map(|v| v.parse::<u8>())
            .collect::<Result<Vec<_>, _>>()
            .ok()
            .and_then(|v| v.try_into().ok())
            .ok_or_else(|| Error::invalid(&self.path, format!("invalid color for {id}")))?;
        let mut compiler = Compiler {
            path: self.path.clone(),
            diagnostics,
            macros,
            calls: vec![],
            depth: 0,
            macro_budget: None,
        };
        let mut names = vec![];
        for rule in self.fields.iter().filter(|f| f.key == "names") {
            let Some(name) = rule.text("name") else {
                compiler.invalid(rule);
                continue;
            };
            names.push(ColonialNameRule {
                name_key: name.into(),
                trigger: rule
                    .get("trigger")
                    .map(|t| compiler.conditions(t, &[], false)),
            });
        }
        Ok(Some(ColonialRegionDef {
            id: id.into(),
            color_rgb,
            provinces: self.provinces.clone(),
            names,
            tax_income: self.number("tax_income")?,
            native_size: self.number("native_size")?,
            native_ferocity: self.number("native_ferocity")?,
            native_hostileness: self.number("native_hostileness")?,
            trade_goods: self.weights("trade_goods")?,
            cultures: self.weights("culture")?,
            religions: self.weights("religion")?,
        }))
    }
}

pub(super) fn configure(
    rules: &mut ColonyRules,
    geo: &ScenarioGeography,
    macros: &Macros,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> Result<(), Error> {
    let defines = &geo.defines;
    rules.max_colonial_nations = scaled_define_or(
        defines,
        "NGame",
        "MAX_COLONIAL_NATIONS",
        1,
        rules.max_colonial_nations,
    )?;
    rules.max_crown_colonies = scaled_define_or(
        defines,
        "NCountry",
        "MAX_CROWN_COLONIES",
        1,
        rules.max_crown_colonies,
    )?;
    rules.large_colonial_nation_limit = scaled_define_or(
        defines,
        "NEconomy",
        "LARGE_COLONIAL_NATION_LIMIT",
        1,
        rules.large_colonial_nation_limit,
    )?;
    let catalog = &geo.province_view;
    for (id, region) in &catalog.colonial_declarations {
        if let Some(def) = region.compile(id, macros, diagnostics)? {
            rules.region_defs.insert(id.clone(), def);
        }
    }
    let modifiers = &catalog.colonial_modifiers;
    rules.large_colonial_modifiers = modifiers
        .get("large_colonial_nation")
        .cloned()
        .unwrap_or_default();
    rules.subject_nation_modifiers = modifiers.get("subject_nation").cloned().unwrap_or_default();
    Ok(())
}
