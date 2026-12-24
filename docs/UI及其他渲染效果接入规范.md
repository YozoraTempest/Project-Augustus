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

## 着色器预编译和渲染管线预准备

**把首次编译放在加载画面内。** 着色器决定怎样画一个表面，渲染管线还要确定顶点数据、绘制方式、深度、混合和采样等状态。同一份着色器用来画单个士兵和成批房屋时，显卡需要分别准备管线。只创建 `Shader` 或读取参数，仍会把一部分工作留到第一次拉近、切图或打开面板时。

### 新增或修改效果时

1. **先用正式资源生成程序。** 从当前内容目录、DLC 和模组实际生效的效果读取声明，沿用上面的编译、校验和回退入口。按内容视图复用程序；切换内容或重载效果时，清除对应的内存缓存。同一个进度条程序可以共享，每个控件的纹理、数值和颜色各自绑定。
2. **让新开局和读档都经过同一入口。** [对局场景](../godot/scenes/game/game.gd)在地图相机就绪后、玩家取得控制前调用 [`prepare_model_pipelines()`](../godot/scenes/map/province_map_view.gd)。无图形设备、禁用 3D 或没有地形相机时跳过此步。选国画面不提前显示兵牌、堡垒等对局图层。
3. **按真实绘制方式准备常用组合。** [士兵和舰船](../godot/scenes/map/soldier_assets.gd)走单模型路径，[城镇、旗帜和贸易站](../godot/scenes/map/settlement_assets.gd)走批量实例路径。区分普通纹理与带第二套纹理坐标的图集，建筑还要带地基数据。新增顶点格式、透明模式或绘制批次时，检查是否需要新的组合。
4. **只做一次不留画面的试绘。** [`prepare_pipelines()`](../godot/scenes/map/model_fx.gd)在实际地图相机下，用正式材质和匹配的顶点格式提交一帧零面积三角形。它们不会覆盖地图像素，帧绘制结束即释放。预热仅覆盖实测会卡顿的常用组合。地图模型、兵牌、地名和列表内容仍按当前视野或可见窗口分批创建；切换期间撤销过期批次。
5. **持久缓存交给引擎。** 保持 Godot 的 `rendering/shader_compiler/shader_cache/enabled` 和 `rendering/rendering_device/pipeline_cache/enable` 开启。首次启动建立本机缓存，后续启动仍声明当前需要的组合，由引擎复用有效条目。驱动、设备、渲染配置或效果变化后允许重建。不要用“已编译”标记跳过检查，也不要随项目分发本机管线缓存。参见 [Godot 管线预编译说明](https://docs.godotengine.org/en/stable/tutorials/performance/pipeline_compilations.html)和[项目缓存设置](https://docs.godotengine.org/en/stable/classes/class_projectsettings.html#class-projectsettings-property-rendering-shader-compiler-shader-cache-enabled)。

### 怎样验收

在独立的用户数据目录里做一次空缓存启动，正常退出，再用同一目录重启。固定显卡、驱动、分辨率、地图位置和内容目录；保留玩家原有缓存。两次都记录加载耗时、首次缩放、打开面板、切入贸易地图和切回普通地图的首帧、最慢帧与内容补齐时间。

切换前后读取 Godot 的管线编译计数。优先检查 `DRAW`（绘制时临时编译）和 `SURFACE`（准备表面时编译）的增量；界面看 `CANVAS`，后台特化看 `SPECIALIZATION`。计数和帧耗时分开记录。已覆盖的地图组合在首次切换时应无需新增 `DRAW` 编译。再快速往返切图，检查旧图层无残留、标注和模型完整、控件能点击、临时试绘节点已经释放。
