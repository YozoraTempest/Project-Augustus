<!--
请优先按改动类型选择专项模板，其他改动使用本模板。
核心模拟、规则、联机与存档  .github/PULL_REQUEST_TEMPLATE/core_gameplay.md
UI、Binder 与着色器渲染     .github/PULL_REQUEST_TEMPLATE/ui_render.md
缺陷修复                  .github/PULL_REQUEST_TEMPLATE/bugfix.md
纯文档或工程配置           .github/PULL_REQUEST_TEMPLATE/docs_chore.md
网页创建 PR 时在地址后加 ?template=<文件名>（已有参数时用 &template=）。
CLI 请先填写模板副本，再运行 gh pr create --body-file <已填写的文件>。
-->

## 变更概述

<!-- 解决什么问题？改完后有什么变化？ -->

## 变更类型

- [ ] feat
- [ ] fix
- [ ] refactor
- [ ] docs
- [ ] chore

## 改动范围与关键实现

- 涉及模块、文件与关键实现：
- 不在本 PR 范围内：

## UI / 原版 .gui 核对

<!-- 可见界面改动必填，否则本节写“不涉及”。 -->

- [ ] 已核对生效的原版 `.gui` / `.gfx` 父窗口、槽位与显示条件，冲突已先获维护者确认。
- [ ] 未搬移静态控件、未借占槽位、未新增未登记的 `.reparent()` / `.remove_child()`。

实机对比截图（改动前 / 改动后）：

## 测试用例说明（必填）

代码改动建议配套符合 `docs/测试规范.md` 的高价值契约测试，优先扩充现有场景。纯具体 EU4 面板布局、纯文档或工程配置改动可说明不适用理由。

以下单选，恢复测试也须逐条填表。禁止笼统写“补充单测”“覆盖逻辑”。

- [ ] 新增或改写了自动化测试（须逐条填下表）
- [ ] 本次无需新增测试（原因：...）

| 测试名称与位置 | 明确用途（验证哪条对外契约 / 防什么真实回归） | 正反对照设计 | 故障注入红灯验证 |
| --- | --- | --- | --- |
| | | | |

## 本地验证结果

<!-- 勾选已通过的命令，未运行或失败请说明原因。 -->

- [ ] `python scripts/check_architecture.py`
- [ ] `cargo fmt --all -- --check`
- [ ] `cargo build --workspace --locked`
- [ ] `cargo clippy --workspace --all-targets --locked -- -D warnings`
- [ ] `cargo test --workspace --locked`
- [ ] `cargo run --locked -p augustus-sample-module --bin augustus-sample`
- [ ] `python scripts/godot_ci_check.py --godot "<GODOT_4_7_2_EXECUTABLE>"`
- [ ] `python scripts/verify_real_eu4.py --mode quick --game-dir "<EU4_DIR>" --godot "<GODOT_4_7_2_EXECUTABLE>"`
- [ ] `git diff --check`
