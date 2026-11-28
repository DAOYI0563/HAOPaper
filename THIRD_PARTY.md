# Third-Party Notices

本项目在 `docs/adr/0001-agentero-integration.md` 的决策下，按模块吸收开源项目
[Agentero](https://github.com/poco-ai/agentero)（MIT License，Copyright (c) poco-ai / Agentero contributors）的
代码并本地改写。吸收范围以 `docs/integration-agentero.md` 第 3 节能力吸收总表为准，不包含其
PDFium/EmbedPDF 前端、React 组件与内置翻译凭证。

## 吸收模块清单

| HAOPaper 落点 | 上游来源文件 | 上游 commit | 改写要点 |
| --- | --- | --- | --- |
| `crates/literature/src/bibtex.rs` | `crates/agentero-core/src/features/paper/analyze/refs/bib.rs`、`refs/latex.rs` | `56344e7552f7e55fff9008f0715a41154c96ec43` | HashMap → BTreeMap 确定性排序；新增 `entry_to_paper` / `paper_to_bibtex` / `entries_to_bibtex` 映射与导出；错误与标识符惯例对齐 HAOPaper |

上游 MIT 许可全文见 Agentero 仓库 `LICENSE`。

## 静态资源

| 落点 | 来源 | 版本 | 许可 | 说明 |
| --- | --- | --- | --- | --- |
| `apps/ui/js/pdfjs/`（pdf.mjs、pdf.worker.mjs、cmaps/、standard_fonts/） | Mozilla pdf.js（pdfjs-dist） | 6.3.289 | Apache-2.0（`apps/ui/js/pdfjs/LICENSE`） | 内置阅读器渲染引擎；未复制 JPX 等罕见格式解码 wasm |
