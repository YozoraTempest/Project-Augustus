# UI 及其他渲染效果接入规范

**原版文件规定怎么摆、怎么画，项目负责填数据、处理操作和提供绘制资源。** 验证真正接入的直接方法：在测试副本中只改一项声明，检查游戏里对应的位置、点击区域或像素是否随之变化。

## 界面：找父窗口和槽位，不抄屏幕坐标

从生效的 `.gui` 读取父子层级、锚点、`origo`、位置、尺寸、对齐、列表间距、滚动、分辨率条件和显隐动画；由贴图决定的尺寸或帧数从 `.gfx` 与素材读取。**若 `.gui` 中有声明而代码缺乏解析，必须补充解析，不得用固定数值覆盖。**

需求与生效的原版 `.gui` 父子层级、显示条件或槽位归属冲突时，**必须立即停工上报维护者确认**，禁止私改父节点、隐藏无关控件借位或用外置补丁强加入口。

`move_template` 仅允许移动已挂载的动态模板实例，`place_template` 仅允许动态模板实例或顶层根窗口在自身运行时内就地停靠。两者均拒绝搬移原版 `.gui` 静态子控件。

动态模板只指定**模板名、槽位名和窗口实例**，坐标换算、裁剪与点击范围由公共运行时处理。例如 [建筑选择窗](../godot/scenes/game/binders/eu4_province_build_menu.gd)：

```gdscript
view.mount_template("new_buildings_entry2", "list1", _picker)
```

大小两版各有 `list1`，传入当前 `_picker` 即可匹配对应槽位。只有原版未声明的动态排布才由页面计算；原版资源确实缺失时走独立备用界面，不覆盖正常界面。

## `scripted_gui` 与外置补丁接入

`scripted_gui` 只声明「模板名 + 作用域」，控件几何仍完全由 `.gui` 声明决定，禁止在 GDScript 内复刻原版坐标。外置补丁 `augustus/ui_overlays/*.json` 由 [`overlay_patches.rs`](../crates/augustus-eu4/src/interface/overlay_patches.rs) 加载并经 [`apply_overlay_patches`](../crates/augustus-engine/src/ui/ir.rs) 注入通用 UI IR，再由 `UiRuntime.register_dynamic_overlay` 与 [`ui_scripted_overlay.gd`](../godot/ui/runtime/ui_scripted_overlay.gd) 挂载到宿主面板。

## 渲染：从效果源到唯一着色器编译器

1. **解析与发射物理隔离**：[`crates/augustus-eu4/src/interface/fx.rs`](../crates/augustus-eu4/src/interface/fx.rs) 负责 EU4 `effectFile`、Includes、旧 `.lua` 静态声明与参数提取（严禁出现任何 `.gdshader` 源码，由 `check_architecture.py` 机械守护）；[`crates/augustus-godot/src/fx/`](../crates/augustus-godot/src/fx/mod.rs)（13 个模块）负责动态 `.gdshader` 组装与 HLSL 词法降级（`hlsl_lower.rs`），另有 29 个静态手写 `.gdshader`/`.gdshaderinc` 位于 `godot/`。
2. **统一安全编译入口**：Godot 侧动态效果统一经 [`fx_shader.gd`](../godot/ui/runtime/fx_shader.gd) 的 `candidate()` 编译，注入哨兵 uniform（`augustus_candidate_uniform`）校验 `shader_type`、模式与必需参数，headless 或校验失败时安全回退内置材质。
3. **禁止替写近似公式**：采样方式、混色、透明度与状态分支以生效源文件为准，不另写固定 RGB 近似公式；旧 `.lua` 效果若存在同名现代 `.shader` 则优先取现代源，禁止当作任意 Lua 程序执行。

**交付前对照**：以同一分辨率/缩放对照改前画面后，仅改一项源声明（如移动可点击模板位置，或只改 `progress.shader` 填充阈值），确认点击命中或指定像素同步跟随。详见 [GUI 与渲染现状及余项](GUI与渲染现状及余项.md)。
