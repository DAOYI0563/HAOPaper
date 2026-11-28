---
name: HAOPaper · 总谱工作台
description: 墨色指挥台框住冷色谱纸：发丝线接缝、方刻表面、等宽度量，阴影只属于浮层。
colors:
  # 亮色总谱（:root）为机器可读基准；夜间黑色总谱（[data-theme="dark"]）对应值见 Colors 一节表格。
  canvas: "#eef1f1"
  surface: "#fbfcfc"
  subtle: "#e9edee"
  sidebar: "#f9fafb"
  shell: "#fbfcfc"
  shell-line: "#d3dbdd"
  shell-text: "#131c24"
  shell-muted: "#5c6d77"
  shell-hover: "#e9edee"
  # 浅色壳直接用纸面 primary/red；夜间墨壳在 [data-theme="dark"] 换亮（live #5fd0b8 / cue #ff9aa6）
  live-on-shell: "#0f7f74"
  cue-on-shell: "#b1303f"
  text: "#131c24"
  muted: "#4e5f6a"
  faint: "#5c6d77"
  line: "#d3dbdd"
  rule-strong: "#a9b7bd"
  control-line: "#8494a0"
  primary: "#0f7f74"
  primary-hover: "#0a5d55"
  on-primary: "#ffffff"
  tint: "#dcebe8"
  tint-text: "#0a5d55"
  accent: "#0f7f74"
  red: "#b1303f"
  red-hover: "#8f2432"
  red-bg: "#fbeceb"
  amber: "#8a5f10"
  amber-bg: "#f6efdd"
  plot-muted: "#7d8fa0"
  fill: "#16202a"
  fill-hover: "#28394a"
  fill-text: "#f2f6f7"
  # 遮罩为裸值（非 custom property），登记于此供工具解析：dialog ::backdrop 与 .nav-scrim。
  scrim: "rgb(8 20 25 / .5)"
  scrim-drawer: "rgb(8 20 25 / .46)"
typography:
  # 页标题档 = 谱台题头里的 h1（.page-heading h1 覆盖 base 层 h1 的 25px/-.015em）
  display:
    fontFamily: '"Microsoft YaHei UI","Microsoft YaHei","Segoe UI Variable","Segoe UI",system-ui,sans-serif'
    fontSize: "22px"
    fontWeight: 700
    lineHeight: 1.3
    letterSpacing: "-0.012em"
  body:
    fontFamily: '"Microsoft YaHei UI","Microsoft YaHei","Segoe UI Variable","Segoe UI",system-ui,sans-serif'
    fontSize: "14px"
    fontWeight: 400
    lineHeight: 1.65
  mono:
    fontFamily: '"Cascadia Mono","Cascadia Code","SFMono-Regular",Consolas,monospace'
    fontSize: "0.94em"
  # 字号梯（10–25px）：两份样式表实际用到的每一档及其角色；新文字取档，不另造字号。
  ramp-10:
    fontSize: "10px"
    role: "mono 小章与组题：.stage-no、.nav-label、.sidebar-bottom::before、.avatar 字母"
  ramp-10-5:
    fontSize: "10.5px"
    role: "mono 状态线与元数据基准：.footer、.preview-pill、.chat-context、.chat-title p、.nav-count、.record-meta、.pagination、.compose-toolbar、.chart text、.stage-card .small、≤700 的 .heading-cue"
  ramp-11:
    fontSize: "11px"
    role: "UI 字体微标签与表头：.tag、.panel-kicker、th、.stat small/span、.chart-legend、.note-row、.paper-sub、.file-row small、.speaker、.inline-evidence、.chat-hint、.suggestions button、.dialog-note、.small、.welcome-steps；≤1250/≤1060 的 .stage；mono 的 .heading-cue（题头提示行）"
  ramp-11-5:
    fontSize: "11.5px"
    role: "密级次级文字：.stage、.activity-copy p、.text-link、.empty-note；≤700 的 .tabs button"
  ramp-12:
    fontSize: "12px"
    role: "控件内小字与代码行：.crumb、.search-button、.workspace-initial、.tabs button、.file-row code、.idea-content p、.command-result、.toast、pre、.record-row p、.empty-state p、.stage-card、.subtitle（题头副题，--faint）"
  ramp-12-5:
    fontSize: "12.5px"
    role: "按钮与列表题行：.button、table、.activity-copy strong、.compose-box textarea、.alert、summary、.workspace-switch strong、.question p"
  ramp-13:
    fontSize: "13px"
    role: "交互与浮层次级正文：.nav-item、.message p、.check-list、.field 输入、.dialog-content p/blockquote、h4、.idea-number、.check-field"
  ramp-13-5:
    fontSize: "13.5px"
    role: "小节标题：h3、.chat-title h2"
  ramp-14:
    fontSize: "14px"
    role: "正文基准：body、.document-content"
  ramp-14-5:
    fontSize: "14.5px"
    role: "文档散文：.prose p、.welcome>p"
  ramp-15:
    fontSize: "15px"
    role: "面板标题 h2；≤700 的 .brand 与 .chart text"
  ramp-16:
    fontSize: "16px"
    role: "品牌 .brand"
  ramp-17:
    fontSize: "17px"
    role: "研究问题标题 .question h2"
  ramp-19:
    fontSize: "19px"
    role: "公式版 .formula（唯一衬线档）"
  ramp-21:
    fontSize: "21px"
    role: "窄屏数字档：≤700 的 .stat strong；≤500 的 .chart text"
  ramp-22:
    fontSize: "22px"
    role: "窄屏页标题：≤700 的 h1 / .page-heading h1"
  ramp-24:
    fontSize: "24px"
    role: "统计数字 .stat strong（桌面）、.welcome h2"
  ramp-25:
    fontSize: "25px"
    role: "页标题 h1"
rounded:
  surface: "0px"
  micro: "2px"
  control: "3px"
  float: "4px"
spacing:
  top-bar: "56px"
  foot-strip: "28px"
  table-row: "40px"
  list-row: "44px"
  staff-card: "52px"
  record-row: "58px"
components:
  button-primary:
    backgroundColor: "{colors.fill}"
    textColor: "{colors.fill-text}"
    rounded: "{rounded.control}"
    padding: "8px 13px"
  button-primary-hover:
    backgroundColor: "{colors.fill-hover}"
  button-quiet:
    textColor: "{colors.muted}"
    padding: "8px 8px"
  button-danger:
    textColor: "{colors.red}"
    padding: "8px 9px"
  button-danger-hover:
    backgroundColor: "{colors.red-bg}"
    textColor: "{colors.red-hover}"
  tag:
    backgroundColor: "{colors.subtle}"
    textColor: "{colors.muted}"
    rounded: "{rounded.micro}"
  tag-live:
    backgroundColor: "{colors.tint}"
    textColor: "{colors.tint-text}"
  tab-selected:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.tint-text}"
    padding: "8px 12px"
  panel:
    backgroundColor: "{colors.surface}"
    rounded: "{rounded.surface}"
  field-input:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.text}"
    rounded: "{rounded.control}"
    padding: "9px 11px"
  dialog:
    backgroundColor: "{colors.surface}"
    rounded: "{rounded.float}"
    width: "540px"
  toast:
    backgroundColor: "{colors.shell}"
    textColor: "{colors.shell-text}"
    rounded: "{rounded.float}"
    padding: "10px 16px"
---

# Design System: HAOPaper · 总谱工作台

## Overview

**创意北极星：「总谱工作台」（the Conductor's Score Desk）**

整套界面是一张指挥手中的总谱（`reference.css` 头部注释即此定义）：墨色的指挥台外壳（`--shell`：顶栏 `.topbar`、声部表 `.sidebar`、对话标题块 `.chat-head`、页脚 `.footer`）框住一块冷的谱纸（`--canvas`/`--surface`），所有表面只以 1px 发丝线相接，状态靠位置与克制的提示色读取，一切度量用等宽字体。`radius` 与 `shadow` 只保留给浮层——纸面上的东西不浮起、不倒角、不投影。

这套系统服务于 OPERATE 模式：单人研究者一整天开着同一个窗口，第一判断永远是「现在跑到哪了、要不要我介入」。因此墨壳是承诺而非装饰——它把导航、运行状态和页脚压到最低亮度，让谱纸中央的运行信息（现行小节、提示行、任务表）用位置与三支分级的提示色说话。亮色是「亮色总谱」（`:root`），暗色是「夜间黑色总谱」（`[data-theme="dark"]`，骨白墨线落在近黑上，从不用霓虹配纯黑）。

**Key Characteristics：**

- 墨框纸心：`--shell` 系承载外壳，`--canvas`/`--surface` 承载内容纸面，两界只用 `--shell-line` 相接。
- 发丝线接缝：界面里没有第二条线的粗细——所有接缝是 `1px solid var(--line)` 或 `var(--shell-line)`。
- 等宽度量：数字、编号、时间戳、计数器一律 `--mono` 加 `tabular-nums`。
- 三级提示色各有分工：teal 只标「现行/运行中」，赭色（`--amber`）只标「等你回头看」的提示，朱红（`--red`）只标「现在就要你管」与破坏性动作——主按钮反而是墨。
- 走完即灰：已走完的小节、谱表格与图标章都是灰的（`--muted`/`--rule-strong`/`--subtle`），teal 从不追认历史。
- 方刻表面：面板、表格、记录行圆角为 0；控件 3px、记号 2px；只有浮层有形状豁免（`--float-radius:4px`）。
- 一层高度：阴影只有一个 token `--shadow`，只给浮层（dialog、toast、窄屏抽屉）；世界只靠阴影浮动，没有 backdrop-filter。
- 无障碍基线保持：skip-link、`aria-current`、`aria-modal`、`:focus-visible` 轮廓、`prefers-reduced-motion` 降级。

## Colors

两套主题共享同一组角色 token，各自取一份值；下表逐字抄自 `apps/ui/reference.css` 的 `:root` 与 `[data-theme="dark"]`（YAML frontmatter 登记的是亮色集）。个别 token（`--sidebar`）当前运行时样式层未引用，属于预留位，表中如实标注（`界面预览.html` 仍用它做侧栏地面）。

### 纸面 · score paper

| Token | 亮色总谱 | 夜间黑色总谱 | 用途 |
| --- | --- | --- | --- |
| `--canvas` | `#eef1f1` | `#0e1418` | 工作区底：`.workspace-main`、`.stage-no`、`.activity-icon`、走完的 `.stage-card.done` |
| `--surface` | `#fbfcfc` | `#151d22` | 纸面表层：`.panel`、输入框、`.chat`、`.stage-strip`、表格选中 tab |
| `--subtle` | `#e9edee` | `#1c262c` | 次级地面：`.panel-top`、表头 `th`、行 hover、`.chat-compose`、默认 `.tag`、`.avatar` |
| `--sidebar` | `#f9fafb` | `#101a1f` | 预留（运行时声部表地面实际用 `--shell`；`界面预览.html` 引用） |

### 壳 · shell（亮色总谱为浅壳，夜间总谱为墨壳）

| Token | 亮色总谱 | 夜间黑色总谱 | 用途 |
| --- | --- | --- | --- |
| `--shell` | `#fbfcfc` | `#0a1013` | 顶栏、声部表、对话标题块、页脚的地面 |
| `--shell-line` | `#d3dbdd` | `#26333b` | 壳面上的发丝线与描边（`.icon-button`、`.search-button`、`.sidebar` 右边框、`.nav-item` hover 提示条） |
| `--shell-text` | `#131c24` | `#e7eef0` | 壳面上的正文、当前项文字与壳面上的焦点环色 |
| `--shell-muted` | `#5c6d77` | `#9db0ba` | 壳面上的次级文字（面包屑、导航默认态、页脚） |
| `--shell-hover` | `#e9edee` | `#18242b` | 壳面上的 hover 与当前页底色 |

### 文字与发丝线

| Token | 亮色总谱 | 夜间黑色总谱 | 用途 |
| --- | --- | --- | --- |
| `--text` | `#131c24` | `#e7eef0` | 纸面正文 |
| `--muted` | `#4e5f6a` | `#a9bcc4` | 次级文字：`.heading-cue`、说明段、表头 `th`、`.compose-toolbar`、默认 `.tag`/`.avatar`/`.activity-icon`、走完的谱面记号 |
| `--faint` | `#5c6d77` | `#8ba0aa` | 弱标签：`.eyebrow`、占位符、mono 注脚（`.activity-rev`、`.record-meta`、`.pagination`）、`.stage-card.done .small`。亮值曾由 `#5f707a` 加深——旧值在 `--subtle` 上只有 4.36:1，表头与字数行不达 AA，遂整体加深并把 `th`/`.compose-toolbar` 改用 `--muted` |
| `--line` | `#d3dbdd` | `#28353d` | 一切常规发丝线：面板边框、行分隔、`.tag` 描边、`.heading-cue::after`、粘住题头的底缘线 |
| `--rule-strong` | `#a9b7bd` | `#3f5058` | 重发丝线：hover 边框、滚动条滑块、`.empty-note` 虚线框、走完成的 `.stage-connector.done` |
| `--control-line` | `#8494a0` | `#5c7079` | 控件描边：`.button` 默认边框、`.field` 输入框、`.compose-box` |

### 现行 · teal（只有正在运行的事物是 teal）

| Token | 亮色总谱 | 夜间黑色总谱 | 用途 |
| --- | --- | --- | --- |
| `--primary` | `#0f7f74` | `#5fd0b8` | 现行小节 2px 拍线、导航现行提示条、拍点 `.dot.active`、焦点环、选中 tab 顶线、`blockquote` 1px 引导线、`progress` 的 `accent-color` |
| `--primary-hover` | `#0a5d55` | `#8ee0cd` | 链接与浅面上的 teal 文字、`.inline-evidence` 图标（暗色主题下链接回退用 `--primary`） |
| `--on-primary` | `#ffffff` | `#0b2b27` | teal 地面之上的字色（`.stage.now .stage-no`） |
| `--tint` | `#dcebe8` | `#123330` | teal 的纸面底纹：现行小节/谱表格、`.tag.live`、`blockquote`、图表波动带（2026-11-10 由 `#e2efed` 加深一档——现行色块与白卡面的区分从 3% 提到 6%，扫读时一眼可辨） |
| `--tint-text` | `#0a5d55` | `#93e2ce` | 底纹之上的字色；选中 tab 与 `.stage.now` 的字 |
| `--accent` | `#0f7f74` | `#5fd0b8` | 与 `--primary` 同值的内联钩子：运行时 SVG 图表（`experiments.rs`）以 `stroke="var(--accent, #2563eb)"` 描线，这个 token 就是把运行时图表拉回总谱世界的线 |

**「现行」规则。** teal 不做品牌色、不做 hover 反馈、不做装饰——它只标记正在运行/现行的那一个东西；已走完的小节与谱表格是灰的。一块屏上出现第三处 teal，说明有人在用提示色撒谎。

### 朱批与赭色 · crimson & ochre

| Token | 亮色总谱 | 夜间黑色总谱 | 用途 |
| --- | --- | --- | --- |
| `--red` | `#b1303f` | `#ff9aa6` | 朱批字色：`.tag.red`、`.alert.error`、`.button.danger`、`.form-error`、`.stage-card.cue` 的拍线 |
| `--red-hover` | `#8f2432` | `#ffbcc4` | `.button.danger:hover` 的字色 |
| `--red-bg` | `#fbeceb` | `#3a2027` | 朱批底纹：`.tag.red`、`.alert.error`、danger hover |
| `--amber` | `#8a5f10` | `#e3b56a` | 赭色提示：`.tag.amber`、基础 `.alert`（等回看的待办）及其图标 |
| `--amber-bg` | `#f6efdd` | `#33291a` | 赭色底纹：`.tag.amber`、基础 `.alert` |

**「朱批/赭批」规则。** 提示语义分色：赭色 `.alert` =「等你回头看」（待办、恢复核对），朱色 `.alert.error` =「现在就要你管」（错误、失败）；红同时包办破坏性动作，但破坏性按钮是 outline-only 的朱批（见 Components），从不画成一块实心红。

### 其他谱面记号

| Token | 亮色总谱 | 夜间黑色总谱 | 用途 |
| --- | --- | --- | --- |
| `--plot-muted` | `#7d8fa0` | `#8b9cae` | 图表对照线 `.curve-b` 与灰色图例 `.line-key.gray` |

### 填空 · fills（主控件是墨，不是提示色）

| Token | 亮色总谱 | 夜间黑色总谱 | 用途 |
| --- | --- | --- | --- |
| `--fill` | `#16202a` | `#dfe8ea` | `.button.primary` 与发送键的地面；行 hover 时行首 2px 铅笔印（`inset 2px 0 0`）——主控件用墨（暗色主题反转为亮墨） |
| `--fill-hover` | `#28394a` | `#f0f6f7` | 主控件 hover 地面 |
| `--fill-text` | `#f2f6f7` | `#0d171c` | 主控件字色 |

**「填空」规则。** 主按钮像谱纸上落墨填空的格子：地面是墨色（`--fill`），不是 teal。teal 留给状态，墨留给动作。

### 阴影、遮罩与形状基元

| Token | 亮色总谱 | 夜间黑色总谱 | 用途 |
| --- | --- | --- | --- |
| `--shadow` | `0 18px 44px rgb(10 22 30 / .18),0 2px 6px rgb(10 22 30 / .10)` | `0 18px 44px rgb(0 0 0 / .42),0 2px 6px rgb(0 0 0 / .28)` | 系统唯一阴影 |
| （遮罩） | `rgb(8 20 25 / .5)` | 同值 | `dialog::backdrop` 与 `.modal-backdrop`（frontmatter 登记为 `scrim`，非 custom property） |
| （遮罩） | `rgb(8 20 25 / .46)` | 同值 | 窄屏抽屉遮罩 `.nav-scrim`（frontmatter 登记为 `scrim-drawer`） |
| `--radius` | `0px` | `0px`（不随主题变） | 面板/表格/记录行的圆角 |
| `--control-radius` | `3px` | `3px`（不随主题变） | 按钮与表单控件的圆角 |
| `--micro-radius` | `2px` | `2px`（不随主题变） | 记号级微圆角（`.activity-icon`、`.avatar`；`.tag`/`.mark` 等仍写字面 2px） |
| `--float-radius` | `4px` | `4px`（不随主题变） | 浮层专属圆角：`dialog`、`.app-dialog`、`.toast` 共用 |

### 字体栈（两主题共用）

| Token | 值 | 说明 |
| --- | --- | --- |
| `--font` | `"Microsoft YaHei UI","Microsoft YaHei","Segoe UI Variable","Segoe UI",system-ui,sans-serif` | 系统中文 UI 栈；**无 webfont，离线前提是硬约束** |
| `--mono` | `"Cascadia Mono","Cascadia Code","SFMono-Regular",Consolas,monospace` | 一切度量与记号的字体 |

## Typography

**Display/正文：** `--font`（中文优先的系统 UI 栈）；**Label/度量：** `--mono`；**公式：** 唯一衬线豁免是 `.formula` 的 `Georgia,"Times New Roman",serif`（`19px/1.8`，居中，画布底 + 发丝线框）。

**Character：** 中文 UI 黑体负责阅读，等宽负责数字——两套声音在 14px/1.65 的正文之上严格分工：凡数字、编号、时间戳、计数器必为 mono 且 `font-variant-numeric:tabular-nums`。

**字号梯（见 frontmatter `type:`）。** 两份样式表实际用到 18 档：10–15px 以半像素为步（10/10.5/11/11.5/12/12.5/13/13.5/14/14.5/15），16px 以上是整档（16/17/19/21/22/24/25）。一个整天开在同一个窗口里的工作台，密度不能靠堆字号解决，只能靠声部分层：微档 10–10.5（mono 记号与元数据）、注记档 11–12.5（标签、表头、按钮、列表题行）、正文档 13–14.5（阅读与文案），再加 display 25/22 与数字 24/21 两个独立档位，以及 17（研究问题标题）、19（公式版）两处例外。新文字必须取档，不另造字号。

### Hierarchy

- **Display**：全应用只有一个 `h1`——就在 `.page-heading` 的 `.heading-title` 里，被 `.page-heading h1` 钉在 **22px**（700、字距 -.012em）。base 层的 `h1{font-size:25px;line-height:1.3;letter-spacing:-.015em}`（`reference.css`）保留作未进题头时的兜底，25px 这一档目前只此一处声明、无运行时使用者。
- **标题**（`h2` 650、15px；`.question h2` 17px、字距 -.01em；`.welcome h2` 24px）：面板与问题的标题。`h3` 620、13.5px；`h4` 620、13px（只服务于 `.dialog-content`，上缘 18px）。
- **正文**（body 400、14px、行高 1.65）；`.prose p` 14.5px/1.95（≤72ch）、`.question p` 12.5px/1.85（≤66ch）、`.message p` 13px/1.9（≤72ch）、`.subtitle` 12px、`--faint`、≤48ch 单行省略，前置一枚 1×10px 的 `--rule-strong` 竖分隔线（`.subtitle::before`）挂在标题基线上。长文测地控制在 56–74ch，支撑中文长段阅读。
- **Label**（UI 字体 11–11.5px）：`.panel-kicker`、`.tag`、`.chart-legend`、`.note-row`——标签用正常字声，mono 只留给度量。
- **记号**（`--mono` 10–10.5px，字距 .06–.16em）：`.eyebrow`、`.nav-label`、`.sidebar-bottom::before`、`.preview-pill`、`.heading-cue`、`.footer`、`.pagination`、`.record-meta`、`.nav-count`。
- **数字**（`.stat strong` 为 mono 600、24px、字距 -.02em、行高 1.5；≤700 降 21px；进了 ≥1400 边注列的台账形态也降 21px 并右靠）：统计数字是系统中最大的字。

**「度量用等宽」规则。** 数字出现的地方就是 mono + tabular-nums 的地方：表格、输入框、`.stat strong`、`.nav-count`、`.heading-cue`、`.mono`（base 层统一声明）。

## Layout

`.app` 是三行网格：`56px`（`.topbar`）/ `minmax(0,1fr)`（`.shell`）/ `28px`（`.footer`），`height:100dvh`、`min-height:640px`。`.shell` 分两列：`212px` 声部表 + `.main-layout`；`.main-layout` 再分两列：工作区 + 对话栏（`clamp(292px,20vw,360px)`——对话栏是唯一的宽度自治者，1440 收到 292、1920 放到 360）。

**页面身份挂在根上。** `document.documentElement` 同时带 `data-theme` 与 `data-page`（`app.rs` 里与主题同一个 Effect 写入，取值即 `PAGES` 的 11 个 id）。所有分栏与页面级排布都靠 `[data-page="..."]` 定位，不需要给每页加类名。

`.workspace-main` 是滚动的那根纸栏：横向内边距由自定义属性 `--pad` 统一管（基准 `30px`，≥1600 放 `40px`、≤1250 收 `20px`、≤700 收 `14px`），顶部内边距为 0——因为题头粘在它顶上；`scroll-padding-top:82px` 让锚点跳转不被题头盖住；`scrollbar-gutter:stable`。

**谱台题头常驻。** `.page-heading` 是 `position:sticky;top:0;z-index:6` 的两行网格：第一行 `.heading-cue`（跨两列的 mono 提示行，尾部拉一条发丝线），第二行左边 `.heading-title`（`h1` + `.subtitle` 同行基线对齐）、右边运行控件 `.button-row`；地面 `--canvas`、底缘一条 `--line` 发丝线，靠 `margin:0 calc(var(--pad)*-1)` 出血到整栏宽。滚多远都答得出「跑到哪了、要不要我管」。

`.view` 是网格不是纵列：`display:grid;grid-template-columns:minmax(0,1fr);gap:16px;align-content:start;align-items:start`。**默认整幅纸单列**——清单、表格与设置页要的是行宽。≥1400px 才开第二条声部：`.workspace-main>.view{grid-template-columns:minmax(0,1fr) clamp(300px,24%,336px)}`，左列是工作本身（工作列），右列只放边注（边注列）。通栏成员固定那五类：嵌套的 `.view`、`.tabs`、任何 `:has(table)`、`.stage-strip`、`.alert`。逐页摆位见「响应式契约」的 ≥1400 行与 `reference.css` 里的中文注释；`idea/theory/simulation/reports/settings` 五页显式保持单列。

### 响应式契约（断点抄自三个样式文件）

| 断点 | 重排内容 |
| --- | --- |
| ≥1600px | `--pad` 放到 `40px`、工作区底边距 44px，`.chat-body` padding 22px（对话栏宽度由 `clamp(292px,20vw,360px)` 自己长到 360px，不再有单独断点值） |
| ≥1400px | **开边注列**：`.workspace-main>.view` 变 `minmax(0,1fr) + clamp(300px,24%,336px)`，其余成员默认落工作列；总览（谱线第 1 行、下一步行动 ‖ 当前研究问题 第 2 行、二十格谱表通栏第 3 行且转 5 列，`.stats` 在边注里改成纵向台账）、文献与证据（修复队列进边注）、分支与策略（首块工作台/评测通栏，次两块并排，待决策退右列）、备份（预检通栏，备份任务进边注）、项目管理（工具条通栏，项目卡自动铺两列）；`选题与辩论 / 理论工作台 / 仿真中心 / 成果资料 / 模型与服务` 显式保持单列 |
| ≤1250px | 声部表 `212px→190px`，`--pad` 收到 20px、底边距 30px，`.stage` 与 `.stage-no` 收紧，搜索按钮只留图标；**题头收口**——运行控件从标题右侧挪到第 3 行整宽（`.page-heading{grid-template-columns:minmax(0,1fr)}` + `.button-row{grid-column:1;grid-row:3}`） |
| ≤1200px（overrides） | `.provider-row` 转纵向，`.stage-board` 4 列→2 列 |
| ≤1060px | `.main-layout` 单列：对话栏落到工作区下方（`min-height:540px`、`max-height:720px`），`.app` 高度转 auto，`.workspace-main{overflow:visible}`（粘附对象随之变成页面本身）；纸面因此变宽，**题头解除收口**——运行控件回到标题右侧第 2 行 |
| ≤900px（overrides / reader） | `.evidence-columns` 双栏证据对照→单栏（`.app-dialog` 的 `:has(.evidence-columns)` 宽 `min(1120px,100%)` 也随之失去意义）；`reader.css` 的 PDF 阅读器同步收口——`.hp-reader-body` 双栏→单栏，`.hp-sidebar` 去掉左缘描边改顶部发丝线并限高 `220px` |
| ≤700px | 顶栏收口（隐藏 `.crumb`/`.preview-pill`/搜索按钮，显示 `.mobile-menu`）；声部表变抽屉：`.nav-open .sidebar` 固定 `inset:56px auto 0 0`、宽 `min(280px,86vw)`，配 `.nav-scrim` 遮罩（`inset:56px 0 0`、`rgb(8 20 25/.46)`、无模糊——世界只靠阴影浮动）；`.stage-strip` 换行、小节变 `flex:1 0 46%` 的两列谱格（`.stage-connector` 隐藏，谱线改由格边的发丝线 `border-right`/`border-bottom` 保留）；`.stats`、`.form-grid`、`.stage-board`、`.welcome-steps` 转单列；`th,td` 行高 40px→44px；`.footer-detail` 隐藏；`--pad` 收到 14px，**题头再次收口**（控件落第 3 行、`gap:12px`、`.heading-cue` 降 10.5px） |
| ≤500px | `.chart text` 提到 21px（≤700 为 15px），保证窄屏图表仍可读 |

## Elevation & Depth

纸面是平的，而且是方的：纸面上的深度感全部来自地面明度分级（`--canvas` → `--surface` → `--subtle`）与发丝线，不来自阴影。阴影在整个系统只声明一次——`--shadow` 这一个 token——且只发给浮层：原生 `dialog` 与 `.app-dialog`、`.toast`、以及 ≤700px 的 `.nav-open .sidebar` 抽屉。遮罩层同样只有一个配方族：`rgb(8 20 25/.5)`（`dialog::backdrop` 与 `.modal-backdrop`；抽屉遮罩略浅，为 `.46`），且全系统没有任何 `backdrop-filter`——浮层不磨砂，只投影。

**「浮层」规则。** 纸面不浮起。看到 `var(--shadow)` 的地方，必然是可以关掉、划走、离开当前谱面的东西。

## Shapes

形式语言是「方刻」，圆角梯是 **0 / 2 / 3 / 4**：纸面元件直角（`--radius:0px`——`.panel`、表格、`.file-row`、`.record-row`、`.nav-item`、`.tabs button`、`.alert`、`.stage-card`）；控件近直角（`--control-radius:3px`——base 层给 `button,input,textarea,select` 统一上圆角）；`--micro-radius:2px` 是记号级微圆角，只给小方章（`.tag`、`.avatar`、`.activity-icon`、`.mark`、`.workspace-initial`、`kbd`、`.workspace-switch`、`.compose-toolbar button`）；`--float-radius:4px` 是浮层专属——`dialog`、`.app-dialog`、`.toast` 共用同一档，没有第三块豁免。

接缝只有发丝线一种：常规面用 `1px solid var(--line)`，墨面用 `--shell-line`，控件描边用 `--control-line`（hover 升 `--rule-strong`）；2px 是「拍线」专用宽度——tab 顶线、`.nav-item` 提示条、现行/朱批拍线（`inset 0 2px 0`）；`blockquote` 引导线是 1px。图标统一 `svg.icon` 17px、`stroke-width:1.7`、圆头圆角，随 `currentColor`。`.stage-no`（21px）、`.activity-icon`（28px）、`.avatar`（20px）、`.mark`（28px）都是小方章。

## Components

### 按钮 `.button`（min-height 36px、radius 3px、12.5px 半粗字）

- **默认**：`--surface` 地面 + `--control-line` 描边；**hover**（`:not(:disabled)` 守卫，下同）`--subtle` 地面 + `--rule-strong` 描边；**pressed** 全局 `button:active:not(:disabled)` 下沉 1px；**disabled**（overrides）`opacity:.5` + `not-allowed` + 描边降到 `--line`；**focus** 2px `--primary` 轮廓、偏移 2px。
- **`.button.primary`**：墨色填空——`--fill` 地面 / `--fill-text` 字色 / `--fill` 描边，hover 到 `--fill-hover`。主控件是墨，不是提示色。
- **`.button.quiet`**：无边透明、`--muted` 字色，hover 才落 `--subtle` 底、字升 `--text`。次级动作默认隐形。
- **`.button.danger`**：outline-only 朱批——透明底 + 透明描边、`--red` 字色；hover 才现出 `--red` 边框、`--red-bg` 底纹，字升到 `--red-hover`。从不画实心红块。

### 标签 `.tag`（2px 圆角小章，描边一律 `--line`）

标签是记号不是状态灯：默认中性（`--subtle` 底、`--muted` 字、发丝描边）；`.tag.live` 才是现行章（`--tint` 上 `--tint-text`）；`.tag.amber` 标等待（赭）、`.tag.red` 标失败/回滚（朱）、`.tag.neutral` 显式中性。

### 选项卡 `.tabs`（下划线式，非药丸）

一行贴底发丝线（`margin-bottom:-1px` 接住）；未选透明、`--muted` 字色、radius 0，hover 落 `--subtle`；选中 `[aria-pressed="true"]` 变 `--surface` 底 + `--line` 框 + **顶部 2px `--primary` 横线** + `--tint-text` 字——像谱表上被抬起的那小节。

### 面板 `.panel`

`--surface` 地面、1px `--line` 框、radius 0、`overflow:hidden`；`.panel-top` 落 `--subtle` 地面、底缘发丝线；`.panel-body` 内边距 18px；`.panel-kicker` 是 11px UI 字体的 `--muted` 引导标签（600 字重、字距 .02em——mono 眉题是禁用习惯）。`.question` 变体左侧一列发丝线、标题 17px、正文 ≤66ch。

### 表单 `.field` / `.form-grid` / `.check-field`

`.field` 是 label（12px/560）+ 控件的纵排；输入控件 `--surface` 底、`--control-line` 描边（hover `--rule-strong`）、radius 3px、内边距 9px 11px，focus 走全局 2px 轮廓；`.form-grid` 双列（≤700 单列）；`.check-field` 复选行用 `accent-color:var(--primary)`；错误文案 `.form-error` 为 `--red`。`.compose-box` 是特例：`focus-within` 时 teal 描边 + `0 0 0 1px` 外圈。`progress` 是 6px 细轨 + teal `accent-color`。

### 表格（`table` + `.table-wrap`）

12.5px、`th` 落 `--subtle`（11px、`--muted`、字距 .06em）；`th,td` 行高 40px（≤700 44px）、`padding:0 16px`、底缘发丝线，**表头下缘换 `--rule-strong` 重发丝线**——台账第一行的刻线感；行 hover 整行落 `--subtle`，且**行首落一枚 2px 墨色铅笔印**（`tbody tr:hover td:first-child` 的 `box-shadow:inset 2px 0 0 var(--fill)`）——悬停不靠对比度说话；`.paper-title`/`.paper-sub` 提供「标题 + mono 副行」的单元格节奏；`.text-link` 是链接式文字按钮（`--primary-hover`，暗色回退 `--primary`）。横向溢出交给 `.table-wrap` 滚动。

### 记录清单 `.record-row` / `.provider-row`

每条记录一行（`min-height:58px`）、行间发丝线、hover 落 `--subtle` 并行首现铅笔印（与表格同一记号）、radius 0、`:not(:disabled)` 守卫；`.record-meta` 用 mono 10.5px `--faint` 排元数据；`.provider-row`（配置行，`min-height:52px`）骑在同一套行规上，保证设置页与数据页扫读节奏一致。

### 活动行 `.activity-row`

`min-height:44px`、行间发丝线；`.activity-icon` 是 28px 中性方章（`--canvas` 底、`--muted` 图标——图标章不发光）；`.activity-copy` 左对齐标题+说明；`.activity-rev` 修订号 mono 靠右。`.file-row`（文件/分支行，`min-height:44px`、hover `--subtle` + 行首铅笔印、mono `<small>` 副行）共用同一行规。

### 统计 `.stats` / `.stat`

三列等分、顶部一条发丝线、列间 `--line` 竖线；`.stat strong` 为 mono 24px/600 等宽数字（tabular figures），`<small>` 标签用 UI 字体、`<span>` 单位用 `--faint`。≤700 转单列、行间改横线。

### 图表 `.chart`（SVG，样式定义在 `reference.css`，`界面预览.html` 有同源示例）

图内文字 mono 10.5px `--faint`；`.grid-line` 是 1px `--line` 网格；`.curve-a` 现行方法为 2px teal 实线，`.curve-b` 对照方法为 1.5px `--plot-muted` 虚线（dash 5 4）；`.band` 用 `--tint` 画波动带；`.chart-legend` 里 `.line-key`（teal 实线段）与 `.line-key.gray`（灰虚线段）作图例；`.note-row` 在 `--subtle` 地面上落一条脚注。运行时 Leptos 图表（`experiments.rs`）不走这些 class，而是内联 `var(--accent, #2563eb)`——`--accent` token 保证它与主题同色。

### 对话面板 `.chat`（右侧常驻）

`--surface` 地面、左缘一条发丝线；`.chat-head` 是墨色标题块（`--shell` 底、`--shell-text` 字、`--shell` 底线）；`.chat-context` 是 mono 10.5px 的描边上下文胶囊；`.message` 测地 ≤72ch，`.avatar` 20px 中性方章（`--subtle` 底、`--muted` mono 字母），用户消息 `.message.from-user p` 加发丝线框落 `--subtle`；`.chat-compose` 在 `--subtle` 地面上，`.suggestions` 小片、`.compose-box` 见表单节、`.compose-toolbar` mono 排字数（`--muted`）、发送键是 28px 的墨色方钮。

### 谱台题头 `.page-heading`（常驻，滚动时不离开）

`position:sticky;top:0;z-index:6` 的两行网格：第 1 行 `.heading-cue` 跨两列——mono 11px `--muted` 说一句「跑到哪、桌上有几枚待办」，尾部 `.heading-cue::after` 拉一条 1px 发丝线补满整行；第 2 行左边 `.heading-title`（`h1` 22px + `.subtitle` 12px `--faint`，中间一枚 1×10px 的 `--rule-strong` 竖分隔线，基线对齐），右边 `.button-row`（运行控件，钉在 `grid-column:2;grid-row:2`）。地面 `--canvas`、底缘 `--line` 发丝线，用 `margin:0 calc(var(--pad)*-1)` 出血到整栏宽，`padding:14px var(--pad) 11px`。它与页脚走带、总览谱表一起构成三层常驻读数——纸面滚动多少都不丢位置。

### 页脚 desk strip `.footer`

28px 高的桌沿（亮色总谱浅壳、夜间总谱墨壳）：mono 10.5px 排运行状态，`.dot` 为空闲灰点、`.dot.active` 为 `--live-on-shell` 拍点，`.footer-detail`（项目并发计数）≤700 隐藏；右端是 `HAOPaper / 0.1` 版本戳。

**页脚走带 `.footer-staff`** —— 六枚 `.staff-tick`（`flex:0 1 216px`，每枚 3px 高，格间 3px 缝），由 `FooterStaff` 组件按 `STAFF_STAGES` 六小节渲染：`done` = `color-mix(--shell-muted 58%,transparent)` 的灰洗、`now` = `--live-on-shell`、`cue`（有 AwaitingReview/Blocked/Failed 时）= `--cue-on-shell`。整块 `aria-hidden="true"`——它是进度形状的余光提示，文字版位置在左端的运行状态里已经说过。六小节的定义只有一份（`STAFF_STAGES`），总览谱条与这条走带共用，两处不会再各自数拍子。

### 对话框与 toast（系统中唯一的 elevation）

- **原生 `dialog`**：540px 宽、`--float-radius`（4px）圆角、`--shadow`、`::backdrop` `rgb(8 20 25/.5)`；`.dialog-header` 底缘发丝线。`.dialog-content` 自带排字修复：`> * + *` 上缘 12px（标题后收为 7px）、`h4` 13px/620、`p` 13px/1.9、`blockquote` 1px teal 引导线 + `--tint` 底纹、`pre` mono 12px/1.75。
- **`.app-dialog` + `.modal-backdrop`**（`overrides.css`，Leptos 实际使用的工作区对话框）：宽 `min(760px,100%)`，`:has(.evidence-columns)` 时放宽到 `min(1120px,100%)`；同 4px 圆角、同 `--shadow`。
- **`.toast`**：墨底、`--float-radius` 圆角小条，底部居中、`z-index:100`，进场即动效节拍的 cue-in。

### 折叠块 `details` / `summary`

`details` 顶缘一条发丝线；`summary`（12.5px/560）去掉原生 marker，用 `summary::before` 画一枚 5×6px、`--muted` 的折角记号（`clip-path:polygon(0 0,100% 50%,0 100%)`——不是拿 border 拼的三角形），展开时旋转 90°（`.16s ease` 过渡）并把字色升到 `--text`。

### 空态与弱信息块 `.empty-note` / `.empty-state`

`.empty-note` 是 `--rule-strong` 虚线发丝框 + mono 11.5px `--faint` 的说明块（空列表、中性审计信息复用）；**`role="status"` 的读取中状态改用实线**（`--line` 实框、`--muted` 字）——读取中不等于空抽屉。`.empty-state` 是居中版：28px `--faint` 图标 + 12px `--muted` 文案。

### 顶栏指挥台 `.topbar`（z-index 60）

`--shell` 满幅；`.brand` 含 `.mark` 反色方章（亮字底墨）；`.crumb` 用 `--shell-muted` 排路径、当前页 `--shell-text`；`.preview-pill` 是 mono 描边小牌；`.icon-button`/`.search-button` 透明 + `--shell-line` 描边、hover 落 `--shell-hover`；`kbd` 提示 `Ctrl K`。

### 声部表 `.sidebar` 附加件

`.workspace-switch`（墨底描边切换器 + `.workspace-initial` 28px mono 方章）、`.nav-label`/`.sidebar-bottom::before`（10px mono、字距 .16em 的组题）、`.nav-count`（mono 计数）、`.connection-note`（mono 10.5px 连接状态 + 静态中性 `.dot`，墨面上取 `--shell-muted`）。

## Signature Moves · 签名动作

1. **小节线（metered stage measure）** —— `.stage-strip` / `.stage` / `.stage-no` / `.stage-connector`：等宽小节、发丝线小节线；**走完的是灰的**——`.stage-connector.done` 转 `--rule-strong`、序号章落 `--subtle` 底 `--muted` 字；现行小节 `.stage.now` 用 `box-shadow:inset 0 2px 0 var(--primary)` 画一条 2px teal「现在线」并落 `--tint` 底，序号章转 teal 底 `--on-primary` 字。≤700 折成两列谱格、格线保留发丝缝。
2. **提示行（cue line）** —— `.heading-cue`：mono 11px 说一句「跑到哪、桌上有几枚待办」，`.heading-cue::after` 拉出一条 1px 发丝线补满整行；它现在是**粘住题头的第一行**，滚动多远都在。
3. **声部表（part rail）** —— `.sidebar` 用 `--shell` 地面（亮色总谱浅壳、夜间总谱墨壳） + `.nav-item` 的 2px 左缘提示条：默认透明，hover 现出 `--shell-line` 的淡痕，`aria-current="page"` 时点亮为 `--live-on-shell`（浅壳用纸面 teal，墨壳用亮 teal）、字升 `--shell-text`、图标同转 `--live-on-shell`、底色为**现行行微染**（`color-mix(--live-on-shell 14%, --shell)`）；底部第二组用 `.sidebar-bottom::before` 以 CSS 生成 `WORKSPACE` mono 组题（字距 .16em）。
4. **提示语义分色** —— `.tag` 默认中性、`.tag.live` 才是现行章；基础 `.alert` 是赭色的「等你回头看」（`--amber` 字 + `--amber-bg` 底 + 赭色发丝框），`.alert.error` 才是朱批的「现在就要你管」；`.button.danger` 是 outline-only 朱铅笔，hover 才见框。提示是带色发丝框的规则说明行，不是实心色卡。
5. **一行一线（row grid）** —— 表格 `th,td` 定高 40px，`.activity-row`/`.file-row` `min-height:44px`，`.record-row` `min-height:58px`（`.provider-row` 52px），行与行之间只允许一条 1px 发丝线；**hover 用位置说话**——行首落一枚 2px 墨色铅笔印（`inset 2px 0 0 var(--fill)`），不靠底色对比。一列作业要能像谱表一样扫过去。
6. **阶段谱表（staff board）** —— `.stage-board`：`gap:1px` 垫 `--line` 底色，让全阶段卡片天然被 1px 线分格（直接接在 `.panel-top` 下时 `.panel>.stage-board` 去掉顶线以免叠成 2px），桌面 4 列（`repeat(4,minmax(0,1fr))`）、≤1200 两列、≤700 单列。`.stage-card` 方格三态（app.rs 以 `class:done`/`class:now`/`class:cue` 挂上）：done = 压暗格（`--canvas` 底 `--muted` 字），now = `--tint` 底 + 2px teal 顶拍线，cue（AwaitingReview/Blocked/Failed）= 2px 朱批顶拍线、mono 小注转红。三态已由 `trunk` 重编后的运行时截图验证（1440 明/暗各一次）。≥1400 通栏后转 5 列，一行正好是一段的五拍。
7. **双声部谱面（two-voice desk）** —— 工作列在左、边注列在右，只在 ≥1400px 打开（`minmax(0,1fr) + clamp(300px,24%,336px)`）；通栏的只有五类成员（嵌套 `.view`、`.tabs`、`:has(table)`、`.stage-strip`、`.alert`），摆位逐页用 `[data-page]` 作者化指定，而不是让自动放置游标随手安排。**清单、表格与设置页永远整幅纸**——边注是留给有余裕的页面的，不是配额。
8. **页脚走带（footer spine）** —— `.footer-staff` 的六枚 3px tick 常驻在桌沿里，用 `--live-on-shell` / `--cue-on-shell` 报「第几小节、要不要接手」；这是位置读数的第三层（题头文字 → 走带形状 → 总览谱表），也是全系统唯一一处纯装饰性但语义真实的墨面构件（`aria-hidden`，文字版读数已在左端说过）。

## Motion · 动效

全系统只有两处自写的动效节拍（keyframes）：

- **拍点脉冲** —— `.dot.active`：拍点是 7px 圆点，扩散环画在 `.dot.active::after` 上（`inset:-1px`、`background:inherit`），`animation:beat 2.4s cubic-bezier(.16,1,.3,1) infinite` 只动 `transform:scale(1→1.8)` 与 `opacity:.55→0`——走合成器不逐帧重绘（2026-11-10 由 box-shadow 扩散改来：旧法让渲染进程 + GPU 进程在窗口开着时恒定烧 ~12–19% 单核，最小化也不停）。伪元素静态样式即 `opacity:0`，`prefers-reduced-motion` 掐灭动画后回到干净圆点。**拍点由 `app.rs` 的 `class:active` 绑定 `RunStatus::Running|Queued`——只有题头提示行与页脚在「正在跑/排队中」时跳，空闲时全系统零动画（2026-11-10 实测：空闲 0.4% 单核，跳动画时 ~7.5%）；侧栏连接注脚 `.connection-note .dot` 是静态中性点（墨面上取 `--shell-muted`）。**
- **toast 进场（cue-in）** —— `@keyframes cue-in`：`.28s cubic-bezier(.16,1,.3,1) both`，透明度 0→1 加 8px 上浮（`translate(-50%,8px)` → `translate(-50%,0)`）。

其余都是状态过渡（transitions），不算第三处节拍：按钮/链接的 .15s、`.nav-item` 的 .16s、`.stage-connector` 的 .2s，以及 `details` 折角记号 `summary::before` 展开时 90° 旋转的 .16s——它们与 hover 同族，`prefers-reduced-motion:reduce` 下与 keyframes 一并被全局掐灭（`transition:none!important; animation:none!important; scroll-behavior:auto!important`）。

## Browser Surfaces · 浏览器表面

由调色板着色的「没人画的那部分」：

- `::selection`：`--tint` 底 + `--tint-text` 字。
- `caret-color:var(--primary)`：输入光标是 teal。
- `color-scheme`：`:root` 为 `light`、`[data-theme="dark"]` 为 `dark`（`overrides.css`），控件与滚动条随主题取色。
- 细滚动条：`scrollbar-width:thin` + `scrollbar-color:var(--rule-strong) transparent`；WebKit 侧滑块 11px、`--rule-strong` 配 3px 透明描边（`background-clip:content-box`）显得更细，hover 转 `--muted`，track 透明。
- 焦点环：`:focus-visible` 一律 `outline:2px solid var(--primary)` + `outline-offset:2px`；**墨壳上（`.topbar`/`.sidebar`/`.footer`/`.chat-head` 之内）轮廓改用 `--shell-text`**——teal 在墨上只有 3.4:1；`.compose-box textarea` 取消自身轮廓改由容器 `focus-within` 表达。
- `font-variant-numeric:tabular-nums`：`table,td,th,input,select,.stat strong,.nav-count,.heading-cue,.mono` 统一声明，数字成表。
- 层叠基准：`@layer theme, base, components, utilities` 与 Tailwind 4 的层级约定对齐。

## Build Path · 构建路径（`buildPath: "code"`）

这轮重做完全发生在 CSS 层：`apps/ui/reference.css`（令牌 + 组件层）与 `apps/ui/overrides.css`（表单、记录、阶段谱表、抽屉等补丁）；Leptos 标记的 class 名未改动，Rust 侧无需搬动。组装入口是 `apps/ui/input.css`（`@import "tailwindcss"` + 两个样式文件 + `@source "./src"`）。构建命令为 `npm run css`（Tailwind 4 CLI：`tailwindcss -i apps/ui/input.css -o apps/ui/style.css --minify`），在 Windows 上直接执行（`npm ci` 安装的是 Windows 原生二进制）。`apps/ui/style.css` 与 `dist/` 都是 gitignore 的构建产物（`.gitignore` 第 2、10 行）。

## Verification Route · 验证路径

```
node scripts/ui-shot.mjs --label after --theme both
```

`scripts/ui-shot.mjs` 起一个本地 http 服务托管 `dist/`（trunk 构建产物），注入桩化的 `window.__TAURI__`（`core.invoke` 按命令名回 fixture 数据、`event.listen` 空转），让真实 Leptos UI 无需 Tauri 宿主就能渲染 fixture 内容；CSS 直接取 `apps/ui/style.css`，所以纯样式改动不必重编 wasm。默认对 11 个页面（overview/papers/ideas/theory/simulation/reports/branches/policies/settings/backups/projects）× 亮暗两主题各截一张图（playwright-core chromium，默认 `msedge` 通道，默认视口 1440×900，主题经 `localStorage.haopaper-theme` 注入）。选项：`--states on` 追加 navhover/rowhover/focus 三种交互状态图；`--scroll N` 把 `.workspace-main`（或页面）滚到 N px 再截——用来验证粘住的题头；`--port` 换端口（默认 9421，Windows 偶尔把该段保留下来会 `EACCES`，换 9611 之類即可）；`--width 420`（≤700）触发移动端抽屉（`.mobile-menu` 点击后截 drawer 图）；输出落 `.impeccable/review/<label>/<page>.<theme>.png` 并附 `report.json`（收集 `.alert.error` 文案、空态计数与未处理命令）。当前金标准是 `.impeccable/review/after2/`（布局重做轮：11 页 × 两主题、1440×900），滚动验证在 `layout-scroll/`、响应式梯子在 `layout-1440|1250|1060|700|420/`、清理后的复核在 `final2/`；更早的精修轮在 `.impeccable/review/refine-20261110/`，视觉重做前的产物在 `.impeccable/review/after/`，最初基线在 `.impeccable/review/before/`。fixture 落后于应用时会把 `.alert.error` 报出来（例如新增 RPC 未桩化 → 「无法读取后台响应」），那是桩数据的缺口，不是界面缺陷。

## Do's and Don'ts

### Do:

- **Do** 只用发丝线接缝：纸面 `1px solid var(--line)`，墨面 `var(--shell-line)`，控件描边 `var(--control-line)`（hover 升 `--rule-strong`）；2px 只属于拍线（tab 顶线、导航提示条、inset 拍线）。
- **Do** 把新数字、新计数、新时间戳排成 `--mono` + tabular-nums；数字大字走 `.stat strong`（24px/600）。
- **Do** 让三支提示色各司其职：teal = 正在运行，赭 = 等你回头看，朱 = 现在就要你管；走完的事一律灰掉；主动作继续用墨色填空（`--fill`）。
- **Do** 新表面沿用方刻语言：面板 0px、控件 3px、记号 2px；只有可关掉的浮层才配 `--float-radius`（4px）与 `--shadow`。
- **Do** 新列表/新表格对齐既有行规（40 / 44 / 52 / 58px），行间只放一条发丝线，hover 用行首铅笔印而不是底色跳变。
- **Do** 新文字从 18 档字号梯里取档（frontmatter `type:`），标签用 UI 字声、度量才用 mono。
- **Do** 改完样式先跑 `npm run css` + `node scripts/ui-shot.mjs --label <name> --theme both`，亮暗两主题都要过目。
- **Do** 混合颜色时用 `color-mix(in srgb, var(--token) N%, transparent)` 从既有 token 派生（`.alert` 边框、拍点扩散都是这么做的）。

### Don't:

- **Don't** 引入 webfont 或任何运行时网络请求——离线是前提，字体栈只用系统字体。
- **Don't** 把 teal 当品牌色撒在 hover、装饰或历史状态上——已走完的小节、谱表格与图标章都是灰的；也**Don't** 把破坏性按钮涂成实心红。
- **Don't** 给纸面元件加投影或大圆角——第二支阴影、第五档圆角都要先问「这是浮层吗」；也**Don't** 用 backdrop-filter 磨砂，世界只靠阴影浮动。
- **Don't** 在令牌表之外发明新色值；`--sidebar` 是预留位，用之前先想清楚角色；运行时图表内联的 `var(--accent, #2563eb)` 里那个兜底蓝只在 token 缺失时才可能出现。
- **Don't** 用色块卡片替代结构：提示是带色发丝框（`.alert`），空态是虚线说明块（`.empty-note`），不是彩色卡。
- **Don't** 退化无障碍基线：新交互件必须有 `:focus-visible` 环（墨壳上换骨白）、必要的 `aria-current`/`aria-modal`，动效必须接受 `prefers-reduced-motion` 降级。
