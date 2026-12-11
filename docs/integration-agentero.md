# Agentero → HAOPaper 融合整合方案

**状态**：P0 已实现并通过测试（第 4 节全部落地：BibTeX、标签/收藏/已读、轻量批注阅读器、划词翻译；总纲已按第 10 节修订）。P1–P3 按第 5–8 节排期留待后续里程碑；第 12 节开放决策维持。
**依据**：[总纲.md](../总纲.md) v2.0、[docs/adr/0001-agentero-integration.md](adr/0001-agentero-integration.md)、[GLOSSARY.md](../GLOSSARY.md)
**来源**：上游 `Agentero` 仓库（MIT，v0.15.5，只读参考，不跟踪上游）

## 1. 目标

以**融合替代**方式把 Agentero 的能力分批内置进 HAOPaper，最终只保留 HAOPaper 一个产品。首版（Phase 0–7A）交付 P0 全部 + 轻量批注阅读器 + 划词翻译；P1–P3 按排期在后续里程碑交付。现有 Agentero vault 不迁移。

## 2. 已确认决策清单

| ID | 决策点 | 结论 |
| --- | --- | --- |
| Q1 | 产品形态 | 融合替代：Agentero 最终退役，只保留 HAOPaper |
| Q2 | 能力范围 | P0–P3 全量吸收 |
| Q3 | 3.2 红线 | 坚持：全部内置编译，发布版不 spawn 任何 agentero 进程 |
| Q4 | 数据布局 | 沿用 HAOPaper 自有布局（sources/ + records），可自行改进 |
| Q5 | 阅读器排期 | 首版（Phase 0–7A）内置轻量批注阅读器 |
| Q6 | 上游维护 | 本地吸收改写：复制模块进 HAOPaper 后自行修正；不 submodule、不 path 依赖、不跟踪上游 |
| Q7 | 旧库迁移 | 不迁移：现有 Agentero vault 自然弃用 |
| Q8 | 阅读器边界 | 页码跳转、划选高亮、文字批注、批注侧栏、批注进证据链、划词翻译 |
| Q9 | PDF 渲染 | pdfjs-dist 6.3.289（package.json 已声明未接线，接上） |
| Q10 | 批注存储 | records 原生记录 kind=annotation，body: pdf_artifact/page/rect/quote/text/color |
| Q11 | 代码组织 | 折进现有 crate（literature/storage/apps-ui），不新建吸收孤岛 crate |
| Q12 | P1–P3 排期 | 翻译深化 → 学术雷达 → 双链笔记 → ACP/MCP server |
| Q13 | 翻译实现 | model-gateway BYOK；不吸收 Hunyuan 内置凭证 |
| Q14 | 总纲 | 原地修订（见第 10 节清单） |
| Q15 | P0 清单 | BibTeX 导入导出、论文标签/收藏/已读、批注阅读器、划词翻译；身份识别/元数据抓取不重复吸收（PaperSearchService 已覆盖） |
| Q16 | 计划落盘 | 先方案文档审阅，确认后修订总纲 |
| Q17 | 验收 | 同意功能/性能/无迁移条款，数字实测后修订 |
| Q18 | 双链笔记 | 项目工作区 notes/ 目录为真源 + records 双链索引 |
| Q19 | Agent 接口 | 内置 MCP server（只读、默认关）+ ACP client（BYOA 可选）都做 |
| Q20 | 术语/决策落盘 | GLOSSARY.md + docs/adr/0001 |

## 3. 能力吸收总表

| Agentero 能力 | 处置 | HAOPaper 落点 | 来源参考 |
| --- | --- | --- | --- |
| BibTeX 解析/生成 | **吸收** | crates/literature（新模块 bibtex） | agentero-core `features/paper/analyze/refs/{bib,bbl}.rs`、cli `export` |
| 论文标签/收藏/已读 | **吸收语义**（tags_json/is_read 概念） | crates/storage + records + 文献列表 UI | catalog `tags_json`、`is_read` |
| 批注/高亮数据模型 | **借鉴**（quote+page+rect 字段形态），格式自定 | records kind=annotation | `marks/annotations.json` 说明（docs/backend/data-model.md） |
| 划词/全文翻译 | **自研** | crates/model-gateway + apps/ui | 仅参考交互（划词→弹层→可钉为批注） |
| RSS/Atom/JSON Feed 解析 | **吸收** | crates/literature（新模块 feeds） | agentero-core `features/paper/discovery/feeds/*`（feed-rs 流程） |
| Cool Papers 浏览 | **自研**（复用其 API 结论） | crates/literature + apps/ui 广场 | `features/paper/discovery/coolpapers.rs` |
| Wiki 双链索引/改名 | **吸收**（P3） | crates/storage（双链索引表）+ notes/ 目录 | agentero-core `features/markdown/wiki/*` |
| MCP server | **参考实现**（rmcp 3.1 工具面与安全边界） | 新模块（P3b） | crates/agentero-mcp |
| ACP client | **参考协议实现**（P3b） | 新模块 | docs/backend/agent.md、`features/agent/*` |
| 论文身份识别、元数据抓取、批量导入 | **不吸收** | PaperSearchService 已覆盖（总纲 3.2 表），仅借鉴 DOI/arXiv 归一化细节 | `features/paper/import/identifiers*`（只读对照） |
| 版面解析 layout.json | **不吸收** | MinerU 为权威解析路径 | — |
| PDF 渲染（EmbedPDF/PDFium） | **不吸收** | pdfjs-dist | — |
| 内置 Hunyuan-MT 翻译凭证 | **不吸收** | BYOK | — |

## 4. P0 首版实施计划（Phase 0–7A 增量）

### 4.1 BibTeX 导入/导出（Phase 1 导入，Phase 7A 导出）

- `crates/literature/src/bibtex.rs`：吸收改写 Agentero 的 bib/bbl 解析（去 specta/schemars 派生，错误走 anyhow/thiserror，HTTP 走 `literature::client()`）。
- 导入：bib 文件 → 逐条解析 → 与 PaperSearchService 身份核验（DOI/arXiv）→ 生成 `search::Paper` 候选 → 走既有入库与 MinerU 流程。
- 导出：`crates/report` 导出包新增 `references.bib`，来源为项目内已入库论文记录；随研究快照冻结。

### 4.2 论文标签 / 收藏 / 已读（Phase 0A/1）

- `crates/storage`：标签作为论文级元数据存 records（复用修订机制），收藏/已读为布尔状态字段；支持重命名标签（引用一并更新）。
- `apps/ui` 文献列表：标签筛选、收藏/已读角标。

### 4.3 轻量批注阅读器（Phase 1）

- 接线 pdfjs-dist：`apps/ui` 新增 Reader 组件（canvas 渲染 + 高亮覆盖层 + 文本选择）。
- 功能：页码跳转、划选高亮、文字批注、批注侧栏列表；与既有证据跳转整合（`open_artifact_page` 从系统阅读器改为打开内置阅读器并定位页码）。
- 批注记录：`kind=annotation`，body 字段 `pdf_artifact / page / rect / quote / text / color`；写入走 records 修订与 `source_refs` 机制；批注被 evidence 引用后即进证据链，修订/作废沿用既有 invalidation 流程。
- 导出：report.md / index.html 批注条目带 page+quote 回跳。

### 4.4 划词翻译（Phase 1，随阅读器）

- `crates/model-gateway` 新增 `translate(text, lang)`：单轮 Chat 协议、用户自配模型（BYOK）。
- UI：划选 → 弹出翻译层；失败 `notifyError` Toast 不阻塞阅读；可一键「钉为批注」（写入 4.3 的批注记录）。
- 不落盘默认；全文对照翻译留待 P2。

### 4.5 首版验收（Q17）

- 功能：PDF 打开与页码跳转、划选高亮、文字批注、批注侧栏、批注进证据链且导出带回跳、划词翻译 BYOK 成功/失败路径。
- 性能（沿用总纲 3.1 口径，数字实测后修订）：50 页文本型 PDF 首屏渲染 P95 ≤ 3 s；批注/翻译交互反馈 P95 ≤ 100 ms；打开单个 PDF 时进程私有工作集 ≤ 400 MB（原 250 MB 口径为「未打开 PDF 或大图时」）。
- 迁移：无迁移验收项（Q7=C）。

## 5. P1 学术雷达（首版后第一批）

- `crates/literature/src/feeds.rs`：吸收 Agentero 的 feed 解析流程（RSS/Atom/JSON Feed），订阅管理存 records。
- Cool Papers 浏览 + 一键入库：复用其公开 API，与 PaperSearchService 按 DOI/arXiv 去重。
- `apps/ui` 新增「学术雷达」入口（广场 + 订阅列表）；排期上翻译深化先行（Q12）。

## 6. P2 翻译深化

- 全文翻译与原文/译文对照视图（基于 4.3 阅读器），BYOK，分页缓存，导出可含对照版本。

## 7. P3a 双链笔记

- 项目工作区新增 `notes/` 目录：Markdown 为真源（frontmatter + `[[双链]]`），外部工具可读、Git 可 diff。
- records 存双链索引（吸收 Agentero wiki 索引/改名/heading-rename 模块）；笔记可与论文、批注互链；导出直接打包 notes/。

## 8. P3b Agent 接口

- **内置 MCP server**：参考 agentero-mcp（rmcp 3.1）实现，loopback、默认关闭；只读查询研究状态/证据/文献（`vault_search/paper_get/evidence_query` 形态）；与 3.2 红线相容（外部客户端连它，不是它依赖别人）。
- **ACP client**（BYOA 可选）：参考 Agentero 的 ACP 集成实现，允许用户自带外部 Agent 驱动 HAOPaper；权限沿用 restricted/ask/auto 三模式思路；不构成任何功能的运行依赖，未配置时应用完全自足。

## 9. 吸收技术路线

- 抽取：从上游 `Agentero` 仓库复制目标模块 → 折进对应 crate → 改名为 haopaper 风格、去 specta/schemars 派生、错误类型与 HTTP 客户端对齐 HAOPaper 惯例。
- 版权：保留 MIT 版权声明，新增/更新 `THIRD_PARTY.md` 记录吸收模块与来源 commit。
- 测试：移植 bib 解析 round-trip、tags 更新、wiki 索引改名等单测；不搬 UI 测试。
- 禁用清单（防误引入）：liteparse/PDFium、EmbedPDF 及前端依赖、内置翻译凭证、React 组件。

## 10. 总纲修订清单（审阅通过后执行）

1. 3.2 能力表新增行：`agentero → 内置模块`（BibTeX 导入导出、论文标签/收藏/已读、轻量批注阅读器、划词翻译、学术雷达、双链笔记、MCP server 与 ACP 可选接入）。
2. 新增「PDF 阅读与批注」章节（第 6 章之后）：功能边界、批注记录 schema、证据跳转整合、划词翻译。
3. 1.1 首版范围增补：轻量批注阅读器、划词翻译、BibTeX 导入导出、论文标签/收藏/已读。
4. 58 节 Phase 表：P0 项并入 Phase 0A/1/7A；P1–P3 排期表（翻译深化 → 学术雷达 → 双链笔记 → ACP/MCP）。
5. 3.1 性能表新增 PDF 打开行（首屏 P95 ≤ 3 s、交互 ≤ 100 ms、内存 ≤ 400 MB，实测后修订）。
6. 54 节导出清单：新增 `references.bib`、批注回跳、notes/ 打包（P3a 后）。
7. 末尾验收清单：增补 4.5 节条款。

## 11. 回滚与推进

- 本文件与 ADR 先行落盘，总纲修订在用户确认后单独提交；实现按 crate 分提交（git 历史可逐段回退）。
- 上游 `Agentero` 仓库保持只读参考，任何重抽以 commit 记录溯源。

## 12. 开放决策（后续立项时定，不阻塞首版）

- 4.5 性能数字实测后修订。
- ACP client 的协议实现选型与 MCP 工具面细节（P3b 立项时定）。
- 学术雷达排序/去重算法细节（P1 立项时定）。
- notes/ 与批注互链的数据细节（P3a 立项时定）。
