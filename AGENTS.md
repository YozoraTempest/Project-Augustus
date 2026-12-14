# 协作与开发底线

- **分层架构**：坚持 Rust 核心（引擎与模拟）+ Godot 4 薄表现壳（单轨声明式 UI 运行时与按逻辑名绑定的 Binder），禁止跨层越权或 GDScript 直读 EU4 资产。
- **声明驱动**：EU4 数据规则与 `.gui`/`.gfx` 布局一律从实际加载声明读取，禁止硬编码常量表或屏幕坐标覆盖；缺失解析时补解析，仅在原版资源缺失时走备用界面。需求与生效的原版 `.gui` 父子层级、显示条件或槽位归属冲突时，必须立即停工上报维护者确认。禁止搬移静态控件、隐藏其他原版按钮借位或用外置补丁硬塞原版不存在的入口。
- **架构守卫**：严守 [`scripts/check_architecture.py`](scripts/check_architecture.py) 的 13 类架构红线，提交前必过本地门禁与架构检查。
- **提交与文档纪律**：坚持原子化 PR 与中文 Conventional Commits。PR 必须严格按 [默认模板](.github/PULL_REQUEST_TEMPLATE.md) 或对应的[专项模板](.github/PULL_REQUEST_TEMPLATE/) 填写，新增、恢复或改写测试须逐条说明用途、对外契约与故障注入红灯结果，可见 UI 改动须核对原版 `.gui` 层级并附实机截图。公开文档与代码注释严禁暴露内部阶段/方案代号或开发流水账，严禁夹带受版权保护的 EU4 资产。

# 测试规范

完整规范见 [docs/测试规范.md](docs/测试规范.md)，以下为不可突破的硬约束：

- **随改动配契约测试 + 逐条写明用途**：修复 Bug 或修改核心、解析、协议、引擎机制时，建议随 PR 配套符合准入矩阵的高价值对外契约测试，优先扩充既有场景，逐条写明用途与故障注入红灯结果。纯具体 EU4 面板布局或纯文档改动可说明理由不增测。
- **接口即测试面**：只验证模块对外稳定契约与可观测状态变化；严禁穿透私有字段、下划线方法、内部 RNG 计数、内部 JSON 路径或内部 Godot metadata。
- **零生产污染**：严禁在生产代码中加入测试跳过分支、测试模式开关、仅服务单测的 `pub` 暴露，或为单一实现硬抽虚假 Mock trait。
- **拒绝脆性与镜像测试**：禁止裸拼大结构体全字段、硬编码易变版本号或逐字节 pretty-JSON 快照，禁止复述生产公式的镜像测试；不引入 GUT/GdUnit4/`mockall`，不写逐 EU4 面板坐标/文案回归。
- **红灯证明与正反对照**：任何新增或实质改写测试前必须经故障注入确认会红灯；涉及隐藏、裁剪、拒绝或忽略的用例必须在同场景包含正对照。
- **目录归属**：模块级边界测试放同文件 `#[cfg(test)] mod tests` 或相邻 `tests.rs`；协议集成测试放 `crates/<crate>/tests/<协议域>.rs`；微世界闭环放 `apps/<app>/tests/mini_eu4_<功能域>.rs`；Godot 无头脚本放 `godot/tests/ci_<能力域>_check.gd` 并打印唯一 `AUGUSTUS_CI_<能力域>_CHECK_OK`。
- **Rust 命名四不原则**：采用 `<主体或场景>_<可观测行为或不变量>` 的小写 `snake_case`，禁止加 `test_` 前缀、禁止含代号或 PR/Issue 编号、禁止用 `_works`/`_basic`/`_misc`/`_regression` 等空洞词、禁止以私有函数名命名。
- **版权与状态隔离**：`tests/fixtures/` 仅允许 100% 原创最小资产且位于 `godot/` 导入树之外；禁止修改夹具原文件或本地 EU4 目录，覆写一律走 `tempfile::tempdir()` overlay，异步测试须带超时上限且退场零 `ObjectDB` 泄漏。

# 按任务必读文档

- 提交流程与本地门禁：[CONTRIBUTING.md](CONTRIBUTING.md)
- 核心算法与规则开发：[docs/基本编码规范.md](docs/基本编码规范.md)
- 分层边界与铁律索引：[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
- UI 布局与着色器接入：[docs/UI及其他渲染效果接入规范.md](docs/UI及其他渲染效果接入规范.md)
- 玩家文案与富文本色码：[docs/本地化规范.md](docs/本地化规范.md)
- 测试分层与准入红线：[docs/测试规范.md](docs/测试规范.md)
