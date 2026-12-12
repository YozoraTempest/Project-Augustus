# Project Augustus 分阶段路线图（Roadmap M0–M5）

> **文档状态**：正式基线（同步至 `main@6f9c4d3` · M0–M4-A 已全部合入）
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
    M4B["M4-B 纵深四闭环 (待推进)\n叛军/分离主义 · 思潮\n任务树 · 殖民闭环"]
    M4C["M4-C Godot 联机大厅 (可并行)\nN 人锁步 · 重连与 OOS 定位"]
    M4D["M4-D 高频 QoL 与清债 (可并行)\nMacrobuilder · Ledger\nGUI 红线清债 · 视听"]
    M5["M5 远期扩展\n阶级/时代/HRE/教廷/灾难"]

    M0 --> M1 --> M2 --> M3 --> M4A --> M4B --> M5
    M3 -.-> M4C
    M4A -.-> M4D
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
| **M2-C 科技、理念、宗教文化与贸易** | 三系科技升级与解锁、陆军型号选择与战斗中延迟换装、理念组与国家理念（M4-A 已扩至 57 键统一解析）、宗教统一度与传教、文化税收三档与转文化、贸易节点拓扑/收税/引导与商人 AI；`SaveCodec` 演进至 v4（M4-A 已升至 v6，含 `v1..v6` 迁移） | 科技暂不计思潮/邻国折扣（留待 M4-B）；理念不含政策/弃组/动态触发；传教费用为线性近似；文化未接文化联盟/晋升；贸易不含轻舰/贸易公司/迁港/旅程时间；威望与正统度闭环已于 M4-A 交付 |
| **模拟框架与无头验证** | 编译期日结计划（M2 30 节点，M3 起 32 节点）、常驻 Rayon 池（M4-A 迁入 `augustus-engine::compute`）、核心锁步（现 `PROTOCOL_VERSION=6` / `RULES_VERSION=5`）、`augustus-cli`（`headless-sim` / `augustus-lockstep` TCP 双端 / `scripts-audit` / `mcp` 13 工具） | 锁步 CLI 用于确定性验证，Godot 联机大厅规划于 M4-C |
| **UI 单轨与 FX/L10n 收口（#70/#71）** | 收口至 `poll_simulation()`/`world_committed` + `UiRefreshController` + 有界读模型 + `UiTooltipManager`（淘汰早期双轨订阅与旧桥接层）；会话共享 `ContentView`/`Arc<ContentStack>` 落实 `replace_paths`；13 个动态 `.gdshader` 发射器集中于 `augustus-godot/src/fx/` 并由 `fx_shader.gd` 统一编译（另有 29 个静态手写 `.gdshader`/`.gdshaderinc`）；玩家文案唯一英文/原版回退口径 | 已接与未接原版 `.gui` 清单见 [GUI与渲染现状及余项.md](./GUI与渲染现状及余项.md) |

> **测试与验证注记**：PR #65 清理早期独立回归测试集后，`augustus-engine` 现保留 10 个核心单元测试（`save.rs` / `time.rs` / `vfs/tests.rs`）以验证引擎独立性，其余 crate 无单元测试；`augustus-cli headless-sim` 仍用于离线 20/30 年逐字节确定性核验，GUI 布局改动以「修改测试声明检查控件与点击区域跟随」结合同场景回归矩阵验收。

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

## 4. 下一阶段（M4-B / M4-C / M4-D 与 M5）

- **M4-B · 大战略纵深四闭环（下一核心阶段）**：叛军与分离主义（`separatism`、叛军起义与镇压、`spawn_rebels`）、思潮（`common/institutions/`、发源/传播/拥抱与科技惩罚）、任务树（`missions/` 解析与复用 M4-A 脚本引擎）与殖民闭环（殖民者派遣/增长/成城商品抽取、`colonisationpanel.gui` 激活）。
- **M4-C · Godot 多人联机大厅（可并行）**：抽离共享多端 TCP 传输协议（`1..N` 席位 + 观察者 + `Checkpoint` 断线重连），升级 `Local / NetHost / NetClient` 三态驱动并激活 `frontend.gui` 多人房间与 OOS 域定位提示。
- **M4-D · 高频 QoL、GUI 红线清债与视听补强（可并行）**：接入 `macrobuildinterface.gui` 与 `ledger.gui` 高频页，清偿存量 GUI 红线擦边项，并补强音频选曲与地图视听细节。
- **M5 · 远期扩展**：阶级（Estates）、时代（Ages）、HRE、教廷与灾难（Disasters）等机制留待 M5 分期推进。
