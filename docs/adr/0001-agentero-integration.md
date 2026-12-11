# 吸收 Agentero：融合替代、自有布局、不迁移

HAOPaper 决定以「融合替代」方式吸收开源项目 Agentero 的用户可见能力：P0–P3 分批内置后 Agentero 退役（详见 `docs/integration-agentero.md`）。吸收后沿用 HAOPaper 自有数据布局（`sources/` + records 表），不保留 Agentero vault 文件格式兼容；现有 Agentero vault 不迁移，自然弃用。代码按模块 vendor 进现有 crate 并本地改写，不 submodule、不 path 依赖、不跟踪上游。

**Status**: accepted

**Considered Options**

- 并存互补（Agentero 继续当阅读器，HAOPaper 共享数据）→ 拒绝：用户明确最终只用 HAOPaper；并存要求长期维护 vault 文件格式兼容。
- Agentero vault 兼容布局作为文献层 → 拒绝：会使数据模型追随上游 schema 演进；HAOPaper 自有布局下 records 的修订、证据链、导出机制现成。
- 迁移现有 Agentero vault → 拒绝：现有库规模可控且不再增长，一次性迁移的成本高于其收益。
- git submodule / path 依赖上游 → 拒绝：上游桌面目标无条件拖入 liteparse/PDFium，与 50 MB 安装包目标冲突；本地吸收改写更符合「自行改进」的长期意图。

**Consequences**

- Agentero 的文件格式（marks、catalog.sqlite、layout.json）不构成 HAOPaper 契约：批注用 records `kind=annotation` 自定，双链笔记用 `notes/` + records 索引自定。
- 上游升级不再自动获得：需要时人工对比上游 `Agentero` 仓库对应模块重抽，MIT 版权声明保留并登记。
- 不吸收：liteparse/PDFium、EmbedPDF 前端、React UI、内置翻译凭证；PDF 渲染用 pdfjs-dist，翻译走 model-gateway BYOK。
- 3.2 红线（自包含）继续有效；ACP client 与内置 MCP server 均为可选集成，不构成任何功能的运行依赖。
