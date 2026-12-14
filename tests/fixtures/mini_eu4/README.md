# mini_eu4

供开局、存读档和席位视野测试共用的纯模拟世界。全部地名、历史、规则、文本和位图均为本仓库原创。目录不含 EU4 游戏文件、菜单、贴图或音频，不需要 Godot 导入。两个国家沿用协议中的 FRA 和 ENG 标签，分别代表 Fen Republic 和 Ember Guild。旧军制读取 FRA 的单位组。

从仓库根运行 `cargo test --locked -p augustus-cli --test mini_eu4_simulation -- --nocapture`。测试调用正式安装识别和完整开局加载器，输出单次加载和续跑对拍耗时。

## 地图与历史

96 × 48 像素。每省宽 16 像素，贯穿全高，横向首尾相接。

| 省份 | 1 Dawn | 2 Lark | 3 Gale | 4 Rose | 5 Ash | 6 Moss |
| --- | --- | --- | --- | --- | --- | --- |
| MINI_OPENING，1444.11.11 | FRA | FRA 首都 | FRA | ENG | ENG 首都 | ENG |
| MINI_SECOND，1453.5.29 | FRA | FRA 首都 | ENG | ENG | ENG 首都 | ENG |

默认开局有 3–4 和 6–1 两处国界。FRA 可见 4、6，无法直接看见 5。ENG 可见 1、3，无法直接看见 2。后续席位测试可分别将边境和对方首都作为可见与不可见的对照。第二书签会改变国界。

- `map/default.map` 指定各文件和省份编号上界 7。`definition.csv` 将编号 i 映射为 RGB (30i, 220−20i, 40i)。按色带生成 24 位 `provinces.bmp`。其余三张图均为 8 位索引 BMP，调色板第 i 项为灰度 i。`terrain.bmp` 全为 1，对应 `terrain.txt` 的非水草地。`trees.bmp` 全为 0，`rivers.bmp` 全为 255。
- `common/country_tags`、`common/countries` 和 `history/countries` 声明国家、颜色、首都与科技组。`history/provinces` 保存归属、控制权、核心、发展度和商品。3 号省的日期块用于核对历史回放。
- `common/bookmarks` 和 `localisation` 提供剧本日期、推荐国家和英文显示文本。
- `common/defines.lua` 提供征兵、人力、军费、士气、移动、作战宽度与科技成本参数。`static_modifiers` 提供基础人力、基础及发展度陆军上限，`tradegoods` 定义芦苇。`technology.txt` 选择第 0 级，`technologies` 中军科立即启用 `units` 下的步骑兵并赋予正士气。
- 开局国库和君主点数为零。`decisions/charter.txt` 的一次性决议 `ratify_charter` 为 FRA 提供 25 金币和 100 军事点。通过 `Command::EnactDecision` 执行后即可征兵和两次招将。

## 扩展

新增日期时在原省份历史中追加日期块，登记书签及本地化。新增省份时同步修改编号上界、颜色表、省图与历史，并复查左右环接和双方腹地视野。测试单个字段的覆盖时，将对应相对路径的文件写到临时目录，通过 `ContentStack` 追加 Mod 层，保留此目录只读。

真实菜单、书签和音乐另由受信任本机执行 `python scripts/verify_real_eu4.py --mode quick`。可用 `--game-dir`、`--godot` 指定路径，用 `--mods "目录一,目录二"` 逐项独立抽检。使用 `--mode full` 另跑原版服务器四个场景和 CLI 一年续跑。首次运行会构建 release 产物，后续可用 `--skip-build` 复用。
