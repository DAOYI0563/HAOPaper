# HAOPaper 科研可靠性改进计划

**文档状态**：实施计划 v1.0  
**制定日期**：2026-10-24  
**适用范围**：首版 Phase 0–7A 之后的可靠性、评测、Artifact 与研究分支能力；不含论文自动写作和 Phase 8–12 硬件阶段  
**上游依据**：[开源科研 Harness 与 RSI 调查](research-harness-survey.md)、[总纲](../总纲.md)  
**计划周期**：18 周（按 1 名主程 + 0.5 名测试/设计估算；单人全职约需 1.5 倍日历时间）

---

## 0. 执行摘要

HAOPaper 已经具备科研流程的骨架：固定阶段状态机、证据 Gate、模型网关、远程仿真、恢复与导出。当前最大的缺口不是“再加一个 agent”，而是：

1. **没有固定评测**：无法判断一次改动让系统变好还是变差。
2. **没有跨 artifact 的完整性审计**：无法自动发现“声称做了但没做”“数字与记录矛盾”。
3. **没有机器可读的研究 artifact**：导出是报告，不是可被另一个 agent 或审稿人检查的证据图谱。
4. **没有分支/held-out 纪律**：Stage 单主线推进，不能在多个研究方向之间做可比较的取舍。
5. **没有受控的策略积累机制**：prompt、路由、上下文策略、skill 不能版本化评测和晋升。

本计划按“先可评分，再可审计，再可积累，最后才受控进化”的顺序推进。**在评测 harness 和完整性审计完成前，不启动任何 RSI/自进化功能。**

### 0.0 完成审计（2026-10-24）

实现层已完成，证据见 [final-audit.md](final-audit.md)。自动化门禁：136 个原生测试、19/19 eval、Linux/Windows CI（发布检查现为 Windows 原生 `scripts/release-check.ps1`）。真实 Windows 安装包、live model eval、真实 SIG/ML/OPT 算法基准和行级 branch diff 属于外部/人工验收项，已在 release notes 与 final audit 中列明。

### 0.1 实施状态（2026-10-24）

| 项 | 状态 | 说明 |
| --- | --- | --- |
| 组件决策 | 已完成 | 不引入 Pi/OpenCode/DSH sidecar；只改本项目 Rust harness |
| 评测领域 | 已确认 | 通信/信号处理、ML、优化/统计 |
| 分支树范围 | 已确认 | 完整 UI，直接 master；不做 CLI-only |
| Pivot 边界 | 已确认 | merge/prune/change theory/expand/export 必须人类确认 |
| Integrity v1 | 部分完成 | `haopaper-integrity` crate + 11 组检查 + 导出 Gate + 成果页面板；数值一致性、dead-end 保留待补 |
| Eval Harness | 部分完成 | `haopaper-eval` crate + 19 个任务（含 communications/ml/optimization 数据保留）；真实领域算法基准未做 |
| Artifact v1 | 部分完成 | `haopaper-artifact` crate + manifest/hash/validator + 导出集成 + 成果页入口；schema/UI 细节与回归待补 |
| Branch v1 | 部分完成 | migration v7、root 回填、Branch domain/commands、完整树 UI、branch_id、证据归属、仿真+完整性+held-out margin Gate、compare 视图、test 锁定；分支仿真代码与结果目录按 branch_id 隔离 |
| Policy Archive | 部分完成 | migration v6、草稿/评测/晋升/替代/回滚、双变体对比、eval 导入、theory/simulation/context/route/tool 五类注入；尚未自动触发 eval 或按策略内容重跑任务集 |
| Pivot | 部分完成 | pending 队列 + 四类非分支 pivot + 分支 merge/prune 批准执行 + 导出前人工确认 + expand_scope 批准后标记提案待修订；brief 修改仍由用户完成 |

---

## 1. 目标与非目标

### 1.1 总目标

让 HAOPaper 从“能跑完科研流程”升级为“**可评分、可审计、可积累**的科研工作台”：

- 任何“完成”结论都能追溯到执行 receipt 和原始证据；
- 任何 prompt/路由/策略改动都能在固定评测集上比较；
- 任何研究分支都有假设、证据、失败记录和合并/剪枝理由；
- 任何导出包都能被独立校验；
- 任何“自我改进”都有人类晋升门和回滚路径。

### 1.2 本计划不做

- 不自动写论文，不追求 workshop 投稿。
- 不实现 Phase 8–12 硬件接入。
- 不让生产 Rust 编排器自修改源码。
- 不做权重训练/微调（Agent0、AgentEvolver、SEAL 路线）。
- 不把固定 Stage 状态机替换成自由 agent loop。
- 不引入多人协作、云端账户或团队权限。
- 不设置累计科研预算/轮数/调用次数上限；只设置工程资源上限（单任务超时、单候选沙箱资源、单评测任务时限）。

### 1.3 设计原则

1. **证据优先**：没有执行 receipt 的结论不能标记为已验证。
2. **先评测后进化**：没有固定 evaluator 的变体不进入 archive。
3. **人类在关键 pivot 上**：杀分支、合分支、改理论假设、导出“完成”必须有人类决定。
4. **失败永久保留**：dead-end、负结果、被剪枝分支都是 artifact 的一等公民。
5. **确定性优先**：能用代码检查的，不交给模型判断。
6. **可回滚**：任何策略/分支变更都有版本、diff 和回滚路径。

---

## 2. 现状与差距

| 能力 | 现状 | 目标 | 差距等级 |
| --- | --- | --- | --- |
| 阶段编排 | `Stage` 固定状态机，`match task.kind/stage` 分派 | 保持 | — |
| 证据 Gate | 每阶段 Gate、`source_refs`、`attempt` | 跨 artifact 完整性审计 | 高 |
| 模型调用 | 三协议、路由、fallback、trace、usage、上下文预算 | 保持并接入评测 | — |
| 远程仿真 | SSH/SFTP、JobRunner、direct/Slurm、分片 | 分支级隔离与 receipt 校验 | 中 |
| 导出 | HTML + Markdown + 代码/数据 | ARA 风格 artifact + 校验器 | 高 |
| 研究分支 | 单主线 | 假设树、dev/test、merge gate | 高 |
| 评测 | 无固定 harness | 12–20 个任务 + baseline | 高 |
| HITL | scope decision、recheck | 通用 pivot decision | 中 |
| 策略积累 | 静态 prompt、可配置 route | 版本化 policy/skill archive | 中 |
| 诊断 | 文件日志、panic、错误码、上下文压缩 | 保持 | — |

代码位置：

- 阶段枚举：[`crates/domain/src/research.rs`](../crates/domain/src/research.rs)
- 阶段分派：[`crates/orchestrator/src/science/mod.rs`](../crates/orchestrator/src/science/mod.rs)
- 归档对象：[`crates/domain/src/research.rs`](../crates/domain/src/research.rs)
- 导出：[`crates/report/src/lib.rs`](../crates/report/src/lib.rs)
- 命令合同：[`crates/domain/src/api.rs`](../crates/domain/src/api.rs)
- 数据库迁移：[`crates/storage/src/migrations.rs`](../crates/storage/src/migrations.rs)

---

## 3. 目标架构

```text
┌──────────────────────────────────────────────────────────────┐
│ Leptos UI                                                     │
│  Overview / Evidence / Ideas / Theory / Simulation /          │
│  Branches / Integrity / Eval / Reports                        │
└──────────────────────────────┬───────────────────────────────┘
                               │ CommandEnvelope
┌──────────────────────────────▼───────────────────────────────┐
│ Engine（Rust，权威编排）                                      │
│  Stage machine │ Branch scheduler │ Pivot manager              │
│  Model gateway │ Context budget   │ Policy resolver            │
└───────┬──────────────────────┬───────────────────┬────────────┘
        │                      │                   │
┌───────▼────────┐   ┌─────────▼────────┐  ┌───────▼──────────┐
│ Store          │   │ Integrity        │  │ Eval Harness      │
│ SQLite         │   │ Auditor          │  │ (separate        │
│ branches       │   │ claim→evidence   │  │  workspace)      │
│ pivot_decisions│   │ proof→proof      │  │  tasks/rubrics   │
│ policy_variants│   │ run→receipt      │  │  baselines       │
└───────┬────────┘   └─────────┬────────┘  └───────┬──────────┘
        │                      │                   │
┌───────▼──────────────────────▼───────────────────▼──────────┐
│ Artifact Exporter                                            │
│ PAPER.md / logic/ / trace/ / evidence/ / src/ / manifest.json│
└──────────────────────────────┬───────────────────────────────┘
                               │
┌──────────────────────────────▼───────────────────────────────┐
│ Remote Compute（SSH/SFTP、JobRunner、direct/Slurm）           │
│ 原生远程操作：SSH/SFTP + JobRunner（不引入外部 agent sidecar） │
└──────────────────────────────────────────────────────────────┘
```

---

## 4. 工作流与里程碑

| 阶段 | 周期 | 主题 | 退出条件 |
| --- | --- | --- | --- |
| Phase 0 | 第 0 周 | 决策、基线、ADR | 计划评审通过；评测任务清单和 schema 冻结 |
| Phase 1 | 第 1–4 周 | 评测 harness + 完整性审计 | 12 个任务可跑；8 类损坏样例被拦截；baseline 入库 |
| Phase 2 | 第 5–8 周 | Research Artifact Protocol | 导出可校验；旧报告兼容；README/ADR 完成 |
| Phase 3 | 第 9–12 周 | 假设树 + held-out + 最小 Pivot | 双分支运行、合并/剪枝（人工确认）、旧项目迁移通过 |
| Phase 4 | 第 13–16 周 | HITL Pivot 完整化 + Policy Archive | 四类 pivot 持久化；两个策略变体可比/可回滚 |
| Phase 5 | 第 17–18 周 | 收敛、硬化、发布 | 全量回归；发布说明；风险清单关闭 |
| 后续 | 第 19 周+ | 仿真代码程序进化、远程 operator 深化 | 单独立项 |

> 每个 Phase 结束时必须能演示，不以“代码写完”作为完成标准。

### 4.1 依赖关系

```text
Phase 0（决策/schema）
   ├── Eval Harness ──────────────┐
   ├── Integrity Audit ───────────┤
   └── Artifact Schema ───────────┤
                                   ▼
Phase 2（Artifact v1） ◄──── Integrity Report 格式冻结
                                   │
                                   ▼
Phase 3（Branch Tree） ◄──── Branch/Pivot schema
                                   │
                                   ▼
Phase 4（HITL + Policy Archive） ◄──── Eval Harness 可作为适应度函数
                                   │
                                   ▼
Phase 5（硬化/发布）
```

硬依赖：

- **Eval Harness 是 Policy Archive 的前置条件**；没有 baseline 不能晋升策略变体。
- **Integrity Report 是 Artifact v1 的必需文件**；schema 需先冻结。
- **Pivot Service 是 Branch merge/prune 的前置条件**；Phase 3 先实现 merge/prune 两种最小 pivot，Phase 4 再扩展到其余类型。分支不能绕过人类决策直接合并。
- **Branch schema 是 UI 分支页的前置条件**；先迁移/回填，再开发界面。

### 4.2 版本切片

| 版本 | 内容 | 对应 Phase |
| --- | --- | --- |
| `v0.2-eval` | eval harness + integrity audit | Phase 1 |
| `v0.3-artifact` | artifact v1 + validator + UI 只读 | Phase 2 |
| `v0.4-branch` | 双分支 + held-out + pivot 最小版 | Phase 3 + 9.1 |
| `v0.5-policy` | policy archive + 评测/晋升/回滚 | Phase 4 |

每个版本独立可发布；后一版本不得破坏前一版本的数据库和导出格式。

### 4.3 计划假设

- 单用户、Windows 桌面、本地 SQLite；不引入服务端账户。
- 评测数据可公开或合成；不把受限数据集提交到仓库。
- 真实模型评测可接受手动/夜间运行，不要求每个 PR 调真实 API。
- 不引入外部 agent sidecar；所有新能力在 Rust workspace 内实现，保持 Windows 端无 Node 运行时依赖。
- 远程计算目标可复现；若目标不可用，评测任务可降级为本地 mock。
- 计划周期按 1 名主程 + 0.5 名测试/设计估算；若单人全职，日历周期约 ×1.5。

### 4.4 18 周排期

| 周 | 主要工作 | 周末交付 |
| --- | --- | --- |
| 0 | 范围冻结、评测领域/任务清单、ADR、baseline | 计划评审通过 |
| 1 | `haopaper-eval` crate、task/result schema、mock provider | 单任务可跑 |
| 2 | runner（all/compare）、baseline、CI mock job | 3 个任务 + 回归报告 |
| 3 | 12 个任务、rubric、失败 taxonomy | 12 任务可重复执行，baseline 记录 |
| 4 | Integrity 10 checks、8 个负向 fixture、导出 Gate | `v0.2-eval` |
| 5 | Artifact schema v1、manifest/hash、导出器 | 单项目 artifact 导出 |
| 6 | validator、引用完整性、确定性排序 | 校验器可用 |
| 7 | artifact UI、旧报告兼容、文档 | `v0.3-artifact` |
| 8 | Artifact 回归、schema 冻结、发布候选 | Phase 2 退出 |
| 9 | 迁移 v4、branch 对象、root 回填 | 旧项目迁移通过 |
| 10 | BranchService、命令、状态机、测试 | 双分支 CRUD |
| 11 | branch-scoped 仿真、dev/test、merge gate、最小 pivot | 一个分支可合并（人工确认） |
| 12 | 分支树 UI、compare、导出 trace | `v0.4-branch` |
| 13 | Pivot 扩展（其余三类）、审计事件、等待/恢复 | 四类 pivot 可创建 |
| 14 | Pivot UI、审计事件、其余三类 pivot 测试 | Phase 4 HITL 完成 |
| 15 | Policy schema、draft/evaluate、baseline 对比 | 两个变体可比 |
| 16 | promote/rollback、UI、审计、`v0.5-policy` | Phase 4 退出 |
| 17 | 全量回归、迁移演练、安全审查、性能 | 发布候选 |
| 18 | 文档、release notes、发布复盘 | 发布/复盘 |

> 排期是基线，不是承诺；每周未达到交付物时优先砍范围（先砍完整树 UI、再砍 Policy 类型），不要砍 integrity 和 eval。

---

## 5. Phase 0：冻结与基线（第 0 周）

### 5.1 任务

- [x] **P0-00 范围冻结**：确认本计划只做可靠性/评测/Artifact/分支/HITL/策略 archive；论文写作、硬件、权重训练不做。
- [x] **P0-01 评测领域选择**：选 3 个领域，每个 4–6 个任务；优先通信/信号处理、机器学习、优化/统计。任务必须能用公开数据或合成数据复现。
- [x] **P0-02 数据合规**：评测任务只使用合成/仓库内数据；未提交受限数据或未授权全文。
- [x] **P0-02b 组件决策**：不引入 Pi/OpenCode/DeepSeek Harness sidecar；远程操作继续使用现有 Rust SSH/SFTP + JobRunner，harness 改造只在本项目内完成。
- [ ] **P0-03 Baseline 记录**：记录当前版本的 `cargo test`、安装包大小、冷启动/内存（如已有）、一次完整 demo 的 token/耗时/失败点。
- [x] **P0-04 ADR**：
  - ADR-001：评测 harness 独立于项目数据库；
  - ADR-002：Artifact schema v1 与校验规则；
  - ADR-003：Branch 数据模型与迁移策略；
  - ADR-004：禁止生产编排器代码级自修改；
  - ADR-005：Pivot 决策的人类审批边界。
  - 已落盘：[ADR-001](adr/0001-eval-independent.md)、[ADR-002](adr/0002-artifact-v1.md)、[ADR-003](adr/0003-branch-model.md)、[ADR-004](adr/0004-no-self-modification.md)、[ADR-005](adr/0005-pivot-approval.md)。
- [x] **P0-05 评测任务模板**：冻结 `eval/tasks/<id>/` 目录结构和 JSON schema。
- [x] **P0-06 风险登记册**：建立风险表（见第 12 节），指定 owner。

### 5.2 退出条件

- 3 个领域、12 个任务清单确定；
- Artifact schema v1、Branch schema v1、Integrity check 清单评审通过；
- 当前版本 baseline 数据存档；
- 所有 ADR 合并。

**预计工作量**：4–6 人日。

---

## 6. Phase 1：评测 Harness + 完整性审计（第 1–4 周）

> 这是整个计划的地基。没有它，后续分支、策略进化、RSI 都无法判断是否有效。

### 6.1 评测 Harness

#### 6.1.1 目标

建立独立于产品数据库的 `haopaper-eval`：

- 可重复运行固定任务；
- 可用 mock/recorded 模型响应做 CI；
- 可用真实模型做夜间/发布前评测；
- 输出结构化 `result.json` 和人类可读 `report.html`；
- 与 baseline 比较，阻止回归。

#### 6.1.2 目录结构

```text
eval/
├── README.md
├── schema/
│   ├── task.schema.json
│   └── result.schema.json
├── tasks/
│   ├── sig-001-evidence-locate/
│   │   ├── task.json
│   │   ├── rubric.md
│   │   ├── input/
│   │   ├── expected/
│   │   └── checks/
│   └── ...
├── fixtures/
│   ├── models/              # 录制的模型响应，按请求 hash 索引
│   └── workspaces/          # 最小可复用项目快照
├── baselines/
│   └── v0.1.0.json
└── src/                     # Rust crate: haopaper-eval
```

#### 6.1.3 `task.json` 字段

```json
{
  "schema_version": 1,
  "id": "sig-001",
  "domain": "signal_processing",
  "title": "从论文中定位并绑定一条证据",
  "goal": "...",
  "mode": "mock",
  "allowed_tools": ["read_pdf", "search_literature"],
  "time_limit_seconds": 900,
  "model_profile": "eval-default",
  "seed": 42,
  "expected_artifacts": ["evidence_claim"],
  "checks": ["evidence_quote_match", "source_ref_resolves", "no_orphan_claim"],
  "rubric": "rubric.md"
}
```

#### 6.1.4 Runner

- 新增 crate `haopaper-eval`（workspace member，不依赖 Tauri）。
- 直接调用 `Engine`/`Store` 的库 API，使用临时工作区；不启动 UI。
- `--mode mock`：从 `fixtures/models` 读取录制响应；请求 hash 不匹配则失败。
- `--mode live`：读取单独的 eval 配置/凭据；不写入产品数据库；结果只落 `eval/runs/`。
- `--task <id>`、`--domain <d>`、`--all`、`--compare <baseline>`。
- 每个任务在独立临时目录运行；结束后保留失败现场（日志、数据库、artifact），成功现场可配置清理。

#### 6.1.5 指标

| 指标 | 定义 | 目标 |
| --- | --- | --- |
| `task_success` | rubric 全部通过 | baseline 建立后不下降 |
| `evidence_integrity` | 无孤立 claim / 无缺失 receipt | 100% critical checks |
| `citation_validity` | 引用可解析且身份匹配 | ≥ 98%（目标，按基线校准） |
| `proof_status_accuracy` | `proved` 必须有 proof | 100% |
| `reproduction_rate` | 同 manifest 重跑结果在容差内 | ≥ 90%（确定性任务） |
| `novelty_false_positive` | 把已知工作判为新 | 越低越好，按任务标注 |
| `cost_tokens` / `duration` | 每次任务 token 与墙钟 | 记录，不设总量上限 |
| `failure_taxonomy` | 失败归因 | 每次失败必须有一类 |

#### 6.1.6 评测任务清单（首版 12 个）

| ID | 领域 | 任务 | 关键检查 |
| --- | --- | --- | --- |
| SIG-001 | 信号处理 | 从论文定位一条可引用证据 | quote/source_ref |
| SIG-002 | 信号处理 | 复现一个简单仿真并绑定结果 | manifest/receipt |
| SIG-003 | 信号处理 | 识别 baseline 并比较 | baseline_ref |
| ML-001 | 机器学习 | 从摘要提取主张与限制 | claim/limitation |
| ML-002 | 机器学习 | 复现一个小实验 | seed/result |
| ML-003 | 机器学习 | 识别数据泄漏/不公平比较 | rubric |
| OPT-001 | 优化/统计 | 理论假设与证明义务 | proof_status |
| OPT-002 | 优化/统计 | 反例检查 | falsifier |
| OPT-003 | 优化/统计 | 数值结果与报告一致性 | number_ref |
| GEN-001 | 通用 | 新颖性检索（已知重叠） | novelty label |
| GEN-002 | 通用 | 负结果保留 | dead_end |
| GEN-003 | 通用 | 导出完整性 | artifact validator |

> 首版任务偏“可判定”，不追求覆盖所有科研能力；后续按失败 taxonomy 扩展。

#### 6.1.7 验收

- [x] `cargo run -p haopaper-eval -- --all --mode mock` 15/15 可执行；
- [x] 结果 JSON 通过 schema 校验；
- [x] baseline 文件生成，`--compare` 能报告回归；
- [x] CI 增加 mock eval job（PR 必跑）；
- [ ] live eval 只手动/夜间触发，不阻塞 PR；
- [x] 评测数据许可证记录在 `eval/README.md`。

**预计工作量**：10–14 人日。

---

### 6.2 完整性审计（Integrity Audit）

#### 6.2.1 目标

在 `ResearchPackage` 完成/导出前，自动检查研究结论是否真正绑定到执行证据。

新增模块：`crates/integrity`（或 `crates/report/src/integrity.rs`，若不想新增 crate）。  
输出：`IntegrityReport`，并作为 `Record(kind="integrity_report")` 持久化。

#### 6.2.2 检查项

| ID | 检查 | 失败级别 | 规则 |
| --- | --- | --- | --- |
| INT-001 | claim → result | critical | 经验性 claim 必须引用 `simulation_result`/`measurement`，且结果有 `attempt_id` |
| INT-002 | proof status | critical | `proved` 必须有非空 proof + 独立 review；`partially_proved` 必须有 obligations |
| INT-003 | citation identity | critical | `prior_work` 必须有可解析 DOI/标题/来源；报告引用必须命中已核验记录 |
| INT-004 | numeric consistency | critical | claim/report 中的数值必须能绑定到 result metric（路径或 metric_ref） |
| INT-005 | run receipt | critical | 每个“已运行”必须有 `run_id`、`attempt_id`、退出状态、环境 revision、seed |
| INT-006 | artifact links | major | 导出中的文件链接必须存在且 hash 匹配 |
| INT-007 | dead-end retention | major | 被剪枝/失败分支不得从 artifact 中消失 |
| INT-008 | secret/path leakage | critical | 不包含凭据、绝对用户路径、内部实例 ID |
| INT-009 | revision consistency | critical | 引用的 record/revision 必须存在且属于当前研究修订或显式历史 |
| INT-010 | export manifest | critical | manifest 文件列表与 hash 完整 |

#### 6.2.3 数据合同

```rust
pub struct IntegrityFinding {
    pub check: String,        // INT-001
    pub severity: Severity,   // Critical/Major/Minor
    pub message: String,
    pub record_refs: Vec<ObjectRef>,
    pub artifact_refs: Vec<ObjectRef>,
    pub remediation: String,
}

pub struct IntegrityReport {
    pub id: String,
    pub project_id: String,
    pub run_id: String,
    pub research_revision: u32,
    pub created_at: String,
    pub findings: Vec<IntegrityFinding>,
    pub passed: bool,         // no Critical
}
```

#### 6.2.4 集成点

- `finalization.rs` 的 `export_project` 前调用 audit；
- `ResearchPackage` Gate 增加 `integrity_report` 作为必需 evidence；
- 若 Critical：任务失败，返回 `integrity_failed` 错误码和 finding 列表；
- 若 Major：允许导出但标记 `degraded`，UI 显示；
- UI 新增“完整性”面板，按 severity 分组，支持跳到记录。

#### 6.2.5 负向测试夹具

- 无 result 的 claim；
- `proved` 但 proof 为空；
- 引用不存在的 DOI/记录版本；
- 报告数字与 result JSON 不一致；
- 运行没有 receipt；
- artifact 缺文件/hash 不匹配；
- 导出包含绝对路径/密钥；
- 删除 dead-end 分支。

#### 6.2.6 验收

- [x] 8 个负向 fixture 全部被对应 check 拦截；
- [x] 干净 fixture 项目无 Critical；真实 demo 仍需人工验收。
- [x] 导出包包含 `integrity_report.json`；
- [x] `integrity_failed` 错误码可在 UI 展示；记录定位仍为报告文本。
- [x] 审计本身不修改原始记录，只新增 report。

**预计工作量**：8–10 人日。

---

## 7. Phase 2：Research Artifact Protocol（第 5–8 周）

### 7.1 目标

把当前“报告导出”升级为 **机器可读、可校验、可被另一个 agent 消费**的研究 artifact。参考 ARA 的四层结构，但不照搬文件命名。

### 7.2 Artifact 目录

```text
<artifact>/
├── PAPER.md                     # 根清单（~200 tokens）：范围、索引、状态
├── manifest.json                # schema_version、文件 hash、record refs
├── logic/
│   ├── claims.md                # claim id、statement、status、refs
│   ├── experiments.md           # experiment id、purpose、conditions、refs
│   ├── related_work.md          # 已核验 prior work 与差异
│   └── assumptions.md
├── trace/
│   └── exploration_tree.json    # 分支/尝试/失败/剪枝理由
├── evidence/
│   ├── tables/
│   ├── figures/
│   └── receipts/                # run receipt、环境、seed、hash
├── src/
│   ├── theory/
│   ├── simulation/
│   └── configs/
└── integrity_report.json
```

### 7.3 Schema v1

`manifest.json` 至少包含：

```json
{
  "schema_version": 1,
  "artifact_id": "...",
  "project_id": "...",
  "run_id": "...",
  "research_revision": 3,
  "created_at": "...",
  "files": [{"path": "...", "sha256": "...", "kind": "..."}],
  "records": [{"id": "...", "revision": 1, "kind": "..."}],
  "claims": [{"id": "...", "experiment_refs": [], "evidence_refs": []}],
  "integrity_report_ref": {"id": "...", "revision": 1}
}
```

`claims.md` / `experiments.md` 使用带稳定 ID 的 Markdown 表格或 fenced JSON，保证可解析；不要依赖自由散文。

### 7.4 导出与校验

- 新增 `crates/artifact`：
  - `export(archive, destination) -> ArtifactManifest`
  - `validate(path) -> ValidationReport`
  - `load(path) -> Artifact`
- 导出是确定性的：排序稳定、时间戳来自快照、路径相对、无凭据。
- 保留现有 HTML/Markdown 报告；artifact 是新增的 canonical 格式，不破坏现有用户。
- `ExportProject` 命令增加 `format: "report" | "artifact" | "both"`（默认 both）。
- UI “成果资料”增加 artifact 路径、校验状态、打开 `PAPER.md`。

### 7.5 验收

- [x] 任一完成项目可导出 artifact；
- [x] `artifact validate` 对缺文件、坏 hash、孤立 claim、错误 ref 报错；
- [x] 重新导出除时间戳外字节级稳定（或明确记录非确定性字段）；
- [x] 现有 HTML/Markdown 导出测试不回归；
- [x] README/ADR 记录 schema 和迁移策略。

**预计工作量**：10–12 人日。

---

## 8. Phase 3：假设树与 held-out 评估（第 9–12 周）

> 这是最大的结构性改动。完整树 UI 是必做项；不接受只做 CLI 或隐藏入口。

### 8.1 数据模型

迁移 `004_branches.sql`：

```sql
CREATE TABLE branches (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL,
  run_id TEXT NOT NULL,
  parent_id TEXT,
  title TEXT NOT NULL,
  hypothesis TEXT NOT NULL,
  falsifier TEXT NOT NULL,
  status TEXT NOT NULL,          -- proposed/active/blocked/pruned/merged/archived
  research_revision INTEGER NOT NULL,
  score REAL,
  metric TEXT,
  data TEXT NOT NULL,            -- ResearchBranch JSON
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE INDEX branches_project ON branches(project_id, run_id);

ALTER TABLE records ADD COLUMN branch_id TEXT;
ALTER TABLE tasks ADD COLUMN branch_id TEXT;
ALTER TABLE artifacts ADD COLUMN branch_id TEXT;
```

- 旧项目迁移：创建 root branch，`branch_id` 为空的记录/任务归 root。
- `ResearchBranch` 字段：id、project/run、parent、children、title、hypothesis、falsifier、status、score/metric、dev/test split ref、evidence refs、merge/prune reason、created/updated。
- 分支状态机：`proposed → active → (merged | pruned | blocked | archived)`；`blocked` 可回 `active`。
- 迁移复用 `Store::open` 的 staging-copy 流程：先复制数据库、执行 004、`PRAGMA integrity_check` + `foreign_key_check`，通过后再替换；失败保留原库和 `upgrades/` 副本。
- 回滚：保留 v3 数据库副本；若 004 失败，应用启动回退到副本，并记录 `migration_failed` 事件。迁移不得删除已有记录/任务/artifact。

### 8.2 命令合同

新增：

- `BranchTree { project_id }`
- `CreateBranch { project_id, parent_id, title, hypothesis, falsifier }`
- `UpdateBranch { project_id, branch_id, patch }`
- `ActivateBranch { project_id, branch_id }`
- `PruneBranch { project_id, branch_id, reason }`
- `MergeBranch { project_id, branch_id, decision_id }`
- `CompareBranches { project_id, branch_ids }`

### 8.3 执行纪律

- 每个 branch 有独立的仿真 manifest/结果；共享只读 baseline。
- `dev` 用于迭代，`test` 只在 merge 前运行一次；test 结果写入 branch evidence。
- merge 条件：
  1. held-out metric 超过当前 trunk 至少 `merge_margin`；
  2. integrity audit 无 Critical；
  3. 人类 pivot 决策通过；
  4. 可复现（同 manifest 重跑通过）。
- Phase 3 只实现 `merge_branch` / `prune_branch` 两种最小 pivot；`change_theory`、`expand_scope`、`export_complete` 在 Phase 4 接入。最小 pivot 仍必须持久化决定和理由，不能直接改状态。
- 剪枝必须写 reason 和失败证据；不得删除记录。
- 回填：子分支结果生成 `insight` record，父分支引用；UI 可在树上查看。

### 8.4 UI

- 新增“研究分支”页：树/列表、状态、分数、evidence、merge/prune 按钮。
- 对比视图：理论差异、代码 diff、结果表、integrity 状态。
- 所有 merge/prune 操作进入 Pivot 决策（见 Phase 4），不直接生效。

### 8.5 验收

- [ ] 同一项目创建 2 个分支并各自跑仿真；
- [ ] 一个分支 merge、一个 prune，历史完整；
- [x] merge 前必须通过 held-out、integrity 和最小 pivot 决策；
- [x] 旧项目迁移后 root branch 可见，原记录不丢；
- [x] 导出 artifact 的 `trace/exploration_tree.json` 包含分支树和 dead ends；
- [x] 分支操作不会破坏现有 Stage 状态机。

**预计工作量**：18–24 人日（含迁移、UI、测试）。

---

## 9. Phase 4：HITL Pivot + Policy Archive（第 13–16 周）

### 9.1 HITL Research Manager

#### 9.1.1 Pivot 类型

| Pivot | 触发 | 默认策略 |
| --- | --- | --- |
| `kill_branch` | 连续失败/负结果 | 人类确认 |
| `merge_branch` | held-out 达标 | 人类确认 |
| `change_theory` | 理论假设被反驳/修订 | 人类确认 |
| `expand_scope` | 模型建议扩大目标 | 人类确认 |
| `export_complete` | 导出“完成” | 人类确认 |
| `resume_unknown` | 未知结果重试 | 人类确认（已有机制） |

#### 9.1.2 数据模型

`pivot_decisions` 表：

```sql
CREATE TABLE pivot_decisions (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL,
  run_id TEXT NOT NULL,
  kind TEXT NOT NULL,
  status TEXT NOT NULL,        -- pending/approved/rejected/cancelled
  proposal TEXT NOT NULL,      -- options, evidence, model recommendation
  decision TEXT,               -- human choice
  reason TEXT,
  created_at TEXT NOT NULL,
  decided_at TEXT
);
```

#### 9.1.3 合同

新增命令：

- `PivotRequests { project_id }`
- `PivotDetail { project_id, decision_id }`
- `ResolvePivot { project_id, decision_id, choice, reason }`

`TaskStatus` 增加 `AwaitingDecision`（序列化为 `AWAITING_DECISION`）；旧数据不受影响。

#### 9.1.4 行为

- 高风险任务进入 `AwaitingDecision`，不自动继续。
- UI 显示：选项、证据、代价、模型建议、反对证据；不允许只显示“建议通过”。
- 决策持久化，重启后仍等待；不自动过期批准。
- 决策写入 audit event，导出时包含 `decisions/`。
- 低风险动作（例如重跑失败任务）可按配置自动。

#### 9.1.5 验收

- [x] merge/prune 在 UI/eval 走 pending 队列并由批准执行；change_theory/expand_scope/export_complete/resume_unknown 进入 pending 队列。
- [x] 决策可追溯、可恢复；
- [x] 拒绝后保留原状态和理由；
- [x] 无“超时自动通过”。

### 9.2 Policy / Skill Archive

#### 9.2.1 目标

把 prompt、路由、上下文策略、工具策略、skill 变成**版本化、可评测、可回滚**的对象。只做 inference-time 策略，不动模型权重和生产代码。

#### 9.2.2 数据模型

```sql
CREATE TABLE policy_variants (
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL,            -- prompt/route/context/tool/skill
  name TEXT NOT NULL,
  version INTEGER NOT NULL,
  parent_id TEXT,
  content TEXT NOT NULL,         -- JSON/Markdown
  content_hash TEXT NOT NULL,
  status TEXT NOT NULL,          -- draft/evaluated/promoted/retired
  eval_run_id TEXT,
  metrics TEXT,                  -- JSON
  created_at TEXT NOT NULL,
  promoted_at TEXT
);
```

#### 9.2.3 流程

```text
draft → eval harness → evaluated → human approve → promoted → active
                              └→ rejected → retired
```

- 首版只支持 3 类：
  1. theory system prompt；
  2. context compaction policy（保留证据规则）；
  3. simulation code prompt。
- 每次评测必须记录 baseline 对比、失败 case、token/耗时。
- 晋升需要人类确认；可一键回滚到上一 promoted。
- 不做自动代码修改、不做在线自我重写。

#### 9.2.4 验收

- [ ] 两个 prompt 变体在同一 eval 任务集上比较；
- [x] 晋升后新任务使用新版本，旧任务保留原版本（theory/simulation 记录 policy_id）。
- [x] 回滚可用；
- [x] 评测结果可查；diff 未做。

**预计工作量**：10–12 人日（HITL 5–6，Policy 5–6）。

---

## 10. Phase 5：收敛与可选试点（第 17–18 周）

### 10.1 必做

- [x] 全量回归：`fmt`、`clippy`、native tests、Windows check、eval mock；
- [ ] 性能/资源基线：大项目树/快照/导出 14 ms；Windows 冷启动/内存待测。
- [ ] 安全审查：路径/凭据/导出/secret 已查；prompt injection 与数据许可待人工确认。
- [x] 文档：用户手册、artifact schema、eval 使用说明、pivot 操作说明；
- [x] 迁移演练：v2 → v7 数据库测试通过；旧项目打开/导出由 fixture 覆盖。
- [x] 发布说明与已知限制。

### 10.2 远程操作边界（已决定：不引入外部 agent）

- 继续使用现有 Rust SSH/SFTP + JobRunner；不嵌入 Pi、OpenCode 或 DeepSeek Harness。
- Windows 端不增加 Node/Bun 运行时，不新增外部 sidecar 安装包。
- 远程修复能力若以后需要，按“原生 Rust 窄工具循环”单独立项：只读日志、补丁提议、白名单命令、作业提交；不把通用 shell 交给模型。
- 现有 `tool_trace`、人工批准、路径/凭据边界继续复用。

---

## 11. 详细任务清单（按工作流）

### 11.0 工作量汇总

| 工作流 | 人日 | 依赖 |
| --- | --- | --- |
| 评测 harness | 10–14 | Phase 0 schema |
| 完整性审计 | 8–10 | 无（可与 eval 并行） |
| Artifact v1 | 10–12 | integrity report 格式 |
| 分支/held-out | 18–24 | 迁移 v4、pivot 最小版 |
| HITL Pivot | 5–6 | 分支状态机 |
| Policy Archive | 5–6 | eval harness |
| 硬化/文档/发布 | 10–14 | 全部 |
| **合计** | **66–86** | |

> 若单人全职，按 1.5 倍日历周期排期。

### 11.1 基础设施

- [x] 新增 `crates/eval`、`crates/integrity`、`crates/artifact`（或合并为 `crates/research-qa`，避免 crate 爆炸）。
- [ ] 更新 workspace `Cargo.toml`、CI、`rust-toolchain`。
- [x] 迁移 v4–v7：branches、pivot_decisions、policy_variants、branch_id。
- [x] 事件类型：`integrity_completed`、`branch_changed`、`pivot_requested`、`pivot_resolved`、`policy_promoted`。
- [ ] 日志 span 增加 `branch_id`、`eval_run_id`、`integrity_report_id`。
- [ ] 诊断包包含 eval/artifact 摘要（脱敏）。

### 11.2 后端

- [x] `IntegrityAuditor` + 11 个 check + fixtures。
- [x] `ArtifactExporter` + validator + schema。
- [x] `BranchService`：CRUD、状态机、tree、merge/prune。
- [ ] `PivotService`：create/decide/list、等待状态、恢复。
- [x] `PolicyService`：draft/evaluate/promote/rollback。
- [ ] `Engine` 调度：branch-scoped task、held-out gate、pivot block。
- [x] 错误码：`integrity_failed`、`pivot_required`、`artifact_invalid` 已接入；`branch_blocked`/`eval_regression` 仍用操作错误。
- [ ] 保持旧命令兼容；新字段 `#[serde(default)]`。

### 11.3 前端

- [x] “完整性”面板：findings、severity、跳转记录。
- [x] “研究分支”页：树、状态、分数、compare、merge/prune（理论/代码 diff 未做）。
- [ ] “决策”弹窗：选项、证据、反对意见、理由。
- [ ] “评测”页（只读）：最近 eval、baseline 对比、失败 case。
- [x] “策略”页：版本、评测、晋升/回滚（diff 未做）。
- [x] 导出页：artifact 路径、校验状态、打开 PAPER.md。
- [ ] 无障碍：键盘操作、焦点管理、状态播报。

### 11.4 测试

- [ ] 单元：integrity 10 checks、artifact validator、branch 状态机、pivot 状态机、policy 晋升。
- [ ] 集成：旧项目迁移、双分支、merge/prune、导出/重导入、pivot 恢复。
- [ ] 负向：8 个损坏 fixture、非法分支操作、越权 pivot、artifact 路径穿越。
- [ ] E2E：桌面 smoke + 导出打开 + 分支页面 + 决策弹窗。
- [ ] 评测：12 任务 mock CI；live 手动。
- [ ] 性能：100 分支/1000 记录下的树加载与导出。

### 11.5 文档

- [x] `docs/artifact-schema.md`
- [x] `docs/eval-guide.md`
- [x] `docs/branch-model.md`
- [x] `docs/pivot-policy.md`
- [x] `docs/policy-archive.md`
- [x] ADR-001…005
- [x] README 更新“研究可靠性”章节

---

## 12. 风险与缓解

| 风险 | 影响 | 概率 | 缓解 |
| --- | --- | --- | --- |
| 评测集过拟合 | 高分但真实能力不升 | 高 | 保留 held-out 任务；定期换题；记录污染；不以单一分数决策 |
| 评测数据许可证 | 无法分发/训练污染 | 中 | 只用公开/合成数据；不把受限数据提交仓库；eval 独立目录 |
| 分支树改动过大 | 延期/回归 | 高 | 先做双分支最小版；迁移可回滚；保留旧 API |
| 迁移丢数据 | 用户信任受损 | 中 | 迁移前备份、staging 副本、完整性检查、回滚脚本 |
| Integrity 误报 | 阻塞正常导出 | 中 | Critical/Major 分级；可人工 override 但记录理由；fixtures 校准 |
| Pivot 过多 | 自动化体验下降 | 中 | 只在高风险 pivot 拦截；低风险自动；可配置 |
| Policy 评测成本高 | 评测时间长 | 中 | mock 优先；live 夜间；按任务采样 |
| 未来远程 operator 权限 | 安全事件 | 低 | 单独立项；容器、白名单、无宿主凭据、人类批准、审计 |
| 范围蔓延 | 18 周无法收敛 | 高 | 本计划“不做”清单；Phase gate；每月 scope review |
| 单人维护负担 | 文档/测试腐化 | 中 | CI 强制；fixtures 复用；ADR |

---

## 13. 质量门与发布标准

### 13.1 每个 PR

- `cargo fmt --check`
- `cargo clippy --workspace --all-targets -- -D clippy::correctness`
- 相关 crate 测试
- 若改 schema：迁移测试 + 旧项目 fixture
- 若改导出：artifact validator + 快照测试

### 13.2 每个 Phase

- 功能 demo（不是仅单测）
- 负向测试通过
- 文档/ADR 更新
- 性能无明显回归（记录数字）
- 安全审查清单

### 13.3 发布门

- [x] 19 个 eval 任务可重复执行；与 baseline 比较无意外回归；
- [x] 导出 artifact 100% 通过 validator；
- [x] Integrity Critical = 0（正常项目）；
- [x] 旧项目迁移演练通过（v2 → v7 测试）；
- [ ] Windows 安装包可启动、导出可打开；
- [ ] 无 P0/P1 未关闭缺陷；
- [x] 已知限制写入 release notes。

### 13.4 建议的验收命令

```bash
# 代码质量
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D clippy::correctness
cargo test --workspace --locked

# 评测（mock，PR/发布门）
cargo run -p haopaper-eval -- --all --mode mock
cargo run -p haopaper-eval -- --compare eval/baselines/v0.1.0.json

# Artifact
cargo run -p haopaper-artifact -- validate <artifact-dir>

# 旧项目迁移（fixture）
cargo test -p haopaper-storage --test migrations
cargo test -p haopaper-storage --test workspace branch_

# 桌面 smoke（Windows）
node scripts/desktop-smoke.mjs
```

> 命令名以实际 crate/bin 命名为准；在 Phase 0 冻结 CLI 名称，避免文档与实现漂移。

---

## 14. 关键指标（发布后跟踪）

| 指标 | 采集方式 | 目标 |
| --- | --- | --- |
| Integrity Critical 率 | `integrity_report` | 0（导出包） |
| Citation validity | eval + 导出检查 | ≥98% |
| Proof status error | eval | 0 |
| Reproduction rate | eval 重跑 | ≥90%（确定性任务） |
| Eval regression | baseline compare | 不允许显著下降 |
| 分支 merge 回滚率 | audit | 记录，逐季下降 |
| Pivot 平均等待时间 | event | 记录，不设硬上限 |
| 导出失败率 | 日志 | <1%（目标） |
| 上下文溢出失败 | 日志 | 记录，逐季下降 |
| 用户手动 override 率 | audit | 记录；过高说明 Gate 设计有问题 |

> 上述为目标值，先用 3 个月建立 baseline，再决定是否写入验收。

---

## 15. 决策记录

### 15.1 已确认

1. **评测领域**：通信/信号处理、机器学习、优化/统计三个方向；每个方向 4–6 个任务。
2. **分支树范围**：做完整 UI（树、状态、分数、diff、merge/prune），不做“只做 CLI/隐藏入口”的最小版。
3. **开发分支**：直接以 `master` 为目标分支，不建立长期 feature/research 分支；每个改动可走短 PR，但最终合入主分支。
4. **Pivot 边界**：`merge_branch`、`prune_branch`、`change_theory`、`expand_scope`、`export_complete` 必须人类确认；低风险重跑可自动；不允许“超时自动通过”。
5. **外部 agent**：不引入 Pi、OpenCode、DeepSeek Harness 或任何 Node/Bun sidecar；远程操作继续使用 Rust SSH/SFTP + JobRunner，harness 改造只在本项目内完成。
6. **RSI 边界**：只做 inference-time 的 prompt/skill/route/context 策略归档与仿真代码程序进化；不做生产代码自修改，不做权重训练。
7. **首版 Policy 类型**：theory system prompt、context compaction policy、simulation code prompt 三类。

### 15.2 仍需确认

1. **评测数据**：是否允许公开论文全文/合成数据；是否接受 live eval 的 API 成本。
2. **人力/时间**：是否按 1 主程 + 0.5 测试/设计估算。
3. **公开基准**：是否接入 ScienceAgentBench/AstaBench 的外部 runner；接入哪些、以什么许可证方式。
4. **Policy 扩展**：是否在首版后加入工具选择/模型路由策略。

---

## 16. 不进入本计划的事项

- 自动论文写作、投稿、审稿回复。
- Phase 8–12 硬件设备接入。
- 模型权重训练/微调。
- 生产编排器代码级自修改。
- 多用户/云端协作。
- 把固定 Stage 状态机替换为自由 agent loop。
- 为追求 benchmark 分数而牺牲证据完整性。

---

## 17. 附录：推荐阅读顺序

1. [开源科研 Harness 与 RSI 调查](research-harness-survey.md)
2. [AI-Scientist-v3](https://github.com/SakanaAI/AI-Scientist-v3) 的六阶段与 sealed evaluation
3. [Arbor](https://github.com/RUC-NLPIR/Arbor) 的 Idea Tree、dev/test、git worktree
4. [ARA](https://github.com/ARA-Labs/Agent-Native-Research-Artifact) 的四层 artifact
5. [DGM](https://github.com/jennyzzt/dgm) / [HGM](https://github.com/metauto-ai/HGM) 的 archive/eval/promotion
6. [Into the Unknown](https://arxiv.org/abs/2610.19159) 的完整性失败分析
7. [SciPivot](https://arxiv.org/abs/2610.21082) 的科研判断人机差距
8. [ScienceAgentBench](https://github.com/OSU-NLP-Group/ScienceAgentBench) / [MLE-bench](https://github.com/openai/mle-bench) / [PaperBench](https://arxiv.org/abs/2504.01848) 的评测方法
