# GUI 与渲染中间层：现状、回归验收与余项

本文记录当前主干原版 `.gui` 布局、FX 效果渲染的实际接入状态、同场景像素/命中回归基准及尚未接入的余项清单。

---

## 1. 已接入的原版 GUI 布局与交互能力

- **全量 `.gui` 解析与挂载**：[`eu4_adapter.rs`](../crates/augustus-eu4/src/interface/eu4_adapter.rs) 可将本机 129 份原版 `.gui` 的 858 个根、8,798 个节点及 70 个 `shieldType` 转为通用 UI IR（29 处 `LEFT`/`RIGHT`/`UPPERL_LEFT` 锚点语义保留原文待核实）。
- **动态挂载与跨宿主换槽**：页面通过 `view.mount_template(template, slot, window, source)` 与 `view.move_template(instance, slot, window)` 在同一系统窗口内跨画布层、子视口容器与嵌入窗口挂槽，坐标换算、滚动裁剪与命中由公共运行时处理。
- **典型已验收场景**：
  - **分辨率与窗口拖动**：[`eu4_trade_view.gd`](../godot/scenes/game/binders/eu4_trade_view.gd) 保留文档级 `900`/`1080` 高度分档标记；外交宣战/结盟/侮辱/伪造宣称在多尺寸下随根位置移动；[`eu4_war_overview.gd`](../godot/scenes/game/binders/eu4_war_overview.gd) 读取战分指针与数值偏移及 `moveable` 拖动开关。
  - **界面联动与弹窗复用**：战争盾牌按 `menubar.gui` 动画随底部日志开合上移；从主菜单进选国复用已绘制地图，首帧即可点选；省份历史按钮显示截止开局日的记录；单选交战陆军打开 `combat.gui`，战后弹出 `end_of_combat.gui` 战报；小地图四分类按钮打开 `minimappanel.gui` 纵向分类窗；财政破产及省份/贸易报错复用 `eu3dialog.gui` 确认窗；日志齿轮打开 `msg_filters.gui`。

---

## 2. 效果源文件驱动核验（含 PR #71 运行时收口）

[`fx.rs`](../crates/augustus-eu4/src/interface/fx.rs)（含 `discovery.rs`/`legacy.rs`/`masked_flag.rs`/`arrows.rs`）负责 EU4 FX 源文加载、Includes 与参数提取；[`crates/augustus-godot/src/fx/`](../crates/augustus-godot/src/fx/mod.rs)（13 个模块，合并 `hlsl_lower.rs`）独占 `.gdshader` 发射；[`fx_shader.gd`](../godot/ui/runtime/fx_shader.gd) 通过 `candidate()` 哨兵 uniform 校验及 headless 回退统一编译（`augustus-eu4` 侧 0 行 `.gdshader` 源码，由 `scripts/check_architecture.py` 机械守护）。

下表记录「仅修改一处原版表达式，实际画面像素/输出随之变化」的已验证链路：

| 视觉效果 | 消费的原版输入 | 修改公式后观测到的实测变化 |
|---|---|---|
| 普通按钮与主菜单状态 | 精灵显式 `effectFile` → GFX 图块自绑定 `AugustusEffect` → 默认态 | 单放 `.shader`/`.lua` 后目标按钮红/绿通道 `0.20 → 0.60`，邻按钮不变 |
| 建筑、军队、地图进度条 | `progress.shader` 颜色/纹理与横纵填充入口 | 仅改填充阈值，军队与地图 7 处进度条中段由满段变空段 |
| 普通盾徽与旗面四态 | `shieldType` + `maskedflag` 普通/悬停/按下/禁用四态 | 外交瑞典盾面四态 RGB 依次为 `(43,62,117)` / `(60,79,134)` / `(25,44,100)` / `(61,61,61)`；改悬停公式变为 `(105,116,166)` |
| 地图战争迷雾 | `pdxmap.shader` 包含的 `standardfuncsgfx.fxh::GetFoW` 与 `NGraphics` 参数 | 仅改雾公式，2D 采样 `0.4353 → 0.2510`；单改 Lua 数值改变对应参数 |
| 海面与湖面反射/水底 | `water`/`PdxLake` 视线、反射混色、高光及 `reflection.dds`/`fractal_noise.tga` | 修复视线方向后，北大西洋亮度中位数由 `0.700 → 0.190`，拉多加湖保持浅岸与陆地色差 |
| 选中省份边界 | `BORDER_COLOR_SELECTION_R/G/B/A` 与 `border.shader` 混色 | 选巴黎 2D/3D 呈黄边；仅改 Lua 红通道变绿，仅改 shader 混色变蓝 |
| 河床与河面叠色 | `river.shader` 混色、漫反射与高光 + 河床法线/季节色图 | 仅改混色公式，开罗以南尼罗河中心 RGB `(0.220,0.239,0.267) → (1.000,0.173,0.906)` |
| 顶栏与提醒光晕 | `SHIELD_GLOW_RANGE` 振幅与线性明暗变化 | `1 → 0.25` 时顶栏首帧透明度 `0.5 → 0.875` |

---

## 3. 同场景回归验收基准

在同一 EU4 1.37.5 素材、Godot 4.7.2 Vulkan Forward+、GUI Scale `1.0` 下，以修改前工作树 `53d2f3c` 为像素基线，并配合「移动测试声明看点击区域是否跟随」验证：

| 场景 / 维度 | 屏幕像素对比与行为表现 | 点击命中与专项验证结论 |
|---|---|---|
| 音频设置（1920×1080） | 全图 **0 像素**差异（27 个共有可见控件一致） | 主音量 80 / 音乐 65 / 音效 36 显示一致 |
| 视频设置（1920×1080） | 仅 VSync 迁移区及右侧列表 **5,435 像素**变化，其余 **0** | 两侧 VSync 开关、GUI Scale `+` 均生效，列表滚动后 `Particles` 完整可见 |
| 建筑选择小版（1920×813） | 全图 **0 像素**差异（Castle 位于 `(502,607)` 48×48） | `Back (639,770,79,31)` 内 `(717,785.5)` 命中、外 `(720,785.5)` 不命中 |
| 建筑选择大版（1920×1080） | 全图 **0 像素**差异（Castle 位于 `(502,877)` 48×48） | `Back (639,1041,79,31)` 内 `(717,1056.5)` 命中、外 `(720,1056.5)` 不命中；接入 FX 后不可买建筑覆盖原版 `cannot_select`，改模板偏移后点击区同步移动 |
| 贸易商人交互（1080 高） | 高度分档 `899/900/1079/1080` 选普通/大/大/超大；改门槛 1040 跟随切换 | 波尔多 `Collect (0 → 0.565)` → 改派香槟 → `Recall` 归零全部鼠标实操通过 |
| 战争盾牌与底部日志 | 日志关闭时顶部 y=`1000`（1080P）/ `804`（900P 120%），打开时上移至 `890` / `672` | 上移后旧坐标无效、新位置打开战争总览（注：900P 120% 下日志左侧 3 个筛选按钮按原版 −1325 右锚出屏属原版声明行为） |
| 选国首帧与森林雾色 | 首帧（233/156 ms）即可点省 90；正交相机修正并行视线后，芬兰针叶林 RGB 中位数 `(75,81,85) → (56,63,31)` | 倾斜相机远侧树冠仍保留原版距离雾；南北木框不叠雪；行军箭头子像素亮度 `0.219 → 0.468`；巴黎阴影 96 帧相位漂移 `0.6674 → 0.0026` 纹素 |

---

## 4. 尚未接入或局部保留的原版余项清单

以下列明**仍未完整接入**或**参数仍为项目内置常量**的项目（已修复的贸易 900/1080 分档、战争总览指针偏移、`msg_filters.gui` 及破产/省份/贸易复用 `DefaultConfirm` 已从余项移除）：

1. **未接入或局部手工的界面声明**：
   - **大厅外交关系行**：[`country_select_presentation.gd`](../godot/scenes/country_select/country_select_presentation.gd) 仍手写行高 38、图标 32、步长 17，待对照 `frontend.gui/diplomatic_listbox` 确认模板契约。
   - **舰队/海战部分组件**：`unitpanel_card.gui` 的 `embarked_unit`/`naval_units`/`unitstrength_ship` 与 `mapicons.gui` 的 `navy_combat_mapicon` 未接完整；`construction_progress_mapicon`、`fort_mapicon`、`trade_mapicon`、`battle_mapicon` 尚未按根名接入。
   - **低分辨率与局部混合**：`settings_dialog.gd` 新增的 VSync 行部分固定定位（无同名原版行）；小地图目前只实现地形/政治模式与部分颜色常数。
   - **模型/DLC ZIP IO 冻结区（M3-A 待办）**：[`map_landmarks.gd`](../godot/scenes/map/map_landmarks.gd)、[`settlement_assets.gd`](../godot/scenes/map/settlement_assets.gd)、[`model_materials.gd`](../godot/scenes/map/model_materials.gd) 的 ZIP 读取由 `check_architecture.py` `FROZEN_MODEL_ACCESS` 暂时白名单冻结，留待 M3-A 在 Rust `ContentStack` 引入线程安全 ZIP 层后连同 `SoldierAssets` 一并迁回 Rust。
2. **尚未消费的原版 FX / `defines.lua` 参数**：
   - **未接 UI/地图 FX**：财政 `linechart.shader`（`inflation_linechart` 当前显式隐藏）、肖像 `portrait.shader`、书签推荐光晕透明度曲线（原精灵未声明曲线，保留项目动画）、全屏后处理链（`downsample`/`bloom`/`restorescene`）、独立 `sky.shader`、`traderoute.shader`、`strait.shader`、`particle.shader` 及 3D 舰船/尾流。
   - **尚未动态读取的 `defines.lua` 常量**（已有活跃读取：`ARROW_MOVEMENT_SPEED`、`CITY_SPRAWL_AMOUNT`）：`LIGHT_SHADOW_DIRECTION_X/Y/Z`（`province_map_view.gd` 固定 `-5/-8/-5` 轴向转换）、`MINIMAP_PLAYER/FRIENDLY/ENEMY_COLOR_*`（`eu4_minimap.gd` 固定）、`MILD/NORMAL/SEVERE_WINTER_VALUE`（`seasons.rs` 固定 90/145/255）、`PROVINCE_NAME_DRAW_DISTANCE`（`map_ink.gdshader` 固定 500²）与 `DRAW_DETAILED_CUTOFF`（`map_names.gd` 固定 400）。
3. **尚未按名接入的原版 `.gui` 文件**：基包 129 份 `.gui` 中约 33 份已有入口线索，其余约 96 份（含 HRE、教廷、天朝、阶层、任务树、议会、国家宗教/政府改革、`government_mechanics/*`、Macrobuilder 完整版、Ledger、Event Window 等）留待后续垂直切片按需接入。
