# 协作指南

这份是总索引和共同约定。每个模块目录下有一份 `数据与接口.md`，写那个模块读写哪些数据、格式、对外接口、占用的编号、怎么扩展、怎么测试。
改哪个模块，先读那个模块的文档；改动跨模块时，再看下面的「数据怎么流动」和「接口变更规则」。

项目整体介绍、目录结构、编译方法见 [README.md](README.md)。

## 1. 模块和文档

| 模块 | 位置 | 在哪里运行 | 文档 |
|---|---|---|---|
| 词条库工具 | `dev/item_system/` | 开发机 | [数据与接口](dev/item_system/数据与接口.md) |
| 启动器（后端 + 网页界面 + 命令行） | `launcher/dfl/`、`launcher/ui/`、`launcher/df.py` | 玩家电脑，启动器进程 | [数据与接口](launcher/dfl/数据与接口.md) |
| 生成游戏数据（重随） | `launcher/reroll/` | 玩家电脑，每次启动由启动器调用 | [数据与接口](launcher/reroll/数据与接口.md) |
| 主运行时 DLL | `dev/dark_core/` | 游戏进程 | [数据与接口](dev/dark_core/数据与接口.md) |
| 游戏内界面（装备工坊） | `dev/dark_ui/` | 游戏进程 | [数据与接口](dev/dark_ui/数据与接口.md) |
| 物品锁定、弃置标记 | `dev/dark_lock/` | 游戏进程 | [数据与接口](dev/dark_lock/数据与接口.md) |
| 一键出售 | `dev/dark_sell/` | 游戏进程 | [数据与接口](dev/dark_sell/数据与接口.md) |
| 第五个护符槽 | `dev/dark_slot/` | 游戏进程 | [数据与接口](dev/dark_slot/数据与接口.md) |
| 飞行（熔炉百相之羽） | `dev/dark_wings/` | 游戏进程 | [数据与接口](dev/dark_wings/数据与接口.md) |
| F9 测试面板 | `dev/dark_dev/` | 游戏进程，只在开发机 | [数据与接口](dev/dark_dev/数据与接口.md) |
| 打包、更新包、发布 | `dev/tools/` | 开发机 | [数据与接口](dev/tools/数据与接口.md) |

相关的专题文档：

- [`dev/event_flags/说明.md`](dev/event_flags/说明.md)：事件旗标怎么挑、现在用了哪些（权威表）。
- [`dev/存档与角色记录.md`](dev/存档与角色记录.md)：游戏存档和 DLL 角色记录的对应关系。
- [`dev/coop/联机计划.md`](dev/coop/联机计划.md)：联机设计，13.2 节是新功能要遵守的规矩。
- [`dev/item_system/词条一览.md`](dev/item_system/词条一览.md)：每个词条的数值和改动记录。
- [`dev/launcher_py/移植约定.md`](dev/launcher_py/移植约定.md)：启动器 Python 代码的写法约定（进程、编码、杀毒软件相关的规矩）。

## 2. 数据怎么流动

```
开发机                          玩家电脑：启动器（每次启动）                      游戏进程（YAFSML 加载）
─────────                       ────────────────────────────                    ──────────────────────
dev/item_system                 launcher/dfl  ──调用──▶ launcher/reroll
  extract_affixes.py                 │                    reroll.py  ──▶ out/ 覆盖包（regulation.bin、msg、地图）
  ──▶ launcher/reroll/data/          │                    scripts.py ──▶ out/ 覆盖包（事件、对话、动作脚本）
      affixes/affixes.json           │                    write_dll_defs ──▶ dll/dark_core/*.txt  ──▶ dark_core
      rows.json                      │                                   ──▶ dll/dark_sell/*.txt  ──▶ dark_sell
  id_lock.json（编号锁定）            │                                   （dark_ui、dark_dev 也读 dark_core 的定义文件）
                                     ├──▶ yafsml/YAFSML.ini（加载 dll/ 下全部 DLL）
                                     └──▶ dll/dark_core/bossmods.txt

游戏进程内：
  dark_ui   ──dr_ws_* 导出（API 版本号）──▶ dark_core      装备工坊的快照、增量、动作
  dark_core ──dr_lock_set / dr_lock_set_many──▶ dark_lock
  dark_lock ──dr_gift_* / dr_who_fresh──▶ dark_core
  dark_sell ──dr_msg_confirm──▶ dark_core                  确认框文字
  dark_core ──dark_wings_frozen──▶ dark_wings
  dark_dev  ──dll/dark_core/*_req.txt（读完就删）──▶ dark_core
  DLL ↔ 游戏脚本：事件旗标握手（请求 → 处理 → 熄灭 / 应答）

玩家数据：%APPDATA%\EldenRing\DarkReforged\角色记录\
  装备记录 items_N.txt 等（dark_core）、lock_items.txt（dark_lock）、discard_items.txt（dark_core / dark_lock）、
  free_wishes.txt（dark_sell）、boss_slots.txt / boss_mode.txt（dark_core 写，启动器读）
```

每个箭头的格式、写方和读方，在两端模块的文档里都有出处（文件和函数名）。

## 3. 接口变更规则

这些规则让新旧版本的启动器和 DLL 混用时不出错。玩家可能只更新了一部分文件，联机时两边的版本也可能不同。

**定义文件（`dll/<名字>/*.txt`，启动器写、DLL 读）**

- 一行一条，第一列是行类型，Tab 分隔。DLL 读的时候不认识的行类型一律忽略（dark_core 各 `parse` 的 `_ => {}`）。
- 加功能：加一种新的行类型，或者在已有行的**末尾**追加列。旧 DLL 会忽略新行和新列；新 DLL 读旧文件时缺的列用默认值，缺的行类型当功能关闭。
- 不要改已有列的位置和含义。非改不可时换一个新的行类型名。
- 文件是启动时在本机生成的，新文件要加进 `dev/tools/make_package.py` 的 `EXCL`，不打进整合包。
- 写方和读方的文档都要更新：行格式写在读方（DLL）的文档里，写方的文档列出处。

**DLL 导出函数**

- 已发布的导出不改签名。要新的参数，就加一个新导出（例如 `dr_lock_set_many` 和 `dr_lock_set` 并存）。
  调用方用 `GetProcAddress` 动态解析，解析不到新导出时退回旧导出。
- 导出函数里的 panic 不能穿出 FFI 边界：现有导出在入口用 `catch_unwind` 包住（例如 `dr_lock_set`、工坊的 `dr_ws_*`），新导出照做。

**装备工坊协议（dark_core ↔ dark_ui）**

- 两边各有一个 `API` 常量（`dev/dark_core/src/gear/workshop.rs`、`dev/dark_ui/src/data.rs`），对不上时工坊不显示。
- 追加新行、在行尾追加新列，而且界面缺这一行 / 列时能照常工作的，可以不升版本。
  改了已有列的位置或含义，或者新界面离开这一行就不能用的，两边 `API` 一起加 1，并在两处的历史注释里写上这一版加了什么。
  详见 [dark_ui 文档 8.1 节](dev/dark_ui/数据与接口.md)。

**存档和记录里存的编号**

- 存档、装备记录里存的物品编号、效果编号、事件旗标，发布以后就不能改。
- 词条库的护符模板和效果编号由 `dev/item_system/id_lock.json` 按名字锁定。加词条时，`id_lock.json` 的改动要一起提交。

## 4. 编号登记

加任何新的参数行、物品、文字、事件旗标之前，先查对应模块文档的「占用的编号」一节。
新占的区间写回那一节，常量名和文件一起写上。下面是概览，细表以模块文档为准。

| 种类 | 区间 | 归属 | 细表 |
|---|---|---|---|
| SpEffect | 369000 ~ 369405 | 重随：难度档、训练木桩、坠落、庆典油脂、唤声船 | [reroll 第 5 节](launcher/reroll/数据与接口.md) |
| SpEffect | 400000 ~ 411999 | 重随：骨灰容器 | 同上 |
| SpEffect | 7200000 ~ 7218007 | 词条库：合并效果、触发档位、新词条标记、霜铠 | [item_system 第 5 节](dev/item_system/数据与接口.md) |
| SpEffect | 7296900 ~ 7311999 | 重随各功能（战技倍率、触发复制、异常、高难度倍率、魇化、咒痕、疫病、入侵 NPC、命中标记副本、测试骨灰、敌人效果包）；其中 7304100 ~ 7304163、7305000 ~ 7305003 属于词条库 | reroll、item_system |
| SpEffect | 7319900 ~ 7330000 起 | 重随：骨灰前缀和强化、斗技场 | reroll |
| SpEffect | 7400000 起、7490000 ~ 7490095 | 重随：数值词条叠加副本、词条数值随机占位行 | reroll |
| SpEffect | 7800001 起 | 敌人随机器，不能用 | — |
| 其他参数表 | NpcParam、BuddyParam、Atk / Bullet / Behavior、强化、商店、掉落表等 | 重随 | reroll 第 5 节 |
| 物品 | 道具 9143 ~ 9244、299900；护符 4140 ~ 9513、20000 起；武器容器 200000000 / 230000000 / 240000000 起；防具 29000000 / 30000000 起 | 重随、词条库 | reroll、item_system |
| 文字 | 80090000 ~ 80099999（菜单、提示）；4190 ~ 4196（锁定 / 送给）；103054、40515（第五护符槽）；69000000（幻化） | 重随、dark_lock、dark_slot、dark_core | 各模块文档 |
| 事件旗标 | 9950 ~ 9969（难度）；92000 ~ 92599、93000 ~ 93999（本项目预留段） | 各模块 | [`dev/event_flags/说明.md`](dev/event_flags/说明.md)（权威表） |
| 事件编号 | 1040490710 ~ 1040490999（公共事件块，不存档） | 重随的脚本模块 | reroll 第 5 节 |

挑事件旗标前先跑 `dev/event_flags/scan_flags.py 起 止`，确认原版、随机器和我们的脚本都没有用到。
有些旗标只写在代码常量和 DLL 定义文件里，扫描工具看不到，所以还要查 `dev/event_flags/说明.md` 的表。

## 5. 编码和换行

仓库的 `.gitattributes` 是 `* -text`：git 不转换换行和 BOM，文件按原样存取。**改文件时保持它原来的编码和换行**，
提交前用 `git ls-files --eol <文件>` 或 `git diff` 看一眼有没有整份换行被改掉。

| 文件 | 编码和换行 |
|---|---|
| `更新日志.txt` | UTF-8 带 BOM，CRLF |
| `launcher/reroll/settings.json`、`launcher/reroll/data/guide.json` | UTF-8 无 BOM，LF |
| Python 源码 | UTF-8 无 BOM，LF（`dev/boss_mods/build.py` 例外：CRLF，它的多行字符串是写进游戏脚本的 Lua，别转） |
| Rust 源码 | 各文件不一样：dark_core 大多 LF，`*_mox_filter.rs` 是 CRLF；dark_lock、`dark_sell/src/lib.rs` 是 CRLF；dark_ui 见它的文档 9.2 节 |
| 本文件和各 `数据与接口.md` | UTF-8 无 BOM，LF |
| 启动器写的 `YAFSML.ini` 等 | 见 [`dev/launcher_py/移植约定.md`](dev/launcher_py/移植约定.md) 的编码清单 |

DLL 读文本时容忍 BOM 和 CRLF；DLL 写的记录、重随写的定义文件都是 UTF-8 无 BOM、LF。

## 6. 玩家看得到的文字

- 风格照原版：护符、道具说明那样平实，带上具体数字。不用「不是…而是…」这类转折句。
- 不出现开发用语：DLL、重随、中位数、DLC 之类。
- 启动器界面的玩家视图只显示 `§ ` 开头的行、`§% N` 进度条和带 `[错误]` 的行（`launcher/dfl/gui/app.py` 的 `on_run_line`）。
  其余输出只进详细日志。
- 界面图标照原版的样子，不用彩色圆点、方块当图标。
- 给玩家的操作做成图形界面的按钮、对话框，或者 `df.py` 的动作，不做命令行菜单。
- `更新日志.txt` 写在最上面那个「（未发布）」版本里，分【新增】【调整】【修正】，从玩家角度写改了什么。

## 7. 联机（Seamless Co-op）

联机界面在发布包里是隐藏的，但新功能都按联机来设计，现在的代码在联机下也要能用。规矩在
[`dev/coop/联机计划.md`](dev/coop/联机计划.md) 13.2 节（G1 ~ G11）。写新功能时最常碰到的几条：

- 直接写敌人内存的改动（速度、架势、补血）只让房主做；客机跳过或者经联机通道转给房主。
- 敌人身上的效果不走网络同步，两台电脑各挂各的，所以两边要挂一样的：抽签、概率由房主决定，或者用房主发来的种子算。
- 玩家角色永远不算敌人。
- 新加的存档旗标要决定联机时要不要受 `flagguard.rs` 保护。
- 更新日志里不写联机相关的内容。

## 8. 性能和稳定性（游戏进程里的代码）

- 每帧执行的代码只在对应的词条、功能确实生效时才跑（例如穿着带这个词条的装备）。
  定义文件里有这个词条不算。和装备无关的全局机制降低频率。
- 遍历其他角色只用 dark_core `chrs.rs` 的 `live!` / `around!`，不要直接读 `chr_inses_by_distance`（读新存档时它的缓冲是无效的）。
  存下来的角色地址，用之前先校验。
- 两个游戏版本（2.7.1.0、2.7.2.0）的地址分开写，见 `dev/vendor/` 下 fromsoftware-rs 的本地副本和各 DLL 文档。
- 诊断日志要有条数上限，不能刷屏。
- 给测试用的辅助功能做成 F9 面板（dark_dev）的按钮，经请求文件交给 dark_core，见 [dark_dev 文档](dev/dark_dev/数据与接口.md)。

## 9. 测试

- **不要在真实的玩家数据上跑会写文件的测试。** `%APPDATA%\EldenRing\` 下的存档和角色记录只在副本上测。
  启动器的测试用 `dev/launcher_py/tests/harness.py` 的 `fake_env`（它会拦住真实目录）。
- 重随在副本目录上跑：把 `reroll.CORE_DIR` / `SELL_DIR` 指到副本，输出也写到副本，见 [reroll 文档第 8 节](launcher/reroll/数据与接口.md)。
- Rust：在各 crate 目录 `cargo test --release`（要先按 README 配好仓库外的 `.cargo/config.toml`）。
  - dark_core：环境变量 `DR_DEFS_DIR` 指向一份新的重随输出时，会多跑一组用真实定义文件的测试。
  - dark_lock：`patch_samples` 把改写后的样本写到 `RNG_LOCK_TEST_OUT`（没设就是系统临时目录），不会动仓库里的 `.gfx`。
  - dark_ui：还可以用离线预览工具 `src/bin/preview.rs` 出截图，见它的文档第 7 节。
- 改了词条库要重新跑 `extract_affixes.py`，看 `提取报告.txt`，再用副本重随核对 `affixes.txt`。
- 能在游戏里验证的改动，提交说明里写明「已实测」还是「未实测」。

## 10. 提交和合并

- 开发都在 `main` 上。外部贡献从自己的分支向 `main` 提 PR；维护者审查后在本地用 `git merge --no-ff` 合并，再推送。
- 提交信息用中文，第一行概括改了什么。
- 不提交：编译产物（`dll/`、`target/`）、本机生成的 `out/`、缓存和状态、token 文件。`.gitignore` 已经覆盖这些。
- 改了接口（定义文件的行、导出、工坊协议、编号），同一个提交里把两端模块的 `数据与接口.md` 一起改掉。
- 外部贡献的大块功能现在放在单独的 `*_mox_filter.rs` 文件里，原文件只留很薄的转发（装备工坊筛选页）。改这些文件时保持这种拆分。
