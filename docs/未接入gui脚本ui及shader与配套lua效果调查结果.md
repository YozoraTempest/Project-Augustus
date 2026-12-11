# 未接入 GUI 脚本的界面、Shader 与配套 Lua：调查结果

**2026-12-11 · 实施前的静态调查。** 下文中的“当前”“未接入”和 33／96 份文件统计均指调查时的工作区。实施后，按钮、进度条、普通盾徽、水面反射和迷雾等已有运行时消费者；最新覆盖和余项见[实施记录](GUI与渲染中间层实施记录.md)，实测画面见[同场景验收](GUI同场景回归验收.md)。

界面错位最值得先处理的不是项目启动器，而是**已经加载原版窗口、随后又丢掉声明或抵消原坐标的页面**。贸易商人窗的分辨率档、宣战窗的根偏移、战争总览的具名偏移都有可追踪的例子。

渲染方面，**没有找到当前前端从 EU4 安装目录读取并执行原版 `.shader` / `.fxh` 或效果 Lua 的路径**。安装目录确实提供了纹理、字体、模型、效果名以及部分被程序读取的图形参数。项目据此选用自己的 Godot shader、内置控件或 CPU 绘制。一些算法参照了原版源码，这与修改原版公式后能自动生效是两件事。

- 要改公共层：看[GUI 自动布局与动态模板挂载方案](GUI自动布局与动态模板挂载方案.md)。
- 要定位具体问题：第 1、2 节按界面找项目文件；第 3–5 节按视觉效果找实际消费者；附录列出基包 GUI 文件范围。

## 1. 哪些正常游戏路径仍绕过了声明

下表的“原版”路径从安装目录的 `interface/` 起算；游戏页面简称 **B/** 为 [godot/scenes/game/binders/](../godot/scenes/game/binders/)。行号对应本次调查的开发目录，不是对某个远端提交的审查。“可达”依据场景入口、加载条件和信号连接；本次未做画面对比或鼠标实测。

| 玩家操作 | 原版声明 → 项目实际行为 | 处理判断 |
|---|---|---|
| **不同分辨率打开贸易商人窗** | `countrytradeview.gui:150–158` 声明 `large` 最小高 900、`huge` 1080，子窗三档在 723/775/827 行。[贸易页第 49 行](../godot/scenes/game/binders/eu4_trade_view.gd#L49)只保留窗口根；[构建器](../godot/ui/runtime/ui_builder.gd#L53)仅遍历到标记才登记；[选择档位](../godot/scenes/game/binders/eu4_trade_view.gd#L149)缺标记时用无穷大。按这条路径两档均不会入选。 | **优先修公共文档装载。** 既有测试只检查窗口打开和发送，不检查 1080 时可见的是哪一档。 |
| **外交 → 宣战／外交行动** | `countrydiplomacyview.gui:3015` 的 `DeclareWarDialog` 声明位置为 (290, −15)。[宣战页第 160 行附近](../godot/scenes/game/declare_war_dialog.gd#L151)在父层减去 `root.position`，横向修改被抵消；纵向另按背景对齐。[其他行动页](../godot/scenes/game/binders/eu4_action_sheet.gd#L129)也自行换算页眉、子窗和背景。列表负坐标旗帜、修剪接缝有实际用途。 | 把跨宿主换算交公共层，保留裁剪与装饰。宣战的惩罚确认已用 `DefaultConfirm`，快捷键仍写在页面（:401–409）。 |
| **省份操作失败、财政破产／报错、贸易失败** | [省份错误](../godot/scenes/game/binders/province_view_binder.gd#L420)找不到项目内联错误槽便建 `AcceptDialog`；[财政](../godot/scenes/game/binders/economy_view_binder.gd#L237)的破产确认及无内联槽的错误、[贸易错误](../godot/scenes/game/binders/eu4_trade_view.gd#L211)也走原生弹框。其他页面已经能通过 [stock_dialog.gd](../godot/scenes/save/stock_dialog.gd#L5)装载 `eu3dialog.gui:229,304` 的 `DefaultConfirm/DefaultInfoDialog`。 | **确有已实现交互仍用本地布局**，不是缺素材时的备用。优先共用现有通用模板；没有找到专用破产弹窗声明。 |
| **展开消息、设置消息级别** | `menubar.gui:1417–1433` 给 `WarOverviewButtonWindow` 开闭端点及时长；[战争盾牌](../godot/scenes/game/binders/eu4_war_overview.gd#L231)使用收起端点，[消息栏切换](../godot/scenes/game/binders/eu4_message_feed.gd#L245)只切自身。消息设置按钮实际[打开自建三档菜单](../godot/scenes/game/binders/eu4_message_feed.gd#L222)；原版在 `menubar.gui:412` 另有 `menu_message_settings`。 | 第一个是**缺状态联动**，第二个是简化界面。先核实原版两个设置入口各自打开什么，再替换弹层。 |
| **战争总览调整战分指针、拖动窗口** | `waroverview.gui:4–15` 给指针与数值各自的 offset；[页面绘制](../godot/scenes/game/binders/eu4_war_overview.gd#L433)从底图轨道、指针牌和字体墨迹重新算位置，未使用这两项独立标记。原版窗口还有 `moveable=1`，未发现当前窗的拖动处理。 | 战分决定沿轨道走多远；GUI 应决定轨道上指针和文字的偏移。拖动是独立的输入能力，不是补坐标。 |
| **打开省份首部／国家选择右栏／设置附加项** | `provinceview.gui:249–279` 给大小版首部及低分辨率位置，[省份页](../godot/scenes/game/binders/eu4_province_window.gd#L79)直接选大版；原版选择条件尚未核实。大厅有 `frontend.gui:diplomatic_listbox`，但[关系行](../godot/scenes/country_select/country_select_presentation.gd#L99)自己指定行高 38、图标 32、横向步长 17。设置主体用 `settings.gui`，[VSync 与错误提示](../godot/scenes/settings/settings_dialog.gd#L167)则部分固定定位。 | 三者是局部混合。大厅先确认行项目是否另有可用模板；项目新增的 VSync 控件没有证据表明有同名原版行。 |
| **舰队、舰载陆军、海战兵牌** | [舰队页](../godot/scenes/game/binders/eu4_fleet_view.gd#L55)用 `unitpanel_main/sub.gui` 显示人数与列表，部分摘要放在 `multi_unitpanel/desc`、`mission_desc` 和 tooltip。原版 `unitpanel_card.gui:32,184,383` 另有 `embarked_unit/naval_units/unitstrength_ship`。地图[舰队标记](../godot/scenes/map/fleet_markers.gd#L62)取 `mapicons.gui:800/navy_mapicon` 的子集，战斗用染色；未见使用 `:1123/navy_combat_mapicon`。 | 舰队页面不是全盘未接。应分开做舰载信息、战斗兵牌和未实现的海军手动编组；不可把已有的“拆半”算作手动编组。 |
| **发出包围网行动** | [外交动作选择](../godot/scenes/game/binders/eu4_action_sheet.gd#L46)把加入、退出归到通用外交对话框；`countrydiplomacyview.gui:4315,4422` 有 `FormCoalitionDialog` 与行模板。 | **候选，不是确认错配。** 原版创建、加入已有包围网和退出是否共用此窗，尚无原版运行证据。 |

## 2. 文件级盘点：已接主体、局部手工与独立备用

下列是上述问题所在的完整使用场景。**普通控件、CPU 绘图、动态列表本身都不是“没接 GUI”的证据**；判断标准是项目是否忽略或覆盖了原版实际提供的布局。

| 场景／项目文件 | 实际使用的声明 | 仍由项目决定／何时降级 |
|---|---|---|
| 启动器、目录选择：`scenes/launcher/launcher.tscn`、`eu4_directory_dialog.tscn` | 项目自己提供选安装目录的界面，选目录之前必须能用。 | 项目专用，不列错位迁移。加载页 `opening_load.gd:22–117` 已读 `load_screen.gui/load_screen` 的状态、提示、背景槽，画作轮换和淡入由项目负责。 |
| 主菜单／大厅／开局模式：`main_menu.gd:88–141`、`country_select.gd:31–108`、`lobby_game_flow.gd:62–90` | `frontend.gui/mainmenu,lobby,bookmark_entry` 等，`startgamedialog.gui/start_game_dialog`。推荐国家的盾牌、起点、步长源自声明；代码负责按国家生成。 | 缺主菜单文档时是三个本地按钮；大厅缺文档不会凭空生成完整大厅。置灰多人等属于玩法入口；不能算未读主菜单。 |
| 设置／存档：`settings/settings_dialog.gd:90–164,389–431`、`save/save_dialog.gd:52–169`、`save_browser.gd:94–141` | `settings.gui/menu_settings[_ingame],settings_item`；`ingamesavemenu.gui/menu_save` 与 `ingameloadmenu.gui/menu_load`，两者均复用 `frontend.gui` 的存档／目录行。 | 目录、关键窗口或所需资源缺失按页面条件启用本地设置面板或文件选择器。启动场景是 `.tscn` 不代表用户平时看到的就是本地固定布局。 |
| 国家面板宿主、朝廷、军事、科技、理念：`B/eu4_{court,military,technology,ideas}_view.gd` | `countryview.gui/tab_*` 承载朝廷、经济、贸易、外交、科技、军事、理念。各自的 `country*view.gui` 提供背景、表格、选择器和行；如 `countrymilitaryview.gui:1862` 兵种选择，`countrytechnologyview.gui:293,651,1111` 三科技模板。 | 业务未实现的字段删去或置灰；缺原版关键件，军事和科技可用项目列表，理念可局部省略条目或用备用页。未接国家宗教、阶层等面板不等于这些功能用固定布局实现了。 |
| 财政、贸易：`B/economy_view_binder.gd:56–158`、`eu4_economy_art.gd:128–295`、`eu4_trade_view.gd:36–82` | `countryeconomyview.gui` 的收入／支出／贷款行和滑杆，`countrytradeview.gui` 的节点行与商人子窗。 | 财政仍按底图可见轨道排拖动区，隐藏通胀曲线；贸易隐藏未接指标。两者各有缺项备用，正常路径的弹框和档位见第 1 节。 |
| 外交、行动、宣战、议和：`B/eu4_diplomacy_page.gd:140–300`、`eu4_action_sheet.gd:46–154`、`game/declare_war_dialog.gd:101–173`、`game/peace_dialog.gd:50–146` | `countrydiplomacyview.gui` 的主窗、关系行和专用／通用行动窗；伪造宣称取 `eu3dialog.gui/FabricateClaimDialog`，和谈取 `peaceview.gui/peace_view,peace_entry`。 | 外交正文重挂载、固定高度的错误提示、接受度色块是页面扩展；和平页缩放以底图边界为依据。缺关键资源时部分入口不可用，不是全套本地替代。 |
| 顶栏、时钟、暂停、密集列表：`B/topbar_binder.gd:74–120,234–314`、`speed_controls_binder.gd:41–102`、`eu4_pause_banner.gd:7–33`、`eu4_outliner.gd:129–201` | `topbar.gui/topbar,pause_window`、`alerts.gui/alerticon_*`、`speed_controls.gui`、`outliner.gui` 的四类实际数据行、列表与配置项。 | 稳定度附加点击区由已有控件范围推导；概览裁剪、动态列表高度与数据有关。原始资源缺失可见简版时钟、顶栏摘要，或隐藏相应窗。 |
| 消息、小地图、Esc：`B/eu4_message_feed.gd:39–129`、`eu4_minimap.gd:45–125`、`game/game.gd:334–389` | `menubar.gui` 中的 `message_window_container`、`message_item`、地图底图及 Esc 菜单；`minimappanel.gui/minimap_panel` 的缩放和模式按钮。 | 小地图跨文件组合到自建右下宿主；当前只实现部分模式，缺图时显示独立的模式按钮，没有伪造整张小地图。Esc 缺背景才用本地菜单。 |
| 省份、州、殖民、建筑：`B/province_view_binder.gd:82–125`、`eu4_province_window.gd:145–231`、`eu4_colonial_window.gd:22–64`、`eu4_province_build_menu.gd:43–103,181–272` | `provinceview.gui/provinceview,building_start,building_offset,building_max_per_row,new_buildings_entry2,building_progress_entry`；殖民页取 `colonisationpanel.gui`。建造与取消在建订单用通用确认窗。 | 建筑选择器小／大版均是原声明，选版门槛是代码中的高度 >813；在本次对照中没有找到同等的脚本阈值。槽数、报价和进度由模拟给出。省历史窗、雇佣兵按钮未接完整操作。 |
| 围城、招募、船坞：`B/eu4_siege_view.gd:30–98,194–232`、`eu4_recruitment_view.gd:23–103`、`eu4_shipyard.gd:43–94` | `siege.gui/siege,siege_tick_pie`；招募和船坞取 `provinceview.gui/build_army_view,build_navy_view,queue_entry,build_unit_offset`。 | 围城饼图按声明槽绘动态扇形；报价行用声明步长铺开。缺船坞模板才用自建列表；围城炮击等禁用按钮属于未实现行为。 |
| 陆军、编组、舰队、战争总览：`B/eu4_army_view.gd:77–132,615–753`、`eu4_army_rows.gd:44–59`、`eu4_army_reorganization.gd:29–99`、`eu4_fleet_view.gd:55–102`、`eu4_war_overview.gd:156–260` | 陆军读 `unitpanel_{main,card,sub}.gui`；左右编组窗和行取 `reorg_window_{main,sub}.gui`。战争盾牌来自 `menubar.gui`，汇总及行来自 `waroverview.gui`。 | 陆军卡原型停放坐标归零，再挂到单选、多选或编组宿主；不是所有模板都应归零。舰队缺模板有 VBox 备用。军队解散已有原版通用确认窗。 |
| 地图上的兵牌、提示、调试：`map/army_counter.gd:33–137`、`map/fleet_markers.gd:62–105`、`ui/runtime/ui_tooltip_manager.gd:171–225`、`scenes/debug/debug_console.gd:82–161` | 陆军、战斗与围城读 `mapicons.gui/unit_mapicon,combat_mapicon` 及子控件；不是用 Godot 普通窗口生成，而是解释几何后自己绘制。全局提示读 `core.gui/ToolTip` 和 `frontend.gui` 偏移；控制台在调试开关下可用原版 `core.gui/console_wnd`。 | 兵牌缺模板时用简图；Tooltip 排版避边、延迟分段由项目实现，大厅另有 `lobby_tooltip.gd`。调试指令工具栏、地图框选和地理投影属项目逻辑，不能硬套窗口布局。 |
| 非活跃／测试资产 | `godot/scenes/info/army_organization_panel.tscn` 是旧编组窗；当前对局入口使用上面的原版编组窗。项目内 `godot/ui/eu4/shell` 被测试引用。 | 不把旧场景、测试壳列为玩家正在使用的硬编码页面。 |

**已加载文件也可能只接了少数模板。** 例如 `mapicons.gui` 的 `navy_combat_mapicon`、`construction_progress_mapicon`、`fort_mapicon`、`trade_mapicon` 与 `battle_mapicon` 未找到按该根名的项目引用；已接的 `combat_mapicon` 是另一个根。UI 消失、相似信息在另一处显示、对应玩法未实现，这三种结论不能互相代替。

## 3. Shader 与 Lua：先核实磁盘，再核实执行者

安装目录：`D:/Steam/steamapps/common/Europa Universalis IV`。检查基包松散文件、当地 DLC 压缩包，追踪 [Rust 资源桥](../crates/augustus-godot/src/asset_bridge.rs#L470)、[UI 资源源头](../crates/augustus-eu4/src/interface/assets.rs#L33)、Godot 场景挂载、`preload`、动态材质代码和 CPU 制图路径。没有执行或分发安装目录中的脚本。

| 层 | 本次核对结果 |
|---|---|
| 原版 FX 源文件 | `gfx/FX` 有 **35 个 `.shader`、10 个 `.fxh`**，没有 `.lua`。后者是着色器包含文件，不是额外的 10 个独立效果。 |
| 原版 UI 的效果声明 | 递归扫描基包 `interface` 下 **132 个 `.gfx`**；忽略大小写、去掉 `#` 注释、合并重复斜杠后，有 **561 条 `effectFile`，9 种目标**。见下表。计的是声明次数，不是窗口数、绘制次数或兼容率。 |
| 旧 Lua 路径 | 8 种有效的 `.lua` 名在 `gfx/FX` 均有同名 `.shader`。`gfx/shader_upgrade.lua:421–441` 遍历 `OldFX`，把旧定义转成 `FX/*.shader` 并处理 `.fxh`；本机没有 `gfx/OldFX`。这是**转换工具**，不是每次绘按钮要执行的配套 Lua。本机原版 EXE 如何解析旧别名未做运行时确认。 |
| DLC 声明 | 已装 **123 个 DLC ZIP** 中，80 个含 `interface` 下的 `.gfx`，共 137 个条目；11 个包有有效 `effectFile`，共 **1,634 条**，均为 `buttonstate.lua`。这些包中未找到 `gfx/FX` 下的 Lua、shader 或 FXH。当前 UI 会话用 `InterfaceSource::open → ContentStack::single_base → load_gfx_catalog` 枚举基包松散文件，不能把 DLC 声明算作已进入这个 UI 会话。士兵资源另有 DLC 读取路径。 |
| 项目实际执行 | 资源桥把 `effectFile` 作为**字符串**传出，并另行加载纹理。[UiBuilder](../godot/ui/runtime/ui_builder.gd#L716)给按钮保存小写的文件主名；[UiFeedback](../godot/ui/runtime/ui_feedback.gd#L146)再据此选择本地状态。地图材质由场景和脚本指向 `res://…gdshader`。沿这些执行路径未发现读取并转换任意 EU4 FX 源码的步骤。 |
| `common/defines.lua` | 是另一类输入：少数值确实单独读取（见第 5 节），不等于执行 Lua、更不等于载入 shader。 |

**基包 561 条的构成**（文件名均省略 `gfx/FX/`）：

| 目标 | 条数 | 改原版效果文件内容能否驱动当前实现 |
|---|---:|---|
| `buttonstate.lua` | 357 | 按钮走本地通用状态；修改原公式不会传入。 |
| `progress.lua` | 91 | 已实现的进度控件取进度、纹理／尺寸，由项目绘制。 |
| `buttonstate_nodowneffect.lua` | 41 | 识别名字，不做本地下压变色。 |
| `buttonstate_linear.lua` | 32 | 未见同名专用处理；作为图标时通常只取纹理。 |
| `maskedflag.lua` | 22 | 已接国旗走项目 CPU 合成；不是执行旗帜着色器。 |
| `buttonstate_onlydisable.lua` | 12 | 名字有专门分支；不自动获得原版蒙版动画及文字效果。 |
| `gui_rendertarget.shader` | 4 | 原版战斗／战争结束界面声明四个 3D 占位图，未发现相应报告窗口正在挂载。 |
| `maskedflag_greydown.lua`、`button_overlay.lua` | 各 1 | 前者教程灰盾未定位活动入口；后者政府改革按钮当前走禁用素材。 |

例：`interface/peace.gfx:153` 的 `buttonstate_nodisable.lua` 是注释，未计数。把脚本里看起来像文件名的每一行都算上，会得出不同结果。

## 4. 界面渲染：相同外观背后是不同实现

| 效果 | 原版文件与效果 → 当前绘制路径 | 改动边界 |
|---|---|---|
| 按钮悬停、按下、禁用 | `gfx/FX/buttonstate.shader:175–216` 含七类状态；`buttonstate_linear.shader` 有独立灰态。项目用 [ui_button_state.gdshader](../godot/ui/runtime/ui_button_state.gdshader) 调 RGB ±0.1 或灰度。主菜单 `main_menu.gd:242–291` 多数按钮标记 `menu_local_visual` 后自行调色。 | 改为**另一已支持效果名**可改变行为。未知名不会按原版程序执行；主菜单等还可能跳过公共材质。 |
| 国旗、盾牌、推荐国家光晕 | `general_stuff.gfx:1685–1689/GFX_shield_thin` → `maskedflag.lua`；原版 `maskedflag.shader` 含蒙版、多纹理、交互和自定义国旗分支。[ui_flag_cache.gd:24–88](../godot/ui/runtime/ui_flag_cache.gd#L24) 在 CPU 读取国旗、蒙版、边框，缩放、遮罩、混合后缓存普通纹理；顶栏、省份、外交和议和共用。书签与顶栏光晕是原版纹理加本地透明度动画。 | 换已读取的旗面／框会变；改原版蒙版运算或自定义旗帜分支不会自动变。灰盾教程、`coa_shield`、`maskedflag_seal` 的精确原版调度未核实。 |
| 进度、士气、饼图、曲线 | `progress.shader:91–119,141–165` 定义颜色／纹理与横纵填充。建筑 [attach_progress](../godot/scenes/game/binders/eu4_province_build_menu.gd#L396) 和军队 `eu4_army_view.gd:581–610` 用本地 `TextureProgressBar`；围城 `eu4_siege_view.gd:218–232` 按原槽位画扇形。财政原有 `inflation_linechart` 和 `linechart.shader`，当前 `eu4_economy_art.gd:61–62` 明确隐藏该控件。 | 进度比例和素材可生效，不代表执行 `progress.shader`。财政曲线是未显示，不是画错颜色。 |
| 建筑、将领与消息闪光 | `provinceview.gui/building_canbuild` 用原图，建筑菜单 [第 77 行](../godot/scenes/game/binders/eu4_province_build_menu.gd#L77)创建本地正弦透明度与灰／红内联 shader；将领光晕是代码调透明度。消息 `menubar.gfx/GFX_message_new_flash` 则读取图集动画帧率与循环属性，`eu4_message_feed.gd:107–121,171–195` 驱动选帧。 | 同为“闪光”，建筑周期是项目公式，消息帧率是来自素材声明的真输入。 |
| 小地图战争视野、兵点、相机框 | 两份 `.gui` 和 `.gfx` 提供框、尺寸与底图；[eu4_minimap.gdshader](../godot/scenes/game/binders/eu4_minimap.gdshader) 用省份 ID 和探索状态覆盖未知地。兵点、相机框由 `eu4_minimap.gd:149–166,246–272` 绘。 | 颜色和混合常量目前写死，见下节。小地图未知地与主地图战争迷雾不是同一张材质。 |
| 界面文字、肖像与其他未见消费者的 FX | 真实 BMFont 和字图由 `ui_font_cache.gd:118–160` 构造 Godot `FontFile`，富文本由 `ui_rich_text.gd` 排。原版 `text.shader:148–167,248–270` 另有描边、国旗文字分支。安装中也有 `portrait.shader` 的标准、眼睛及头发效果。 | 已读字体不是执行原版文字 shader；未定位上述肖像 FX 的 UI 执行入口。本次没有重新启用高 DPI 或替换字体。 |

## 5. 地图、模型和光影：原始输入一直追到最后一笔

[地表资源入口](../crates/augustus-godot/src/terrain_textures.rs#L85)读取基础／增强资源，[ProvinceMapView](../godot/scenes/map/province_map_view.gd#L262)选择路径。具有所需高度和海岸数据时用 3D 网格和 `flat_relief.gdshader`；降级时显示 2D 地图和 `province_map.gdshader`，两者共用 `map_colors.gdshaderinc`。`godot/scenes/map` 中共有 **11 个主 shader、10 个包含文件**；材质文件数不包含 Rust 预计算、内置方向光、场景内联 shader 或 HUD 小地图。

| 效果 | 真正读取的输入 → 实际绘制者 | 原版对应与明确缺口 |
|---|---|---|
| 陆地、季节、积雪 | 地形索引、`atlas0.dds`、法线、四季色图、`seasons.txt`、`climate.txt` → Rust 准备纹理，`map_colors.gdshaderinc:79–149,217–244` 与 `map_season.gdshaderinc` 采样混合。 | 参照 `pdxmap.shader/terrain,terrainunlit,underwater`；图集采样、光照和混色公式是本地实现。冬季三档在 Rust 固定，不读同名 Lua 参数。 |
| 海水、湖、海岸 | 海色色图、水下地形、泡沫、噪声、反射贴图、高度／海岸场 → `map_colors.gdshaderinc:152–189,309–339` 的程序波、海床扰动、反射与近岸泡沫。 | `pdxwater.shader/water,waterunlit,PdxLake` 是对照；未发现原版冰图、水法线 BMP 或 `WaterRefraction` 场景缓冲的同一路径，海湖共用项目水材质。 |
| 河道 | `rivers.bmp` → [river_field.rs](../crates/augustus-godot/src/river_field.rs) 生成方向、距离和宽度场，另读河床、河面及法线纹理 → `map_colors.gdshaderinc:192–214` 在地表内合成。 | 未执行 `river.shader`。命名运河位图没有定位到活动的水面绘制入口。 |
| 国界、省界、占领 | 省份／政治数据、`border5.dds`、`border5data.dds`、`border1.dds`、`occupation.dds` → Rust `border_field.rs` 烘焙边界，再由 [map_boundaries.gdshaderinc](../godot/scenes/map/map_boundaries.gdshaderinc#L130) 和地表混合。 | 参照原版 `border.shader` 的条带；局部高亮近似不等于原版整个 Bloom。读取部分边界材质，不覆盖整组边框、转角及 Lua 颜色定义。 |
| 探索、战争迷雾、远景移云 | 玩家已探索／当前可见状态 → `province_map_view.gd:792–890` 和 `war_fog_transition.gd` → `war_fog.gdshaderinc`。未知地用羊皮纸纹理；另读 `Fogofwar.dds` 作云影、反射／雪噪声。 | `standardfuncsgfx.fxh` 可作公式对照。**贴图叫 Fogofwar 不等于用贴图决定玩家能看见哪里**；未见单独的原版 `sky.shader` 渲染步骤。 |
| 日照、模型投影、地表阴影、后处理 | [方向光与 shadow atlas](../godot/scenes/map/province_map_view.gd#L294)用 Godot 的光照与阴影；Rust [relief_light.rs](../crates/augustus-godot/src/relief_light.rs)另烘焙地形明暗，模型材质自算表面光。菜单打开时切换 `game.tscn:24–35` 的灰紫地图滤镜。 | 原版有 `shadow.fxh`、`shadowblur.shader`、`downsample.shader`、`bloom.shader`、`restorescene.shader`。未发现相应的全屏降采样→泛光→还原链；菜单滤镜不是该管线。 |
| 树、边框、城堡港口和纪念物 | `forest.gd:26–85,115–164` 取树网格、 tint 与季节图，用 `MultiMesh` 和 `forest.gdshader`。南北框架用 `frame.gdshader`；聚落读文化、地点、实体、网格与材质，经 `model_materials.gd:14–61` 选 `settlement.gdshader`；部分纪念物另读指定 DLC。 | 对照 `tree.shader/pdxmesh.shader`。密度、摆位、缩放门槛、部分光照是项目规则；框架拼路径不等于解释了整个实体链。 |
| 士兵、旗帜、陆军箭头和选中环 | 士兵实际使用 mesh 材质标签、国家色、贴图、骨骼及动画；`soldier_assets.gd:240–263` 根据 `AlphaBlend` 等选 `soldier_cutout/soldier_surface`。聚落旗由 `flag_motion.gd` 烘焙骨骼位移再用 `settlement_flag`；行军箭头从原版贴图和路径生成网格，用 `army_metal/army_ring`。 | 这些走项目材质，不是执行 `pdxmesh.shader` 或 `arrow.shader`。旗杆、UI 盾牌、国名文字不是同一效果。舰队兵牌可达，未发现 3D 舰船与尾流路径。 |
| 地图文字与未挂渲染项 | 原版 `interface/core.gfx:tahoma_60` 指向 `gfx/fonts/Mapfont`；Rust 求领土文字路径，`map_names.gd` 放字，[map_ink.gdshader](../godot/scenes/map/map_ink.gdshader)贴合地形；缺字有项目字体回退。 | 未执行 `mapname.shader`。原版 `traderoute.shader`、`strait.shader`、`particle.shader` 及炮口、火花等资产未见对应的活动渲染链。地图存在海峡关系或项目绘的封锁红线，不表示已加载原版海峡材质。 |

### 修改 Lua 的哪一项会生效

| 原版 `common/defines.lua` 图形项 | 现状与证据 |
|---|---|
| `ARROW_MOVEMENT_SPEED = 2`（:2253） | **读取。** [army_markers.gd:258–267](../godot/scenes/map/army_markers.gd#L258)取文本、提取值，控制箭头展开速度；不可用时用默认值。 |
| `CITY_SPRAWL_AMOUNT = 3.0`（:2228） | **读取。** [settlements.rs:156–162](../crates/augustus-eu4/src/map/settlements.rs#L156)提取数值，桥接层用它与发展度计算城市建筑预算。 |
| `LIGHT_SHADOW_DIRECTION_X/Y/Z = −5/−8/+5`（:2242–2244） | **数值写在项目里。** `province_map_view.gd:295–296` 用 (−5, −8, −5)，Z 按地图坐标反向。改原版定义不跟随；后续接线须保留这次轴向转换。 |
| `MINIMAP_PLAYER/FRIENDLY/ENEMY_COLOR_*`、`MINIMAP_UNIT_COLOR_BASE_LERP`（:2359–2368） | **数值写在项目里。** [eu4_minimap.gd:10–12](../godot/scenes/game/binders/eu4_minimap.gd#L10) 固定 `00b4ff/5abe00/ff0000` 与 `0.4`。 |
| `MILD/NORMAL/SEVERE_WINTER_VALUE`（:2245–2247）、`PROVINCE_NAME_DRAW_DISTANCE`、`DRAW_DETAILED_CUTOFF` | 前者在 `crates/augustus-eu4/src/map/seasons.rs:79–81` 固定 90/145/255；地名字距在 `map_ink.gdshader:36` 使用 250000（500²），细节阈值在 `map_names.gd:8` 用 400。查到对照数值，没查到这些键的动态读取。 |

**建议的渲染工作顺序。** 先接日照向量和小地图颜色：有明确来源、有活动消费者，且改一个值即可验证。其次处理共享按钮的状态分支，以及进度和盾牌两类在多个界面真正使用的效果。若目标是“模组改 shader 源码也能改变画面”，验收必须包含**不改效果名、不换贴图，只改原版效果公式，项目输出也随之改变**。这需要受支持的源码读取、包含文件解析、效果入口与材质绑定；继续增加按文件名选 Godot 材质的分支达不到这个目标。先用一个按钮效果闭环，再决定覆盖哪些地图或多阶段效果；不应把执行旧转换器或整份 Lua 当作前置条件。

## 附录：原版 GUI 文件的检索范围

本机基包 `interface` 下递归计 **129 份 `.gui`**。对 `apps/`、`crates/`、`godot/` 的 285 份候选源码／场景（`.rs/.gd/.tscn/.tres/.godot`；排除 tests、fixtures、导入缓存与 target）按完整文件名检索，**31 份有字面命中**。再沿动态路径补回 `ingame%smenu.gui` 生成的存、读档两份，得到 **33 份有来源线索，96 份没有找到页面按名装载的线索**。这是文件级清单，不是“33 个完整页面”或“96 个错位页面”。通用离线检查能枚举文件，也不等于玩家打开窗口时实际用它。

**33 份有来源线索**（本段文件名均省略 `.gui`）：

- 前端与公用：`core, frontend, load_screen, startgamedialog, settings, eu3dialog, ingamesavemenu, ingameloadmenu`。
- HUD 与地图图标：`topbar, alerts, speed_controls, menubar, minimappanel, outliner, mapicons`。
- 国家与外交：`countryview, countrycourtview, countrydiplomacyview, countryeconomyview, countryideasview, countrymilitaryview, countrytechnologyview, countrytradeview, peaceview, waroverview`。
- 省份与部队：`provinceview, colonisationpanel, siege, unitpanel_card, unitpanel_main, unitpanel_sub, reorg_window_main, reorg_window_sub`。

**其余 96 份的按名检索清单**（同样省略 `.gui`；最后一组位于子目录）。其中 `combat`、`end_of_combat`、`end_of_war`、`mapmode_more`、`provincehistory` 等另经场景入口核对；其余只标为待对照的原版文件，不根据名称推断游戏行为。

- 国家与国际机制：`ages_view, blessings, casus_bellis, celestialempireview, countrydecisionsview, countryestatesview, countrygovernmentview, countryhistory, countrymissionsview, countrynativesview, countryreformview, countryreligionview, countrystabilityview, countrysubjectsview, estate_privileges, faction, great_powers, holy_orders_view, hre, hre_vote, papacy, parliament, poweractionsview, religiousreforms, warsubsidydialog`。
- 地图、经济与军政页面：`combat, end_of_combat, end_of_war, explore_mission_dialog, flagship_designer, goto, ledger, macrobuild_mapicons, macrobuildinterface, macrobuildinterface_override, mapmode_more, navalmissions, peace, provincehistory, rightclickmenu, trade_company_investments_view, trade_goods, tradeinterface`。
- 前端、消息与其他：`achievements, backend, campaign_stats, chat, contentview, credits, dlc_browser, endgamedialog, eventwindow, hints, hotjoin, ingame_accountbadge, ingamelobby, language_selection, matchmaking, matchmaking_chat, messagesettings, metaserver, modifier_interface, msg_filters, musicplayer, name_heir_message, nationdesignersave, nationdesignerview, new_age_popup, new_colonial_country_message, news_banner, nudge, online_accountcreate_simple, options, playeraiprefs, pops_login, shortcut_picker, social_view, startup_screen, subscription_banner_view, subscription_message_view, tutorial`。
- `government_mechanics/`：`arabic_trade_influence, blood_gathering, council_of_ten, cultural_unity, divine_authority, egyptian_westernization, end_time, hessian_militarization, militarization, ottoman_decadence, parliament_vs_monarchy, prussian_militarization, russian_mechanics, russian_modernization, three_flames_bar`。

## 附录：原版 FX 文件如何归类

下表覆盖本机 `gfx/FX` 的全部 35 个主文件，名称省略 `.shader`。分组按原版文件用途；项目侧对应关系以第 4、5 节的实际调用为准。没有 `effectFile` 显式引用的效果，也可能由原版引擎内部选用。

| 文件组 | 安装文件 | 本次定位 |
|---|---|---|
| 按钮与界面合成 | `button_overlay, buttonstate, buttonstate_linear, buttonstate_nodowneffect, buttonstate_onlydisable, buttonstate_rendertarget, static_button, gui_rendertarget` | 若干效果名参与项目按钮分流；没有对应原版程序的直接加载。渲染目标与普通按钮的状态不要混为一类。 |
| 文字、旗帜和界面图形 | `coa_shield, maskedflag, maskedflag_greydown, maskedflag_seal, portrait, progress, linechart, text` | 旗帜与进度有活跃本地实现；财政曲线隐藏；未确认专用肖像、教程灰盾等页面的活跃消费。 |
| 地表、地图实体与标记 | `arrow, border, mapname, particle, pdxmap, pdxmesh, pdxwater, river, sky, strait, traderoute, tree` | 地表、实体、文字等有本地渲染路径；其余按上文区分“原版素材存在”和“项目确实绘制”。 |
| 后处理和通用工具 | `bloom, downsample, restorescene, shadowblur, color, DebugLines, simple` | 前四种未见原版多阶段渲染链；后三种未定位到项目中一一对应的原版程序消费者。 |

10 个包含文件为 `buttonstate.fxh, constants.fxh, defines_glsl.fxh, defines_hlsl.fxh, gui.fxh, pdxmap.fxh, posteffect_base.fxh, shadow.fxh, sprite_animation.fxh, standardfuncsgfx.fxh`。例如项目迷雾实现参照最后一项，实际参与编译的是项目内的 `.gdshaderinc`，不是安装目录中的 `.fxh`。以后若支持直接读取源码，修改包含文件后依赖它的材质是否更新，也属于验收条件。

**证据边界。** 本报告核对当前工作区、已安装文件、可达代码和现有测试的断言；未启动原版或项目、未抓取 GPU 调用，也未核验每个 DLC 的启用状态。对“是否直接读取效果程序”，源码链可以给出判断；对原版 EXE 对未命名效果的分派、外观是否逐像素一致、尚无入口的模板原本用于哪种操作，保留为未核实。没有改游戏代码或原版素材。
