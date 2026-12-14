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

## 测试用例说明（必填，防止乱写或未经批准的测试）

遵循 `docs/测试规范.md` 的「默认不新增 + 逐条审批」原则。本次是否新增、恢复或实质改写自动化测试？

- [ ] 否
- [ ] 是

选「是」须逐条填表，禁止笼统写“补充单测”“覆盖逻辑”。

| 测试名称与位置 | 明确用途（验证哪条对外契约 / 防什么真实回归） | 审批依据 | 故障注入红灯验证 |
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
