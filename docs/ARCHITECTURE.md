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

[OpeningWorld](../crates/augustus-eu4/src/world.rs)根据日期装配历史和声明。脚本条件有真、假、未知三种结果。即便声明解析成功，缺少条件、效果或修正的实际用途时，也可能无法执行。可用 `scripts-audit` 分别检查条件支持程度与选定国家的开局判断。

### 3.2 世界、命令和存档

单机模拟线程或联机权威端独占可写的 `World` 和 `Simulation`。查询只读，命令在提交时检查身份、目标和当前条件。日结由 [45 个节点](../crates/augustus-core/src/simulation/stages.rs)组成，按是否月初、是否启用 AI 选择执行计划。可并行的预算与贡金准备只读取同一时期的世界，实际扣款有确定顺序。

| 核心接口 | 变体数 | 用途 |
| --- | ---: | --- |
| [ModifierKey](../crates/augustus-core/src/modifier.rs) | 208 | 规则可以读取的修正键 |
| [ModifierSource](../crates/augustus-core/src/modifier.rs) | 70 | 区分修正来源，便于叠加和撤销 |
| [Command](../crates/augustus-core/src/command.rs) | 175 | 提交玩家和 AI 的操作 |
| [QueryRequest](../crates/augustus-core/src/query.rs) | 41 | 按权限查询页面、详情和报价 |
| [EventKind](../crates/augustus-core/src/events.rs) | 67 | 描述已经发生的模拟事件 |

表中按 Rust 枚举的顶层变体计数。例如多个隐蔽行动共用一个命令，原版的脚本事件也远多于模拟事件种类。

[存档格式 25](../crates/augustus-core/src/save.rs)支持从 v1 逐版迁移。恢复时先装配开局内容，再恢复持久数据和跨日任务。旧档缺失的历史按迁移规则处理，不能把现行开局奖励重新发给旧局。联机开房只接受当前格式、规则匹配且未受调试污染的存档。当前协议 25、规则 24、随机算法 1，网络使用 TCP v4。

### 3.3 从提交到刷新

[DirtyDomains](../crates/augustus-core/src/dirty.rs) 用位 0–37 标记 38 类变化，末两位为宫廷和继承。变化标记决定哪些读数需要更新，事件则供消息、回执和自动化消费。标记本身不授予读取权限。

[权威增量](../crates/augustus-core/src/world/sync.rs)在服务端按席位生成。`ListPatch` 用 64 位标记列表变化，包括独立保障和本国间谍席位。省份补丁位 22、23、24 分别表示公司成员、革命状态和伟大工程。`AuthoritativeDelta` 用十组扩展传递公司与节点政策、行政、传统与情报、革命与训练、列强、竞争、军事、宫廷与继承、信仰与交互、国家身份与建国数据。分组、清除和重连规则见[模拟与联机框架](模拟与联机框架.md)。

### 3.4 Godot 桥接与窗口

- `AugustusSession` 管理本地模拟、联机房主或客户端会话，接收命令，提供查询与回执。`GameSession` 每帧调用 `poll_simulation()`，将提交交给 `UiRefreshController`。面板按可见性、变化类别和对象订阅刷新。
- `AugustusMapRenderer` 管理地图绘制数据和局部更新。省份易主、探索范围和军队移动只刷新受影响的内容。
- `AugustusAssetBridge` 处理纹理、字体、模型与效果。界面运行时根据原版描述构建窗口，Binder 按控件名绑定数据和操作。当前 [binders 目录](../godot/scenes/game/binders/)包含 72 个 GDScript，含共用组件。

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
10. **存档与确定性闭环**：新增核心状态须纳入 `SavedGame` 与 `SaveCodec` 迁移并传播 `debug_tainted`，保持 `BTreeMap`、定点 `Money`/`Decimal` 与确定性 `RandomStream` 约束。

### 4.2 自动检查的覆盖范围

运行 `python -X utf8 scripts/check_architecture.py`。下表按[脚本](../scripts/check_architecture.py)输出列出 13 类检查的当前范围。不同检查会读取同一文件，数字不能相加。

| 检查对象 | 范围 | 主要约束 |
| --- | ---: | --- |
| 禁用路径 | 21 | 不恢复旧入口 |
| 孤立脚本 | 132 | 场景脚本必须有实际引用 |
| 文件访问 | 244 | 资源通过统一入口读取 |
| Binder 规则 7、8 | 132 | Binder 禁用深路径，场景列表避免循环销毁节点 |
| UI 运行时 | 157 | 统一处理色码和界面数据 |
| 引擎 | 17 | 不引入模块或 Godot 依赖 |
| 示例模块 | 7 | 可独立运行 |
| EU4 着色器边界 | 123 | 不嵌入 Godot 着色器语法 |
| 规则核心 | 240 | 隔离界面与显示文案 |
| 选国场景 | 1 | 控制入口脚本规模 |
| 已移除符号 | 704 | 避免旧接口重新出现 |
| 提交通知 | 166 | 使用统一的变化标记和订阅入口 |
| 场景树 | 132 | 限制未登记的节点搬移与移除 |
