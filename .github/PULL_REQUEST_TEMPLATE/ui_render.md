## 变更概述

<!-- 解决什么问题？改完后有什么变化？ -->

## 改动范围与关键实现

- 涉及模块、文件与关键实现：
- 不在本 PR 范围内：

## 原版 `.gui` / `.gfx` 与渲染规范核对

<!-- 对照 docs/UI及其他渲染效果接入规范.md、docs/本地化规范.md 和 CONTRIBUTING.md §6，说明不适用项。 -->

- [ ] 已核对生效的原版 `.gui` / `.gfx` 父窗口、槽位、锚点与显示条件，冲突已先获维护者确认。
- [ ] 未搬移静态控件、借占槽位或新增未登记的 `reparent()` / `remove_child()`。
- [ ] Binder 通过 `UiRefreshController` 和 `AugustusSession.DIRTY_*` 单轨刷新，未裸连 `world_committed` 或手写 `1 << N`。
- [ ] 列表使用 `UiListController`，富文本使用 `UiRichText`，无裸 `§` 色码，提示使用 `UiTooltipManager`。
- [ ] 文案优先使用原版英文词条，缺失时回退到项目英文 `.po` / `.yml`，未硬编码中文。
- [ ] 涉及着色器时，解析位于 `crates/augustus-eu4`（零 `.gdshader`），动态发射位于 `crates/augustus-godot/src/fx/`，统一由 `fx_shader.gd` 的 `candidate()` 编译。

## 交付前实机核对

- 生效的源文件、父窗口与槽位：
- 同一分辨率与缩放下，仅改一项源声明后，点击热区或指定像素如何跟随变化：
- 改动前实机截图：
- 改动后实机截图：

## 测试用例说明（必填）

代码改动建议配套符合 `docs/测试规范.md` 的高价值契约测试，优先扩充现有场景。纯具体 EU4 面板布局、纯文档或工程配置改动可说明不适用理由。

纯具体 EU4 面板改动可选“无需新增”，注明已由上述实机截图验证。以下单选，恢复测试也须逐条填表。禁止笼统写“补充单测”“覆盖逻辑”。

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
