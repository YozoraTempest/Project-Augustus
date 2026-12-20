# GUI 与渲染中间层：现状、回归验收与余项

本文记录当前主干原版 `.gui` 布局、FX 效果渲染、政府改革、政府机制、信仰资源与国家政策数据/查询接入现状、动态殖民领与外交吞并/中继界面、同场景像素/命中回归基准及尚未接入的余项清单。

---

## 1. 已接入的原版 GUI 布局与交互能力

- **全量 `.gui` 解析与挂载**：[`eu4_adapter.rs`](../crates/augustus-eu4/src/interface/eu4_adapter.rs) 将本机读取的原版 `.gui` 解析为 [`augustus-engine::ui::ir::UiDocument`](../crates/augustus-engine/src/ui/ir.rs)（仓库自身仅保留 2 份备用 `.gui` 壳：`godot/ui/eu4/shell/interface/province.gui` 与 `topbar.gui`）。
- **动态挂载与 `scripted_gui` 覆盖**：页面通过 `view.mount_template(template, slot, window, source)` 与 `view.move_template(instance, slot, window)` 在同一系统窗口内跨画布层、子视口容器与嵌入窗口挂槽，并通过 `UiRuntime.register_templates_from` 进行伴生模板只读登记（不修改已冻结的模板字典）；外置 `augustus/ui_overlays/*.json` 补丁经 [`overlay_patches.rs`](../crates/augustus-eu4/src/interface/overlay_patches.rs) 与 `apply_overlay_patches` 注入，由 `UiRuntime.register_dynamic_overlay` 与 [`ui_scripted_overlay.gd`](../godot/ui/runtime/ui_scripted_overlay.gd) 按作用域挂载到 5 处宿主面板（省份窗、宫廷页、决议页、外交页、国家内政页）。
- **原版 `.gui` 零搬移原则**：新增功能只复用原版声明中已有的模板、槽位与行（如属国页 `subject_interaction_window` 与外交页 `ANNEXVASSAL`/`CANCELANNEX` 行）或使用独立 `UiSpec` 叠加层（中继对话框）；不向原版窗口搬移、隐藏或改写无关静态控件，原版资源缺失时统一走 `UiSpec` 可交互备用界面。
- **宗教页与信仰资源现状**：宗教页继续直绑 `interface/countryreligionview.gui` 的现有页面框架，保持背景（`religionpanel_bg_top`/`religionpanel_bg_bottom`）、主/副教名称（`current_religion_name`/`secondary_religion_name`）与图标（`current_religion_icon`/`secondary_religion_icon`、副教横幅显隐）、宗教统一度（`religiousunity_value` 与 `religious_unity_icon_with_frame` 提示）口径；顶栏传教士计数、省份窗传教进度与开始/取消传教操作、Macrobuilder 传教士页保持可用。政府机制与信仰资源的数据解析、支持性检查、只读查询 RPC、调试协议与 MCP 操作已接入，但原版 `countryreligionview.gui` 的机制条/交互模板（`countryreligionview`、各宗教 `specific_window`、`personal_deity`、`fervor_specific_window`、`powers`、守护者/神祇/信条模板、`holy_orders_view` 等）与桥接层会话信仰读模型、GDScript 信仰面板暂缓未接入，不以占位控件冒充可用界面。
- **国家政策与议会界面现状**：国家政策的数据解析、支持性检查、只读查询 RPC、调试协议与 MCP 操作已接入，但原版 `countrydecisionsview.gui` 的政策子窗（`policies_window`）、选择窗（`new_policy_window`）与选择 checkbox（`decision_checkbox`）仍由 [`eu4_decisions_view.gd`](../godot/scenes/game/binders/eu4_decisions_view.gd) 的 `PRUNED` 列表裁剪，暂缓恢复；桥接层未提供政策读模型或 GDScript 政策面板，当前仅可通过 Rust 只读查询、调试协议与 MCP 操作，不以占位控件冒充可用界面。特殊议会暂缓。
- **普通议会**。省份页的 [授席控件](../godot/scenes/game/binders/eu4_parliament_seat.gd) 使用 `provinceview > top_section_window` 下的 `add_parliament` 和 `have_parliament`，由 `DefaultConfirm` 确认。符合资格时，小地图旁显示入口与席位数。[议会窗口](../godot/scenes/game/binders/eu4_parliament_view.gd) 绑定 `interface/parliament.gui`，从 `parliament_window` 的 `start_issue` 打开 `select_new_issue_window`，在 `seats_listbox` 逐席查看和确认让步。窗口区分支持率和当月结案概率，展示生效收益与到期日。跨日后需重新确认。部分项目提示在中文 Mod 下仍回退为英文。详见[普通议会](GAMEPLAY_RULES.md#20-普通议会)。
- **天朝**。从小地图旁打开[天朝窗口](../godot/scenes/game/binders/eu4_celestial_view.gd)，点击已知朝贡国的盾徽可查看外交。在位国可确认颁行「资助庠序」或「昭告国号」，使用贤能的国家可在政府页确认强化政府。中华改革尚不可操作。详见[天朝规则](GAMEPLAY_RULES.md#21-天朝)。
- **主菜单**。联机读档错误提示指向当前 v18 格式，长提示避开底排按钮。缺少游戏目录时联机按钮使用英文回退，加载内容后优先采用游戏及 Mod 词条。
- **典型已验收场景**：
  - **分辨率与窗口拖动**：[`eu4_trade_view.gd`](../godot/scenes/game/binders/eu4_trade_view.gd) 使用 `coordinate_space = "baseline_1080"` 与 `layout_resolution.y >= rule.x` 适配高度分档；外交宣战/结盟/侮辱/伪造宣称在多尺寸下随根位置移动；[`eu4_war_overview.gd`](../godot/scenes/game/binders/eu4_war_overview.gd) 读取战分指针与数值偏移及 `moveable` 拖动开关。
  - **界面联动、事件窗与纵深面板**：战争盾牌按 `menubar.gui` 动画随底部日志开合上移；从主菜单进选国复用已绘制地图，首帧即可点选；省份历史按钮显示截止开局日的记录；单选交战陆军打开 `combat.gui`，战后弹出 `end_of_combat.gui` 战报；小地图四分类按钮打开 `minimappanel.gui` 纵向分类窗；财政破产及省份/贸易报错复用 `eu3dialog.gui` 确认窗；日志齿轮打开 `msg_filters.gui`；[`eu4_decisions_view.gd`](../godot/scenes/game/binders/eu4_decisions_view.gd) 接入决议页；[`eu4_event_window.gd`](../godot/scenes/game/binders/eu4_event_window.gd) 挂在 `game.gd` 常驻 `EventHost` 锚点，单人自动暂停并监听 `DIRTY_SCRIPT`。现行主干已接通稳定页叛军与灾难子视图（[`eu4_rebels_subview.gd`](../godot/scenes/game/binders/eu4_rebels_subview.gd)、[`eu4_disasters_subview.gd`](../godot/scenes/game/binders/eu4_disasters_subview.gd)，直绑 `countrystabilityview.gui`）、科技页与省窗思潮抽屉/种田三按钮（[`eu4_country_institutions.gd`](../godot/scenes/game/binders/eu4_country_institutions.gd)、[`eu4_province_institutions.gd`](../godot/scenes/game/binders/eu4_province_institutions.gd)）、原版经济分类思潮地图模式（`I` 键轮换与色阶渲染）、任务树（[`eu4_missions_view.gd`](../godot/scenes/game/binders/eu4_missions_view.gd) 解锁 `tab_missions`，含 5 列原版网格、10 项箭头子控件、`missionicons_*.gfx` 与 `provinces_to_highlight` 悬停高亮）、殖民面板 `colonisationpanel.gui`、时代面板（[`eu4_ages_view.gd`](../godot/scenes/game/binders/eu4_ages_view.gd) 直绑 `ages_view.gui`）、政府页专制主义槽位与文化晋升区（[`eu4_culture_subview.gd`](../godot/scenes/game/binders/eu4_culture_subview.gd) 直绑 `countrygovernmentview.gui` `cultures_window`）、政府改革窗（[`eu4_government_reforms_view.gd`](../godot/scenes/game/binders/eu4_government_reforms_view.gd) 直绑 `countryreformview.gui`，含逐层候选与选中修正说明、`horizontal = 2` 横向列表声明归一、进度条、确认对话框及备用 `UiSpec` 窗；顶栏 `government_reforms_button`/`government_reforms_progress` 进度与政府页 `government_type_icon` 五类政体图标帧，其中神权/原住民按五帧美术互补定位且尚未经原版实机核对）、阶级主页与特权弹窗（[`eu4_estates_view.gd`](../godot/scenes/game/binders/eu4_estates_view.gd) 直绑 `countryestatesview.gui` 与 `estate_privileges.gui`）、神圣罗马帝国与选侯投票弹窗（[`eu4_hre_view.gd`](../godot/scenes/game/binders/eu4_hre_view.gd) 直绑 `hre.gui`、[`eu4_hre_vote_dialog.gd`](../godot/scenes/game/binders/eu4_hre_vote_dialog.gd) 直绑 `hre_vote.gui`）、教廷面板（[`eu4_papacy_view.gd`](../godot/scenes/game/binders/eu4_papacy_view.gd) 直绑 `papacy.gui`）、`menubar` 右下角浮条入口（[`eu4_minimap.gd`](../godot/scenes/game/binders/eu4_minimap.gd) `f_button_1` 教廷 / `f_button_2` 神罗）、Macrobuilder 入口（[`eu4_macrobuilder.gd`](../godot/scenes/game/binders/eu4_macrobuilder.gd) `papal_button` / `hre_button`）与 `provinceview` 帝国省份按钮（[`eu4_province_window.gd`](../godot/scenes/game/binders/eu4_province_window.gd) `hre_button`）、舰队护航按钮与贸易节点选单（[`eu4_fleet_view.gd`](../godot/scenes/game/binders/eu4_fleet_view.gd) `unitpanel_main.gui` + [`eu4_naval_mission_view.gd`](../godot/scenes/game/binders/eu4_naval_mission_view.gd) `navalmissions.gui`）以及顶栏真实时代状态与灾难警报（时代、灾难、专制主义、文化晋升、阶级、政府改革、神罗、选侯投票、教廷与舰队护航在无原版资产时均提供 `UiSpec` 可交互备用界面）。
  - **动态殖民领与外交吞并界面**：会话为运行时新增动态国家按 `max_id + 1` 追加渲染编号（不重排旧编号），新殖民领领土即时刷新政治地图 256 宽配色 LUT；地图排字为殖民领生成首都标签与完整本地化合成国名标签（领土不足时在首都附近海面合成），战争迷雾可见性掩码按最大渲染编号开表并按 render id 裁剪，未探索殖民领的省份、国名与标签不泄露。[`ui_flag_cache.gd`](../godot/ui/runtime/ui_flag_cache.gd) 为无静态 `gfx/flags/<tag>.tga` 的殖民领合成并缓存半拼旗（左半母国旗面、右半殖民领配色，无母国旗则整面纯色）。属国页 [`eu4_subjects_view.gd`](../godot/scenes/game/binders/eu4_subjects_view.gd) 直绑 `countrysubjectsview.gui`，展示殖民区、关税、动态标识、半拼旗及吞并进度/暂停原因/预计完成日期，并复用 `subject_interaction_window` 原版模板发起/取消吞并；外交页 [`eu4_diplomacy_page.gd`](../godot/scenes/game/binders/eu4_diplomacy_page.gd) 在 `influence` 行动组展示原版 `ANNEXVASSAL`/`CANCELANNEX` 行并按本国影子世界本地报价；错误码映射到原版本地化文案，无原版资产时提供 `UiSpec` 备用操作。
  - **联机原版窗口链路**：`frontend.gui` / `matchmaking.gui` / `multiplayer_menu.gui`（已修复缩放与嵌入底框；直连开房与加入；原版地址栏兼容 `host:port`、`relay://host:port[/CODE]` 与 `relays://host:port[/CODE]` URI；[`game_session.gd`](../godot/autoload/game_session.gd) 自动过滤 `169.254.x.x` 链路本地地址并接收 `--host` / `--join` / `--tls-ca` 启动参数）、[`country_select.gd`](../godot/scenes/country_select/country_select.gd)（420 行 ≤ 450）+ [`lobby_multiplayer.gd`](../godot/scenes/country_select/lobby_multiplayer.gd)（多人选国大厅、`Source::CleanSave` 干净 v18 存档开房、大厅 `LimitedLedger` 开关、移除原生灰框 `AcceptDialog` 改由大厅聊天栏输出房间地址 + `StockDialog.open_notice` 提示；大厅聊天与校验面板展示 6 位房间码并支持复制房间码）、[`multiplayer_menu.gd`](../godot/scenes/main_menu/multiplayer_menu.gd) 以 F2 打开独立 `UiSpec` 中继对话框 [`lobby_relay_dialog.gd`](../godot/scenes/main_menu/lobby_relay_dialog.gd)（地址、6 位房间码、TLS 开关、URI 预览与复制、DNS/IPv6/端口校验）且不改动原版 `.gui` 静态控件、`chat.gui`（[`multiplayer_chat.gd`](../godot/scenes/game/binders/multiplayer_chat.gd) 局内聊天）、`menubar.gui` + `ingamelobby.gui`（[`multiplayer_players.gd`](../godot/scenes/game/binders/multiplayer_players.gd) 玩家列表、踢人、原席归还、掉线 AI 接管、旁观者上帝视野切国与自由视角，以及主动重同步；已退役旧 14 域 OOS 弹窗）。
  - **汉化 Mod 解码与字体默认色修复**：[`encoding.rs`](../crates/augustus-eu4/src/encoding.rs) 统一使用 `Utf8OrWindows1252` 解码（剥离 UTF-8 BOM 后优先按 UTF-8 解析，失败回退 Windows-1252，同时兼容原版与汉化 Mod）；[`asset_bridge.rs`](../crates/augustus-godot/src/asset_bridge.rs) 读取 `.gfx` `bitmapfont.color` 默认字体色，修复事件羊皮纸等深色文字场景的字体显色。
  - **高频面板、3D 舰船与动态音频**：
    - **Macrobuilder**：`macrobuildinterface_override.gui` + `macrobuildinterface.gui`（[`macrobuilder.rs`](../crates/augustus-godot/src/macrobuilder.rs)、[`eu4_macrobuilder.gd`](../godot/scenes/game/binders/eu4_macrobuilder.gd)），含 8 个生产/内政页（`land`/`navy`/`core`/`missionary`/`autonomy`/`culture`/`building`/`development`）+ 外交页（`diplomacy` 4 子类），支持单趟批量报价与地图点击联动。
    - **Ledger 总账**：`ledger.gui`（[`ledger.rs`](../crates/augustus-godot/src/ledger.rs)、[`eu4_ledger.gd`](../godot/scenes/game/binders/eu4_ledger.gd)），含 5 大章节（`Country`/`Military`/`Economy`/`Trade`/`Relations`）7 页总账与 20 行（`WINDOW_ROWS = 20`）虚拟滚动池。
    - **3D 舰船与动态音频**：[`assets/ships.rs`](../crates/augustus-eu4/src/assets/ships.rs) + [`ship_assets.rs`](../crates/augustus-godot/src/ship_assets.rs) 接入 `gfx/models/ships/*.asset` 3D 舰船模型与航行/海战动画（共享异步读取、分帧构建与点击选中）；[`assets/music.rs`](../crates/augustus-eu4/src/assets/music.rs) 解析 `songs.txt` 战时（`is_at_war`）/殖民（`num_of_colonists`）加权选曲，并补齐高频交互音效。
    - **通用列表运行时能力**：[`UiListController`](../godot/ui/runtime/ui_list_controller.gd) 在初始化绑定 `ScrollContainer` 模板时自动执行跨轴负偏移扩边（通用适配原版及 Mod 列表，无需页面硬编码坐标），并通过 `fit_template_overlap` 处理重叠模板盒水平间距压缩；[`UiStockList`](../godot/ui/runtime/ui_stock_list.gd) 支持隐藏滚动条模式（`SCROLL_MODE_SHOW_NEVER` / `SCROLL_MODE_DISABLED` 保持滚轮可用且杜绝超界滚动条外溢）。
    - **红线清债**：完成省窗建造菜单（[`eu4_province_build_menu.gd`](../godot/scenes/game/binders/eu4_province_build_menu.gd)）、理念页 VFS、舰队兵牌国旗、选国页与小地图模板字典只读清债，清零全仓 GDScript 裸 `§` 色码与 [`eu4_colonial_window.gd`](../godot/scenes/game/binders/eu4_colonial_window.gd) 红线。

---

## 2. 效果源文件驱动核验（含运行时统一编译收口）

[`fx.rs`](../crates/augustus-eu4/src/interface/fx.rs)（含 `discovery.rs`/`legacy.rs`/`masked_flag.rs`/`arrows.rs`）负责 EU4 FX 源文加载、Includes 与参数提取；[`crates/augustus-godot/src/fx/`](../crates/augustus-godot/src/fx/mod.rs)（13 个模块，合并 `hlsl_lower.rs`）负责动态 `.gdshader` 发射（另有 29 个静态手写 `.gdshader`/`.gdshaderinc` 位于 `godot/`，如地图水墨、兵牌与按钮状态着色器）；[`fx_shader.gd`](../godot/ui/runtime/fx_shader.gd) 通过 `candidate()` 哨兵 uniform 校验及 headless 回退统一编译（`augustus-eu4` 侧 0 行 `.gdshader` 源码，由 `scripts/check_architecture.py` 机械守护）。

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

> **CI 自动化边界**：公共 CI 通过 `scripts/godot_ci_check.py`（`ui mechanics check`）自动守护 `Baseline1080`+`origo`+缩放+`Viewport.push_input`、TGA `normal` 纹理热区与 `bitmapfont` 默认色机制；具体 EU4 面板布局不做逐面板像素回归，仍以「修改测试声明检查控件与点击区域跟随」结合实机截图验收。

在 EU4 1.37.5 素材、Godot 4.7.2 Vulkan Forward+、GUI Scale `1.0` 下，以早期基线 `53d2f3c` 为像素对照，并配合「移动测试声明看点击区域是否跟随」与实机专项验证：

| 场景 / 维度 | 屏幕像素对比与行为表现 | 点击命中与专项验证结论 |
|---|---|---|
| 音频设置（1920×1080） | 全图 **0 像素**差异（27 个共有可见控件一致） | 主音量 80 / 音乐 65 / 音效 36 显示一致 |
| 视频设置（1920×1080） | 仅 VSync 迁移区及右侧列表 **5,435 像素**变化，其余 **0** | 两侧 VSync 开关、GUI Scale `+` 均生效，列表滚动后 `Particles` 完整可见 |
| 建筑选择小版（1920×813） | 全图 **0 像素**差异（Castle 位于 `(502,607)` 48×48） | `Back (639,770,79,31)` 内 `(717,785.5)` 命中、外 `(720,785.5)` 不命中 |
| 建筑选择大版（1920×1080） | 全图 **0 像素**差异（Castle 位于 `(502,877)` 48×48） | `Back (639,1041,79,31)` 内 `(717,1056.5)` 命中、外 `(720,1056.5)` 不命中；接入 FX 后不可买建筑覆盖原版 `cannot_select`，改模板偏移后点击区同步移动 |
| 贸易商人交互（1080 高） | 高度分档 `899/900/1079/1080` 选普通/大/大/超大；改门槛 1040 跟随切换 | 波尔多 `Collect (0 → 0.565)` → 改派香槟 → `Recall` 归零全部鼠标实操通过 |
| 战争盾牌与底部日志 | 日志关闭时顶部 y=`1000`（1080P）/ `804`（900P 120%），打开时上移至 `890` / `672` | 上移后旧坐标无效、新位置打开战争总览（注：900P 120% 下日志左侧 3 个筛选按钮按原版 −1325 右锚出屏属原版声明行为） |
| 选国首帧与森林雾色 | 首帧（233/156 ms）即可点省 90；正交相机修正并行视线后，芬兰针叶林 RGB 中位数 `(75,81,85) → (56,63,31)` | 倾斜相机远侧树冠仍保留原版距离雾；南北木框不叠雪；行军箭头子像素亮度 `0.219 → 0.468`；巴黎阴影 96 帧相位漂移 `0.6674 → 0.0026` 纹素 |
| Mapfont 冷开局与山坡裁切修复 | 修复冷开局 Mapfont 加载失败与回退字形被山坡裁切 | 涉及 `asset_bridge.rs`、`game_session.gd`、`map_ink.gdshader`、`map_names.gd` |
| 地图局部脏刷新 | 256 宽 60 KB 政治调色板 LUT + `refresh_dirty_provinces` 局部更新（消除 5632×2048 44 MB 全图重传） | 实机 EU4 验收单省占领更新 P95 **10 μs**、割让更新 P95 **59 μs**（远低于 `< 2 ms` 预算）；月度 3,500 省自治度衰减触发 **0 次**纹理上传 |

---

## 4. 尚未接入或局部保留的原版余项清单

以下列明**仍未完整接入**或**参数仍为项目内置常量**的项目（已修复的贸易分档、战争总览指针偏移、`msg_filters.gui`、破产/省份/贸易复用 `DefaultConfirm`、决议页、`eu4_event_window.gd` 事件窗、Macrobuilder、Ledger、3D 舰船模型、大厅外交关系行模板、属国吞并与殖民领展示、外交页吞并入口、中继大厅/对话框、舰队面板 `embarked_unit`/`naval_units`/`unitstrength_ship`、`navy_combat_mapicon`、`mapicons.gui` 四类根图标、政府改革窗与备用 `UiSpec` 窗、顶栏政府改革进度、政府页五类政体图标帧、财政 `linechart.shader` 与全场景红线清债已从余项移除）：

1. **未接入或局部手工的界面声明**：
   - **低分辨率与局部混合**：`settings_dialog.gd` 新增的 VSync 行部分固定定位（无同名原版行）；[`eu4_minimap.gd`](../godot/scenes/game/binders/eu4_minimap.gd) 已支持 10 种地图模式与 `eu4_minimap_category_modes.gd` 四分类列表，但部分颜色常数仍待与原版配置对齐。
2. **原版 FX / `defines.lua` 参数**：
   - **未接 UI/地图 FX**：肖像 `portrait.shader`（项目当前无对应入口与肖像场景，保留为余项）、书签推荐光晕透明度曲线（原精灵未声明曲线，保留项目动画）、全屏后处理链（`downsample`/`bloom`/`restorescene`）、独立 `sky.shader`、`traderoute.shader`、`particle.shader` 及舰船尾流（注：`strait_marks.gdshader`、`eu4_message_flash.gdshader` 等静态着色器与 3D 舰船模型已在 `godot/` 落地）。
   - 地图光照、小地图单位颜色、冬季强度、省名绘制距离和细节距离已全部经共享 [`lua_defines.rs`](../crates/augustus-eu4/src/script/lua_defines.rs) 动态读取，并支持 `common/defines/*.lua` 补丁覆写。
3. **尚未按名接入的原版 `.gui` 系统**：政府机制与信仰资源的数据解析、支持性检查、只读查询 RPC、调试协议与 MCP 操作已接入，但原版机制条、交互模板、独立机制面板 UI，以及原版 `countryreligionview.gui` 的机制条/交互模板与信仰资源面板模板（`countryreligionview`、各宗教 `specific_window`、`personal_deity`、`fervor_specific_window`、`powers`、守护者/神祇/信条模板、`holy_orders_view` 等）与桥接层会话信仰读模型、GDScript 信仰面板均暂缓未接入（待后续单独实机接入）；宗教页现有背景、主副教名称/图标、统一度与传教士/传教操作保持可用。国家政策的数据解析、支持性检查、只读查询 RPC、调试协议与 MCP 操作已接入，但原版 `countrydecisionsview.gui` 的政策子窗（`policies_window`）、选择窗（`new_policy_window`）与选择 checkbox（`decision_checkbox`）仍保持裁剪暂缓恢复，桥接层未提供政策读模型与 GDScript 政策面板；普通议会已接入，特殊议会暂缓。（任务树、殖民面板、Macrobuilder、Ledger、阶级与特权、政府页文化晋升、政府改革窗 `countryreformview.gui`、顶栏政府改革进度与政府页五类政体图标、神罗与选侯投票、教廷、舰队护航选单、属国吞并与殖民领展示、外交页吞并动作及中继大厅/对话框已接入）。
