// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;

use crate::content::ContentStack;

use super::{FxLoadError, FxSource, FxUnit, Token, block, lex, normalize_main, read_unit, top};

/// 已有的渲染宿主。声明使用 `ui_button` 或 `map_post` 指定绑定位置。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FxTarget {
    UiButton,
    MapPost,
}

/// 单个 FX 文件中 `AugustusEffect` 声明的宿主参数。
pub struct FxBinding {
    /// UI 按钮实际使用的 GFX 图块名。
    pub slot: Option<String>,
    /// 地图后处理使用的 Effect 入口；省略时宿主选择唯一入口。
    pub effect: Option<String>,
    /// 地图后处理的输入，由地图宿主解析。
    pub input: Option<String>,
    pub order: i32,
}

/// 找到绑定后才载入依赖，供应给对应的渲染宿主。
pub struct FxPlugin {
    pub source: FxSource,
    pub binding: FxBinding,
}

impl FxSource {
    /// 返回主文件的自绑定目标；无声明时为 `None`，声明错误时附带来源路径。
    pub fn binding(&self) -> Result<Option<(FxTarget, FxBinding)>, FxLoadError> {
        self.units.last().map_or(Ok(None), read_binding)
    }
}

/// 枚举当前内容层 `gfx/FX` 中选中宿主的插件，结果按虚拟路径排序。
/// 同路径的现代文件优先于 Lua。目录错误单独返回，单文件错误保留在列表中。
pub fn discover_effects(
    stack: &ContentStack,
    target: FxTarget,
) -> Result<Vec<Result<FxPlugin, FxLoadError>>, FxLoadError> {
    let mut files = BTreeMap::new();
    for extension in ["shader", "lua"] {
        for path in stack.list_files("gfx/FX", extension, true)? {
            let key = path
                .with_extension("")
                .to_string_lossy()
                .to_ascii_lowercase();
            files.entry(key).or_insert(path);
        }
    }
    let mut plugins = Vec::new();
    for path in files.into_values() {
        let plugin = (|| {
            let unit = read_unit(stack, &path)?;
            if !unit.text.contains("AugustusEffect") {
                return Ok(None);
            }
            let unit = normalize_main(unit)?;
            let Some((plugin_target, binding)) = read_binding(&unit)? else {
                return Ok(None);
            };
            if plugin_target != target {
                return Ok(None);
            }
            let source = FxSource::with_dependencies(stack, unit)?;
            Ok(Some(FxPlugin { source, binding }))
        })();
        if let Some(plugin) = plugin.transpose() {
            plugins.push(plugin);
        }
    }
    Ok(plugins)
}

fn read_binding(unit: &FxUnit) -> Result<Option<(FxTarget, FxBinding)>, FxLoadError> {
    let error = |reason: String| FxLoadError::Binding {
        path: unit.path.clone(),
        reason,
    };
    let tokens = lex(&unit.text);
    let mut declarations =
        top(&tokens).filter(|part| matches!(part, [Token::Atom("AugustusEffect"), ..]));
    let Some(declaration) = declarations.next() else {
        return Ok(None);
    };
    if declarations.next().is_some() {
        return Err(error("每个文件只能声明一次 AugustusEffect".into()));
    }
    let [_, Token::Atom("="), tail @ ..] = declaration else {
        return Err(error("需要 AugustusEffect = { ... }".into()));
    };
    let (_, mut fields) = block(tail).ok_or_else(|| error("AugustusEffect 表没有闭合".into()))?;
    let mut target = None;
    let mut slot = None;
    let mut input = None;
    let mut effect = None;
    let mut order = None;
    while !fields.is_empty() {
        let [Token::Atom(key), Token::Atom("="), value, rest @ ..] = fields else {
            return Err(error("字段必须采用 名称 = 值 的写法".into()));
        };
        fields = rest;
        let field = match *key {
            "Target" => &mut target,
            "Slot" => &mut slot,
            "Input" => &mut input,
            "Effect" => &mut effect,
            "Order" => {
                let Token::Atom(number) = value else {
                    return Err(error("Order 必须是整数".into()));
                };
                let value = number
                    .parse::<i32>()
                    .map_err(|_| error("Order 必须是 32 位整数".into()))?;
                if order.replace(value).is_some() {
                    return Err(error("Order 字段重复".into()));
                }
                continue;
            }
            _ => return Err(error(format!("未知字段 {key}"))),
        };
        let Some(value) = value.quoted().filter(|value| !value.trim().is_empty()) else {
            return Err(error(format!("{key} 必须是非空字符串")));
        };
        if field.replace(value.to_owned()).is_some() {
            return Err(error(format!("{key} 字段重复")));
        }
    }
    let target = match target.as_deref() {
        Some("ui_button") if slot.is_some() && input.is_none() && effect.is_none() => {
            FxTarget::UiButton
        }
        Some("ui_button") => {
            return Err(error(
                "ui_button 需要 Slot，只接受 Slot 和 Order 参数".into(),
            ));
        }
        Some("map_post") if slot.is_none() => FxTarget::MapPost,
        Some("map_post") => return Err(error("map_post 不接受 Slot 参数".into())),
        Some(target) => return Err(error(format!("未知宿主 {target}"))),
        None => return Err(error("缺少 Target 字段".into())),
    };
    Ok(Some((
        target,
        FxBinding {
            slot,
            input,
            effect,
            order: order.unwrap_or_default(),
        },
    )))
}
