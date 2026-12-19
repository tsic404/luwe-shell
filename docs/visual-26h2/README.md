# luwe-shell 26H2 视觉对照记录

- 设计锚点：`tsic/lume-design@ada429da8a06a365fb6637b11dbe649d56a5c035`
  - 页面图稿：`luwe-shell/usage/prototype*.svg`
  - 共用样式与规则：`luwe-shell/design/interaction-basis.md`「三项目共用的页面样式」
  - 共享控件令牌：`luwe-sdk/design/controls-1.1.md`、`luwe-sdk/design/contracts.md` C-50 与 `switch-state-labels.md` AC-72–74 / TC-tech-74；依赖锁定 `luwe-sdk@5dc3e3f41f100e2b8874b2e9d2e42346691e088a`（PR #6 合入：26H2 Switch、令牌与宿主状态文字新入口）
- 面板厚度与预览几何补充：`tsic/lume-design@1a1e67700887f65878547c9050a820b4c635c40c`（当前锚点 `ada429d` 的祖先，C-64 条文未变；细 44、标准 48、宽 64 逻辑像素，预览条带按 `s × t` 缩放）
- 目标仓与分支：`luwe-shell`，`multica/TSI-5405`
- 截图入口：`scripts/capture-visual-26h2.sh`（真实 GTK 4 进程渲染，不是设计稿贴图）
  - `scripts/capture-visual-26h2.sh --head-sha <完整 SHA> [--full] [输出目录]`
  - 默认 `core` 集合 19 张，覆盖 10 个面、浅/深/高对比、减少透明/减少动态与 1280×800 / 640×480 / 488×480 逻辑视口。
  - `--full` 覆盖 20 个场景、三主题与三视口的扩展矩阵，共 56 张截图；无 `DISPLAY` 时脚本自动改用 `xvfb-run`。
  - 出处钉住：`--head-sha` 必须是 40 位小写十六进制完整提交 SHA，且等于检出的 HEAD；脚本从 `.git` 解析 git dir 并以显式 `--git-dir`/`--work-tree` 运行 `git status --porcelain --untracked-files=all`（不改 Git 全局配置），必须可读取且无未提交或未跟踪改动，Git 无法核验工作树时直接失败退出，不以源码摘要替代干净提交校验。`build.rs` 把编译时 HEAD 写入 `--build-sha`，并把 `Cargo.toml`、`Cargo.lock`、`crates/luwe-shell/Cargo.toml`、`build.rs`、`crates/luwe-shell-core/Cargo.toml`、`crates/luwe-shell/src` 与 `crates/luwe-shell-core/src` 的内容摘要写入 `--source-digest`，同时全部登记 `rerun-if-changed`。脚本校验待用二进制的 `--build-sha` 与 `--source-digest` 都等于当前检出，不一致时（仅默认路径）重编并复核；场景进程失败、未写出 PNG 或旧 PNG 残留都会使脚本非零退出。每次渲染前先删除同名旧图，成功后写出 `capture-manifest.tsv`（`format=luwe-shell-visual-26h2-v2`、`strict=1`、`worktree_status=git-verified-clean`、`head_sha`/`checkout_head`/`binary_build_sha`、`binary_source_digest`/`checkout_source_digest`、`github_event_name`、原始 `github_sha`、`github_ref`、`merge_sha`、`pr_head_sha` 与 19 条 `shot` 记录）：`pull_request` 事件的合成 merge `GITHUB_SHA` 单独记入 `merge_sha`，事件真实的 `pull_request.head.sha` 独立记入 `pr_head_sha`，`push` 事件不得把 `GITHUB_SHA` 标成合成 merge。
  - 测试侧出处门禁：`visual_26h2.rs::capture_entry_point_renders_the_core_comparison_matrix` 用 `git rev-parse --verify HEAD` 读取完整 40 位 SHA，Git 因 `dubious ownership` 拒绝时回退读取 `.git` 元数据；事件 PR head、原始 `GITHUB_SHA`、`GITHUB_REF` 由 CI 事件上下文独立注入，测试分别校验渲染检出/二进制 stamp/源码摘要以及 `pull_request`（检出=合成 merge≠事件 PR head）与 `push`（`merge_sha`/`pr_head_sha` 为空且 `GITHUB_SHA`=检出）的关系。读不到完整 head、不可核验工作树、stamp/摘要不符、事件关系不成立或 19 张矩阵不完整都会明确失败。CI 把 manifest 与截图留在 `LUWE_SHELL_CAPTURE_DIR` 并上传 `visual-26h2-provenance` 制品、把 manifest 写入 job step summary，成功时也可读。不依赖 Git 出处的浅/深主题渲染探针拆为独立用例 `direct_theme_probes_render_light_and_dark_faces`。脚本自身的严格出处、不可核验/脏工作区、源码摘要不符、错配二进制、渲染失败与缺图由临时仓库用例覆盖。
  - 每张截图顶部 caption 条写出场景、视口、主题与完整 head SHA；默认 head SHA 取 `git rev-parse HEAD`。`reduced-motion` 场景由脚本传入真实的 `--reduced-motion` 开关，入口在根节点挂 `.reduced-motion` 关闭过渡/动画，不再以减少透明代替。
  - 本次交付的 core 截图以交付提交的完整 head SHA 渲染，并作为附件附在 TSI-5405 交付评论；逐面对照记录随交付评论给出完整 head，仓库内单提交无法写入自身 SHA，故不把带自身 SHA 的 PNG 再提交进仓库。
- 动效时序：普通弹层淡入约 160 ms、淡出约 120 ms；切换时旧内容保留在 `transition-out` 层继续淡出且立即停止接收输入；同一弹层在途期间发生普通内容刷新（toast tick、SDK 更新）时，淡入起点与淡出层均跨刷新保留并从原起点继续，不截断为直接切帧或移走旧层。减少动态直接切帧；撤销/锁定立即撤除旧内容，不等待转场。`ui::tests::motion_timing_checks` 在同一路径、同一构建下分别验证普通、普通刷新中途、减少动态与撤销分支。
- 自动验证：`crates/luwe-shell/tests/visual_26h2.rs` 对样式表按选择器块校验令牌与回退（不是全局子串包含），对 640×480 浅/深快捷设置按标题、Wi‑Fi 瓦片、勿扰瓦片、电量瓦片与勿扰分区等固定设计值目标区域校验像素（期望值写死为冻结稿常量，不从 palette 派生），并校验 `--source-digest`、严格出处 manifest 关系、19 张矩阵与独立探针；`tests/ui_acceptance.rs` 对启动器搜索命中与桌面菜单活动行做固定区域像素检查，并把同一断言用于 baseline/另一交互的反例。`luwe-shell` 的 GTK 集成测试加载真实样式表后验证四边三档外框与 `pick`、488 紧凑胶囊、C-64 预览/取消/拒绝/应用、输出缩放 2.0 下同一逻辑边界/命中/预览、原图复用/回退与大小写冲突、动效时序/在途普通刷新/减少动态，见下方验证记录。

## 全局视觉基线

颜色、圆角与阴影取自冻结稿与 `luwe-sdk/design/controls-1.1.md`，由 `crates/luwe-shell-core/src/contrast.rs` 与 `crates/luwe-shell/src/theme.rs` 生成；每对前景/背景仍由 `contrast.rs` 的对比度测试把关。

| 角色 | 浅色 | 深色 | 高对比度（实底） |
| --- | --- | --- | --- |
| 窗口/壁纸底色 | `#E6EDF8` | `#151B29` | `#000000` |
| 表面（面板/弹层） | `#EFF2F9`（透明时 96%） | `#202431`（透明时 96%） | `#000000` |
| 抬升/输入/按钮面 | `#FFFFFF` | `#323744` | `#000000` |
| 正文 | `#1C2027` | `#F6F7FA` | `#FFFFFF` |
| 次文 | `#555E6B` | `#C5CBD6` | `#FFFFFF` |
| 主操作/未读 | `#0F6CBD` | `#78BFFF` | `#FFFF00` |
| 边框 | `#D4DBE6` | `#545D70` | `#FFFFFF` |
| 焦点 | `#1C2027`（2px 内框） | `#F6F7FA`（2px 内框） | `#00FFFF`（3px 内框） |
| 当前/预选底 | `#E6F1FC` | `#233F57` | `#003366` |
| 警告 / 错误 / 成功 | `#FFF5D8` / `#FDE7E9` / `#E6F1FC` | `#443B25` / `#4A2A2E` / `#233F57` | 实底 + 黄/红/绿文字 |

- 字形：Noto Sans CJK SC 优先并回退系统无衬线；标题 20/600（工作区标题 24/600）、分组标题 16/600、列表行 14/500、正文 14、说明 13、角标 11–12。
- 圆角：卡片 8（高对比 4）、控件 5（高对比 4）、按钮 4（高对比 2）；弹层用四层深蓝低透明阴影，高对比取消阴影并以实边和 3px 焦点区分。
- 壁纸：浅色与深色使用冻结稿同一张蓝色云带壁纸（`wallpaper::draw_wallpaper`），高对比度为纯黑实底；工作区卡片使用同一壁纸的 232×144 / 180×144 缩略图。
- 控件外观：`luwe-sdk-controls` 控件由共享 crate 绘制，Shell 不添加 `.luwe-*` 覆盖规则（`visual_26h2.rs` 自动断言）；仅把宿主 `gtk-interface-color-scheme` 随主题设为 Light/Dark，让共享控件与 GTK 输入框在深色、高对比下保持可读。通知中心「手动勿扰」随 SDK 绘制 40×20 轨道、14×14 滑块与 ≥48×48 布局盒，按 `Light`/`Dark`/`HighContrast` 使用 SDK 26H2 令牌；状态文字由宿主经 C-50 直接提供（符合支持语言子标签时中文 `关`/`开`、英文 `Off`/`On`，其他语言 `None`），Shell 不另绘标签。
- 行为与无障碍：既有焦点名（`focus:overlay-back`、`banner-*`、`notification-*`、`calendar-*` 等）、Tab/Esc 键序、可读名称/描述与焦点外框原样保留；通知开关的真实键盘导航与激活由 `ui::tests::gtk_surfaces_render_with_focus_keyboard_and_accessibility` 经 `xdotool` 驱动 `Tab`/`Space` 并等待回读验证，不是程序化 `emit_clicked`；视觉重排未改动核心状态机与意图契约。

## 逐面对照

> 截图路径可按 `scripts/capture-visual-26h2.sh` 的默认输出约定复现：`<输出目录>/<宽>x<高>/<主题>/<场景>.png`，caption 条标注的完整 head SHA 即交付提交的 SHA。

| 面 | 设计稿与条目 | 实现位置 | 对齐要点 | 交付截图（视口 / 主题） |
| --- | --- | --- | --- | --- |
| 桌面与壁纸 | `prototype.svg` 桌面区；`interaction-basis.md` 共用样式（`AC-6`、`AC-34`、`C-27`） | `ui::build_desktop`、`desktop_icon_button`、`wallpaper::draw_wallpaper`、`icons::*` | 壁纸/纯黑高对比底；主目录、回收站、卷与目录项 38px 矢量图标 + 14/500 名称；桌面菜单入口；焦点外框与桌面文字对比度 | `ready` 1280×800 浅色 / 高对比；`ready` 640×480 浅色 |
| 面板与任务栏 | `prototype-taskbar-26h2.svg`、`prototype-taskbar-compact.svg`；`C-84`、`AC-105`–`AC-108` | `ui::build_panel_horizontal`、`build_panel_vertical`、`build_launch_button`、`build_workspace_button`、`build_task_button`、`build_quick_button`、`build_clock_button`、`build_bell_button` | 标准厚 48px（C-84），边界线改用内嵌描边，实际外框与命中范围均为含边界的整档厚度（细 44 / 标准 48 / 宽 64）；左启动品牌标 + 启动、工作区胶囊 34px 高/17px 圆角与长条+圆点标记（紧凑档按可用宽度减少圆点与内边距，488 宽全部子项留在胶囊内且不侵入首任务槽）、居中任务组 40×40 命中区/20px 图标与活动底线、按需共享状态、右组快捷设置/时间日期/铃铛 17px 角标；紧凑按原布局逻辑收起文字与日期，488 宽保持键盘可达 | `ready` 1280×800 浅色 / 高对比；`taskbar-overflow` 488×480 浅色 |
| 启动器 | `prototype-launcher.svg`、`prototype-launcher-flow.svg`；`C-27`、`C-60`–`C-63`、`AC-33`、`AC-80`–`AC-83` | `overlays::build_launcher`、`build_launcher_home`、`build_launcher_all`、`build_launcher_calculator`、`build_launcher_settings`、`ui::app_icon_widget` | 648px 卡宽；标题 20/600 + 返回；搜索框；固定应用 90px 宫格（6/4/2 列）与 40px 彩色图标（有 `icon_name` 原图即复用，缺失或不可加载才回退内置矢量/`Generic`）；右上「全部应用/切换窗口」；最近打开 32px 图标行及清除；底部「计算/设置项/会话菜单」右对齐；空态/无匹配/设置不可用沿用原状态文案 | `launcher-home` 1280×800 浅色 |
| 工作区与任务切换 | `prototype.svg` 工作区概览卡；`prototype-task-flow.svg`；`prototype-launcher-flow.svg`；`AC-6`、`AC-34`、`AC-96`–`AC-100` | `overlays::build_workspaces`、`build_window_switcher`、`build_task_group`、`build_task_overflow` | 586px 概览卡；标题 24/600 + 「本席所有屏幕」副题；每区 256px 卡、壁纸缩略图、80×4 当前条、2px 预选/等待确认边框与窗口数/作用域；窗口切换与任务组/溢出 408px 卡，保留只读与失效原因 | `workspaces` 1280×800 浅色 |
| 通知中心与横幅 | `prototype-notifications.svg`；`C-18`、`C-74`、`C-75`、`AC-20`、`AC-21`、`AC-94`、`AC-95` | `overlays::build_notifications`、`dnd_section`、`ui::build_feedback` | 通知中心 372px 卡：标题 20/600 + 未读数强调色 + 返回；勿扰卡显示实际手动/计划状态与原因并绑定 SDK Switch（40×20 轨道、14×14 滑块、≥48×48 布局盒，状态文字随确认值显示对应语言的 `关`/`开` 或 `Off`/`On`，随浅/深/高对比令牌着色且 Shell 不覆盖 `.luwe-*`）；通知历史行带 3px 未读条、20px 应用图标、14/500 标题、13px 时间与正文、右对齐动作按钮；顶部横幅 416px 卡（22px 图标 + 来源·时间 + 收起，15/600 标题、13px 正文）；Toast 248×50 居中卡（18px 成功色对勾 + 15px 文本），不抢焦点、不加未读 | `notifications` 1280×800 / 640×480 浅色；`banner-and-toast` 1280×800 浅色；同一 head 的中英文开关与键盘/计划对照见 TSI-5405 证据 |
| 快捷设置与子视图 | `prototype-quick-settings.svg`、`prototype-audio-flow.svg`；`C-67`–`C-69`、`AC-87`–`AC-89`、`AC-101`–`AC-103` | `overlays::build_quick_settings`、`quick_tile`、`section_heading`、`build_audio_devices`、`build_sharing_details`、`build_notification_privacy` | 408px 卡宽 + 标题 20/600 + 「关闭」；网络/勿扰/电量三块 50px 状态瓦片（24px 图标 + 13px 标签）；会话音量、勿扰、音频（输出/输入、音域、禁用「打开声音设置」说明）、亮度只读/可写状态、媒体播放器与捕获、共享与 Agent 协作入口保留原有实际回读与失败说明；子视图复用 408px 卡与行样式 | `quick-settings` 1280×800 浅色 / 深色、640×480 浅色 / 深色 |
| 面板设置 | `prototype-panel.svg`；`C-64`–`C-66`、`AC-84`–`AC-86` | `overlays::build_panel_settings`、`panel::preview_strip_rect`、`wallpaper::panel_preview_widget` | 516px 卡宽；候选预览屏幕框按所表示的输出视口 1:4 缩放（1280×800 → 320×200，640×480 → 160×120）并固定 160×120/320×200 的顶部对齐框，条带贴所选边且厚度为 `s × t`（细 44 → 11、标准 48 → 12、宽 64 → 16）；候选切换只改预览与摘要，不改当前生效面板位置/厚度；取消恢复生效设置，未确认应用被拒绝并保留生效设置与显示原因，部分失败只应用已确认输出；应用经合成器确认后才替换生效面板及命中边界 | `panel-settings` 1280×800 浅色 |
| 桌面菜单 | `prototype-desktop-menu.svg`；`C-70`–`C-73`、`AC-90`–`AC-93` | `overlays::build_desktop_menu`、`build_empty_trash`、`build_name_prompt` | 308px 菜单宽；18px 图标 + 14px 行文本；分组分隔线；当前排序强调色与「当前」标记、可展开项 `›`、危险项用错误色；空回收站确认与新建命名沿用同一卡片语言 | `desktop-menu` 1280×800 浅色 |
| 会话菜单 | `prototype-launcher.svg` 会话菜单分镜；`C-83`、`AC-83` | `overlays::build_session_menu` | 340px 卡宽；说明系统负责执行；锁屏/退出登录行带 20px 图标、14/500 标题、说明与右对齐动作按钮，禁用时给出原因 | `session-menu` 1280×800 浅色 |
| 日历 | `prototype-notifications.svg` 日历块；`AC-20`、`AC-21` | `overlays::build_calendar` | 376px 卡宽；18/600 月份标题、时区与 32×32 上下月按钮；14/500 星期标题与日期网格；今日 32px 强调色圆形；保持既有月份切换与无障碍日期名称 | `calendar` 1280×800 浅色 |
| 五种呈现与窄屏 | `interaction-basis.md` 共用样式与材质回退规则；`C-79`、`C-83`、`AC-104` | `theme::stylesheet`、`contrast.rs`、`config.rs` 视口/主题参数、`ui::build_window`、`ui::build_overlay_card` 自适应卡宽与滚动、`ui::refresh` 弹层动效 | 浅色/深色/高对比度令牌与高对比实底；减少透明/无模糊时表面改为不透明；普通弹层淡入 160 ms、淡出 120 ms，切换时旧层淡出且立即禁用输入，减少动态由 `--reduced-motion` 在根节点开启 `.reduced-motion` 关闭过渡直接切帧（不改主题、透明度或内容像素），撤权/锁屏立即生效；弹层宽度按 `min(设计宽, 视口宽-32)` 收敛并在超长时内部滚动，640/488 视口保持完整键盘路径 | `reduced-transparency` 1280×800 深色；`reduced-motion` 1280×800 浅色；`quick-settings` / `ready` 640×480；`taskbar-overflow` 488×480 |

## 已知差异与未覆盖项

1. **共享控件已升级到 C-50 合入版本**：本仓把 `luwe-sdk-controls` 与 `luwe-sdk-locale` pin 升级到 `5dc3e3f41f100e2b8874b2e9d2e42346691e088a`（PR #6 合入）。通知中心「手动勿扰」每次重建都经 `Control::bind_switch` 绑定，由 SDK 绘制 40×20 轨道、14×14 滑块与 ≥48×48 布局盒（布局侧最小尺寸，不是实际指针命中测量），并显示宿主提交的完整同语言文字对：按主语言子标签匹配，主语言为 `en` 时直接文本为 `Off`/`On`；主语言为 `zh` 时先看显式脚本，仅已登记的 `Hans` 给 `关`/`开`，`Hant`/`Latn`/`Bopo` 等其他已登记脚本传 `None`，无已登记脚本时再看区域，`TW`/`HK`/`MO` 传 `None`，其余保留 `zh` 简体缺省（含 `zh`、`zh-SG` 与 C-50 夹具 `zh-Hans-CN`，其 `Rquq` 不是已登记 ISO 15924 脚本）；其他主语言（包括 `zha`、`enm` 这类前缀相近但不同语言）传 `None` 走 SDK 缺省。Shell 未启用 `localization` 特性、没有控件消息目录，因此走 C-50 的直接文本路径，语言取自既有 `FormattingContext.language_preferences` 主语言（不读取系统/进程 locale），不另绘状态标签、不修改 SDK 内部标签，也不覆盖 `.luwe-*`。Shell 其余界面文案仍是夹具中的中文，英文对照只覆盖同一 Switch 位置的状态文字；Shell 仅设置宿主 `gtk-interface-color-scheme` 使深色/高对比下共享控件与输入框可读。
2. **图标回退与系统图标**：应用图标有 `icon_name` 且为可读文件或已安装主题图标时按原图绘制（启动器 40px、任务栏 20px、通知/列表按各自尺寸），缺失或不可加载时才回退内置矢量/`Generic`；桌面系统项与面板动作图标仍使用 `icons.rs` 的矢量重绘，待官方素材补齐后替换。
3. **通知中心未读计数显示条件**：既有核心行为在打开通知中心时把记录标为已读（`open_notifications`），所以 `notifications` 场景显示「历史通知（2）」而不显示「N 条未读」；有未读时（如 `banner-and-toast`、`notifications-dnd`）标题旁会出现 13/600 强调色未读计数。
4. **真实联调不在本单范围**：Seatloom / Session / Services / Settings 的真实后端接入仍按原计划另行推进；本仓渲染使用 `demo.rs` 夹具快照，状态覆盖与交互路径未变。TC-tech-84 的输出缩放条件以夹具快照 `OutputView.scale=2.0`（逻辑 1280×800 → 物理 2560×1600）在真实 GTK 控件上验证逻辑边界/命中/1:4 预览不变，不接入真实 Seatloom。
5. **截图环境**：`xvfb-run` + MESA 会打印环境级 `MESA-EGL: DRI3 error` 提示（无 GPU 的虚拟显示）；无桌面会话总线的测试容器中 GTK 还会提示无法连接 accessibility bus（`at-spi/bus`），均为环境级提示，样式表解析/加载无错误。CI 同样在 `xvfb-run` 下执行渲染测试。
6. **命中与键盘证据范围**：`≥48×48` 断言测的是 GTK 布局盒（widget bounds），不是实际指针点击命中测试。真实键盘激活由 `xdotool` 发送 `Tab`/`Space` 事件并在同一用例内等待回读，覆盖中文 `关 → 开 → 关`、英文 `Off → On` 与计划生效手动关闭时仍为 `关`。CI `test` 作业在 Arch 容器中安装 `xdotool`；有显示但缺少 `xdotool` 时该用例明确失败，不静默跳过；无显示且未设 `LUWE_SHELL_REQUIRE_DISPLAY` 时，按仓库既有 GTK 用例规则跳过。

## 验证记录

在交付提交上执行：

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
xvfb-run -a env LUWE_SHELL_REQUIRE_DISPLAY=1 cargo test --workspace
cargo run -q -p luwe-shell -- --self-check
scripts/capture-visual-26h2.sh --head-sha "$(git rev-parse HEAD)" <输出目录>
```

`cargo test --workspace` 的 GTK 键盘用例需要 PATH 中的 `xdotool`（CI 的 `test` 作业已安装）。

验证分层：

- `crates/luwe-shell-core/src/panel.rs` 与 `tests/ui_acceptance.rs::pure_panel_geometry_helpers_*`：C-64 厚度、四边矩形、1:4 预览条带的纯 helper 单测（T 的局部证据，不声称覆盖 GTK 布局）。
- `crates/luwe-shell/src/ui/controls.rs::tests::switch_state_labels_follow_host_language_without_catalog`：C-50 宿主语言子标签边界——`zha`/`zha-CN`/`enm`/`enm-GB`/`zh-Hant`/`zh-Hant-TW`/`zh-Latn`/`zh-Latn-CN`/`zh-Bopo`/`zh-TW`/`zh-HK`/`zh-MO`/`fr-FR`/`de-DE` 均传 `None`，`zh-Hans-CN`/`zh-Hans`/`ZH-CN`/`zh`/`zh-SG` 传中文对，既有空偏好默认与 `en-US` 保持。
- `crates/luwe-shell/src/ui/mod.rs::gtk_surfaces_render_with_focus_keyboard_and_accessibility`：真实 GTK 窗口 + 实际样式表下的集成证据——四边×三档共 12 组实际外框边界与 `pick` 内外点在输出缩放 1.0 与 2.0 两种条件下分别通过；640×480/1280×800 预览条带（左细/右宽/上宽）及 1280×800@2.0 的 1:4 预览/应用后边界与命中；取消恢复生效面板；未确认拒绝保留生效设置并显示原因；部分失败与确认应用后的实际边界/命中；`.desktop`/普通 ID/缺图/大小写冲突与目录逆序在 40px 与 20px 的原图复用、回退与不串图；SDK `Switch` 的 12 组静态矩阵（中文 `zh-Hans-CN` 与英文 `en-US` × `notifications`/`notifications-dnd` × 浅/深/高对比）断言 `luwe-switch`/`luwe-on` 类、40×20 轨道、14×14 滑块与 3/23 px 位置、≥48×48 布局盒（不是实际指针命中）、主题类与轨道/滑块像素颜色、按钮语义、`手动勿扰` 可读名称、确认状态文字（`关`/`开` 与 `Off`/`On`）及其唯一性（无 Shell 另绘标签）。同一用例的另一路径经 `xdotool` 发送真实 `Tab` 聚焦 `focus:action:dnd-manual` 与真实 `Space` 激活并等待回读：键盘回读断言确认状态值与文字、角色、可读名称、可访问 `checked`、`luwe-on`、无重复状态标签与轨道/滑块 bounds，不重复静态矩阵的像素颜色或 ≥48×48 布局盒断言；覆盖中文「关 → 开 → 关」、英文 `Off → On`、计划生效手动关闭时有效勿扰保持开启且手动开关显示「关」，以及回读重建后焦点仍留在同一开关。另验证动效 160/120 ms 时序、在途普通刷新连续、减少动态切帧与撤销即时生效。
- `crates/luwe-shell/tests/visual_26h2.rs`：选择器级样式断言、640×480 浅/深快捷设置固定设计值目标区域像素断言、严格出处门禁（事件 PR head/合成 merge/检出/二进制各自原值与关系）、manifest/摘要闭合与脚本用例（不可核验工作树、pull_request/push 归类、56 张 full 矩阵计数）、独立直渲探针；临时改错角色/主题时的同一断言反例失败与恢复后通过记录见 TSI-5405 / PR #3 证据栏（临时改动未提交）。
- `crates/luwe-shell/tests/ui_acceptance.rs`：纯 helper 单测覆盖 12 组 `panel_rect` 与 12 组预览条带；GTK 脚本交互用例对启动器搜索命中与桌面菜单目标区域做固定像素断言，并在 baseline 与另一交互上输出同一断言的反例失败原因。

结果见 TSI-5405 交付评论与代码 PR 证据栏。
