# Project Augustus 架构规范

## 1. 怎样追踪一次操作

以在决议页启用政策为例。界面先读取本国的候选和费用，玩家确认后提交命令。模拟端根据当前世界重算资格与费用，成功后一起更新政策、点数和修正。若跨日后报价失效，界面需要重新查询。联机时这一步由房主或专用服执行，其他席位只能收到允许公开的结果。

这一过程把四件事分开了。内容层解释原版声明，规则层决定能否执行，网络层按席位传递结果，Godot 负责展示和收集输入。玩法细节见[国家政策](GAMEPLAY_RULES.md#19-国家政策)，协作流程见[贡献指南](../CONTRIBUTING.md)。

## 2. 分层与依赖

```mermaid
flowchart LR
    Files[本机游戏、DLC、Mod] --> VFS[通用引擎与内容栈]
    VFS --> EU4[EU4 内容适配]
    EU4 --> World[开局世界与规则]
    World --> Server[专用服或房主]
    Server --> Net[按席位同步]
    Net --> Session[Godot 会话]
    World --> Local[本地模拟]
    Local --> Session
    Local --> CLI[无头工具]
    EU4 --> Assets[界面、地图与视听资产]
    Assets --> GUI[Godot 客户端]
    Session --> GUI
```

上图表示数据流。代码依赖遵循下表，通用引擎无需了解具体游戏。

| 目录 | 职责 | 边界 |
| --- | --- | --- |
| [augustus-engine](../crates/augustus-engine/) | 文件叠加、历法、随机流、计算池、修正累加和通用界面描述 | 不依赖 EU4、Godot 或规则核心。独立[示例模块](../examples/sample-module/)演示复用。 |
| [augustus-eu4](../crates/augustus-eu4/) | 装配地图、书签、历史、脚本与资源，把声明转换成规则或界面描述 | 原版文件名、语法和编码留在这里，Godot 着色器由桥接层生成。 |
| [augustus-core](../crates/augustus-core/) | 管理世界、命令、日结、脚本执行、查询、存读和席位可见性 | 不访问界面节点，不生成玩家文案，不依赖内容解析器。 |
| [augustus-net](../crates/augustus-net/) | 大厅、身份、权威房间、客户端副本、TCP 与中继 | 传输和合并核心已过滤的数据，不在客户端推演对手。 |
| [augustus-godot](../crates/augustus-godot/) 与 [godot](../godot/) | 会话、资源、地图、界面运行时和窗口绑定 | 主线程领取已提交的结果。控件不持有独立的规则状态。 |
| [augustus-cli](../apps/augustus-cli/) | 内容检查、脚本统计、无头模拟、调试与 MCP | 与客户端共用规则。无头会话有自己的时间线。 |
| [augustus-server](../apps/augustus-server/) | 独立托管、中继和本机联机验证 | 可脱离 Godot 运行。 |

## 3. 运行机制

### 3.1 从文件到开局

[虚拟文件系统](../crates/augustus-engine/src/vfs/)按基础游戏、DLC 和 Mod 组织目录和 ZIP。上层可覆盖同名资源，也可通过 `replace_path` 遮蔽下层目录。查询单个文件与枚举目录必须遵守同样的遮蔽规则。会话共用内容视图，避免地图、兵模、音乐和界面各自决定加载顺序。

[规则装配](../crates/augustus-eu4/src/assets/rules.rs)从安装目录独立构建。自动开局根据内置包目录选择 1.37.5 零付费七包或纯文件。显式选择可装配完整 DLC，读档按已记录的规则恢复。渲染层能读取某个美术包，不代表模拟启用了相应玩法。

[OpeningWorld](../crates/augustus-eu4/src/world.rs)根据日期装配历史和声明。脚本条件有真、假、未知三种结果。即便声明解析成功，缺少条件、效果或修正的实际用途时，也可能无法执行。可用 `scripts-audit` 分别检查条件支持程度与选定国家的开局判断。

[脚本审计](../crates/augustus-core/src/script/ast.rs)遍历所有分支，列出潜在缺口。[效果执行](../crates/augustus-core/src/script/exec.rs)按顺序读取当前世界。`if` 只进入首个为真的分支，只有所有条件明确为假才执行 `else`。组合条件按三值逻辑求值，结果仍然未知时停止并返回错误。随机列表只计算仍有非零权重的修正，迭代先选定目标再执行。没有目标时跳过循环体。

进入子作用域后，`THIS` 指向当前目标，`PREV` 指向上一层，`ROOT` 和 `FROM` 沿用根目标和来源。改国号后，作用域、命名目标和已选定的国家跟随原实体。显式国家标签在用到时重新解析。效果失败由调用方放弃本次操作，执行器自身不提交。

### 3.2 世界、命令和存档

单机模拟线程或联机权威端独占可写的 `World` 和 `Simulation`。查询只读，命令在提交时检查身份、目标和当前条件。日结由 [45 个节点](../crates/augustus-core/src/simulation/stages.rs)组成，按是否月初、是否启用 AI 选择执行计划。可并行的预算与贡金准备只读取同一时期的世界，实际扣款有确定顺序。

[决议、任务奖励和事件选项](../crates/augustus-core/src/script/exec.rs)先筛选前置条件，再用同一个脚本执行器在候选世界中执行。查询只返回可用状态或选项编号，丢弃候选世界、随机进度和通知。命令按当前状态重新执行，成功才一并提交。AI 的决议和任务候选只用于排序与筛选，最终仍须执行成功。

可见事件进入待选列表时已结算即时效果。选项与 `after` 一起执行，失败时保留待选实例。读档或重试只处理后续选择。隐藏事件在触发时完成选择。自动选择对每个候选最多尝试一次，只有没有满足条件的候选时才走无选项流程。日结按到期日和序号处理当天开始时已到期的事件，失败的项目保留原序号，下次日结再试。

以建国为例，模拟端在一次提交中迁移国家身份和关联数据，保留原有席位。国家代次用来区分先后使用同一国号的国家。建国前取得的报价随身份变化失效，界面要按新身份重新查询。宫廷人物也有独立身份，联统双方可以指向同一位君主。

[SaveCodec](../crates/augustus-core/src/save.rs) 只接受当前存档格式 27。先检查顶层版本，再从原始 JSON 校验重键、必填字段和规则选择。按原内容栈恢复持久数据与跨日任务，保留已转存的 v27 状态，不重放开局奖励。检查点独立校验锁步协议，复用同一世界恢复逻辑。联机开房只接受当前格式、规则匹配且未受调试污染的存档。当前锁步协议 50、规则 49、随机算法 1，网络使用 TCP v4。

### 3.3 从提交到刷新

[DirtyDomains](../crates/augustus-core/src/dirty.rs) 使用 64 位位图，位 0–37 标记 38 类变化，包括国家身份、宫廷和继承。变化标记决定哪些读数需要更新，事件则供消息、回执和自动化消费。标记本身不授予读取权限。

[权威增量](../crates/augustus-core/src/world/sync.rs)在服务端按席位生成。服务端先按视野和控制权裁剪，再将变化编码为基础数据与十组增量扩展。例如联姻双方都已知时可以公开关系，继承争议的待答信息只交给控制该国的玩家。分组、清除和重连规则见[模拟与联机框架](模拟与联机框架.md)。

### 3.4 Godot 桥接与窗口

- `AugustusSession` 管理本地模拟、联机房主或客户端会话，接收命令，提供查询与回执。`GameSession` 每帧调用 `poll_simulation()`，将提交交给 `UiRefreshController`。面板按可见性、变化类别和对象订阅刷新。
- `AugustusMapRenderer` 管理地图绘制数据和局部更新。省份易主、探索范围和军队移动只刷新受影响的内容。
- `AugustusAssetBridge` 处理纹理、字体、模型与效果。界面运行时根据原版描述构建窗口，Binder 按控件名绑定数据和操作。[窗口绑定脚本](../godot/scenes/game/binders/)按页面组织，共用组件负责重复交互。

### 3.5 内容与表现的分界

原版 `.gui` 定义窗口和模板，`.gfx` 定义精灵。动态内容使用原槽位和可复用列表，缺失控件时局部降级。悬停提示按需查询。富文本由 Rust 解析，运行时消费结构化片段。效果参数由内容层读取，桥接层生成 Godot 代码，动态编译集中在 `fx_shader.gd`。原版窗口的接入范围见[界面与渲染现状](GUI与渲染现状及余项.md)。

### 3.6 调试与自动化

[CLI 的 13 个 MCP 工具](../apps/augustus-cli/src/mcp.rs)按用途分为四组。

| 用途 | 工具 |
| --- | --- |
| 建立、保存和恢复会话 | `session_start`、`session_save`、`session_load` |
| 查看局势与可选操作 | `observe_summary`、`query_state`、`legal_actions`、`poll_events` |
| 操作游戏 | `execute_command`、`advance`、`debug_exec` |
| 查看和操作窗口 | `screenshot`、`ui_inspect`、`ui_action` |

先查询当前国家的可用操作，再带上返回的目标和报价执行命令。天朝、行政、商贸、谍报、列强和革命等玩法共用这些入口。界面工具需连接本机 Godot 调试会话，截图来自实际运行的窗口。调试命令需额外授权，联机对局禁用调试 IPC。

## 4. 不可突破的架构铁律与自动化门禁索引

### 4.1 10 条核心架构铁律

1. **单一真相源**：可变游戏状态只存于 `augustus-core::World` 与 `Simulation`，前端/桥接层/CLI 不维护第二份可写业务状态。
2. **核心纯净性**：`crates/augustus-core/src/` 严禁 UI 成员名、非注释 CJK 文案或退化符号；错误统一使用结构化英文错误码。
3. **单一内容与资产入口**：除登记的本地 FileAccess 操作外，`godot/` 严禁 `FileAccess`/`ZIPReader` 直读本地或 EU4 文件，`augustus-godot` 禁用 `ZipReader`，统一走 `augustus-engine::vfs` + `AugustusAssetBridge`。
4. **Shader、引擎与 IR 边界纯净**：`crates/augustus-eu4/src/` 严禁出现 `.gdshader` 或 Godot 着色器语法；`crates/augustus-engine` 与 `examples/sample-module` 严禁依赖 `augustus-core`/`augustus-eu4`/`augustus-godot`/`godot`/`jomini` 或泄漏 EU4 资源路径、`GuiDocument`/`EU4_*`、`§` 色码及非 `src/ui` UI 成员名与非注释 CJK。
5. **禁止 God Object 与重复加载**：三大桥接类职责保持分离；`ContentView` 与 `AssetBridge` 按内容视图去重缓存；`country_select.gd` ≤ **450 行**。
6. **零空壳与零退役回流**：严禁铺设未接规则的空壳面板或孤儿玩法脚本，严禁恢复 `FORBIDDEN_PATHS` 与 `RETIRED_SYMBOLS`。
7. **松耦合容错绑定**：`godot/scenes/game/binders/` 严禁出现含 `/` 的 `get_node`/`$` 深路径；只按逻辑 `name` 经 `UiView` 操作控件并静默容忍缺失。`move_template` 仅允许移动已挂载的动态模板实例，`place_template` 仅允许动态模板实例或顶层根窗口在自身运行时内就地停靠。两者均拒绝搬移原版 `.gui` 静态子控件。需求与生效的原版 `.gui` 父子层级、显示条件或槽位归属冲突时，必须立即停工上报维护者确认，禁止私改父节点、隐藏无关控件借位或用外置补丁强加入口。
8. **增量列表复用**：`godot/scenes/**/*.gd` 严禁在 `for` 循环体内调用 `.free()`/`.queue_free()`；动态列表使用 `UiView.bind_keyed_list` / `UiListController`。
9. **单轨刷新与统一色码**：禁止在 `godot/scenes/game/` 手写 `1 << N` 位掩码（一律 `AugustusSession.DIRTY_*`）；禁止绕开 `UiRefreshController` 裸连 `world_committed`；禁止在 `godot/scenes/` 出现裸 `§` 色码字面量及前端手写 `§` 解析器、`JSON.parse_string` UI 文档或 `Expression`/`eval`。
10. **存档与确定性闭环**：新增核心状态须纳入 `SavedGame` 与 `SaveCodec` 读写并传播 `debug_tainted`，保持 `BTreeMap`、定点 `Money`/`Decimal` 与确定性 `RandomStream` 约束。

### 4.2 自动检查的覆盖范围

运行 `python -X utf8 scripts/check_architecture.py` 查看[自动检查](../scripts/check_architecture.py)的当前范围。脚本检查模块依赖、文件访问、着色器边界与界面绑定，也会查找孤立脚本、已移除的接口和绕过统一刷新流程的代码。它不能代替具体玩法、存读与联机测试，相关命令见[贡献指南](../CONTRIBUTING.md)。
