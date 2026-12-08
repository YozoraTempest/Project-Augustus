# Project Augustus 分阶段路线图（Roadmap M0–M3）

> **文档状态**：正式基线（v1.0）
> **配合规范**：架构约束见 [ARCHITECTURE.md](./ARCHITECTURE.md)；M0 原子拆解见 [M0_PLAN.md](./M0_PLAN.md)。
> **总体节拍**：**先止血恢复对局可玩性与架构边界（M0） → 打通内政与经济闭环（M1） → 补齐外交/海陆军事/发展差异化深度（M2） → 抽离独立 `augustus-engine` 并开放完整 Mod 与脚本生态（M3）**。

---

## 路线图总览

```mermaid
flowchart LR
    M0["M0 止血重构与可玩基线\n清理128空壳 · 恢复对局\n拆分桥接 · 通用UI运行时 · SaveCodec v1"]
    M1["M1 内政与经济闭环\nCommand+Modifier骨架 · 君主点数/稳定/核心化\n生产/要塞维护/贷款 · 和平期AI"]
    M2["M2 核心大战略深度扩展\nA.多边外交与联盟\nB.海陆完整军事\nC.科技/理念/宗教文化/贸易"]
    M3["M3 引擎沉淀与Mod生态\n独立augustus-engine · 多层ContentStack\nLua defines · Trigger/Effect · scripted_gui · 多书签"]

    M0 --> M1 --> M2 --> M3
```

---

## M0：架构止血、可玩性恢复与边界收敛

### 1. 目标
彻底清理 128 个 0 业务接入的 EU4 `.gui` 空壳文件，第一时间恢复对局全套可玩闭环，收口跨语言越界与内存泄漏，建立“通用声明式 UI 运行时 + 薄 Binder + `ContentStack` + 清洁 `SaveCodec` v1 + 防回归 CI 护栏”的健康工程基线。

### 2. 核心交付件
1. **清理债务与立即恢复对局可玩性**：
   - 删除 `godot/ui/eu4/{interface,mounted,government_mechanics}/` 下 128 个静态空壳脚本与 38 个预览 `.tscn`（共 9,509 行死代码），删除孤儿 `eu4_ui_preview.*` 与 `scenes/new_game/*`（保留 `godot/ui/eu4/shell/` 供 Rust 测试夹具使用）。
   - 在 `godot/scenes/game/game.{gd,tscn}` 立刻恢复完整对局可玩操作（日期/暂停/倍速、财政/人力、省份详情/建造/招募、军队编组/行军/撤退/解散、宣战/和谈、存读档/设置/主菜单）。
2. **核心纯净性与清洁存档**：
   - `augustus-core` 引入统一 `Command` 与结构化 `CommandError`（剥离硬编码中文错误文案与 `Country` 中的 EU4 图标/展示字段）。
   - 将 `SaveEnvelope` / `SaveCodec` 收归 `crates/augustus-core/src/save.rs`，一次性重置清洁 `SAVE_SCHEMA_VERSION = 1`，删除 v1–v10 迁移代码与 `uses_unified_military`，并接入 `augustus-cli` / `mcp`。
3. **`ContentStack` 骨架与内容解析收口**：
   - 在 `crates/augustus-eu4/src/content.rs` 建立统一 `ContentStack`（M0 单目录 Base 层实现 + 预留 DLC/Mod 覆盖层与 `replace_path` 单元测试）。
   - 合并两套本地化解析器、合并 Rust/GDScript 两套 DDS 解码器、将 `.fnt`/书签/DLC/目录校验收归 `augustus-eu4`。
4. **拆分 `旧地图桥接对象` 与缓存修复**：
   - 拆分为 `AugustusSession`、`AugustusMapRenderer`、`AugustusAssetBridge`。
   - 修复 UiSession::documents 无去重内存泄漏、main_menu.gd 重复创建旧地图桥接对象与 country_select.gd 临时纹理缓存失效。
5. **通用声明式 UI 运行时 + 薄 Binder + 首批垂直切片**：
   - 补齐 `OverlappingElementsBox` / `CheckBox` / `Scrollbar` / `EditBox` 基线排版 / 点击穿透等通用控件语义，将 `country_select.gd` 从 1,509 行瘦身至 < 400 行。
   - 淘汰 `mock.rs` 假 `"0"`，建立 `UiView` 缺失控件容错协议并预留 `scripted_gui` 挂载钩子。
   - 以薄 Binder 替换对局首批切片（顶栏/时钟/省份主视图），其余对局面板保持可玩过渡态。
6. **防回归护栏**：新增桥接层集成测试、Godot headless 端到端冒烟脚本与架构守卫检查并接入 `.github/workflows/ci.yml`。

### 3. 量化验收标准
- **死代码清零**：`godot/ui/eu4/{interface,mounted,government_mechanics}` 目录彻底移除；全仓 0 个孤儿玩法脚本；`country_select.gd` 代码行数 **< 400 行**。
- **跨语言零越界**：架构守卫脚本确认 `godot/` 下 **0 处** `FileAccess` 读取 EU4 `.txt`/`.dlc`/`.dds`/`.fnt`/`.yml`；`crates/augustus-core` 下 **0 处** UI 图标字段或面向玩家硬编码中文错误文案。
- **完整可玩闭环**：从启动器进入 1444 对局，无报错完成“暂停/1×–8× 倍速 → 造建筑 → 招兵/取消 → 合拆编/解散 → 行军/撤退 → 宣战 → 作战/占领/围城 → 割地和谈 → 存档并读档续玩”。
- **内存与缓存**：选国大厅连续点击切换 20 个不同国家，`AugustusAssetBridge` 文档缓存条目数保持稳定（无重复追加）。
- **自动化全绿**：`cargo fmt/clippy/test` 全绿；`augustus-godot` 与 `augustus-cli` 存档往返测试通过；CI 中 Godot headless 导入 + 冒烟测试 + 架构守卫全绿。

### 4. 明确不做（Non-Goals）
- 不新增任何新大战略游戏机制（不做君主点数/贸易/海军/事件/理念生效）。
- 不挂载任何无核心数据支撑的新 EU4 `.gui` 装饰窗口。
- 不支持多书签开局（锁定 1444.11.11），不加载第三方 Mod 文件系统层，不实现 Trigger/Effect 脚本或 Lua `defines` 求值器。
- 不做地图纹理脏矩形局部刷新（仅预留接口签名）。

### 5. 本阶段沉淀回引擎底座的共性能力
- 确立 `ContentStack` 虚拟文件系统契约、统一 `Command`/`CommandError` 执行框架、清洁 `SaveCodec` v1 容器、通用声明式 `UiRuntime`/`UiView` 容错绑定运行时与 `scripted_gui` 挂载口。

---

## M1：内政与经济闭环（最小可玩大战略循环）

局内 UI 按 [响应式 UI RFC §7.2 的五条 M1 防返工铁律](./RFC_REACTIVE_UI.md#72-m1-阶段-ui--binder-编写防返工铁律可直接派发给-m1-codex-worker)交付薄 Binder，为 M1.5 迁移保留稳定的绑定与命令接口。

### 1. 目标
在 M0 稳固基线上，将“纯陆战沙盒”升级为**有资源取舍、有和平期建设与战时财政博弈、可稳定连玩数十年的最小完整大战略游戏闭环**。

### 2. 核心交付件
1. **`Command` 扩展与通用分层 `Modifier` 骨架（`augustus-core`）**：
   - 建立最小分层 `Modifier` 聚合管线（`Global -> Country -> Province`，支持加值/千分比乘数与来源追溯），供建筑、稳定度、自治度、战耗与后续科技/理念统一接入。
2. **君主点数与内政资源**：
   - 实现 ADM / DIP / MIL 君主点数池（基础产出 + 君主三围、上限、月结算与消耗）。
   - 实现稳定度（`-3..=+3`，含 ADM 提升稳定命令与税收/人力/叛乱风险修正骨架）、过扩与**核心化（Coring）**流程（割地后需消耗 ADM 与时间造核，不再零代价吞并）、省份自治度（影响税收与人力产出）。
3. **经济闭环补齐**：
   - `augustus-eu4` 解析商品基础价格（`common/prices/*.txt`）与生产/要塞/贷款核心常量。
   - `augustus-core` 实现**生产收入**、**要塞维护费**（含开/关要塞维护命令）、**陆军维护费滑条**（影响月军费与最大士气）、**贷款与利息/还款/破产**机制，以及和谈赔款基础项。
4. **和平期基础 AI（`augustus-core::world::ai`）**：
   - 复用玩家同源 `Command` 接口，让非玩家国家在和平期能：调整军费、偿还贷款、核心化新领土、按收益建造建筑、维持合理常备军并在实力占优时主动宣战，使 1444 世界持续运转。
5. **垂直切片 UI（薄 Binder，淘汰 `mock.rs`）**：
   - 顶栏 `topbar` 接通真实 ADM / DIP / MIL、稳定度、国库月收支净额与真实红/绿帧图标；彻底删除 `crates/augustus-eu4/src/interface/mock.rs` 假 `"0"` 表。
   - 省份面板接通“核心化按钮/进度、自治度、生产收入、要塞开关”。
   - 交付经济垂直切片窗口（收入/支出明细、陆军维护滑条、借贷/还款）。

### 3. 量化验收标准
- **核心模拟闭环**：新增核心单元测试 ≥ 60 个，覆盖君主点数结算、稳定度修正、核心化耗时/取消、自治度衰减、生产收入、要塞维护、维护费滑条、贷款/利息/破产、和平期 AI 决策与 `SaveCodec` 存读档一致。
- **20 年无头压力与确定性测试**：通过 `augustus-cli` 无头跑通 1444–1464（20 年）全自动推演，无 panic/NaN/负溢出；中途存档再读档续算至 1464，`SaveCodec::encode_json` 的最终输出与连续运行 **逐字节一致**。
- **假数据清零**：`crates/augustus-eu4/src/interface/mock.rs` 彻底移除；顶栏展示的 ADM/DIP/MIL/稳定度/国库/人力全部为真实模拟数据（未实现项如商人/水手/威望按 `UiView` 规则显式隐藏或标记 `—`）。
- **端到端可玩性**：玩家可连续游玩 20 年，完整体验“和平期降军费造建筑 → 攒点升稳 → 宣战借贷打赢割地 → 造核还贷”。

**自动化验收结果**

- `augustus-core` 共 **234** 项单测，相较 `6c0e8d6` 的 135 项净增 **99** 项。
- 六国合成世界和 EU4 1.37.5 原版全图均通过 7,305 天压测。游戏历法每年固定 365 天，第 3,652 天（1454.11.13）存读档后，两个场景均在第 7,300 天（1464.11.11）及第 7,305 天（1464.11.16）得到逐字节一致的存档。原版全图载入 974 个国家和 4,941 个省份，累计发生 610 场战争、完成 136 次造核和 121 项建筑、破产 328 次。
- 工作区构建、测试、格式、Clippy、架构检查和 Godot 4.7.2 无头导入及测试均已通过。20 年实机人工游玩留待维护者验收。

默认 `cargo test -p augustus-cli --test m1_twenty_year_determinism --locked` 运行合成场景。设置 `AUGUSTUS_EU4_DIR` 后，同一命令再运行原版全图场景。CLI 的 `headless-sim --game-dir <DIR> --years 20 --player FRA --save-at-year 10` 按游戏历法周年结束和存读档。

### 4. 明确不做（Non-Goals）
- 不做贸易节点流向与商人分配、不做通货膨胀之外的复杂货币政策。
- 不做同盟/附庸/多边参战/AE（排入 M2-A）。
- 不做海军/炮兵/将领/ZOC（排入 M2-B）。
- 不做科技研发、国家理念生效、宗教/文化转变（排入 M2-C）。
- 不做 HRE/天朝/教廷/阶层/任务树/事件脚本/多书签/Mod 挂载。

### 5. 本阶段沉淀回引擎底座的共性能力
- **分层 `Modifier` 聚合器与来源解释管线**（大战略引擎最核心的通用计算原语）。
- **通用资源池与定时进度任务抽象**（君主点数、造核/建造/招募共享统一进度与取消退款范式）。
- **经济/预算账本与 AI 决策同源 `Command` 框架**。

---

## M1.5：响应式 UI 基础设施

M1 内政经济闭环验收后、M2 外交与账本启动前，按 [响应式 UI RFC §7.1](./RFC_REACTIVE_UI.md#71-分阶段渐进演进路线图严禁推倒-m0严禁拖慢-m1) 落地通用 `UiNode` IR、响应式绑定和增量列表，并迁移 M1 的 UI 切片。

---

## M2：核心大战略深度扩展（五件套闭环交付）

### 1. 目标
围绕 EU4 核心战略纵深，按 **A → B → C** 三个子里程碑逐个攻克。**硬性准入原则**：每个子模块必须以 **“核心规则 + 单元测试 + 桥接快照/命令契约 + 垂直切片薄 Binder UI + AI 适配”五件套** 完整闭环交付，拒绝只写数据解析或只挂 UI 壳子的半成品合入 `main`。

### 2. 分模块核心交付件

#### M2-A：多边外交与联盟战争
- **规则与数据**：国家关系/好感度、外交官与外交冷却、同盟、军事通行权、附庸/属国基础版、宣战理由（CB）、多方参战与战争领导权、单独媾和、基础侵略扩张（AE）与包围网警告。
- **AI 与 UI**：和平期外交 AI（结盟/拆盟/宣战评估含双方盟友实力对比）；外交视图薄 Binder（基于 `countrydiplomacyview.gui`）与多方和谈界面。

#### M2-B：立体陆战与海陆联动
- **规则与数据**：将领招募与属性（火力/冲击/机动/围城）、地形与渡河战斗惩罚、炮兵兵种与后排火力/围城加成、要塞控制区（ZOC）、海军舰队（轻/重/桨/运输船）、海战基础结算、海峡封锁与陆军渡海运输。
- **AI 与 UI**：海陆协同与 ZOC 寻路；军队面板接入将领委任与炮兵/海军编组，地图渲染舰队标记与海峡状态。

#### M2-C：科技、理念、宗教文化与贸易
- **规则与数据**：ADM/DIP/MIL 科技研发与解锁（建筑/兵种/理念槽）、国家理念与理念组真正接入 M1 的 `Modifier` 管线（淘汰当前仅展示文案的状态）、省份宗教/文化容忍与传教/转文化、简化版贸易节点流向与商人引导/收税。
- **AI 与 UI**：AI 科技/理念选择与商人分配；科技/理念/贸易垂直切片薄 Binder（同步解锁顶栏商人、传教士、威望、水手等真实字段）。

### 3. 量化验收标准
- 每个子模块（M2-A / M2-B / M2-C）均满足：
  - 核心新增规则单测覆盖率覆盖全部正向与边界错误码；
  - `SaveCodec` 升级后完成跨版本迁移单测（自 M1 起正式维护可演进 Schema）与 30 年无头推演确定性校验通过；
  - 对应垂直切片薄 Binder 在 Godot headless 冒烟测试中通过，且在缺失任意 1 个可选控件的 Mod 夹具下不崩溃；
  - AI 能实际使用该模块全部核心机制（如 M2-A 实际拉盟友参战、M2-B 实际带将领与炮兵围城、M2-C 实际升级科技解锁新兵种）。

### 4. 明确不做（Non-Goals）
- 不做 DLC 级特化政体全覆盖（如 HRE 改革全套、天朝朝贡全套、教廷改革全套、革命时代）。
- 不做多人联机锁步同步与 Steam Workshop 自动下载管理。
- 不做完整 Clausewitz Event/Mission 脚本虚拟机（留待 M3）。

### 5. 本阶段沉淀回引擎底座的共性能力
- **多边外交关系图与联盟/多方战争状态机**。
- **陆海混合寻路与控制区（ZOC）图论约束引擎**。
- **数据驱动的科技树 / 理念槽 / 有向网络流（贸易图）通用计算原语**。

---

## M3：引擎沉淀、完整 Mod 生态与性能演进

按 [响应式 UI RFC](./RFC_REACTIVE_UI.md) 将通用 `UiNode` IR 迁入 `augustus-engine`，并为 Mod 和 `scripted_gui` 增加外置 JSON 绑定。

### 1. 目标
在 EU4 主干玩法跑通并验证全部通用原语后，正式抽离独立的奥古斯都通用大战略引擎底座，开放 EU4 第三方 Mod 生态、脚本化扩展能力与多书签支持，并完成渲染热路径优化。

### 2. 核心交付件
1. **正式抽离 `crates/augustus-engine`**：
   - 将 M0–M2 沉淀验证的通用原语（`ContentStack`、确定性 `Simulation`/`GameClock`/`RandomStream`、`Command`/`Event` 总线、分层 `Modifier` 引擎、`SaveCodec`、通用声明式 UI IR、`GameContentModule` 插件 trait、通用地图管线）迁入独立 `crates/augustus-engine`。
   - `crates/augustus-eu4` 成为标准可插拔游戏模块，并建立最小原生示例模块（验证引擎真正脱离 EU4 亦可运行独立小地图对局）。
2. **完整多层 `ContentStack` 与 EU4 Mod 加载**：
   - 解析 EU4 `.mod` / `descriptor.mod` 元数据、Mod 依赖顺序、文件级覆盖与 `replace_path` 目录截断。
   - 在启动器提供 Mod 勾选与加载顺序配置，支持主流 UI 改版 Mod 与全改地图 Mod 启动验证。
3. **受限脚本层与 `scripted_gui` 挂载**：
   - 引入沙盒化 Lua `defines` 求值器（替代当前 `defines.lua` 简单键值提取，兼容 Mod 修改 defines 表达式）。
   - 实现最小 Clausewitz Trigger / Effect 编译器与解释器，优先支撑**决议（Decisions）、基础事件（Events）与 `scripted_gui`**（直接接入 M0 预留的 `UiRuntime.register_dynamic_overlay` 钩子）。
4. **多书签历史回放**：
   - 解除 `START_DATE = "1444.11.11"` 硬编码限制，支持按所选书签或自定义日期动态回放省份/国家/外交/战争历史。
5. **地图渲染热路径优化**：
   - 实现 `AugustusMapRenderer::refresh_dirty_provinces(ids)` 局部脏矩形更新，替换当前每次占领/割地全图 5632×2048（44 MB）重绘上传。

### 3. 量化验收标准
- **引擎独立性**：`crates/augustus-engine` 对 `augustus-eu4` 零依赖，自带独立最小非 EU4 示例规则模块并跑通无头推演与存档往返测试。
- **Mod 兼容基线**：至少通过 3 类典型 EU4 Mod 测试夹具——① 纯 UI `.gui`/`.gfx` 布局改版 Mod（验证薄 Binder 容错）、② 数据与 `defines.lua` 改动 Mod、③ 含 `replace_path` 与基础 `scripted_gui` 的综合 Mod。
- **多书签验证**：至少 3 个原版书签（含 1444 与中后期书签）可正常开局、渲染并推进 1 年无错误。
- **渲染性能**：单省份占领变更触发的政治/归属纹理更新耗时降至 **< 2 ms**（相比全图 44 MB 重绘降低一个数量级以上）。

### 4. 明确不做（Non-Goals）
- 不承诺 100% 兼容 Paradox 全部冷门隐藏脚本效果（按真实主流 Mod 使用频次迭代白名单）。
- 不内置 Mod 编辑器或创意工坊客户端。

### 5. 本阶段沉淀回引擎底座的共性能力
- 完整独立发行的 **`augustus-engine`**（含 VFS/Mod 栈、确定性模拟内核、通用声明式 UI IR + 运行时、脚本化扩展钩子与高性能大地图渲染器），使奥古斯都正式具备承载 EU4 之外第二款大战略游戏模块的能力。
