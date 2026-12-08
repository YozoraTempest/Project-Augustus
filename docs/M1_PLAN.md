# Project Augustus M1 内政与经济闭环工程拆解计划（M1 Execution Plan）

> **文档状态**：已拍板（Accepted v1.0 · 2026-12-08 · 基于 `main@6c0e8d6`）
> **配合规范**：架构约束见 [ARCHITECTURE.md](./ARCHITECTURE.md)；全局路线图见 [ROADMAP.md](./ROADMAP.md)；响应式 UI 演进与 M1 防返工铁律见 [RFC_REACTIVE_UI.md](./RFC_REACTIVE_UI.md)；协作门禁见 [CONTRIBUTING.md](../CONTRIBUTING.md)。
> **M1 总原则**：**先在 Wave 1 并行完成 UI 运行时微加固/门禁与核心分层 `Modifier` 底座，再串行打通“君主点数/内政 → 经济/贷款/赔款”核心规则，随后并行收口“存档 Schema 演进 + 和平期 AI”与“垂直切片薄 Binder UI”，最后以 20 年无头确定性压测完成 M1 出口验收；每个 WP 对应 1 个可独立过双平台 CI 合入 `main` 的原子 PR。**

---

## 1. M1 目标、范围边界与 `main@6c0e8d6` 真实基线

### 1.1 M1 阶段目标（对齐 [ROADMAP.md](./ROADMAP.md#m1内政与经济闭环最小可玩大战略循环)）

将当前已跑通陆战/围城/割地的 M0 沙盒，升级为**有资源取舍（ADM/DIP/MIL）、有和平期建设与战时财政博弈（生产、要塞、维护费滑条、借贷/破产、和谈赔款）、有完整和平期与战时财政 AI、可连续稳定游玩 20 年（1444–1464）的最小大战略内政与经济闭环**。

玩家端到端核心体验闭环：
> **和平期调低军费 / 停用非边境要塞攒钱造建筑 → 积累君主点数提升稳定度 → 宣战后拉满军费并视需借贷打赢战争 → 割地并索取和谈赔款 → 消耗 ADM 核心化新领土、压自治度、偿还贷款 → 进入下一轮扩张周期。**

### 1.2 明确不做（M1 Non-Goals）

严格遵守 `docs/ROADMAP.md` 与 `docs/RFC_REACTIVE_UI.md` 的阶段边界，以下内容**严禁**混入任何 M1 PR：

- **经济与货币**：不做贸易节点有向流向、商人分配、贸易船保护、通货膨胀外的复杂货币政策（排入 M2-C）。
- **外交**：不做同盟、附庸、军事通行权、多方参战、单独媾和、侵略扩张（AE）与包围网（排入 M2-A）。
- **军事**：不做将领招募与属性、地形/渡河战斗修正、炮兵兵种、要塞控制区（ZOC）、海军舰队与渡海（排入 M2-B）。
- **发展与文化**：不做科技研发升级、国家理念生效、宗教传教/容忍、文化转变、顾问雇佣与在职加成（排入 M2-C；开局静态展示保持原样）。
- **特化机制与生态**：不做 HRE / 天朝 / 教廷 / 阶层 / 任务树 / 事件脚本 / Lua `defines` 求值器 / 多书签模拟 / 第三方 Mod 文件系统挂载（排入 M3）。
- **UI 基础设施边界**：不在 M1 提前实现 M1.5 的完整 `UiDataContext` / `UiStateBridge` 跨 FFI 订阅引擎、通用 `UiNode` IR 改造、虚拟滚动或嵌套延时锁定 Tooltip（M1 仅做 RFC §7.1 指定的轻量微加固，并严格遵守 RFC §7.2 五条防返工铁律）。

### 1.3 `main@6c0e8d6` 真实代码基线核对（避免重复建设或误列已完成项）

动笔前逐模块审计 `main@6c0e8d6` 真实源码，确认 M1 的真实起点如下：

| 维度 | `main@6c0e8d6` 真实状态（已验证源码） | 对 M1 拆解的直接影响 |
| --- | --- | --- |
| **M0 止血与 `mock.rs`** | `crates/augustus-eu4/src/interface/mock.rs` **已于 M0 彻底删除**，并由 `scripts/check_architecture.py` `FORBIDDEN_PATHS` 硬性禁止回流；`world/localisation.rs`、`map_session.rs` 亦已删除；`report.rs:285-306` 仅保留 `UNBOUND_SLOTS` 只读元数据（含 `text_ADM`/`text_DIP`/`text_MIL`/`text_stability`/`text_prestige`）。 | **不重复列“删除 `mock.rs`”任务**；M1 仅需在 `WP-M1-06` 接通顶栏真实数据后，将已接通槽位从 `report.rs::UNBOUND_SLOTS` 与 `topbar_binder.gd` 占位列表中移除。 |
| **君主与继承人加载** | `crates/augustus-core/src/country.rs:27-30, 66-71` **已有** `Country.monarch: Option<CourtPerson>`、`heir: Option<CourtPerson>`（含 `name`/`adm`/`dip`/`mil`）；`crates/augustus-eu4/src/world/history.rs:100-112, 546-597` **已从 `history/countries/*.txt` 解析** 1444 在位君主三围与摄政覆写（含奥斯曼 `Mehmed II Fatih 6/4/6` 实测断言）。 | `WP-M1-03` 无需重写君主解析器；只需补齐**缺失君主/冲突历史（如 `SOF`）/无名摄政时的回退三围策略**，并基于 `Country.monarch` 接通 ADM/DIP/MIL 月产出与点数池。 |
| **省份发展度、商品与要塞停用** | `crates/augustus-core/src/province.rs:25-37` **已有** `trade_good: Option<String>`、`development: Development { tax, production, manpower }`、`fort_mothballed: bool`、`garrison: Option<u32>`；`world/siege.rs:414-424` **已有** `World::set_fort_mothballed(id, mothballed)`（停用即清零驻军，且 `reinforce_garrisons` 已跳过停用要塞）。 | `WP-M1-04` 直接复用 `fort_mothballed` 字段与围城驻军联动，只需补齐**归属/控制权限校验 + 非首都可维护要塞校验 + `Command::SetFortMothballed` + 月度要塞维护费扣款**。 |
| **省份历史与核心/自治度** | `crates/augustus-eu4/src/world/history.rs:353-434` 当前仅解析 `owner`/`controller`/`culture`/`religion`/`trade_goods`/`base_*`/建筑，**尚未解析 `add_core` / `remove_core` / `local_autonomy`**。 | `WP-M1-03` 必须在 `history.rs` 补齐 `add_core`/`remove_core`/`local_autonomy` 解析，并在 `Province` 落地 `cores: BTreeSet<String>`、`local_autonomy` 与 `coring` 进度任务。 |
| **经济与建筑定义** | `crates/augustus-core/src/economy.rs` 采用 `Money`（`rust_decimal::Decimal`）+ `monthly_amount` 余量累加器（确保 12 个月累计严等于年额）；`crates/augustus-eu4/src/world/buildings.rs:174` 当前仅解析 `local_tax_modifier`/`land_forcelimit`/`local_regiment_cost`/`regiment_recruit_speed`/`fort_level` 且硬编码 `constructible: id == "temple"`；`common/prices/*.txt` 尚未解析。 | `WP-M1-04` 新增 `common/prices/*.txt` 解析与经济常量加载（`defines.lua` + `static_modifiers`），沿用 `monthly_amount` 精确余量模型接入生产收入、要塞维护与贷款利息；同时扩展 `BuildingDefinition` 补齐 `local_production_efficiency` 等修正。 |
| **统一命令与 AI 入口** | `crates/augustus-core/src/command.rs` 已有 11 类 `Command` + `World::execute(Command, GameDate)` + `CommandError::error_code()`；`crates/augustus-core/src/world/ai.rs` 的 `direct_war_ai` 当前**仅遍历交战中国家**，和平期国家 0 决策。 | `WP-M1-03` / `WP-M1-04` 按同一范式扩展 `Command` / `CommandError`；`WP-M1-05` 在同源 `World::execute` 上扩展和平期与财政 AI。 |
| **存档与核心单测基线** | `crates/augustus-core/src/save.rs` 已确立 `SAVE_SCHEMA_VERSION = 1` + `SaveEnvelope` + `SaveCodec::write_atomic/read_file`；`crates/augustus-core` 现有 **135 个 `#[test]`**；`apps/augustus-cli/tests/save_roundtrip_determinism.rs` 已有 30+150 天合成夹具往返测试。 | M1 须在 `WP-M1-05` 正式确立可演进 Schema 迁移策略（对齐 ROADMAP“自 M1 起正式维护可演进 Schema”），在 `WP-M1-07` 补齐 **1444–1464（20 年）无头压测 + 第 10 年存读档哈希 100% 一致性测试**，且 M1 净新增核心单测 **≥ 60 个**。 |
| **UI 运行时与 Konata 融合** | `godot/ui/runtime/{ui_runtime.gd, ui_builder.gd, ui_view.gd, ui_font_cache.gd}` 已融合 Konata 的 `responsive_layout`、`fit_window`、`instance_template`、`UiFlagCache` 与 `game.gd:_queue_world_refresh`；但仍存在 RFC §1.3 审计出的痛点：`UiView` 线性 DFS、无 `AtlasTexture` 缓存、`bind_list` 模板自毁 Bug、`UiRuntime.open()` 每次新建 `UiFontCache`、缺统一 `dispatch_command`、`check_architecture.py` 仅有 6 条 M0 规则。 | `WP-M1-01` 前置落完 RFC §7.1 全部微加固项与 §6.4 规则 7/8/10，保证 `WP-M1-06` 编写的新 Binder 从第一行起零返工。 |

---

## 2. GitHub Flow 波次合并 DAG 与工作包总览

### 2.1 波次依赖 DAG（Mermaid）

M1 拆分为 **7 个 PR 粒度的原子工作包（`WP-M1-01` ～ `WP-M1-07`）**，按 **5 个波次（Wave 1 ～ Wave 5）** 合入受保护主干 `main`（每个 PR 均须通过 `Check (ubuntu-latest)` 与 `Check (windows-latest)` 双平台门禁）。

```mermaid
flowchart LR
    subgraph Wave1["Wave 1 · 完全并行（0 文件冲突）"]
        W1["WP-M1-01\nUI 运行时微加固\n+ dispatch_command\n+ 架构门禁 7/8/10"]
        W2["WP-M1-02\nCore 分层 Modifier 聚合器\n+ 通用定时进度任务骨架"]
    end

    subgraph Wave2["Wave 2 · 内政核心"]
        W3["WP-M1-03\n君主点数 · 君主回退\n稳定度 · 过扩 · 核心化 · 自治度"]
    end

    subgraph Wave3["Wave 3 · 经济核心"]
        W4["WP-M1-04\n商品价格 · 生产收入 · 要塞维护\n陆军维护滑条 · 贷款破产 · 和谈赔款"]
    end

    subgraph Wave4["Wave 4 · 并行收口（0 文件冲突）"]
        W5["WP-M1-05\nSaveCodec Schema 演进迁移\n+ 和平期与战时财政 AI"]
        W6["WP-M1-06\n垂直切片薄 Binder UI\n顶栏 · 省份内政 · 经济窗口 · 赔款"]
    end

    subgraph Wave5["Wave 5 · 出口验收"]
        W7["WP-M1-07\n20 年无头压测 · 10 年存读档一致\n单测汇总核验 · 文档收口"]
    end

    W2 --> W3
    W3 --> W4
    W4 --> W5
    W1 --> W6
    W4 --> W6
    W5 --> W7
    W6 --> W7
```

### 2.2 工作包总览表

| WP | 波次 | 标题 | 前置依赖 | 可并行对象 | 核心交付摘要 | 预计新增核心单测 |
| --- | :---: | --- | --- | --- | --- | :---: |
| **WP-M1-01** | Wave 1 | UI 运行时微加固、统一命令派发与 M1 架构门禁前置 | 无 | 与 `WP-M1-02` 并行 | `UiView` $O(1)$ 索引/帧缓存/脏值短路/别名；修复 `bind_list` 模板自毁并落 `bind_keyed_list`；共享 `UiFontCache`；`dispatch_command` 统一薄收口；守卫规则 7/8/10 + `headless_smoke` 保活断言 | 0（桥接 + Godot 无头断言） |
| **WP-M1-02** | Wave 1 | 核心分层 `Modifier` 聚合器与通用定时进度任务骨架 | 无 | 与 `WP-M1-01` 并行 | `augustus-core` 落 `Global -> Country -> Province` 定点加值/千分比乘数 + 结构化枚举来源追溯；落 `TimedTask` 进度/取消阶梯退款原语；接入建筑税收与驻军修正验证 | ≥ 14 |
| **WP-M1-03** | Wave 2 | 君主点数、稳定度、过扩、核心化与省份自治度 | `WP-M1-02` | 串行 | `history.rs` 补 `add_core`/`remove_core`/`local_autonomy` 与君主缺失回退；核心落 ADM/DIP/MIL 点数池、稳定度 `-3..=+3`、过扩、造核（含取消退款）与自治度升降/月衰减 | ≥ 22 |
| **WP-M1-04** | Wave 3 | 经济闭环：商品价格、生产、要塞维护、维护滑条、贷款破产与赔款 | `WP-M1-03` | 串行 | `augustus-eu4` 解析 `common/prices/*.txt` 与经济常量；核心落生产收入、要塞维护与开关命令、陆军维护滑条（联锁最大士气/补员）、贷款/利息/自动借贷/还款/破产、和谈赔款 | ≥ 26 |
| **WP-M1-05** | Wave 4 | `SaveCodec` Schema 演进迁移与和平期/战时财政 AI | `WP-M1-04` | 与 `WP-M1-06` 并行 | 确立 `SaveCodec` 跨版本迁移骨架（v1 → v2 迁移与全部 M1 字段完整性校验）；`world::ai` 复用 `World::execute` 落地和平期与战时财政 AI（调军费、还贷、造核、造建筑、维持常备军、占优宣战） | ≥ 16 |
| **WP-M1-06** | Wave 4 | 垂直切片薄 Binder UI（顶栏 + 省份内政 + 经济窗口 + 赔款） | `WP-M1-01`, `WP-M1-04` | 与 `WP-M1-05` 并行 | 按 RFC §7.2 五条铁律升级顶栏（ADM/DIP/MIL/稳定/净收支与红绿帧）、省份内政（造核/自治/生产/要塞开关）、新增经济垂直切片窗口（收支明细/军费滑条/借贷与还款 `bind_keyed_list`）、和谈赔款条与缺控件/缺资产烟测 | 0（桥接单测 + Godot 无头烟测） |
| **WP-M1-07** | Wave 5 | M1 出口验收：20 年无头确定性压测与文档收口 | `WP-M1-05`, `WP-M1-06` | 串行出口 | `augustus-cli` 落地 1444–1464（20 年）全自动无头压测（0 panic/NaN/负溢出）+ 第 10 年存读档续算哈希 100% 一致性测试；全仓单测/门禁/文档收口 | ≥ 4（CLI 集成压测） |

> **并行波次文件冲突审计**：
> - **Wave 1（`WP-M1-01` ∥ `WP-M1-02`）**：`WP-M1-01` 仅触及 `godot/ui/runtime/`、`godot/autoload/game_session.gd`、`crates/augustus-godot/src/{session.rs,error_text.rs}`、`scripts/check_architecture.py`、`godot/tests/headless_smoke.gd`；`WP-M1-02` 仅触及 `crates/augustus-core/src/`。**文件交集为空（0 冲突）**。
> - **Wave 4（`WP-M1-05` ∥ `WP-M1-06`）**：`WP-M1-05` 仅触及 `crates/augustus-core/src/{save.rs,simulation.rs,lib.rs,world/saved_state.rs,world/ai.rs,world/peace_ai.rs}` 与 `apps/augustus-cli/`；`WP-M1-06` 仅触及 `crates/augustus-godot/src/`、`crates/augustus-eu4/src/interface/report.rs` 与 `godot/`。**约定 `WP-M1-05` 不新增破坏 `crates/augustus-godot/src/error_text.rs` 穷尽匹配的 `SaveCodecError` 变体**（复用现有 `Decode` / `UnsupportedSchemaVersion`），确保**文件交集为空（0 冲突）**。

---

## 3. 工作包详细规格（WP-M1-01 ～ WP-M1-07 · Codex Worker Ready）

---

### WP-M1-01：UI 运行时微加固、统一命令派发薄收口与 M1 架构门禁前置

- **波次与前置依赖**：Wave 1（与 `WP-M1-02` 完全并行，无前置依赖）。
- **目标与边界**：按 [RFC_REACTIVE_UI.md §7.1](./RFC_REACTIVE_UI.md#71-分阶段渐进演进路线图严禁推倒-m0严禁拖慢-m1) 与 §6.4，在不动核心模拟层、不引入完整 M1.5 `UiDataContext` 的前提下，先修掉 M0 运行时最致命的性能与模板自毁隐患，打通统一 `dispatch_command` 薄收口，并把 M1 防返工规则固化到 `scripts/check_architecture.py` 与 `godot/tests/headless_smoke.gd`。
- **预计触及文件清单**：
  - **修改**：
    - `godot/ui/runtime/ui_view.gd`（$O(1)$ 节点索引缓存、`AtlasTexture` 帧缓存、`set_text` 脏值短路、别名数组重载、`bind_button` 防重复连接、修复 `bind_list` 模板自毁并落地 `bind_keyed_list`）
    - `godot/ui/runtime/ui_runtime.gd`（支持注入共享 `UiFontCache`、同步更新 `view` 索引失效钩子）
    - `godot/ui/runtime/ui_font_cache.gd`（补充跨窗口纹理与字体共享安全检查及 `AtlasTexture` 缓存键）
    - `godot/autoload/game_session.gd`（持有唯一共享 `ui_font_cache: UiFontCache`；新增统一 `dispatch_command(kind: String, args: Dictionary) -> Dictionary` 薄收口）
    - `crates/augustus-godot/src/session.rs`（新增 `#[func] fn dispatch_command(&mut self, kind: GString, args: VarDictionary) -> VarDictionary`，覆写/适配既有 11 类命令，保留旧 `#[func]` 兼容不拆断 M0 面板）
    - `crates/augustus-godot/src/error_text.rs`（补充桥接参数校验失败的稳定错误码/文案单测）
    - `scripts/check_architecture.py`（新增 RFC §6.4 规则 7、8、10）
    - `godot/tests/headless_smoke.gd`（新增 `bind_keyed_list` 模板保活、行实例恒等、`set_text` 脏值短路与 `dispatch_command` 返回契约断言）
  - **严禁触碰**：
    - `crates/augustus-core/**`、`crates/augustus-eu4/**`、`apps/**`
    - `godot/scenes/game/binders/**`、`godot/scenes/info/**`、`godot/scenes/country_select/**`（保持现有面板零破坏；Binder 升级归 `WP-M1-06`）
- **核心接口与契约草案**：
  ```rust
  // crates/augustus-godot/src/session.rs
  // 返回强约定字典：{ "ok": bool, "code": String, "message": String, "outcome": VarDictionary }
  #[func]
  fn dispatch_command(&mut self, kind: GString, args: VarDictionary) -> VarDictionary
  // 支持既有 11 类 snake_case 命令名：
  // "start_construction" | "start_recruitment" | "cancel_recruitment"
  // "move_army" | "stop_army" | "retreat_army" | "merge_armies" | "split_army" | "disband_army"
  // "declare_war" | "make_peace"
  // 执行前自动复用当前时钟日期；成功且 world.take_control_changed() 时同步刷新政治与归属纹理。
  ```
  ```gdscript
  # godot/autoload/game_session.gd
  var ui_font_cache: UiFontCache # _ready() 中单次构造，供所有 UiRuntime.open(..., ui_font_cache) 复用

  func dispatch_command(kind: String, args: Dictionary = {}) -> Dictionary:
      if not is_started():
          return {"ok": false, "code": "session.not_started", "message": "请先开始游戏", "outcome": {}}
      _advance_clock()
      var result: Dictionary = session.dispatch_command(kind, args)
      if bool(result.get("ok", false)):
          if kind == "make_peace" and not (args.get("provinces", []) as Array).is_empty():
              _territory_changed = true
              refresh_country_labels()
          world_changed.emit()
      return result
  ```
  ```gdscript
  # godot/ui/runtime/ui_view.gd（新增/升级接口）
  # 1. O(1) 缓存：_index: Dictionary[String, Control]（按 root 重建；节点失效自动剔除）
  # 2. 别名支持：set_text_any(names: Array[String], text: String, color := Color.TRANSPARENT) / set_tooltip_any / set_sprite_frame_any / bind_button_any
  # 3. 脏值短路：缓存每个控件上次写入的 text/color/frame，无变化直接 return
  # 4. AtlasTexture 缓存：按 (sheet.get_instance_id(), frames, frame) 缓存 AtlasTexture 与 StyleBoxTexture
  # 5. 修复模板自毁 + 增量列表：
  func bind_keyed_list(
      control_name: String,
      template_name: String,
      items: Array,
      key_field: String,
      row_binder: Callable, # func(row: Control, item: Dictionary, is_new: bool) 或兼容 2 参 func(row, item)
  ) -> void
  # 初始化时若 template 位于 item_host 内，先 remove_child(template) 由私有字典 _detached_templates 持有；
  # 无缝兼容 Konata 的 runtime.top_level_template(template_name)；保留原 bind_list 签名并修复其模板自毁。
  ```
  - **`scripts/check_architecture.py` 新增 3 条 M1 规则**：
    - **规则 7（Binder 禁深层路径直取）**：扫描 `godot/scenes/game/binders/**/*.gd`，禁止 `get_node(".../.../")`、`get_node_or_null(".../.../")` 或多级 `$A/B/C`（允许单段直接子节点如 `SpeedControlsBinder`）。
    - **规则 8（Binder 禁手写列表全销毁）**：扫描 `godot/scenes/game/binders/**/*.gd`，禁止在 `for` 循环中对子节点调用 `.queue_free()`。
    - **规则 10（`augustus-core` 零 UI/Tooltip 污染强化）**：扩展 `check_core_purity`，禁止在 `crates/augustus-core/src/**/*.rs` 的结构体字段或枚举变体中出现 `tooltip`、`bbcode`、`sprite_name`、`texture_path` 等 UI 展示耦合字段。
- **明确 Non-Goals**：
  - 不改 `AssetBridge::load_eu4_ui_document` 的 JSON 协议（留待 M1.5 淘汰 JSON）。
  - 不实现 `UiDataContext`、虚拟滚动或嵌套锁定 Tooltip（留待 M1.5）。
  - 不删除 `GameSession` / `AugustusSession` 现有的 11 个旧方法（保证 M0 过渡面板零回退）。
- **量化验收命令与通过标准**：
  1. `python scripts/check_architecture.py` 退出码 0，输出包含新增的规则检查计数；手工验证临时在 `binders/` 写入多级 `get_node("A/B")` 或循环 `queue_free()` 时可准确拦截（验证后还原）。
  2. `cargo fmt --all -- --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked` 全绿（含 `augustus-godot` 新增命令解析/错误码纯 Rust 单测 ≥ 4 个）。
  3. `godot --headless --path godot --editor --import` 与 `godot --headless --path godot --script res://tests/headless_smoke.gd` 退出码 0：
     - 连续调用 3 次 `bind_keyed_list`，断言第 2/3 次模板未自毁（仍保持模板类型与文本，不退化为裸 `Button`）；
     - 断言未删除 key 的行 `Control` 实例引用恒等（`row_before == row_after`）；
     - 断言连续两次 `set_sprite_frame("icon_gold", 2)` 复用同一 `AtlasTexture` 引用；
     - 断言 `UiRuntime` 销毁后无模板节点泄漏。

---

### WP-M1-02：核心分层 `Modifier` 聚合器与通用定时进度任务骨架

- **波次与前置依赖**：Wave 1（与 `WP-M1-01` 完全并行，无前置依赖）。
- **目标与边界**：在 `crates/augustus-core` 落地大战略引擎最核心的两项通用原语——**分层 `Modifier` 聚合器（`Global -> Country -> Province`）**与**通用定时进度任务抽象（`TimedTask` / 阶梯退款）**，确保 M1 后续的稳定度、自治度、建筑、贷款破产与 M2 的科技/理念全部走同一条可解释、确定性、零 UI 污染的计算管线。
- **预计触及文件清单**：
  - **新建**：
    - `crates/augustus-core/src/modifier.rs`（`ModifierKey`、`ModifierScope`、`ModifierSource`、`ModifierEntry`、`ModifierAccumulator`、`ModifierBreakdown`）
    - `crates/augustus-core/src/timed_task.rs`（`TimedTask`、`TaskProgress`、`RefundPolicy`、`TaskRefund` 通用定时进度与取消退款纯原语）
  - **修改**：
    - `crates/augustus-core/src/lib.rs`（导出 `modifier` 与 `timed_task` 公共类型）
    - `crates/augustus-core/src/world.rs`（在 `World` 上提供只读聚合查询入口，如 `province_modifier_breakdown` / `country_modifier_breakdown`，保持 `World::new` 与现有签名 100% 向后兼容）
    - `crates/augustus-core/src/world/construction.rs`（将省份建筑税收修正接入 `ModifierAccumulator`，并保留 `province_building_tax_modifier` / `province_annual_tax` 返回值 100% 数值一致）
    - `crates/augustus-core/src/world/siege.rs`（将奇观驻军千分比 `monument_garrison_permille` 接入 `ModifierSource::Monument` 查询路径，保持既有围城单测 100% 通过）
  - **严禁触碰**：
    - `crates/augustus-eu4/**`、`crates/augustus-godot/**`、`apps/**`、`godot/**`、`scripts/**`
- **核心接口与契约草案**：
  ```rust
  // crates/augustus-core/src/modifier.rs（纯枚举与定点运算，零字符串展示文案/UI 依赖）

  #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
  pub enum ModifierKey {
      // M1 核心域（M2/M3 按需追加）
      LocalTaxModifier,              // 千分比（permille），如 +400 = +40.0%
      GlobalTaxModifier,             // 千分比
      LocalProductionEfficiency,     // 千分比
      ProductionEfficiency,          // 千分比
      LocalManpowerModifier,         // 千分比
      GlobalManpowerModifier,        // 千分比
      LocalUnrest,                   // 千分定点（如 -2000 = -2.000）
      GlobalUnrest,                  // 千分定点
      CoreCreationCost,              // 千分比
      InterestRate,                  // 千分比（基点或千分点，如 +1000 = +1.0% 年利率）
      LandMoraleModifier,            // 千分比
      FortMaintenanceModifier,       // 千分比
      GarrisonSizeModifier,          // 千分比
      MonthlyAutonomyChange,         // 千分定点/月（如 -100 = -0.100/月）
      LandForcelimitFlat,            // 定点加值（千分定点）
  }

  #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
  pub enum ModifierScope {
      Global,
      Country,
      Province,
  }

  /// 结构化来源追溯（供桥接层与 M1.5 TooltipDocument 本地化渲染，核心层零展示文本）
  #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
  pub enum ModifierSource {
      BaseRule,
      Building { id: String },
      Stability { level: i8 },
      LocalAutonomy { permille: u32 },
      Overextension { permille: u32 },
      NonCorePenalty,
      ArmyMaintenance { permille: u32 },
      Bankruptcy,
      Monument { province: u32 },
      PeaceStatus,
      WarStatus,
  }

  #[derive(Debug, Clone, Copy, PartialEq, Eq)]
  pub enum ModifierValue {
      /// 定点加值（千分定点或 Money）
      Flat(Money),
      /// 千分比乘数（+400 表示 +40%，总系数 = max(floor, 1 + sum_permille / 1000)）
      Permille(i64),
  }

  #[derive(Debug, Clone, PartialEq, Eq)]
  pub struct ModifierEntry {
      pub scope: ModifierScope,
      pub source: ModifierSource,
      pub value: ModifierValue,
  }

  #[derive(Debug, Clone, Default, PartialEq, Eq)]
  pub struct ModifierBreakdown {
      pub key: Option<ModifierKey>,
      pub flat_total: Money,
      pub permille_total: i64,
      pub entries: Vec<ModifierEntry>,
  }

  impl ModifierBreakdown {
      /// 计算最终乘数系数：(1 + permille_total / 1000).max(min_factor)
      pub fn factor_with_floor(&self, min_factor: Money) -> Money;
      /// 对基础值应用加值与千分比乘数：(base + flat_total) * factor
      pub fn apply(&self, base: Money, min_factor: Money) -> Money;
  }
  ```
  ```rust
  // crates/augustus-core/src/timed_task.rs（供建造、招募、造核共享进度与取消退款范式）

  #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
  pub struct TimedTask {
      pub started_on: GameDate,
      pub completes_on: GameDate,
  }

  #[derive(Debug, Clone, Copy, PartialEq, Eq)]
  pub struct TaskProgress {
      pub elapsed_days: u32,
      pub total_days: u32,
      /// 0..=1000 千分比，严禁用 f64 参与规则判定
      pub progress_permille: u32,
      pub remaining_days: u32,
  }

  #[derive(Debug, Clone, Copy, PartialEq, Eq)]
  pub enum RefundPolicy {
      /// 例如招募：<= threshold_permille 全退，超出半退（向零截断到 3 位小数）
      FullBeforeElseHalf { threshold_permille: u32 },
      /// 例如造核：<= threshold_permille 全退，超出不退（或固定比例）
      FullBeforeElseRatio { threshold_permille: u32, late_permille: u32 },
  }

  impl TimedTask {
      pub fn new(started_on: GameDate, completes_on: GameDate) -> Option<Self>;
      pub fn is_complete(&self, date: GameDate) -> bool;
      pub fn progress(&self, date: GameDate) -> TaskProgress;
      pub fn refund_money(&self, paid: Money, date: GameDate, policy: RefundPolicy) -> Money;
      pub fn refund_points(&self, paid: u32, date: GameDate, policy: RefundPolicy) -> u32;
  }
  ```
- **明确 Non-Goals**：
  - 本包不新增稳定度/自治度/过扩/破产实体字段（仅在 `ModifierSource` 预定义枚举并在 `WP-M1-03`/`04` 接入真实状态）。
  - 不修改 `SavedGame` 现有存档结构（零序列化变更）。
  - 不强行重写已通过严格 1.37.5 验收的 `Recruitment` 队列字段结构（仅在后续新任务 `Coring` 直接使用 `TimedTask`，并保证公式语义一致）。
- **量化验收命令与通过标准**：
  1. `python scripts/check_architecture.py` 退出码 0（核心 0 中文、0 UI 字段）。
  2. `cargo fmt --all -- --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked` 全绿。
  3. **新增核心单测 ≥ 14 个**：
     - `modifier.rs`（≥ 8 个）：`Global -> Country -> Province` 三层叠加顺序、负乘数下限钳制（如不低于 0% 或 10%）、多来源合并与 `entries` 顺序确定性、建筑税收与奇观驻军经 `ModifierBreakdown` 输出与既有数值 100% 吻合。
     - `timed_task.rs`（≥ 6 个）：`started_on` 之前/当天/中途/完工边界进度计算、严禁浮点偏差、`FullBeforeElseHalf` 边界等于阈值全退/超阈值半退截断、`FullBeforeElseRatio` 整数点数退款边界。

---

### WP-M1-03：君主点数、君主回退、稳定度、过扩、核心化与省份自治度

- **波次与前置依赖**：Wave 2（串行依赖 `WP-M1-02` 合入 `main`）。
- **目标与边界**：打通 M1 的**内政资源与扩张代价闭环**——让君主三围真实驱动 ADM/DIP/MIL 点数产出，让割地扩张不再零代价（带来过扩惩戒与高自治，需要消耗 ADM 与时间造核），并引入稳定度与省份自治度双向调节（全部通过 `WP-M1-02` 的 `Modifier` 管线作用于税收、人力与叛乱风险骨架）。
- **预计触及文件清单**：
  - **新建**：
    - `crates/augustus-core/src/politics.rs`（`MonarchPowerKind`、`MonarchPowerPool`、`PoliticsRules`、`Coring`、`AutonomyChange`、`PoliticsError`）
    - `crates/augustus-core/src/world/politics.rs`（月度君主点数结算、升稳、造核报价/开始/取消/完工、过扩汇总、自治度月衰减与升降自治命令）
  - **修改**：
    - `crates/augustus-core/src/lib.rs`（导出内政类型与错误）
    - `crates/augustus-core/src/country.rs`（新增 `monarch_power: MonarchPowerPool`、`stability: i8`，按已拍板决策 #1 先以 `#[serde(default = ...)]` 过渡，待 `WP-M1-05` 一次性升至 `SAVE_SCHEMA_VERSION = 2`）
    - `crates/augustus-core/src/province.rs`（新增 `cores: BTreeSet<String>`、`coring: Option<Coring>`、`local_autonomy_milli: u32`（`0..=100_000` 表示 `0.000%..=100.000%`）、`autonomy_changed_until: Option<GameDate>`）
    - `crates/augustus-core/src/command.rs`（新增 4 条内政 `Command` + `CommandError::Politics(PoliticsError)`）
    - `crates/augustus-core/src/world.rs`、`crates/augustus-core/src/simulation.rs`（月初结算君主点数与自治度衰减；每日检查造核完工；`World::with_garrison_monuments` 接入 `PoliticsRules` 或默认值构造器避免破坏既有单测）
    - `crates/augustus-core/src/world/construction.rs`、`crates/augustus-core/src/world/economy.rs`、`crates/augustus-core/src/world/manpower.rs`（将稳定度、自治度与非核心惩戒经 `ModifierBreakdown` 接入税收与人力计算）
    - `crates/augustus-core/src/world/peace.rs`（和谈割地后：新获非核心省份不自动加核心、清空原主进行中的造核、按规则写入征服初始自治度如 50% 或 75%）
    - `crates/augustus-core/src/world/saved_state.rs`（校验恢复后的 `stability` 范围、`local_autonomy_milli <= 100_000`、`coring` 合法性）
    - `crates/augustus-eu4/src/world/history.rs`、`crates/augustus-eu4/src/world.rs`（`apply_provinces` 补解析 `add_core` / `remove_core` / `local_autonomy`，真实 1444 历史按 `add_core` / `remove_core` 精确回放，仅无 `add_core` 记录的最小合成测试夹具按默认规则兜底；`apply_countries` 保留现有君主三围加载，无历史君主或历史冲突国家按确定性 `3/3/3` 兜底）
    - `crates/augustus-godot/src/error_text.rs`（**仅新增** `CommandError::Politics` 匹配臂以保持 workspace 编译通过，不改任何 Godot UI）
  - **严禁触碰**：
    - `crates/augustus-core/src/world/ai.rs`、`godot/**`、`scripts/**`
- **核心接口与契约草案**：
  ```rust
  // crates/augustus-core/src/politics.rs

  pub const MIN_STABILITY: i8 = -3;
  pub const MAX_STABILITY: i8 = 3;
  pub const MAX_AUTONOMY_MILLI: u32 = 100_000; // 100.000%

  #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
  #[serde(rename_all = "snake_case")]
  pub enum MonarchPowerKind { Adm, Dip, Mil }

  #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
  #[serde(rename_all = "snake_case")]
  pub enum AutonomyAction { Raise, Lower }

  #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
  pub struct MonarchPowerPool {
      pub adm: u32,
      pub dip: u32,
      pub mil: u32,
      pub cap: u32, // 默认 999（支持 defines 覆盖）
  }

  #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
  pub struct Coring {
      pub country: String,
      pub task: TimedTask,
      pub paid_adm: u32,
  }

  #[derive(Debug, Clone)]
  pub struct PoliticsRules {
      pub base_monthly_power: u32,          // 默认 3
      pub fallback_ruler_skill: u32,        // 无历史君主或历史冲突国家确定性按 3/3/3 兜底（fallback_ruler_skill = 3）
      pub power_cap: u32,                   // 默认 999
      pub base_stability_cost: u32,         // 默认 100 ADM（+1/+2 递增 +50/+100）
      pub core_adm_per_dev: u32,            // 默认 10 ADM / 点发展度
      pub core_months: u32,                 // 默认 36 月
      pub core_cancel_full_refund_permille: u32, // 默认 100（10% 进度内全退，否则半退或 0）
      pub autonomy_step_milli: u32,         // 默认 25_000（±25%）
      pub autonomy_cooldown_years: u32,     // 默认 30 年
      pub autonomy_peace_decay_milli: u32,  // 默认 100（-0.100% / 月）
      pub conquered_autonomy_milli: u32,    // 割地后非核心初始自治默认 50_000（50%）
      pub overextension_per_dev_permille: u32, // 默认 40（4% / 点发展度）
  }

  // 新增 Command 变体（crates/augustus-core/src/command.rs）：
  // Command::BoostStability { country: String }
  // Command::StartCoring { country: String, province: u32 }
  // Command::CancelCoring { country: String, province: u32 }
  // Command::ChangeAutonomy { country: String, province: u32, action: AutonomyAction }

  // PoliticsError（含稳定 error_code()）：
  // UnknownCountry | InvalidProvince | NotOwnedAndControlled
  // AlreadyMaxStability | InsufficientMonarchPower { kind, required, available }
  // AlreadyCore | AlreadyCoring | NotCoring | CoringBlockedByWar
  // AutonomyAtLimit | AutonomyOnCooldown { until: GameDate } | DateOutOfRange
  ```
  - **修正接入规则（经 `ModifierBreakdown` 统一计算）**：
    - **稳定度（`-3..=+3`）**：正稳定度提供 `GlobalTaxModifier`（每级 +50‰，即 +5%）与 `GlobalUnrest`（每级 -1.000）；负稳定度扣减 `GlobalTaxModifier`（每级 -100‰）与增加 `GlobalUnrest`（每级 +2.000），并按规则影响稳定提升费用。
    - **过扩（Overextension）**：按所有本国拥有且不含本国核心的陆地省份总发展度 × 4% 汇总（千分比 `overextension_permille`），每 100% 过扩叠加 `GlobalUnrest` (+5.000) 与稳定费用加成 (+50%)。
    - **省份自治度（`local_autonomy_milli`）**：直接按 `(100_000 - autonomy) / 100_000` 缩放该省税收与人力产出（首都自治度恒锁定为 0%）；非核心省份自治度下限为 75%（或领地最低自治下限），造核完成后降至 0% 下限并开始和平期月衰减（`-0.100%/月`）。
    - **升/降自治度**：`Raise`（+25%，不超 100%，降叛乱风险骨架），`Lower`（-25%，不低于下限，加叛乱风险骨架），施加 30 年冷却（`autonomy_changed_until`）。
- **明确 Non-Goals**：
  - 不生成叛军军队或触发真实叛乱起义（仅落地 `province_unrest` 修正值骨架，叛军起义属 M2）。
  - 不实现直辖州（States/Territories）行政容量拆分与传教/转文化。
  - 不实现君主寿命、死亡、继承人即位事件循环（1444 君主三围保持稳定，防止 20 年压测引入未定型事件随机性）。
- **量化验收命令与通过标准**：
  1. `python scripts/check_architecture.py` 退出码 0。
  2. `cargo fmt --all -- --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked` 全绿。
  3. **新增核心单测 ≥ 22 个**（`augustus-core` ≥ 18 个 + `augustus-eu4` `history.rs` 核心/自治解析单测 ≥ 4 个）：
     - 君主点数：基础产出 + 君主三围月结、无君主回退三围、上限 999 截断不溢出；
     - 稳定度：`-3..=+3` 边界校验、`BoostStability` 费用随等级递增、税收与叛乱修正生效、点数不足/满稳返回准确 `error_code`；
     - 过扩与核心化：割地后省份变为非核心且过扩上升、`StartCoring` 扣 ADM 与工期计算、`CancelCoring` 按 `TimedTask` 退点、到期自动加核心并清过扩、被占领或易主时的边界处理；
     - 自治度：首都恒为 0%、和平期月衰减、战时不衰减、升/降自治上下限与 30 年冷却拦截、自治度实际缩放省份税收与人力产出；
     - `augustus-eu4`：`history/provinces` 中 `add_core` / `remove_core`（含日期块覆写）与 `local_autonomy` 解析正反例。

---

### WP-M1-04：经济闭环（商品价格、生产收入、要塞维护、陆军维护滑条、贷款破产与和谈赔款）

- **波次与前置依赖**：Wave 3（串行依赖 `WP-M1-03` 合入 `main`）。
- **目标与边界**：完成 M1 完整的财政账本闭环——收入侧补齐“生产收入（基于 `common/prices/*.txt` 商品价格 × 生产发展度 × 修正 × 自治度）”，支出侧补齐“要塞维护费（含开关要塞命令）”与“陆军维护费滑条（同时联动军费支出与军队最大士气/补员）”，并落地“贷款/利息/自动借贷/还款/破产”与“和谈赔款”机制。
- **预计触及文件清单**：
  - **新建**：
    - `crates/augustus-eu4/src/world/prices.rs`（解析 `common/prices/*.txt` 商品基础价格，支持缺省回退）
    - `crates/augustus-eu4/src/world/economy.rs`（从 `common/defines.lua` 与 `common/static_modifiers` 提取生产、要塞维护、陆军维护士气、贷款利率/期限/破产核心常量）
    - `crates/augustus-core/src/loan.rs`（`Loan`、`EconomyRules`、`BankruptcyState`、`EconomyError`）
    - `crates/augustus-core/src/world/loans.rs`（贷款额度测算、主动借贷、月初自动借贷、利息计算、还款、到期展期、破产触发与持续期倒计时）
  - **修改**：
    - `crates/augustus-core/src/lib.rs`（导出经济/贷款类型与错误）
    - `crates/augustus-core/src/economy.rs`（扩展 `MonthlyBudget`、`MonthlySettlement`、`CountryFinances`：新增 `production`、`fort_maintenance`、`loan_interest`、`army_maintenance_permille`（`0..=1000`，默认 `1000`）、`loans: Vec<Loan>`、`next_loan_id: u32`、`bankrupt_until: Option<GameDate>`，全部沿用 `monthly_amount` 余量累加器保证 12 月严等于年额）
    - `crates/augustus-core/src/building.rs` 与 `crates/augustus-eu4/src/world/buildings.rs`（新增 `local_production_efficiency: Money` 字段解析，并将 `constructible` 开放为 `["temple", "workshop", "fort_15th"]` 三类基础建筑）
    - `crates/augustus-core/src/world.rs`、`crates/augustus-core/src/world/economy.rs`、`crates/augustus-core/src/world/siege.rs`、`crates/augustus-core/src/world/military.rs`、`crates/augustus-core/src/world/reinforcement.rs`（接入商品价格表、生产收入、要塞维护费、带归属校验的 `set_country_fort_mothballed`、陆军维护滑条对基础+超额军费及最大士气/补员速率的影响）
    - `crates/augustus-core/src/peace.rs`、`crates/augustus-core/src/world/peace.rs`（扩展 `PeaceQuote` / `quote_peace` / `make_peace` 支持和谈赔款 `ducats_loans: u32`（每份 = 败方 1 笔贷款额度，占 5 战争分数，上限 5 份 = 25 战争分数），签约时败方扣款不足自动借贷、胜方即时入账）
    - `crates/augustus-core/src/command.rs`（新增 5 条经济命令，扩展 `Command::MakePeace` 带 `ducats_loans: u32`；新增 `CommandError::Economy(EconomyError)`）
    - `crates/augustus-core/src/simulation.rs`（月初结算顺序：汇总税+生产、扣军费+要塞维护+贷款利息、到期贷款展期或扣款、国库为负自动借贷、触发破产判定、破产期满清除）
    - `crates/augustus-core/src/world/saved_state.rs`（校验 `army_maintenance_permille <= 1000`、贷款编号唯一性、利率与到期日合法性）
    - `crates/augustus-eu4/src/world.rs`（`OpeningWorld` 加载商品价格与 `EconomyRules` 并注入 `World`；保留 `World::new` 兼容默认规则）
    - `crates/augustus-godot/src/{error_text.rs, session.rs}` & `apps/augustus-cli/src/debug.rs`（仅做 `Command::MakePeace` 新字段与 `CommandError::Economy` 编译适配）
  - **严禁触碰**：
    - `crates/augustus-core/src/world/ai.rs`、`godot/**`、`scripts/**`
- **核心接口与契约草案**：
  ```rust
  // crates/augustus-core/src/loan.rs

  #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
  pub struct Loan {
      pub id: u32,
      pub principal: Money,           // 本金（> 0，精度 3 位小数）
      pub annual_interest_permille: u32, // 年利率千分比，默认 40（4.0%）
      pub issued_on: GameDate,
      pub due_on: GameDate,           // 默认 5 年（60 个月）
  }

  #[derive(Debug, Clone)]
  pub struct EconomyRules {
      pub goods_produced_per_dev: Money,       // EU4 标准 0.20 单位商品 / 生产发展度
      pub default_trade_good_price: Money,     // 未收录商品回退价 2.000
      pub fort_maintenance_per_level: Money,   // 建筑要塞每 2 级 1.0 金币/月（即 0.5/级/月）；首都基础 1 级免费
      pub mothballed_fort_ratio_permille: u32, // 停用要塞付 500‰（50%）维护费
      pub min_morale_milli: u32,               // 滑条为 0 时最大士气线性降至最低 510 milli（0.51 士气，与滑条 0..=1000 线性插值）
      pub base_interest_permille: u32,         // 默认 40（4.0%/年）
      pub loan_months: u32,                    // 默认 60 个月（5 年）
      pub loan_size_per_dev: Money,            // 贷款基数 = max(min_loan_size, total_dev * 0.5)
      pub min_loan_size: Money,                // 默认 10.000
      pub bankruptcy_years: u32,               // 默认 5 年
      pub bankruptcy_morale_penalty_permille: i64, // -500‰（-50% 陆军士气）
      pub bankruptcy_autonomy_hit_milli: u32,  // 破产无偿还直接清空贷款并降稳至 -3 + 惩罚
      pub trade_good_prices: BTreeMap<String, Money>,
  }

  // 新增 Command 变体（crates/augustus-core/src/command.rs）：
  // Command::SetFortMothballed { country: String, province: u32, mothballed: bool }
  // Command::SetArmyMaintenance { country: String, ratio_permille: u32 } // 0..=1000
  // Command::TakeLoan { country: String }
  // Command::RepayLoan { country: String, loan_id: u32 }
  // Command::DeclareBankruptcy { country: String }
  // 扩展 Command::MakePeace { proposer: String, target: String, provinces: Vec<u32>, ducats_loans: u32 }

  // EconomyError（含稳定 error_code()）：
  // UnknownCountry | InvalidProvince | NotOwnedAndControlled
  // NoMaintainableFort | InvalidMaintenanceRatio { ratio_permille }
  // LoanLimitReached { max_loans } | UnknownLoan { loan_id }
  // InsufficientFunds { required, available } | AlreadyBankrupt | NoLoansToBankrupt | DateOutOfRange
  ```
  - **关键规则公式与防溢出守卫**：
    1. **生产收入**：`province_annual_production = base_production * goods_produced_per_dev * trade_good_price * production_modifier_factor * (1 - local_autonomy)`；无主/非陆地或被敌占领归控制者（沿用 `province_tax_country` 规则）。
    2. **要塞维护费**：仅统计建筑提供的 `fort_level`（首都免费 1 级不计费）；启用每级 `0.5` 金币/月（2 级城堡 = `1.0` 金币/月），停用减半（`0.5` 金币/月）。**禁止对仅有首都 1 级无要塞建筑的省份执行停用**（返回 `NoMaintainableFort`）。
    3. **陆军维护费滑条**：`army_maintenance_permille`（`0..=1000`），按已锁定 EU4 1.37.5 稳健口径：同时缩放基础与超额军费为 `cost * (500 + ratio_permille / 2) / 1000`（即 `50%~100%` 军费），最大士气随滑条线性降至最低 `0.51`（`510` milli），滑条为 `0` 时停止月度补员。
    4. **贷款与破产**：动态贷款上限固定为 `max_loans = clamp(floor(月总收入 / 单笔月利息), 5, 50)`（区间 `[5, 50]`，防止微型小国 1 笔贷款即破产与大国无限借债）；月初结算后若 `treasury < 0`，循环自动借贷直至 `treasury >= 0`；若触及贷款上限仍为负，**自动触发破产**：清空全部贷款与负国库归零、稳定度降至 `-3`、君主点数扣至下限（如 `-100` 钳位至 `0`）、清除在建建筑与队列、施加 5 年 `ModifierSource::Bankruptcy`（-50% 陆军士气）。
    5. **和谈赔款**：`ducats_loans: u32`（`0..=5`，每份 5 点战争分数 = `5_000` milli，上限 25 点；金额 = `ducats_loans * country_loan_size(target)`）。纳入 `quote_peace` 总费用与 `accepts_terms` 判定。
- **明确 Non-Goals**：
  - 不实现通货膨胀、贬值货币、腐败度或战争赔款 10 年分期流水（M1 和谈赔款仅做一次性赔款项）。
  - 不实现海军维护、顾问薪水、外交补贴或殖民维护。
- **量化验收命令与通过标准**：
  1. `python scripts/check_architecture.py` 退出码 0。
  2. `cargo fmt --all -- --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked` 全绿。
  3. **新增核心单测 ≥ 26 个**（`augustus-core` ≥ 22 个 + `augustus-eu4` ≥ 4 个）：
     - 商品价格：`common/prices/*.txt` 解析、未知商品回退价、生产收入 × 自治度 × 建筑修正、12 个月余量累计等于精确年产值；
     - 要塞维护：首都免费、建筑要塞全额、停用减半、非己方/无要塞建筑拦截、停用即清零驻军与启后月恢复；
     - 陆军维护滑条：调低军费后月支出下降、最大士气同步下调（且低维护军队作战士气按新上限）、非法比例拦截；
     - 贷款与破产：手动借贷/还款、月初自动借贷、利息精确按月累加、到期自动展期、达到贷款上限自动破产与 5 年后自动解除、重复破产拦截；
     - 和谈赔款：赔款费用纳入战争分数报价、超 5 份拦截、签约后资金转移与败方自动借贷兜底。

---

### WP-M1-05：`SaveCodec` Schema 演进迁移与和平期/战时财政 AI

- **波次与前置依赖**：Wave 4（依赖 `WP-M1-04` 合入 `main`；与 `WP-M1-06` **完全并行，0 文件冲突**）。
- **目标与边界**：
  1. 落实 [ROADMAP.md](./ROADMAP.md)“自 M1 起正式维护可演进 Schema”承诺：按已锁定决策 #1，在 `WP-M1-03`/`WP-M1-04` 以 `#[serde(default = ...)]` 过渡后，于本包一次性将 `SAVE_SCHEMA_VERSION` 演进至 `2`，在 `augustus-core::save` 建立规范的**版本化迁移链（`v1 -> v2`）**与全量 M1 状态往返校验；
  2. 扩展 `augustus-core::world::ai`，让非玩家国家在和平期与战时均通过**同源 `World::execute(Command, date)`**自主运转内政与财政，使 1444 世界能持续稳定演进 20 年不崩溃、不死锁。
- **预计触及文件清单**：
  - **新建**：
    - `crates/augustus-core/src/world/peace_ai.rs`（和平期与财政 AI 决策子模块，保持 `ai.rs` 模块清晰不过度膨胀）
  - **修改**：
    - `crates/augustus-core/src/save.rs`（`SAVE_SCHEMA_VERSION = 2`；实现 `decode_json` 对 v1 存档的显式结构化迁移 `migrate_v1_to_v2`；拒绝 `0` 或 `> 2` 的未知版本；补充全量 M1 字段的 `SavedGame` 捕获/恢复与跨版本测试）
    - `crates/augustus-core/src/world/saved_state.rs`（完善全部 M1 字段的强一致性校验：君主点数不超上限、稳定度范围、造核进度与日期范围、自治度范围、贷款列表与破产日期合法性）
    - `crates/augustus-core/src/world/ai.rs`（将现有交战决策与新增财政/内政决策整合，新增结构化 `PeaceAiDecision` 供 CLI/调试读取，保留 `WarAiDecision` 兼容）
    - `crates/augustus-core/src/simulation.rs`（在 `run_day` 中：月初第 1 天触发和平期/财政 AI 评估，避免每日对 300+ 国家重复计算导致 20 年压测性能退化；战时军事 AI 仍按日运行）
    - `crates/augustus-core/src/lib.rs`（导出 `PeaceAiDecision` 等调试结构）
    - `apps/augustus-cli/src/debug.rs`（在 `country_report` / `province_report` 中补充君主点数、稳定度、过扩、自治度、核心、生产收入、要塞维护、贷款/破产字段，便于无头调试与压测巡检）
    - `apps/augustus-cli/tests/save_roundtrip_determinism.rs`（同步适配新 Schema 版本断言，新增 v1 静态夹具迁移到 v2 并续算测试）
  - **严禁触碰**：
    - `crates/augustus-godot/**`（关键：不改动 `SaveCodecError` 枚举变体集合，确保 `error_text.rs` 零冲突、零编译报错！）
    - `crates/augustus-eu4/**`、`godot/**`、`scripts/**`
- **核心接口与契约草案**：
  ```rust
  // crates/augustus-core/src/save.rs
  pub const SAVE_SCHEMA_VERSION: u32 = 2;
  pub const MIN_SUPPORTED_SAVE_SCHEMA_VERSION: u32 = 1;

  // SaveCodec::decode_json(bytes):
  // - schema_version == 2 => 直接反序列化
  // - schema_version == 1 => 经 migrate_v1_to_v2(Value) 补齐 M1 确定性默认值
  //   （如 stability=0、monarch_power=初始池、army_maintenance_permille=1000、
  //     现有 owned 省份默认补己方 core、local_autonomy_milli=0、loans=[]）后反序列化
  // - 其他版本 => Err(SaveCodecError::UnsupportedSchemaVersion { found, expected: SAVE_SCHEMA_VERSION })
  ```
  - **和平期与财政 AI 决策管线（`world/peace_ai.rs`，月初第 1 天按 `BTreeMap` 标签确定性顺序执行，100% 经由 `World::execute`）**：
    1. **战时/和平期军费与要塞开关**：
       - 处于战争中（或有未解围敌情）：立刻拉满 `SetArmyMaintenance(1000)` 并启用全部停用要塞；
       - 处于和平期且无迫近宣战计划：若月净收支为负或有未还贷款，下调 `SetArmyMaintenance`（如 `500`）并停用非边境要塞（`SetFortMothballed(true)`）。
    2. **偿还贷款**：有贷款且 `treasury >= loan.principal + safety_buffer`（保留至少 3 个月支出缓冲）时，优先还清到期最早的贷款（`Command::RepayLoan`）。
    3. **核心化新领土**：优先扫描所有己方拥有、控制且非核心的省份，按发展度从高到低、省份 ID 升序依次发起 `Command::StartCoring`（优先消化过扩）。
    4. **稳定度维护**：当 `stability < 0` 且 ADM 点数充裕时执行 `Command::BoostStability`（负稳优先救稳，正稳不盲目冲 +3）。
    5. **按收益造建筑**：无未还贷款、国库高于安全线（建筑费 + 6 个月缓冲）且未处于战争时，从己方已核心化省份中挑选**边际月收入增量最高**的可建建筑（`temple` / `workshop`）发起 `Command::StartConstruction`。
    6. **和平期常备军维护**：和平期若现役团数低于目标比例（如 `land_force_limit * 60%`，且预算可承受、人力充裕），每月最多招募 1 团步兵补齐国防底线。
    7. **占优主动宣战（保守可控，防止世界全图大乱斗）**：
       - 仅当：当前未交战、未破产、无贷款、过扩 = 0%、稳定度 ≥ 0、现役兵力 ≥ 目标常备军；
       - 扫描陆地接壤且无停战协议的邻国，仅当己方战力（现役兵力 + 人力折算）显著高于对方（固定阈值 `≥ 1.6×`）且非玩家保护期（开局前 12 个月不主动宣玩家，避免开局 1 天暴毙）时，按确定性评分选最高目标执行 `Command::DeclareWar`（每国每年最多评估一次主动宣战，并记录冷却防止高频刷战）。
       - 战时 `offer_peace` 同步支持在有富余战争分数时顺带索取和谈赔款（`ducats_loans`）。
- **明确 Non-Goals**：
  - 不实现联盟实力评估、外交好感或包围网计算（属 M2-A）。
  - 不使用任何非确定性随机数或 `HashMap` 迭代顺序（严格 `BTreeMap` + 省份 ID / 标签字典序，保证 100% 确定性）。
- **量化验收命令与通过标准**：
  1. `python scripts/check_architecture.py` 退出码 0。
  2. `cargo fmt --all -- --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked` 全绿。
  3. **新增核心单测 ≥ 16 个**：
     - `SaveCodec`（≥ 6 个）：v2 完整往返（含君主点数/稳定/造核/自治/贷款/破产/维护滑条）、v1 存档自动迁移至 v2 并正常 `restore`、非法版本号（0/3/99）拦截、非法 M1 字段（如 `stability = 5` / `autonomy > 100_000` / 重复 `loan_id`）在 `restore` 时返回结构化 `SaveError`。
     - `peace_ai`（≥ 10 个）：和平期赤字降军费与关要塞、战时自动拉满军费与开要塞、有余钱自动还贷、割地后自动造核、负稳自动升稳、富裕时按收益造建筑、低兵力补常备军、占优宣战（含停战/破产/过扩拦截）、两次相同初始状态推演 365 天最终字节级 100% 确定性一致。

---

### WP-M1-06：垂直切片薄 Binder UI（顶栏 + 省份内政 + 经济窗口 + 和谈赔款）

- **波次与前置依赖**：Wave 4（依赖 `WP-M1-01` 与 `WP-M1-04` 合入 `main`；与 `WP-M1-05` **完全并行，0 文件冲突**）。
- **目标与边界**：严格遵循 [RFC_REACTIVE_UI.md §7.2 五条 M1 防返工铁律](./RFC_REACTIVE_UI.md#72-m1-阶段-ui--binder-编写防返工铁律可直接派发给-m1-codex-worker)，将 M1 全部内政与经济能力以薄 Binder 垂直切片接入对局 UI，确保玩家可在客户端完整游玩 20 年闭环，且在无 EU4 资产目录或缺失任意命名控件的 Mod 夹具下零崩溃优雅降级。
- **预计触及文件清单**：
  - **新建**：
    - `crates/augustus-godot/src/economy.rs`（扁平只读快照投影：`country_economy_info`、`country_politics_info`、`province_politics_info`）
    - `godot/scenes/game/binders/economy_view_binder.gd`（经济垂直切片薄 Binder：收支明细、陆军维护滑条、贷款列表走 `view.bind_keyed_list`、借贷/还款/破产按钮走 `GameSession.dispatch_command`）
  - **修改**：
    - `crates/augustus-godot/src/lib.rs`（注册 `mod economy;`）
    - `crates/augustus-godot/src/session.rs`（在 `dispatch_command` 中补齐 M1 新增的 9 条命令路由；暴露 `get_country_economy_info(tag)`、`get_country_politics_info(tag)`；扩展 `quote_peace` / `make_peace` 支持 `ducats_loans`）
    - `crates/augustus-godot/src/info.rs`（在 `province_info` 与 `country_finances` 扁平快照中补齐生产收入、要塞维护、贷款利息、净收支、君主点数、稳定度、过扩、核心/造核进度、自治度与升降冷却）
    - `crates/augustus-godot/src/error_text.rs`（确保全部 `PoliticsError`、`EconomyError` 中文玩家文案完整且有单测覆盖）
    - `crates/augustus-eu4/src/interface/report.rs`（更新 `UNBOUND_SLOTS`：移除已接通的 `text_ADM`/`text_DIP`/`text_MIL`/`text_stability`，保留未实现的 `text_prestige` 等 M2 槽位）
    - `godot/scenes/game/binders/topbar_binder.gd`（按 5 条铁律重构：顶部集中声明 `SLOTS` 与 `UNBOUND_SLOTS`、`_refresh()` 首行可见性短路、接入真实 ADM/DIP/MIL/稳定度/国库与月净收支/红绿帧图标、Tooltip 独立静态纯函数、使用 `UiView` 别名 API 删去手写循环、增加打开经济窗口与快速升稳入口）
    - `godot/scenes/game/binders/province_view_binder.gd`（接入核心化状态/按钮/进度条、自治度与升/降自治按钮、生产收入、要塞维护开关按钮；全部经 `GameSession.dispatch_command` 下发）
    - `godot/scenes/game/game.gd`、`godot/scenes/game/game.tscn`（挂载 `EconomyViewBinder` 与顶栏切换按钮，零新增多层透传信号）
    - `godot/scenes/info/province_info_panel.gd`（同步展示新内政/经济只读字段，不拆断现有建造/招募/编组/宣战/和谈能力）
    - `godot/scenes/game/peace_dialog.gd`（新增和谈赔款份数调节器 `0..=5` 与实时 `quote_peace` 战争分数联动）
    - `godot/ui/eu4/shell/interface/{topbar.gui, province.gui}`（**增量追加** M1 控件名以供 CI 无头夹具测试，严禁删除 `crates/augustus-eu4/tests/interface.rs` 已断言的任何既有控件）
    - `godot/tests/headless_smoke.gd`（新增 `EconomyViewBinder` 节点契约、无 EU4 目录回退、缺单个命名控件 Mod 容错、及贷款列表 `bind_keyed_list` 复用烟测）
  - **严禁触碰**：
    - `crates/augustus-core/**`、`apps/**`、`scripts/check_architecture.py`
- **核心接口与契约草案**：
  - **扁平只读快照契约（Rust → Godot）**：
    - `get_country_politics_info(tag)`：`{ adm, dip, mil, adm_gain, dip_gain, mil_gain, power_cap, ruler_name, ruler_adm, ruler_dip, ruler_mil, stability, can_boost_stability, boost_stability_cost, overextension_text, overextension_permille, bankrupt, bankrupt_until }`
    - `get_country_economy_info(tag)`：`{ treasury, treasury_negative, monthly_tax, monthly_production, total_income, base_army_maintenance, excess_army_maintenance, army_maintenance, fort_maintenance, loan_interest, total_expense, monthly_balance, in_deficit, army_maintenance_permille, loan_size, max_loans, can_take_loan, can_declare_bankruptcy, loans: [{ id, principal, interest_rate_text, due_date, can_repay }] }`
    - `province_info(id)` 增量字段：`{ monthly_production, trade_good_price, is_core, can_core, coring_cost, coring_progress_permille, coring_completes_on, local_autonomy_text, local_autonomy_milli, can_raise_autonomy, can_lower_autonomy, autonomy_cooldown_until, fort_monthly_maintenance, can_toggle_fort_mothball }`
  - **严格落地 RFC §7.2 五条防返工铁律**：
    1. 每个 Binder `_refresh()` 首行强制 `if not is_visible_in_tree(): return`，不缓存任何可写财政/点数状态。
    2. 所有 M1 新操作（`boost_stability`、`start_coring`、`cancel_coring`、`change_autonomy`、`set_fort_mothballed`、`set_army_maintenance`、`take_loan`、`repay_loan`、`declare_bankruptcy`）全部经 `GameSession.dispatch_command(kind, payload)` 一跳直达 Rust，**0 条新增透传 `signal`**。
    3. 经济窗口贷款列表与收支项严格走 `view.bind_keyed_list("loans_list", "loan_entry", loans, "id", _bind_loan_row)`，0 处循环 `queue_free()`。
    4. 控件操作全部走 `UiView` 别名 API（静默容忍控件缺失）；顶栏财政、君主点数、稳定度、经济收支 Tooltip 全部抽为 `static func _format_*_tooltip(data: Dictionary) -> String` 纯函数。
    5. 每个 Binder 顶部声明 `const SLOTS := { ... }` 与 `const UNBOUND_SLOTS := [...]`（如 `text_prestige`, `text_merchants`, `text_sailors`, `text_diplomats`, `text_missionaries` 显示 `—` 并注明 M2 待接入），零假 `"0"`，零新色码解析，零 `FileAccess`。
  - **经济窗口载体（已锁定决策 #2）**：优先直绑 EU4 原版 `interface/countryeconomyview.gui`（通过 `UiRuntime` + 别名槽位 + `bind_keyed_list`），无目录或关键控件不足时自动降级轻量原生交互回退壳，保证有原版目录与无原版目录（CI）双态均完整可操作。
- **明确 Non-Goals**：
  - 不重做既有军事总览、军队编组、建造面板或宣战弹窗的视觉换皮（保持 M0 稳定可玩）。
  - 不在 GDScript 侧做任何税收/生产/贷款额度公式计算（全部由 Rust 快照给出）。
- **量化验收命令与通过标准**：
  1. `python scripts/check_architecture.py` 退出码 0（规则 1–8 & 10 全绿，特别是规则 7 禁深层路径、规则 8 禁循环 `queue_free()`）。
  2. `cargo fmt --all -- --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked` 全绿（含 `augustus-godot` 新增 `error_text` 与 `dispatch_command` 路由测试 + `augustus-eu4` `shell` 夹具测试无回归）。
  3. `godot --headless --path godot --editor --import` 与 `godot --headless --path godot --script res://tests/headless_smoke.gd` 退出码 0：
     - 断言 `game.tscn` 含 `TopbarBinder`、`SpeedControlsBinder`、`ProvinceViewBinder`、`EconomyViewBinder` 及全部既有 M0 节点（零回退）；
     - 断言无 EU4 目录时 4 个 Binder 均正确构建可用回退控件；
     - 断言残缺 `.gui` 夹具（缺单个命名控件）下 0 报错且 `UiDiagnostics` 记录去重缺失名。

---

### WP-M1-07：M1 全量集成验收、20 年无头确定性压测与文档收口

- **波次与前置依赖**：Wave 5（串行依赖 `WP-M1-05` 与 `WP-M1-06` 全部合入 `main`，作为 M1 最终出口门禁）。
- **目标与边界**：兑现 [ROADMAP.md](./ROADMAP.md#3-量化验收标准-1) 全部 M1 出口量化标准——在 `augustus-cli` 落地 **1444–1464（20 年 = 7,305 天）全自动无头压测与第 10 年存读档续算哈希 100% 一致性验证**，核验全仓单测增量、双平台 CI 与实机可玩性，并收口路线图/计划状态文档。
- **预计触及文件清单**：
  - **新建**：
    - `apps/augustus-cli/tests/m1_twenty_year_determinism.rs`（20 年无头压测 + 第 10 年存读档续算字节级哈希一致性集成测试：包含 CI 必跑的多国合成世界夹具 + `AUGUSTUS_EU4_DIR` 环境变量门控的完整 1444 原版全图 20 年压测）
  - **修改**：
    - `apps/augustus-cli/src/main.rs`（可选新增 `augustus headless-sim --game-dir <DIR> --years <N> --player <TAG> --save-at-year <K>` 离线压测子命令，复用同一无头验证逻辑）
    - `docs/ROADMAP.md`、`docs/M1_PLAN.md`（仅在全部门禁通过后更新 M1 验收结论与实际单测统计数据）
  - **严禁触碰**：
    - `crates/augustus-core/src/**`、`godot/scenes/**`（若压测暴露任何模拟 Bug、溢出、死锁或 UI 缺陷，应开独立修复提交或在对应域修复，绝不在验收测试里绕过或放宽断言！）
- **核心压测与断言设计**：
  1. **CI 必跑 20 年多国合成夹具压测（无外部 EU4 目录依赖，执行时间目标 < 5s）**：
     - 构造含 6 个邻接国家（强国/弱国/负债国/多要塞国/高发展商品国）、18 个陆地省份、多种商品价格与可建建筑（`temple`/`workshop`/`fort_15th`）的 1444.11.11 世界。
     - 连续无头推进 **7,305 天（1444.11.11 → 1464.11.11）**，全程开启和平期与战时 AI（含 1 个观察者玩家国或模拟玩家执行升稳/调军费/造核/借贷/还贷命令序列）。
     - 每月断言全图不变式：
       - 所有国家国库、月收支、生产收入、要塞维护、利息均为有限 `Decimal`（无溢出、无负本金贷款、无 `autonomy > 100_000`、无 `stability` 越界 `-3..=+3`、无 `monarch_power > cap`）；
       - 20 年内确实发生过真实内政与经济活动（至少有国家完成过建造、造核、调军费、借贷/还款或战争与割地和谈），证明世界“活起来”而非静止空转。
     - **第 10 年（3,652 天）存读档分叉确定性校验**：
       - 路径 A 连续跑满 7,305 天；
       - 路径 B 在第 3,652 天经 `SaveCodec::write_atomic` 落盘，再 `SaveCodec::read_file` + `SavedGame::restore` 续算剩余 3,653 天；
       - 断言路径 A 与路径 B 在 1464.11.11 的 `SaveCodec::encode_json` 规范化输出 **SHA-256（或字节流）100% 完全一致**。
  2. **本机全图 1444–1464 压测（`AUGUSTUS_EU4_DIR` 存在时运行）**：
     - 载入真实 EU4 1444.11.11 开局（全图数千省份与数百国家），无头跑通 20 年并验证第 10 年存读档续算最终状态哈希 100% 一致，同时打印总耗时与关键世界演化统计（总战争数、总造核数、总建筑数、破产次数）。
- **明确 Non-Goals**：
  - 不在 M1-07 引入 M1.5 的任何响应式 UI 重构。
  - 不把外部 EU4 资产提交进仓库。
- **量化验收命令与通过标准**：
  1. `python scripts/check_architecture.py` 退出码 0。
  2. `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo build --workspace --locked`、`cargo test --workspace --locked` 全绿。
  3. 核验 `crates/augustus-core` 相比 `main@6c0e8d6`（135 个单测）净新增核心单元测试 **≥ 60 个**（总计 ≥ 195 个）。
  4. `cargo test -p augustus-cli --test m1_twenty_year_determinism --locked` 全绿（有本机 EU4 目录时加跑全图 20 年压测）。
  5. `godot --headless --path godot --editor --import` 与 `godot --headless --path godot --script res://tests/headless_smoke.gd` 在 `ubuntu-latest` 与 `windows-latest` 双平台均退出码 0。
  6. 实机端到端手工验收通过：玩家可连玩 20 年完整走通“和平期调军费/关要塞造建筑 → 攒点升稳 → 宣战借贷打赢割地索赔 → 造核还贷 → 存读档续玩”。

---

## 4. M1 单测增量预算与 M1.5 / M2 衔接核对

### 4.1 M1 新增核心单元测试预算（对齐 ROADMAP ≥ 60 要求）

| 模块 / WP | 覆盖主题 | 最低预算 |
| --- | --- | :---: |
| `WP-M1-02`（`modifier.rs` + `timed_task.rs`） | 分层修正聚合、下限钳制、来源追溯、定时进度与阶梯退款 | 14 |
| `WP-M1-03`（`politics.rs` + `world/politics.rs` + `eu4/history.rs`） | 君主点数池、君主回退、稳定度、过扩、核心化、自治度与历史 `add_core` | 22 |
| `WP-M1-04`（`loan.rs` + `world/loans.rs` + `economy.rs` + `eu4/prices.rs`） | 商品价格、生产收入、要塞维护与开关、军费滑条联动士气、贷款/破产、和谈赔款 | 26 |
| `WP-M1-05`（`save.rs` + `world/peace_ai.rs`） | `SaveCodec` v1→v2 迁移、强一致性校验、和平期/财政 AI 确定性 | 16 |
| `WP-M1-07`（`augustus-cli/tests/`） | 20 年无头压测 + 10 年存读档哈希一致性 | 4 |
| **合计** | **超过 ROADMAP ≥ 60 要求的安全余量** | **≥ 82（其中 `augustus-core` 纯核心单测 ≥ 70）** |

### 4.2 与 M1.5（响应式 UI）及 M2（外交/海陆/科技）的无缝衔接点

1. **零返工衔接 M1.5**：`WP-M1-01` 已落地 `dispatch_command` 与 `bind_keyed_list`，`WP-M1-06` 严格遵守 RFC §7.2 五条铁律（集中 `SLOTS`/`UNBOUND_SLOTS`、可见性短路、扁平快照、纯函数 Tooltip）。进入 M1.5 时，顶栏/省份/经济 Binder 只需删去 `_refresh()` 样板并切换至 `UiDataContext`，核心和桥接命令零返工。
2. **零返工衔接 M2**：
   - `ModifierKey` / `ModifierSource` 已预留清晰枚举扩展位，M2-C 的科技/理念/宗教/文化可直接挂入同一 `ModifierBreakdown` 管线；
   - `SaveCodec` 在 M1 确立 `v1 -> v2` 迁移链模板后，M2-A/B/C 每次新增状态（外交关系、舰队、科技树）只需追加单步迁移函数；
   - `world/peace_ai.rs` 与 `world/ai.rs` 全部通过 `World::execute(Command, date)` 下达指令，M2 外交/海陆 AI 可沿同一架构叠加。

---

## 5. 已拍板关键设计决策（2026-12-08 锁定）

以下 **5 项关键工程与玩法设计决策**已于 **2026-12-08** 正式拍板，全部采纳推荐方案 A，作为 M1 各工作包执行与评审的硬性约束（下文保留原选项对比作为决策备忘录）：

| 编号 | 决策主题 | 适用范围 | 已采纳结论（2026-12-08 锁定） |
| :---: | --- | --- | --- |
| **#1** | 存档 Schema 演进 | `WP-M1-03` / `04` / `05` | **方案 A**：`WP-M1-03` 与 `WP-M1-04` 新增字段先以 `#[serde(default = ...)]` 过渡，`WP-M1-05` 一次性将 `SAVE_SCHEMA_VERSION` 升至 `2` 并落地正式 `migrate_v1_to_v2` 与跨版本测试 |
| **#2** | 经济窗口 UI 载体 | `WP-M1-06` | **方案 A**：优先直绑 EU4 原版 `interface/countryeconomyview.gui`（通过 `UiRuntime` + 别名槽位 + `bind_keyed_list`），无目录或关键控件不足时自动降级轻量原生交互回退壳 |
| **#3** | 1444 缺失君主与核心默认策略 | `WP-M1-03` | **方案 A**：无历史君主或历史冲突国家按确定性 `3/3/3`（`fallback_ruler_skill = 3`）兜底；真实 1444 历史精确回放 `add_core` / `remove_core`（仅无 `add_core` 记录的最小合成测试夹具按默认规则兜底） |
| **#4** | 经济与和平期 AI 数值口径 | `WP-M1-04` / `05` | **方案 A**：贴近 EU4 1.37.5 稳健口径——陆军维护滑条 `0..=1000` 对应 `50%~100%` 军费（最大士气线性降至最低 `0.51`，`0` 停止补员）；动态贷款上限 `clamp(floor(月总收入 / 单笔月利息), 5, 50)`；和平期 AI 无债、0 过扩、稳 `≥ 0` 且实力 `≥ 1.6×` 才宣战（开局前 12 个月不主动宣玩家） |
| **#5** | 可建造建筑与双波次并行 | `WP-M1-04` / 全局排期 | **方案 A**：`WP-M1-04` 将 `constructible` 开放为 `["temple", "workshop", "fort_15th"]` 三类基础建筑；采用 Wave 1（`WP-M1-01` ∥ `WP-M1-02`）与 Wave 4（`WP-M1-05` ∥ `WP-M1-06`）双波次并行 |

### 决策点 1：M1 存档 Schema 版本演进策略（`SaveCodec`）
- **背景**：当前 `crates/augustus-core/src/save.rs:14` 为 `SAVE_SCHEMA_VERSION = 1`，`docs/ROADMAP.md` 规定“自 M1 起正式维护可演进 Schema”。M1 将在 `WP-M1-03` 与 `WP-M1-04` 分两批向 `Country`/`Province`/`CountryFinances` 新增字段。
- **选项 A（已采纳 · 2026-12-08）**：`WP-M1-03` 与 `WP-M1-04` 新增字段先加合理 `#[serde(default = ...)]` 保持期间单测平滑，在 `WP-M1-05` 一次性将 `SAVE_SCHEMA_VERSION` 升至 **`2`**，落地正式的 `migrate_v1_to_v2` 迁移函数与 v1→v2 夹具往返测试，自此锁定 v2 契约。
  - *优点*：避免在 M1 中间态产生无意义的 v1→v2→v3 过渡版本号，且交付清晰的 v1→v2 迁移示范供 M2 复用。
  - *缺点*：WP-M1-03/04 合入期间短期存在未升版本号的新字段（仅影响未发布的主干开发档）。
- **选项 B（未采纳）**：在 `WP-M1-03` 即刻升至 v2、在 `WP-M1-04` 再升至 v3，每个 PR 独立维护单步迁移。
  - *优点*：任意中间提交都严格遵守版本单调递增。
  - *缺点*：在单个里程碑内产生临时内部版本号，增加测试夹具维护噪声。

### 决策点 2：经济窗口垂直切片的 UI 载体策略（`WP-M1-06`）
- **背景**：M1 需交付经济窗口（收支明细、陆军维护滑条、借贷/还款列表）。EU4 原版提供 `interface/countryeconomyview.gui`（但 CI 无 EU4 资产目录）；同时本仓尚处于 M1 阶段，完整原生 `UiSpec` 构造器排在 M1.5。
- **选项 A（已采纳 · 2026-12-08）**：**优先直绑 EU4 原版 `interface/countryeconomyview.gui`（通过 `UiRuntime` + 别名槽位 + `bind_keyed_list`）+ 内置无资产/缺控件时自动降级的轻量原生交互回退壳**（与现有 `TopbarBinder` / `ProvinceViewBinder` 架构 100% 一致）。
  - *优点*：玩家挂本机 EU4 目录即可见原版经济页皮肤，CI 无目录环境与 Mod 删改控件场景下回退壳同样 100% 可操作、可烟测。
  - *缺点*：需在 `EconomyViewBinder` 内同时维护一份紧凑的 fallback 控件构建函数（约 60–80 行）。
- **选项 B（未采纳）**：M1 经济窗口完全采用 Godot 原生 `.tscn` 过渡壳（类似 `military_overview.tscn`），待 M1.5 `UiSpec` 落地后再接 EU4 `.gui` 皮肤。
  - *优点*：M1-06 实现最快，无需适配 `countryeconomyview.gui` 控件命名。
  - *缺点*：与 ROADMAP“垂直切片薄 Binder”方向略慢半拍，M1.5 需再做一次 EU4 `.gui` 绑定迁移。

### 决策点 3：1444 开局缺失君主三围与省份核心默认策略（`WP-M1-03`）
- **背景**：审计发现 `history.rs` 已加载历史君主三围，但仍有少数国家（无历史君主块、共和国/特殊政体、或历史冲突国家如 `SOF`）在开局时 `country.monarch == None`；另测试夹具或部分小省份可能未写 `add_core`。
- **选项 A（已采纳 · 2026-12-08）**：
  1. 无历史君主或冲突回退时，按确定性中位值 **`3/3/3`** 计算君主点数产出（确保无君主小国不会被锁死在 0 产出，且完全确定性无 RNG 依赖）；
  2. 省份历史优先精确回放 `add_core` / `remove_core`；若某有主陆地省份在开局历史中**没有任何 `add_core` 记录**（主要针对最小合成单测夹具），仅在单测构造或兜底规则下默认赋予当前所有者核心；真实 1444 历史按原版 `add_core` 精确还原（允许开局存在少量真实历史非核心领土）。
- **选项 B（未采纳）**：无历史君主时按 `0/0/0` 仅吃基础 +3 点/月；开局全部有主省份强制视为所有者核心（忽略历史 `add_core` 差异）。
  - *优点*：实现更简单，开局零过扩。
  - *缺点*：与 EU4 1444 真实历史及小国平衡性偏差较大。

### 决策点 4：贷款破产口径、陆军维护滑条公式与和平期 AI 保守度（`WP-M1-04` / `WP-M1-05`）
- **背景**：这三个数值口径直接决定“20 年无头推演是否出现全球破产潮或死水一潭”。
- **选项 A（已采纳 · 2026-12-08 · 贴近 EU4 1.37.5 稳健口径）**：
  1. **陆军维护滑条**：`0..=1000` 对应支出 `50%..=100%`（即 EU4 标准最低付半薪），最大士气随滑条线性降至最低 `0.51`（`510` milli），滑条为 `0` 时停止补员；
  2. **贷款上限与破产**：动态上限 = `clamp(floor(月总收入 / 单笔月利息), 5, 50)`（防止微型小国 1 笔贷款就秒破产，也防大国无限借债）；超上限仍赤字时自动破产（清空债务、稳降至 -3、5 年 -50% 士气）；
  3. **和平期 AI**：保守扩张——仅在无债、0 过扩、稳 ≥ 0 且实力 ≥ 1.6× 邻国时宣战（开局前 12 个月不主动宣玩家），保证 20 年内既有真实局部战争与扩张，又不会全图失控崩溃。
- **选项 B（未采纳 · 更激进/简化口径）**：
  - 陆军维护滑条 `0..=1000` 直接对应支出 `0%..=100%`；固定贷款上限 20 笔；AI 实力 ≥ 1.2× 即可宣战。
  - *优点*：玩家和平期省钱体感更强，世界战争更频繁。
  - *缺点*：0 军费偏离 EU4 真实经济平衡，AI 1.2× 阈值在 20 年无头压测中更容易引发连环破产。

### 决策点 5：M1 可建造建筑开放范围与波次并行安排确认
- **背景**：当前 `crates/augustus-eu4/src/world/buildings.rs:174` 仅开放了 `temple`（`constructible: id == "temple"`）。M1 新增生产收入与要塞维护后，是否顺带开放生产建筑与要塞建筑？另确认 Wave 1（`WP-M1-01` ∥ `WP-M1-02`）与 Wave 4（`WP-M1-05` ∥ `WP-M1-06`）的双并行排布。
- **选项 A（已采纳 · 2026-12-08）**：
  1. 在 `WP-M1-04` 将 `constructible` 从仅 `temple` 扩展为 **`["temple", "workshop", "fort_15th"]`**（税收、生产、要塞三类核心经济/防御建筑各开放 1 级基础款，无科技门控，刚好完整支撑 M1 闭环）；
  2. 采纳 **Wave 1（`01` ∥ `02`）与 Wave 4（`05` ∥ `06`）双波次并行**，缩短 M1 关键路径至 5 步。
- **选项 B（未采纳）**：M1 保持仅 `temple` 可建造（延后 `workshop`/`fort_15th` 到 M2-C 科技解锁）；所有 7 个 WP 严格全串行执行。
  - *优点*：改动面最小，零合并节奏协调成本。
  - *缺点*：玩家在 M1 无法亲手造生产工坊或新建城堡体验完整经济/要塞投资闭环，且总交付周期拉长约 30%。
