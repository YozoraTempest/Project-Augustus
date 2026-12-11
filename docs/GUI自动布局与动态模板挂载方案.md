# GUI 自动布局与动态模板挂载方案

**决定：默认按 `.gui` 的父子层级和锚点自动布局；动态模板只指定挂到哪个槽位，坐标换算由公共层负责。** 这里的“槽位”是窗口、列表或其他声明控件里承接内容的位置。页面负责选择展示什么、绑定数据和处理点击，不负责把原版坐标翻译成屏幕坐标。

**实施状态（`main@f091753`）：声明布局、动态挂槽与跨宿主换槽已全面落地。** 贸易、建筑、军队与外交均已通过原版声明与移动声明后的点击验证。同一系统窗口内可跨画布层、嵌入窗口与可见子视口容器挂槽；独立系统窗口间仍需分别建槽。已运行能力、像素对比与未接入余项见 [GUI 与渲染现状及余项](GUI与渲染现状及余项.md)。

## 两个典型错位根因与解法

- **贸易页（保留文档级标记）**：`countrytradeview.gui` 把 `900` 和 `1080` 两档高度标记写在窗口外的 `positionType` 中。[`eu4_trade_view.gd`](../godot/scenes/game/binders/eu4_trade_view.gd#L45) 通过保留整份文档元信息与分档标记，保证只挂一个主窗口也能读取分辨率阈值。
- **宣战页（区分参照坐标系）**：[`declare_war_dialog.gd`](../godot/scenes/game/declare_war_dialog.gd#L181) 按布局坐标系换算子窗宿主变换，装饰接缝单独对齐，修改子窗根坐标不再被页眉反向抵消。

## 公共布局流水线分工

| 部件 | 职责 |
|---|---|
| [EU4 适配器](../crates/augustus-eu4/src/interface/eu4_adapter.rs#L7) | `lower_gui_document` 生成带 `children` 的声明树、顶层模板表、锚点、尺寸、分辨率规则与基准坐标模式，保留输入文档与来源，不泄漏 EU4 类型进 IR |
| [UiBuilder](../godot/ui/runtime/ui_builder.gd#L24) | 递归建控件，处理锚点、素材尺寸、文字边距、分辨率分支与列表 `Items`，区分声明参照与物理宿主 |
| [UiRuntime](../godot/ui/runtime/ui_runtime.gd#L74) | 挂载前读取文档级位置标记，分支私有标记保留作用域；动态挂载解析逻辑槽位、创建实例并在 `set_layout_resolution` 重算条件布局 |
| [UiView 与列表池](../godot/ui/runtime/ui_view.gd#L541) | 提供 `mount_template` / `mount_clipped_list_template` / `mount_overlapping_templates` / `move_template`；配合 [`UiListController`](../godot/ui/runtime/ui_list_controller.gd#L135) 处理换槽、滚动与裁剪 |
| [窗口动画](../godot/ui/runtime/ui_window_motion.gd#L13) | 独立读取显示/隐藏端点、方向、曲线与时长，在基准布局之上只叠加一次当前动画位移 |

## 三种父节点与公共接口

1. **声明父级决定“相对谁排”**：普通控件直接用 `.gui` 父级算锚点与 `origo`；贴图未写死尺寸时按当前帧或声明最大尺寸取轴向大小。
2. **槽位决定“模板放在哪里”**：模板内部父子关系不因换槽改变；只有定义为库存停放位置的原型根才把停放偏移换成槽位原点。
3. **物理父级决定“由谁画、滚动和裁剪”**：列表 `Items`、裁剪层、动画层不改变逻辑窗口参照；同一画布内包装层局部位置为 **H⁻¹ × L × p**（`L` 为逻辑参照到画布变换，`H` 为实际宿主到画布变换），可滚动列表以随内容移动的行坐标为 `L`。

```gdscript
# picker 为当前建筑选择窗实例；大小两版均有名为 list1 的槽位
var grid := view.mount_template("new_buildings_entry2", "list1", picker)
if grid == null:
    return
```

- 跨文档模板通过第四参数传入来源 `UiRuntime` 限定查找作用域；槽位缺失或作用域歧义时跳过并写入 `UiDiagnostics`，仅在原版窗口整体不可用时按页面规则进入备用界面。
- 先以**原始屏幕分辨率**选 `if_resolution` 与具名分档，再算几何；GUI Scale 只在对应画布层生效一次。布局重排与动画位移分离保存；点击命中遵循最终控件变换与裁剪，透明盾徽保留原命中掩码。
