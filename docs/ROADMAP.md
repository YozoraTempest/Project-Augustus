# Project Augustus 分阶段路线图（Roadmap M0–M5）

> **文档状态**：正式基线（同步至 `main` · M0–M4-D 与路线 A 服务端权威联机已全量合入）
> **配合规范**：架构约束与门禁见 [ARCHITECTURE.md](./ARCHITECTURE.md)；已实现玩法口径见 [GAMEPLAY_RULES.md](./GAMEPLAY_RULES.md)。

---

## 路线图总览

```mermaid
flowchart LR
    M0["M0 止血与基线 (已合入)\n清 128 空壳 · 三桥接类\nSaveCodec · CI 护栏"]
    M1["M1 内政与经济 (已合入)\nModifier 骨架 · 三点/稳定/造核\n生产/要塞/贷款 · 和平 AI"]
    M2["M2 大战略纵深与单轨底座 (已合入)\nA.多边外交 · B.立体陆海军事\nC.科技/理念/宗教/文化/贸易 · 单轨 UI/FX"]
    M3["M3 引擎抽离与 Mod 生态 (已合入 · PR #73–#88)\nA.augustus-engine/VFS · B..mod/defines\nC.脚本/scripted_gui · D.多书签/Mapfont/局部脏刷新"]
    M4A["M4-A 脚本破壁与原语沉淀 (已合入 · PR #90–#94)\n引擎 A 级原语 · 五速脚本优化\n57 键修正 · 宏/作用域/定点变量 · 威望正统 v6"]
    M4B["M4-B 纵深四闭环 (已合入 · PR #96–#105)\n叛军/分离主义 · 思潮与地图模式\n任务树 · 殖民闭环与红线清债"]
    M4C["M4-C Godot 联机大厅 (已合入 · PR #108/#112/#116–#118)\nN 人房间与大厅 · 断线重连与 AI 接管"]
    M4D["M4-D 高频 QoL 与清债 (已合入 · PR #109–#111/#113/#114)\nMacrobuilder · Ledger\nGUI 红线清债 · 3D 舰船/音乐"]
    RouteA["路线 A · 服务端权威 TCP v4 与专用服 (已合入 · PR #120–#127)\n增量同步/慢客合批 · MultiSeatFog 防开图\nQueryCache/LimitedLedger · augustus-server"]
    M5["M5 远期扩展\n阶级/时代/HRE/教廷/灾难\n殖民领 · 中继/NAT 穿透"]

    M0 --> M1 --> M2 --> M3 --> M4A --> M4B --> M5
    M3 -.-> M4C
    M4A -.-> M4D
    M4C --> RouteA --> M5
    M4D --> M5
```

---

## 1. 已合入阶段总览（M0–M2）

### M0：架构止血与工程基线（已合入）
- 彻底清理 128 个静态 `.gui` 空壳与孤儿场景，恢复 1444.11.11 完整可玩闭环，并将 `country_select.gd` 瘦身至 450 行以内。
- 将桥接层拆分为 `AugustusSession` / `AugustusMapRenderer` / `AugustusAssetBridge`；建立 `ContentStack`、统一 `Command`/`CommandError`、`SaveCodec` 清洁 schema 及双平台 CI 架构守卫。

### M1：内政与经济闭环（已合入）
- 落地分层 `Modifier` 聚合与来源追溯、ADM/DIP/MIL 君主点数、稳定度（`−3..=+3`）、过扩与造核、省份自治度、商品生产收入、要塞封存维护、陆军维护滑条、贷款/利息/破产及和平期 AI。
- 彻底淘汰 `mock.rs` 假 `"0"`，以薄 Binder 接通顶栏、时钟、省份与经济面板。

### M2：核心大战略纵深与单轨 UI/FX 底座（已全部合入）

| 子阶段 / 专项 | 已合入主干的核心能力 | 已知边界（详细数值见 [GAMEPLAY_RULES.md](./GAMEPLAY_RULES.md)） |
| --- | --- | --- |
| **M2-A 多边外交与战争** | 方向性好感、外交官与冷却、盟约、通行权、属国、CB、多方战争与领导权、独立媾和、AE 与包围网；外交页、宣战/盟友预览、战争总览与指定战争和谈 UI；和平外交 AI 与战时 AI | 不将已挂载控件等同于覆盖原版全部外交条款与特殊事件 |
| **M2-B 立体陆战与海陆联动** | 将领招募与委任、地形与渡河惩罚、炮兵后排作战与围城加成、6 条规则要塞 ZOC、4 类舰船造舰与水手池、海战与海峡封锁、运兵与登陆、海陆联动远征 AI；相关 Godot 面板与地图兵牌/海峡线 | 不覆盖原版全部海陆国策、随机脱离、海军学说、战利船、沿海经济封锁或自动运输 |
| **M2-C 科技、理念、宗教文化与贸易** | 三系科技升级与解锁、陆军型号选择与战斗中延迟换装、理念组与国家理念（M4-A 扩至 57 键，M4-B 扩至 71 键统一解析）、宗教统一度与传教、文化税收三档与转文化、贸易节点拓扑/收税/引导与商人 AI；`SaveCodec` 演进至 v7（含 `v1..v7` 迁移） | 思潮惩罚（`expects_institution`）已于 M4-B 接入，科技暂不计邻国折扣；理念不含政策/弃组/动态触发；传教费用为线性近似；文化未接文化联盟/晋升；贸易不含轻舰/贸易公司/迁港/旅程时间；威望与正统度闭环已于 M4-A 交付 |
| **模拟框架与无头验证** | 编译期日结计划（M2 30 节点，M3 32 节点，M4-B 36 节点）、常驻 Rayon 池（M4-A 迁入 `augustus-engine::compute`）、`lockstep.rs`（`PROTOCOL_VERSION=7` / `RULES_VERSION=6` / `RANDOM_VERSION=1` 服务于单机 `Local` 驱动、内容指纹与离线确定性校验）、`augustus-cli`（`headless-sim` / `scripts-audit` / `mcp` 13 工具）与独立专用服 `augustus-server`（`serve` / `probe`） | 联机已于路线 A 全面切换为服务端权威 TCP v4 增量同步，旧 `augustus-lockstep` CLI 已移除 |
| **UI 单轨与 FX/L10n 收口（#70/#71）** | 收口至 `poll_simulation()`/`world_committed` + `UiRefreshController` + 有界读模型 + `UiTooltipManager`（淘汰早期双轨订阅与旧桥接层）；会话共享 `ContentView`/`Arc<ContentStack>` 落实 `replace_paths`；13 个动态 `.gdshader` 发射器集中于 `augustus-godot/src/fx/` 并由 `fx_shader.gd` 统一编译（另有 29 个静态手写 `.gdshader`/`.gdshaderinc`）；玩家文案唯一英文/原版回退口径 | 已接与未接原版 `.gui` 清单见 [GUI与渲染现状及余项.md](./GUI与渲染现状及余项.md) |

> **测试与验证注记**：PR #132–#138 已建立轻量化四层公共 CI 与本机实资产护栏基线（详情见 [`CONTRIBUTING.md`](../CONTRIBUTING.md#4-提交-pr-前的本地门禁与四层测试基线)）：公共 CI 顺序运行 `check_architecture.py`、工作区构建/格式/Clippy、`cargo test --workspace --locked`（26 项公开契约测试：`augustus-engine` 10 + 书签解析 3 + 音乐目录 2 + `mini_eu4` CLI 4 + `mini_eu4` 房间权限与隐私 3 + `save_migrations` 4）、`augustus-sample` 自检及 `scripts/godot_ci_check.py`（使用 `tests/fixtures/{mini_eu4,audio}` 执行 `import` / `load check` / `audio check` / `session check` / `ui mechanics check` 5 项校验）；受信任本机另可通过 `scripts/verify_real_eu4.py --mode quick|full` 运行只读 EU4 实资产护栏（不进公共 CI）。同时保留**独立测试行为逐条审批**与“接口即测试面”原则，不做逐 EU4 面板像素回归、不引入 GUT/GdUnit4 重型插件、不在生产代码加测试专用跳过分支、不搭自托管真机 Runner 或每日定时 cron。

---

## 2. M3：引擎抽离、Mod 生态与性能演进（已合入 · PR #73–#88）

### 2.1 四子阶段实际交付内容

1. **M3-A · 独立 `crates/augustus-engine` 抽离与纯 Rust ZIP 内容栈**：
   - 抽离零 EU4/Godot 依赖的 [`crates/augustus-engine`](../crates/augustus-engine/Cargo.toml)，导出 `ModuleDescriptor`（无空壳插件 trait）及数据结构原语：`vfs::{ContentStack, ContentLayer, ZipLayer, ResolvedAsset, MAX_ENTRY_BYTES}`、`ui::{UiDocument, UiNode, UiOverlayPatch}`、`time`、`dirty::DirtyBits`、`save::SaveCodecError`；通用地图管线仍保留在 `augustus-eu4`。
   - 新增 [`examples/sample-module`](../examples/sample-module/Cargo.toml)（仅依赖 `augustus-engine`）验证引擎独立性、无头推演与存档往返；`augustus-core` 彻底剥离 `jomini` 依赖；地图模型与 `SoldierAssets`（`soldier_dlc.rs` / `assets/soldiers.rs`）统一经 Rust VFS 读取 DLC。
2. **M3-B · 多层 `ContentStack`、Mod 管理器与声明式 `defines.lua`**：
   - 落地 `augustus-eu4/src/assets/mods.rs`（`.mod`/`descriptor.mod` 解析、依赖拓扑排序、`replace_path` 截断）与 `assets/playset.rs`（`rusqlite` 只读 `launcher-v2.sqlite`），并在启动器提供 `mod_manager_dialog.gd` 进行 Mod 勾选与排序。
   - 落地 `augustus-eu4/src/script/lua_defines.rs` 声明式沙盒 Lua 求值器（受 Token/字符串拼接/递归深度预算约束），驱动 `defines.lua` 动态取数与补丁覆写。
3. **M3-C · 受限 Clausewitz 脚本层与 `scripted_gui` 动态覆盖**：
   - 在 `augustus-core/src/script/` 落地 `TriBool` 三值逻辑、受限 `EffectStmt` 效果集、独立 `RandomStream`、`MAX_EFFECT_STEPS`、`TimedModifier` 与 `SaveCodec` v5（`v1→v2→v3→v4→v5` 迁移链）；在 `augustus-eu4/src/script/` 落地编译器、Trigger/Effect、决议、事件、`event_modifiers` 与 `custom_gui`。
   - 接入 `eu4_decisions_view.gd` 决议页与 `eu4_event_window.gd` 事件窗（挂在 `game.gd` 常驻 `EventHost` 锚点，单人自动暂停，PR #87）；落地 `augustus/ui_overlays/*.json` 外置补丁、`apply_overlay_patches`、`UiRuntime.register_dynamic_overlay` 与 `ui_scripted_overlay.gd`，并接入 5 处原版宿主面板（PR #88）。
4. **M3-D · 多书签历史回放、Mapfont 修复与地图局部脏刷新**：
   - 落地 `DateBounds` 动态开局范围与多书签历史回放（PR #84），CLI/Godot/MCP 全面支持 `--start-date`、`--bookmark` 与 `--no-scripts`。
   - 修复冷开局 Mapfont 加载失败及回退字形被山坡裁切问题（PR #86）。
   - 落地 `AugustusMapRenderer::refresh_dirty_provinces` 与 256 宽 60 KB 政治调色板 LUT（PR #82），消除旧 5632×2048（44 MB）整图重传；实机 EU4 验收单省占领更新 P95 **10 μs**、割让更新 P95 **59 μs**（远低于 `< 2 ms` 预算），月度 3,500 省自治度衰减触发 **0 次**纹理上传。

### 2.2 明确不做（Non-Goals）

- 不承诺 100% 兼容 Paradox 全部冷门隐藏脚本效果（按主流 Mod 实际使用频次迭代白名单）。
- 不内置 Mod 编辑器或 Steam Workshop 客户端。

---

## 3. M4-A：引擎原语沉淀、脚本破壁与威望正统闭环（已合入 · PR #90–#94）

1. **`augustus-engine` A 级原语沉淀（PR #90）**：
   - 从 `augustus-core` 抽离 `rng::RandomStream`、泛型 `modifier::ModifierAccumulator<K, Scope, Source, F>`（零 `rust_decimal` 依赖）与 `compute`（Rayon 批处理 + `adaptive` 分包器）；`augustus-engine` 保持零 EU4/Godot/`jomini`/`rust_decimal` 依赖（放行纯 Rust `rayon`）。
   - `Simulation` DAG 与 `Lockstep` 暂缓抽离；`examples/sample-module` 已作为第二消费方接入 `RandomStream` 与 `ModifierAccumulator`。
2. **五速脚本脉冲性能优化（PR #91）**：
   - `ScriptIndex` 落地静态三值剪枝与按 `tag` 分桶，[`income.rs`](../crates/augustus-core/src/script/income.rs) 按次缓存脚本查询中的收入与贸易值，保持存档逐字节一致。
3. **`ModifierKey` 扩容与统一解析（PR #92 + #94）**：
   - [`ModifierKey`](../crates/augustus-core/src/modifier.rs) 扩容至 **57 个变体**并全部绑定真实玩法公式与 Tooltip 拆解；`IdeaEffect` 升级支持 `ModifierValue`（`Flat` + `Permille`），消除旧 `ideas.rs` 的 6 键硬截断，`event_modifiers` / `ideas` / `buildings` / `economy` / `religions` / `technologies` 共用统一解析器。
4. **脚本破壁、动态 `scripted_gui` 帧与审计工具（PR #93 + #94）**：
   - 参数化宏展开支持 `$PARAM$` 替换与 `[[PARAM]]` / `[[!PARAM]]` 条件内联，受深度 8（`MAX_MACRO_DEPTH`）与节点预算 4096（`MAX_MACRO_NODES`）保护。
   - 新增 `Overlord`、`EventTarget`、`GlobalEventTarget`、`any/all/every/random_country`、`neighbor`、`subject` 作用域与确定性迭代，`event_targets` 跨延迟事件与存档保留；`CustomGuiDef::frames` 替换硬编码 `frame=1` 并泛化省份宿主 `.gui` 扫描。
   - 新增 `augustus scripts-audit` 只读 CLI 子命令输出分类 Top-N 未知键与 Clean/Partial/Blocked 覆盖率；落地纯千分位 `i64` 定点脚本变量（`country_variables` / `province_variables`）及高频地域/外交/水手/科技语句；`.mod` 修复为 UTF-8 优先 + Windows-1252 回退解码。
5. **威望正统闭环与版本基线（PR #94）**：
   - 落地 `prestige_milli` 月度衰减（合入 `System::Politics`，仍维持 32 节点拓扑）、战斗/和谈威望来源、静态修正、`YearlyPrestige`/`PrestigeDecay`，以及 `legitimacy_milli`（`YearlyLegitimacy` 接入 `GlobalUnrest`/`DiplomaticReputation`、顶栏与宫廷 `election_info` Tooltip 拆解）。
   - 存档升级至 `SAVE_SCHEMA_VERSION = 6`（完整 `v1→v2→v3→v4→v5→v6` 迁移链），`RULES_VERSION = 5`、`PROTOCOL_VERSION = 6`、`RANDOM_VERSION = 1`。

---

## 4. M4-B：大战略耐玩度四件套与收口基线（已全量交付 · PR #96–#105）

1. **M4-B1 · 叛军与分离主义**：
   - 保留 `"REB"` 伪标签 + `RebelState` 派系映射 + 战术敌对/战斗配置双层抽象（零污染 `WarState`）；加载 50 份 `common/rebel_types/*.txt`（6 大行为抽象）。
   - 落地分离主义（`separatism`）与驻军镇压进 `province_unrest_breakdown`、`spawn_rebels`/`add_nationalism`、剿叛 AI、稳定页原版 `countrystabilityview.gui` 叛军面板（[`eu4_rebels_subview.gd`](../godot/scenes/game/binders/eu4_rebels_subview.gd)）与地图兵牌（隔离 `NATIVE_RAID_KIND` 仅地图显 `Native Uprising` 不入叛军面板）。
   - 新增 `DirtyDomains::REBELS`（`1 << 12`）、`System::Rebels = 407`、2 个叛军修正键（`YearsOfNationalism`、`HarshTreatmentCost`）与 3 条叛军命令（`HarshTreatment`、`AcceptRebelDemands`、`ProvokeRevolt`）。
2. **M4-B2 · 思潮、种田与思潮地图模式**：
   - 加载 `common/institutions/00_Core.txt`（8 大思潮）、开局历史回放 1444 封建制（376 国 / 1,723 省）、动态发源与月度传播（`System::Institutions = 209`）、10% 自治修正发展度拥抱门槛、`TechnologyLevel::expects_institution` 逐年递增科技惩罚、`DevelopProvince` 种田推思潮与和平 AI 拥抱。
   - 接通 `countrytechnologyview.gui`（[`eu4_country_institutions.gd`](../godot/scenes/game/binders/eu4_country_institutions.gd)）与 `provinceview.gui` 思潮抽屉/种田三按钮（[`eu4_province_institutions.gd`](../godot/scenes/game/binders/eu4_province_institutions.gd)）；新增原版经济分类思潮地图模式（`I` 键轮换、色阶渲染与小地图切换，[`institution_map.rs`](../crates/augustus-godot/src/institution_map.rs)）。
   - 新增 `DirtyDomains::INSTITUTIONS`（`1 << 13`）、7 个思潮/种田修正键（含 `DevelopmentCost`）与 `EmbraceInstitution`、`DevelopProvince` 命令。
3. **M4-B3 · 任务树**：
   - 复用 M4-A 同一脚本编译/宏/三值求值/执行管线（零第二套求值器）加载原版 228 份 `missions/*.txt`（1,422 分支 / 4,813 任务），补齐 `map_setup`、`was_tag`、地域名省份集合作用域（Trigger/Effect）、永久宣称/属国控制/计数语句。
   - 接通 `countrymissionsview.gui`（解锁 `tab_missions`、5 列原版网格与 10 项原版箭头子控件、`missionicons_*.gfx` 与 `provinces_to_highlight` 悬停地图高亮，[`eu4_missions_view.gd`](../godot/scenes/game/binders/eu4_missions_view.gd)）及和平 AI 月度领奖。
   - 新增 `DirtyDomains::MISSIONS`（`1 << 14`）与 `CompleteMission` 命令。
4. **M4-B4 · 母国直属殖民闭环与红线清债（殖民领留待 M5）**：
   - 加载 `common/natives/00_natives.txt`（7 组）、`00_colonial_regions.txt`（12 区）与气候修正；实现殖民者行程/派遣/召回/放弃（`System::ColonistTasks = 106`、`System::Colonies = 210`）、超上限二次维护费（`2*(1+k²)`）入 `BudgetForecast`/`MonthlyFinances` 与经济页。
   - 实现满 400 人口 [`colonial_goods.rs`](../crates/augustus-eu4/src/world/colonial_goods.rs) 确定性抽定商品、原住民起义复用叛军战斗管线（`NATIVE_RAID_KIND`）、满 1000 成城转化（母国核心/文化/宗教/自治度）与和平 AI 殖民；`TechnologyLevel` 新增 `colonial_range: u32`（与理念百分比 `ModifierKey::ColonialRange` 物理隔离）。
   - 激活 `colonisationpanel.gui` 进度与按钮、顶栏 `icon_settler`/`text_settlers`，彻底清偿 [`eu4_colonial_window.gd`](../godot/scenes/game/binders/eu4_colonial_window.gd) 全部 6 处 UI 硬编码红线违例；新增 `DirtyDomains::COLONIES`（`1 << 15`）、5 个殖民修正键与 3 条殖民命令（`SendColonist`、`RecallColonist`、`AbandonColony`）。
5. **M4-B 收口版本与验证基线**：
   - 日结 DAG 扩至 **36 节点**，`DirtyDomains` 用满 **16 位（bits 0..15）**，`ModifierKey` 与 `Command` 均扩至 **71 变体**；`SAVE_SCHEMA_VERSION = 7`（`v1..v7` 链式迁移，v1..v6 缺思潮旧档按存档日期回放历史思潮，`v7` 严格不回放）、`PROTOCOL_VERSION = 7`、`RULES_VERSION = 6`、`RANDOM_VERSION = 1`。
   - **1444→1454 十年默认脚本四件套确定性实测**：第 5 年 v7 存读档续算与直跑终档均为 `10,141,088` 字节、14 域指纹 100% 逐字节一致。
   - **`scripts-audit` 最新 FRA 开局基线**：事件 6,366 / 决议 516 / 任务分支 1,422 / 任务 4,813。

---

## 5. M4-C：Godot 多人联机大厅与 N 人直连锁步（已合入 · PR #108 / #112 / #116 / #117 / #118）

1. **共享传输层与 N 人房间协议（PR #108 / #112）**：
   - 抽离纯 `std::net`（零 `tokio`）共享锁步传输 crate [`crates/augustus-net`](../crates/augustus-net/Cargo.toml)，统一 `augustus-lockstep` 与 Godot 客户端的 TCP v3（`TCP_PROTOCOL_VERSION = 3`）线缆协议。
   - 支持 `1..N` 人类席位（上限 32）+ 旁观者实时封帧、32 字节重连令牌与原席重连、32 帧背压、2s/10s 心跳、256 KiB 分块检查点恢复（`Checkpoint::restore` 保留探索视野）与 14 域 `StateFingerprint::diff_domains` 失步定位。
2. **三态模拟驱动与联机权限隔离（PR #116）**：
   - `augustus-godot` 落地 `RuntimeDriver::{Local, NetHost, NetClient}` 三态模拟运行时与异步联机回执，保持 `poll_simulation()` / `world_committed` 单轨刷新。
   - 落实联机权限隔离：任何人类席位可暂停，仅房主可恢复推进与调速；联机模式下 ESC 菜单不冻结 `tree.paused`；联机局严格禁用 Debug IPC 与 `yesman`；联机模式下事件与消息弹窗仅在本地弹出、不触发全房全局暂停（单人局才自动暂停）。
3. **原版联机大厅与局内管理（PR #117 / #118）**：
   - 接入 `frontend.gui` / `matchmaking.gui` 直连开房与加入、[`country_select.gd`](../godot/scenes/country_select/country_select.gd)（415 行 ≤ 450）+ [`lobby_multiplayer.gd`](../godot/scenes/country_select/lobby_multiplayer.gd) 多人选国大厅与 `Source::CleanSaveV7` 干净 v7 存档开房。
   - 接入 `chat.gui`（[`multiplayer_chat.gd`](../godot/scenes/game/binders/multiplayer_chat.gd)）局内聊天、`menubar.gui` + `ingamelobby.gui`（[`multiplayer_players.gd`](../godot/scenes/game/binders/multiplayer_players.gd)）玩家列表/踢人/原席归还/掉线 AI 接管，以及 `eu3dialog.gui` / `stock_dialog.gd` 14 域 OOS 定位弹窗与重同步。
   - **关键边界**：首版联机基于直连 TCP v3（未加密，仅限可信局域网，建议使用独立房间密码），中继服务器与 NAT 穿透留待后续阶段。

---

## 6. M4-D：高频 QoL、视听补强与 GUI 红线清债（已合入 · PR #109 / #110 / #111 / #113 / #114）

1. **伴生模板与全场景 GUI 红线清零（PR #109 / #114）**：
   - `UiRuntime` 新增 `register_templates_from` 伴生模板只读登记，不修改已冻结的模板字典；清偿省窗建造菜单、理念页 VFS、舰队兵牌国旗、选国页与小地图模板字典只读修改及全仓 GDScript 裸 `§` 色码。
   - `scripts/check_architecture.py` 加固：规则 8 扩展至全 `godot/scenes/**/*.gd` 拦截循环 `.free()`/`.queue_free()`，规则 9 拦截 `godot/scenes/` 裸 `§` 色码字面量。
2. **3D 舰船模型与动态音乐音效（PR #110 / #111）**：
   - [`assets/ships.rs`](../crates/augustus-eu4/src/assets/ships.rs) 与 [`ship_assets.rs`](../crates/augustus-godot/src/ship_assets.rs) 接入 `gfx/models/ships/*.asset` 3D 舰船模型与航行/海战动画管线，支持共享异步读取、分帧构建与点击选中。
   - [`assets/music.rs`](../crates/augustus-eu4/src/assets/music.rs) 解析原版 `songs.txt` 实现战时（`is_at_war`）与殖民（`num_of_colonists`）加权选曲，并补齐高频交互音效。
3. **原版 Macrobuilder 与 Ledger 总账（PR #113 / #114）**：
   - Macrobuilder（[`macrobuilder.rs`](../crates/augustus-godot/src/macrobuilder.rs)、[`eu4_macrobuilder.gd`](../godot/scenes/game/binders/eu4_macrobuilder.gd)）：通过 `macrobuildinterface_override.gui` + `macrobuildinterface.gui` 接入 8 个生产/内政页（`land` / `navy` / `core` / `missionary` / `autonomy` / `culture` / `building` / `development`）及外交页（`diplomacy` 4 子类），支持单趟批量报价与地图点击联动。
   - Ledger（[`ledger.rs`](../crates/augustus-godot/src/ledger.rs)、[`eu4_ledger.gd`](../godot/scenes/game/binders/eu4_ledger.gd)）：接入 `ledger.gui` 五大章节（`Country`/`Military`/`Economy`/`Trade`/`Relations`）7 页总账与 20 行（`WINDOW_ROWS = 20`）虚拟滚动池。

---

## 7. 路线 A：服务端权威 TCP v4 联机与独立专用服（已合入 · PR #120–#127）

1. **多席迷雾防开图与席位增量同步（PR #123）**：
   - `augustus-core` 新增 `world/visibility.rs` `MultiSeatFog`（按人类席位与旁观视角隔离视野）与 `world/sync.rs`（席位基线 `AuthoritativeBaseline`、字段级增量 `AuthoritativeDelta` 与影子世界修补），从根源阻断开图信息泄露。
2. **TCP v4 二进制增量协议、慢客合批与权威房间引擎（PR #125）**：
   - `crates/augustus-net/src/v4/` 落地 `TCP_PROTOCOL_VERSION_V4 = 4`：`FrameTag` 控制帧（JSON `Message`）+ Deflate 二进制帧（`WireDictionary` + 字段掩码）、Per-Client `DeltaCoalescer`（`ClientSyncQueue` 慢客合批不拖全房）、超限/断线 32 字节令牌 Hot Resync（含 `last_event_seq` 事件补发）与 `AuthorityRoom` 统一房间引擎。
3. **按需只读 Query RPC 与竞技总账（PR #124 / #127）**：
   - `augustus-core/src/query.rs` 落地按需只读查询聚合与 `LedgerPolicy::{Standard, Limited}`；`crates/augustus-godot/src/session/query_cache.rs` 落地非阻塞 `QueryCache`（Stale-While-Revalidate），覆盖总账 7 页、外交 10 项报价与 acceptance tooltip、宏观外交、和谈表单/报价、贸易总览及权威 `MonthlyBudget` / `pending_option_masks`。
4. **瘦客户端切换与独立零 `tokio` 专用服（PR #126 / #127）**：
   - `RuntimeDriver::NetHost` 运行权威房间与房主 FoW 裁剪影子视图（存盘使用完整权威 `World`），`RuntimeDriver::NetClient` 彻底切换为零模拟瘦客户端。
   - 新增独立零 `tokio` / 零 `rmcp` 专用服务端 `apps/augustus-server`（`serve` 支持 `HostKind::Dedicated`、Room Operator、自动开局、定期干净 v7 自动存档；`probe` 提供 V1–V3 / V5 自动化验收），并从 `apps/augustus-cli` 移除旧 `augustus-lockstep` 与 `augustus-net` 依赖。
5. **实机体验与联机 UI 修复（PR #120 / #121 / #122 / #127）**：
   - PR #120 修复 `matchmaking.gui` 缩放与嵌入底框及大厅玩家行图标；
   - PR #122 移除原生灰框 `AcceptDialog`（改大厅聊天栏输出地址 + `StockDialog.open_notice`）并过滤 `169.254.x.x` 链路本地地址；
   - PR #127 新增联机大厅 `LimitedLedger` 开关与旁观者上帝视野切国，并退役旧 14 域 OOS 弹窗；
   - PR #121 在 `crates/augustus-eu4/src/encoding.rs` 统一 `Utf8OrWindows1252` 解码（兼容原版 Windows-1252 与汉化 Mod UTF-8），并修复 `bitmapfont.color` 默认字体色（事件羊皮纸黑字）。

---

## 8. M5 及后续规划边界

- **M5 · 远期扩展**：殖民领（Colonial Nations）、阶级（Estates）、时代（Ages）、HRE、教廷、灾难（Disasters）以及联机中继服务器 / NAT 穿透等留待 M5 分期推进。
- **架构演进前瞻**：关于早期模拟并行度与联机演进讨论的历史提案，参见 [模拟并行与联机架构革新方案](./模拟并行与联机架构革新方案.md)（当前现行框架以 [模拟与联机框架](./模拟与联机框架.md) 为准）。
