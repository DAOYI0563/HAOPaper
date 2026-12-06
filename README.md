# HAOPaper

## HAOPaper 3 · 研究台

研究台把整个科研流程收进一屏：填想法、拖入文献，点“开始研究”，然后在时间线里等它推进——只有需要你决定时才停下。

五个阶段：读文献 → 找方向 → 推理论 → 跑仿真 → 打包成果。

- 浏览器预览（无需后端）：`npm run desk:dev`
- 构建桌面版：`npm run desktop:build`
- 便携版输出：`target/release/portable/HAOPaper/haopaper.exe`
- `desktop:build` 只更新上面的 portable 目录；想让桌面快捷方式跑新版本，就把该目录（**不要**复制 `portable.txt`）里的文件覆盖到 `.workspaces/installed-app`，或直接用快捷方式启动。

HAOPaper 是一个面向单人研究者的本地 AI 科研工作台。它从模糊的研究意图和 PDF 文献出发，自动推进“文献证据 → 问题发现 → 候选选题 → 多模型辩论 → 理论建模 → 远程仿真 → 复核迭代 → 科研资料导出”的闭环。

论文写作仍由研究者完成；HAOPaper 只负责论文正式撰写之前的科研工作。

## 当前范围

首个交付版本对应方案中的 Phase 0–7A：

- Windows x64 当前用户安装版，Rust + Tauri 2 + React 19 + SQLite。
- PDF 导入、MinerU 解析、证据定位与质量复核。
- 内置轻量批注阅读器（页码跳转、划选高亮、文字批注）与划词翻译（BYOK），批注进入证据链。
- BibTeX 导入导出、论文标签/收藏/已读。
- 多源文献检索、新颖性核查、三模型辩论与裁决。
- 理论包、证明义务、主张—实验映射。
- Python / MATLAB 远程仿真，支持固定 Linux 服务器、分片与断点恢复。
- 理论—仿真冲突后的修订、局部重做与历史保留。
- 离线 HTML、可编辑 Markdown、代码与原始数据的完整导出。
- 阶段检查点、Git 历史、自动增量备份与跨电脑恢复。

Phase 8–12 的硬件知识库、仪器接入和无人值守实验尚未纳入首版。导出物会明确标记“仿真阶段”，不会把未执行的硬件工作显示为已验证。

## 技术结构

| 路径 | 职责 |
| --- | --- |
| `crates/domain` | 领域对象、状态机、数据合同与配置校验 |
| `crates/storage` | SQLite 迁移、工作流、修订、备份、凭据与 Git 检查点 |
| `crates/model-gateway` | OpenAI Chat / Responses / Anthropic Messages 三类协议与流式解析 |
| `crates/judgment` | Jev / Laya 等结构化判断服务适配 |
| `crates/literature` | 文献检索、SciVerse、PDF 获取、MinerU 与 BibTeX |
| `crates/compute` | SSH/SFTP、作业启动、环境检查与作业回执 |
| `crates/orchestrator` | 科研阶段调度、模型调用、证据链与恢复 |
| `crates/report` | 冻结版本的离线 HTML / Markdown 导出 |
| `crates/integrity` | 导出前的科研完整性审计（引用、证明、回执、路径、未决任务） |
| `crates/eval` | 确定性评测 harness（mock 任务、baseline 对比） |
| `crates/artifact` | 机器可读研究 Artifact 导出与校验（manifest/hash/claims） |
| `crates/browser-host` | 浏览器 Native Messaging Host |
| `crates/job-runner` | Linux 端独立作业启动器 |
| `apps/desktop` | Tauri 桌面壳、托盘、单实例与原生命令 |
| `apps/desk` | 研究台界面（React 19 + TypeScript + Vite） |
| `browser-extension` | Edge / Chrome / Firefox 网页连接扩展 |

完整产品与验收规格见 [总纲.md](总纲.md)。Agentero 能力吸收方案与决策见 [docs/integration-agentero.md](docs/integration-agentero.md) 与 [docs/adr/0001-agentero-integration.md](docs/adr/0001-agentero-integration.md)。

## 开发环境

- Rust 1.95（由 `rust-toolchain.toml` 固定）
- Node.js 20+ 与 npm
- Windows 10 22H2 / Windows 11 x64 用于运行桌面版；构建与打包全部在 Windows 原生完成
- 可选：`x86_64-unknown-linux-musl` 目标（`rustup target add x86_64-unknown-linux-musl`）用于打包 Linux JobRunner；未安装时打包脚本复用 `apps/desktop/binaries/` 既有产物

安装前端依赖并构建研究台界面：

```bash
npm ci
npm run desk:build
```

运行原生测试：

```bash
cargo test \
  -p haopaper-domain -p haopaper-storage -p haopaper-model-gateway \
  -p haopaper-judgment -p haopaper-orchestrator -p haopaper-literature \
  -p haopaper-compute -p haopaper-report -p haopaper-browser-host \
  -p haopaper-integrity -p haopaper-artifact
```

评测 harness：

```bash
cargo run -p haopaper-eval -- --all --mode mock \
  --compare eval/baselines/v0.1.0.json
```

完整发布检查：

```powershell
powershell -ExecutionPolicy Bypass -File scripts/release-check.ps1
```

代码检查：

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D clippy::correctness
```

Windows 桌面开发与打包：

```bash
npm run desktop:dev
npm run desktop:build
```

`desktop:build` 在 Windows 原生执行（`scripts/package-windows.ps1`）：构建 Linux JobRunner（musl 静态交叉，未装该 target 时复用既有产物）、浏览器 Host、阅读资源与 NSIS 安装包，产物在 `target\release\bundle\nsis\`。完整的 Windows 安装、WebView2、托盘、扩展注册和性能验收必须在真实 Windows 环境执行。

## 数据与凭据

- 默认工作区位于当前用户的本地应用数据目录；可用 `HAOPAPER_DATA_DIR` 或 `--data-dir` 覆盖。
- 凭据保存在项目目录之外，Windows 下使用 DPAPI 绑定当前用户。
- 备份与迁移包不包含明文凭据；换机恢复后需要重新绑定。
- 项目数据、备份和导出目录默认不进入 Git。
- 运行日志写入数据目录下的 `logs/haopaper.log`，启动时超过 20 MB 自动轮转为 `.1`；panic 会记录消息、位置与 backtrace。
- 模型提供商可配置统一上下文上限。请求发送前会做保守的 token 预检；超过上限时不会发起远程调用，而是尝试备用模型并给出可操作的错误信息。
- 聊天上下文会按“当前修订 → 阶段门 → 理论/辩论/仿真结论 → 文献证据”的优先级压缩。入选记录保留完整引用；放不下的记录生成带 `source_refs` 的结构化摘要；仍放不下的才省略。完整记录始终保存在本地项目中。
- 导出前执行确定性完整性审计：检查引用、证明状态、文献身份、执行回执、材料路径和未决任务。Critical 发现会阻止导出，报告以 `integrity_report` 记录保存，并在“成果资料”页展示。

科研可靠性改进路线见 [docs/haopaper-improvement-plan.md](docs/haopaper-improvement-plan.md)，版本说明见 [docs/releases/v0.2-v0.5.md](docs/releases/v0.2-v0.5.md)，最终实现审计见 [docs/final-audit.md](docs/final-audit.md)。分支运行、真实指标绑定、证据人工复核、补证修复、实验统计、策略实际评测、行动面板、聊天检索与恢复预检的操作和验收说明见 [功能优化实施记录](docs/feature-optimization-implementation.md)。

从已有候选创建预算受控的探索分支、比较匹配的真实结果，并用探索反馈生成后续候选的操作与证据边界见 [候选试验与反馈演化](docs/candidate-pilots.md)。

## 测试范围

当前仓库包含领域合同、存储迁移、备份恢复、模型协议、结构化判断、文献检索、作业生命周期和导出路径的测试，以及 Windows 端的浏览器扩展与桌面冒烟脚本。Windows 专属能力（DPAPI、命名管道、Host 注册）需要在 Windows 或 Windows CI 上验证。

## 许可证

MIT，见 [LICENSE](LICENSE)。


## 便携模式

将 `portable.txt` 放在 `haopaper.exe` 同目录时，工作区数据、日志、凭据和 WebView2 缓存写入同目录的 `data/`，不再写 `%LOCALAPPDATA%`。删除整个目录即可清理。未放 `portable.txt` 时仍使用系统数据目录。
