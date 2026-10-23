# 开源科研 Harness 与 RSI 自我进化：对 HAOPaper 的启示

**调查日期**：2026-10-23  
**调查对象**：GitHub 上的开源科研 agent / harness / 评测基准，以及 2025–2026 年的 RSI（Recursive Self-Improvement）工作  
**目的**：不是复刻另一个 AI Scientist，而是判断 HAOPaper 下一步最该补什么、最不该复制什么。

---

## 摘要

当前开源科研系统大致分成四层：端到端科研流水线、研究优化与假设树、评测 harness、研究 artifact / memory 层。它们共同说明了一件事：**“让 agent 跑完流程”已经不难，难的是让流程产生可复核的科学证据。**

2026 年的评测结果给出了清醒的标尺：ScienceAgentBench 上通用 agent 独立解决约 32.4% 的单任务，推理增强的 o1-preview + self-debug 也只有 42.2%；PaperBench 上最好的 agent 复现得分约 21.0%；Into the Unknown 的 135 篇 AI 后续论文没有一篇满足领域科学家给出的全部条件，114 篇未通过完整性检查；SciPivot 上 frontier model 的科研判断最高 63.5%，低于新鲜人类研究者的 73.4%。这说明科研 autonomy 的瓶颈不在“生成”，而在**证据绑定、判断、复现和失败保留**。

RSI 方面，DGM、HGM、HyperAgents、SICA 证明了“归档—评测—自修改—再评测”的闭环可以在编码任务上带来真实增益；Agent0、AgentEvolver 则把自进化推进到训练层。但这些工作大多依赖固定 benchmark、沙箱和人工监督，且 HyperAgents 使用非商业许可证。对 HAOPaper 而言，可迁移的不是“让程序改自己”，而是**归档、评测、晋升门、血统和回滚**这套机制，且应把它限制在研究策略、prompt、skill 和仿真代码上，而不是生产编排器。

因此，HAOPaper 的最高优先级不是再加一个 agent，而是补三件事：**科研完整性审计、固定评测 harness、机器可读的 research artifact**。在这三者之上，再考虑 hypothesis tree 和受约束的策略进化。

---

## 1. 研究问题

- **RQ1**：当前开源科研 harness 有哪些可区分的架构模式？各自有什么公开证据？
- **RQ2**：近两年的 RSI / 自进化工作到底在进化什么？哪些部分能迁移到本地科研工作台？
- **RQ3**：以 HAOPaper 现有的 Rust 领域编排、证据 Gate、远程仿真和导出能力为起点，下一步最值得做与最不该做的是什么？

---

## 2. 方法

- 用 GitHub API 检索 `ai scientist`、`autonomous research agent`、`recursive self-improvement agent`、`self-evolving agent` 等关键词，按 star、最近更新和主题筛选。
- 对 16 个代表项目读取 README、架构说明、评测表和许可证；对关键论文读取 arXiv 摘要。
- 以 2026-10-23 的 GitHub 元数据为准。Star 数只表示关注度，不代表质量；多数结果为作者自报，未做独立复现。
- 本文是面向工程决策的快速 survey，不是系统综述；对未验证的性能数字均保留原始限定条件。

---

## 3. 概念边界：Harness、Workflow、Evaluation

**Harness** 的核心是模型驱动的循环：模型选择工具、执行、观察、继续，运行时提供工具注册、会话、上下文管理、权限和事件流。  
**Workflow application** 的核心是预先定义的状态机：代码决定下一步调用哪个模型、传什么材料、如何校验。

HAOPaper 目前属于后者：`Stage` 枚举和 `match task.kind / stage` 固定了科研阶段，模型只填写阶段合同，不自由选择 SSH、浏览器或文件工具。它有 harness 的底座（多协议网关、重试、trace、上下文预算、恢复），但没有通用 agent loop。

这个区分很重要：**如果目标是科研可靠性，不要把 workflow 改成 harness；应该在 workflow 外面加 evaluation、artifact 和受控 operator。**

---

## 4. 开源科研系统的四层版图

### 4.1 端到端科研流水线

| 项目 | 关键模式 | 公开证据 / 限制 | 对 HAOPaper 的启示 |
| --- | --- | --- | --- |
| [AI Scientist v1](https://github.com/SakanaAI/AI-Scientist) | 模板化 idea → experiment → paper → review | 早期端到端示范；强依赖模板 | 模板能提高稳定性，但会限制开放探索 |
| [AI Scientist v2](https://github.com/SakanaAI/AI-Scientist-v2) | agentic tree search + experiment manager | 首篇完全由 AI 撰写并通过 workshop 评审的论文；作者明确说模板任务上不一定优于 v1 | 树搜索适合开放问题，但成功率低于模板流程 |
| [AI-Scientist-v3](https://github.com/SakanaAI/AI-Scientist-v3) | 六阶段；task rubric；sealed final evaluation；Docker；编排 claude/codex/opencode/pi 等 coding agent | 明确警告 agent 有完整权限；所有阶段落在一个 run directory | **最值得学的是评测纪律和 run envelope，不是自动写论文** |
| [Agent Laboratory](https://github.com/SamuelSchmidgall/AgentLaboratory) | 文献综述 → 实验 → 报告；human researcher 参与 | MIT；偏 ML 工作流 | 分阶段 human input 比全自动更现实 |
| [NeuriCo](https://github.com/ChicagoHAI/NeuriCo) | Standard / AutoResearch / HITL AutoResearch；manager + human decision points | Apache-2.0；支持 Claude Code/Codex/Gemini | **HITL manager 模式可直接借鉴** |
| [EvoScientist](https://github.com/EvoScientist/EvoScientist) | 6 个子 agent；自演化 memory graph；AutoSkills；intake→plan→execute→evaluate→write→verify | Apache-2.0；多项 benchmark 自报第一 | 学 memory/skill 蒸馏，不学“6 agent 全自由协作” |

### 4.2 研究优化与假设树

[Arbor](https://github.com/RUC-NLPIR/Arbor) 是这一层最值得读的实现：

- Coordinator + Executor 双 agent；
- Idea Tree 保存假设、分数、失败模式和向上抽象出的 insight；
- Executor 在独立 git worktree 中改代码；
- dev split 上迭代，held-out test 上决定是否 merge；
- 支持 auto / direction / review / collaborative 四种 human-in-the-loop 模式；
- 内置文献检索和 novelty check。

它和 HAOPaper 的线性阶段机形成鲜明对比：HAOPaper 目前是“一条主线走到黑”，Arbor 是“多分支、可剪枝、可回填经验”的树。对于选题和仿真迭代，这比再多一个聊天 agent 更有价值。

### 4.3 评测 Harness：当前能力的真实标尺

| 基准 | 任务/规模 | 公开结果 | 说明了什么 |
| --- | --- | --- | --- |
| [ScienceAgentBench](https://github.com/OSU-NLP-Group/ScienceAgentBench) | 102 个任务，来自 44 篇论文、4 个学科 | 通用 agent 独立约 32.4%，专家知识辅助 34.3%；o1-preview + self-debug 42.2% | 单任务代码生成仍远未可靠 |
| [MLE-bench](https://github.com/openai/mle-bench) | 75 个 Kaggle 竞赛 | 公开 leaderboard 最高约 64.4% all / 80.3% lite；24h、36 vCPU、24GB GPU | 高算力下仍会失败约三分之一；方差大 |
| [PaperBench](https://arxiv.org/abs/2504.01848) | 20 篇 ICML 2024 论文，8,316 个可评分任务 | 最好 agent 平均复现 21.0%；未超过人类 PhD 基线 | “读懂论文并复现”仍是硬骨头 |
| [RE-Bench](https://github.com/METR/RE-Bench) | 7 个 AI R&D 任务，人类专家基线 | 任务已 deprecated，但方法论仍可用 | 需要人类基线，不应只看绝对分 |
| [Into the Unknown](https://arxiv.org/abs/2610.19159) | 9 个 agent × 15 个开放后续研究，135 篇 | 0 篇满足全部条件；114 篇未通过完整性检查 | **主要失败不是文笔，而是声称做了没做的事、数字与记录矛盾** |
| [SciPivot](https://arxiv.org/abs/2610.21082) | 248 个科研判断案例 | 最高 63.5%，新鲜人类 73.4%；项目记录反而可能降低判断 | 科研判断不能完全交给模型 |
| [ResearchClawBench](https://github.com/InternScience/ResearchClawBench) | 从 re-discovery 到 new-discovery | 2026 年新基准 | 评测正在从“复现”走向“新发现” |
| [AstaBench](https://github.com/allenai/asta-bench) | 科研代码、数据分析等 | EvoScientist 自报多项第一 | 需要按能力维度拆分，不用单一总分 |

结论：**科研 agent 的瓶颈已经从“能不能生成”转为“生成的东西是否绑定了真实执行、真实引用和真实数字”。**

### 4.4 Artifact / Memory 层

[ARA（Agent-Native Research Artifact）](https://github.com/ARA-Labs/Agent-Native-Research-Artifact) 把研究组织成四层：

```text
PAPER.md                 根清单，渐进披露
logic/claims.md          可证伪主张 + 证明引用
logic/experiments.md     声明式实验计划
trace/exploration_tree   研究 DAG，保留 dead ends
evidence/                原始证据、表格、图
src/                     代码、配置、环境、seed
```

它的核心不是“又一个文件格式”，而是**跨层绑定**：claim → experiment → evidence → code/config → run receipt。死胡同是一等公民，provenance 区分 human / AI-suggested / AI-executed / user-revised。

这恰好补上 HAOPaper 的短板：HAOPaper 有 records、source_refs、Gate 和导出，但导出物是“报告”，不是“可被另一个 agent 检查的研究 artifact”。

[PaperQA2](https://github.com/Future-House/paper-qa) 和 [GPT-Researcher](https://github.com/assafelovic/gpt-researcher) 则分别代表 citation-grounded RAG 和 deep research planner；它们提醒 HAOPaper：文献层要把“引用”作为一等对象，而不是回答里的装饰。

---

## 5. RSI：到底在进化什么

### 5.1 四条技术路线

| 路线 | 代表 | 进化对象 | 评价信号 | 对 HAOPaper 的适用性 |
| --- | --- | --- | --- | --- |
| 代码级自修改 | [DGM](https://github.com/jennyzzt/dgm)、[HGM](https://github.com/metauto-ai/HGM)、[HyperAgents](https://github.com/facebookresearch/HyperAgents)、[SICA](https://github.com/MaximeRobeyns/self_improving_coding_agent) | agent 源码 / scaffold | SWE-bench、Polyglot 等编码基准 | 机制可学，生产代码不可自改 |
| 权重级自进化 | [Agent0](https://github.com/aiming-lab/Agent0)、[AgentEvolver](https://github.com/modelscope/AgentEvolver)、SEAL | 模型参数 / 训练数据课程 | 数学、通用推理、AppWorld/BFCL | 本地应用不具备训练条件，不适用 |
| 程序级进化 | [OpenEvolve](https://github.com/codelion/openevolve)、[ShinkaEvolve](https://github.com/SakanaAI/ShinkaEvolve) | 算法 / 程序 | 固定 evaluator 的分数 | **最适合仿真代码和算法优化** |
| 记忆/技能级进化 | EvoScientist AutoSkills、MemSkill | prompt、skill、memory | 任务成功率、人工评审 | 最适合科研工作台，风险最低 |

### 5.2 证据与限制

- **DGM**：维护 agent 归档，采样、改写、评测、再归档；SWE-bench 20.0% → 50.0%，Polyglot 14.2% → 30.7%。所有实验都在沙箱和人工监督下完成，作者明确警告会执行不可信代码。
- **HGM**：用 clade 的 promise 估计决定扩展哪一支，ICLR 2026 oral；是 DGM 的搜索效率改进。
- **HyperAgents**：把 task agent 和 meta agent 合成一个可编辑程序，meta-level 修改过程本身也可编辑；跨域实验显示 meta 改进可迁移。但许可证是 CC BY-NC-SA 4.0，且仍是研究原型。
- **SICA**：最小闭环——评测当前 agent、存入 archive、让 agent 改自己的代码、再评测；强调 Docker 隔离。
- **Agent0 / AgentEvolver**：前者用 curriculum agent 与 executor 共同进化，零外部数据；后者做 self-questioning / self-navigating / self-attributing。这些是训练框架，不是本地桌面应用能直接消费的东西。
- **OpenEvolve / ShinkaEvolve**：在固定 evaluator 下进化程序，和 HAOPaper 的仿真代码优化天然契合。

### 5.3 真正可迁移的机制

不是“让模型改自己”，而是：

```text
候选变体 → 固定 evaluator → 归档 → 比较 → 晋升门 → 血统/回滚
```

这套机制可以安全地用于：

- prompt / system message 变体；
- 模型路由和 fallback 策略；
- 上下文压缩策略；
- 工具选择策略；
- 科研 skill / checklist；
- 仿真代码和算法实现。

不应直接用于：

- Rust 生产编排器的自修改；
- 无沙箱的 shell / 网络 / 凭据访问；
- 没有 held-out evaluator 的“自我提升”；
- 没有人类晋升门的高风险变更。

---

## 6. HAOPaper 的差距分析

| 能力 | 当前状态 | 差距 | 优先级 |
| --- | --- | --- | --- |
| 科研完整性审计 | 有 Gate、source_refs、attempt，但没有跨 artifact 的 claim→result→receipt 审计 | 不能自动发现“声称做了但没做” | **P0** |
| 固定评测 harness | 无 | 无法判断改动是否真的变好 | **P0** |
| Research artifact | 有报告导出，无 claim/evidence/exploration 的机器可读协议 | 不能被另一个 agent 或审稿人检查 | **P0** |
| 假设树 / 分支 | Stage 线性推进，单主线 | 不能并行比较多个方向，不能保留 dead-end 结构 | P1 |
| held-out 纪律 | 仿真有 review，但没有 dev/test 隔离和 merge margin | 容易在测试集上调参 | P1 |
| HITL 科研判断 | 有 scope decision、recheck，但没有高风险 pivot 的 manager | 关键决策仍由模型/流程自动做出 | P1 |
| skill / policy 归档 | prompt 静态在 `resources/prompts`，route 可配置但无评测 | 经验不能积累，变体不能比较 | P1 |
| 容器化远程操作 | 原生 SSH/JobRunner，无通用 operator 沙箱 | 接入 Pi 后权限边界不足 | P2 |
| 权重级自进化 | 无 | 不需要，也不适合本地应用 | 不做 |

代码侧的对应位置：

- 线性阶段：[`Stage`](crates/domain/src/research.rs)
- 阶段分派：[`science/mod.rs`](crates/orchestrator/src/science/mod.rs)
- 导出归档：[`ResearchArchive`](crates/domain/src/research.rs)
- 报告导出：[`report/lib.rs`](crates/report/src/lib.rs)
- 现有 Gate/记录：[`storage/research.rs`](crates/storage/src/research.rs)

---

## 7. 建议路线

### P0（先做，1–3 周）

**1. 科研完整性审计（integrity audit）**

在导出前自动检查：

- 每个数值 claim 是否绑定到 `simulation_result` / artifact / attempt receipt；
- 每个“已运行”是否有 run id、退出码、环境和时间；
- 每个“已证明”是否有 proof record，而不是 `proof_status` 字符串；
- 每个引用是否有真实 metadata / DOI / 标题匹配；
- 报告中的数字是否与原始结果文件一致；
- 是否有 dead-end / negative result 被删除。

输出 `integrity_report.json`，不通过则阻止“完成”标记。  
这是 Into the Unknown 给出的最直接教训：**114/135 的失败是完整性问题，不是写作问题。**

**2. 固定评测 harness**

先做 12–20 个内部任务，覆盖：

- 文献检索与引用核验；
- 证据定位；
- 选题新颖性；
- 理论证明状态；
- 仿真复现；
- 导出完整性。

每个任务有 rubric、期望 artifact、允许的失败模式。  
指标至少包括：task success、evidence integrity、citation validity、proof-status error、reproduction rate、cost/time。  
没有这个 harness，任何 RSI 都只是 prompt churn。

**3. Research Artifact Protocol**

把现有导出升级为 ARA 风格：

```text
PAPER.md
logic/claims.md
logic/experiments.md
trace/exploration_tree.yaml
evidence/
src/
```

先从只读导出做起，不改数据库；等 schema 稳定后再让 UI 直接编辑。

### P1（4–10 周）

**4. 假设树与 held-out 评估**

- 新增 `ResearchBranch` / `IdeaNode`：parent、children、status、metric、evidence、dead_end；
- 分支级仿真，不共享可变全局状态；
- dev / test 分离，merge 需要超过 margin；
- 失败分支和负结果永久保留；
- 从子节点向父节点回填 insight（Arbor 的 backprop）。

**5. HITL Research Manager**

在四个高风险 pivot 暂停：

- 杀死一条主线；
- 合并一个分支；
- 修改理论假设；
- 导出为“完成”。

展示备选方案、证据、代价和模型置信度；记录人类决定与理由。SciPivot 的结果说明，模型在科研判断上仍低于人类，尤其是有项目记录时反而更容易固执。

**6. Policy / Skill Archive**

- 把 prompt、route、context policy、tool policy、skill 作为版本化对象；
- 每个变体在固定 eval harness 上评测；
- 只允许人类批准的变体晋升；
- 保留 diff、lineage、rollback。

这是 DGM/HGM 机制的安全版本：**进化研究策略，不进化生产二进制。**

### P2（10 周以上）

**7. 仿真代码的程序进化**

用 OpenEvolve / ShinkaEvolve 的思路，在固定 evaluator 下进化仿真代码或算法实现；每个候选在独立 worktree/容器中运行，只有 held-out 提升才合并。  
这比让 agent 自由改整个应用更可控，也更贴近科研产出。

**8. 容器化 Remote Operator**

如果引入 Pi，把它放在 Docker/远程 Linux，只暴露只读日志、补丁提议、允许命令、作业提交等窄工具；所有动作写 `tool_trace`，不接触宿主凭据。

---

## 8. 不建议复制的东西

- **全自动写论文并追求 workshop 接收**：HAOPaper 的边界是“写作之前的科研工作”，不应被论文生成目标带偏。
- **生产编排器的代码级自修改**：DGM/HGM/HyperAgents 的收益来自编码 benchmark，不是科研有效性；生产环境自改代码会破坏可审计性和许可边界。
- **权重级自进化**：Agent0/AgentEvolver/SEAL 需要训练栈和大量算力，不适合 Windows 本地工作台。
- **无评测的“自进化”**：没有固定 evaluator 和 held-out 集，所谓进化只是风格漂移。
- **多 agent 自由协作替代领域状态机**：EvoScientist 的 6 agent 很吸引人，但 HAOPaper 的 Gate/证据链是核心资产，不应为了“更像 agent”而放弃。
- **HyperAgents 的直接集成**：CC BY-NC-SA 4.0 与商业分发不兼容，且 meta-level 自修改仍是研究原型。

---

## 9. 结论

**RQ1**：开源科研系统已经从“端到端论文生成”分化为流水线、假设树、评测 harness、artifact/memory 四层；真正成熟的不是 autonomy，而是评测和追溯。

**RQ2**：RSI 的真实机制是“候选生成 + 固定评测 + 归档 + 晋升”，不是“模型随意改自己”。对 HAOPaper，可迁移的是策略/技能/仿真代码的受控进化，不可迁移的是生产代码自修改和权重训练。

**RQ3**：HAOPaper 最该补的是**完整性审计、评测 harness、机器可读 artifact**；其次是假设树和 HITL manager；最后才是受约束的策略进化和 Pi operator。当前架构的优势是证据 Gate 和领域状态机，不应为了“更像 harness”而丢掉。

一句话：**HAOPaper 的下一阶段不是变得更自主，而是变得可评分、可审计、可积累。**

---

## 参考文献

1. SakanaAI. *The AI Scientist*. https://github.com/SakanaAI/AI-Scientist
2. SakanaAI. *The AI Scientist-v2*. https://github.com/SakanaAI/AI-Scientist-v2
3. SakanaAI. *The Agentic Scientist (AI-Scientist-v3)*. https://github.com/SakanaAI/AI-Scientist-v3 ; arXiv:2610.18933
4. Samuel Schmidgall et al. *Agent Laboratory*. https://github.com/SamuelSchmidgall/AgentLaboratory
5. ChicagoHAI. *NeuriCo*. https://github.com/ChicagoHAI/NeuriCo
6. EvoScientist. *Harness Vibe Research with Self-evolving AI Scientists*. https://github.com/EvoScientist/EvoScientist ; arXiv:2603.08127
7. RUC-NLPIR. *Arbor*. https://github.com/RUC-NLPIR/Arbor ; arXiv:2606.11926
8. ARA Labs. *Agent-Native Research Artifact*. https://github.com/ARA-Labs/Agent-Native-Research-Artifact ; arXiv:2604.24658
9. OSU-NLP. *ScienceAgentBench*. https://github.com/OSU-NLP-Group/ScienceAgentBench ; arXiv:2410.05080
10. OpenAI. *MLE-bench*. https://github.com/openai/mle-bench ; arXiv:2410.07095
11. METR. *RE-Bench*. https://github.com/METR/RE-Bench ; arXiv:2411.15114
12. Starace et al. *PaperBench*. arXiv:2504.01848
13. Kim et al. *Into the Unknown*. arXiv:2610.19159
14. Sun et al. *SciPivot*. arXiv:2610.21082
15. Zhang et al. *Darwin Gödel Machine*. https://github.com/jennyzzt/dgm ; arXiv:2505.22954
16. Wang et al. *Huxley-Gödel Machine*. https://github.com/metauto-ai/HGM ; arXiv:2510.21614
17. Zhang et al. *Hyperagents*. https://github.com/facebookresearch/HyperAgents ; arXiv:2603.19461
18. Robeyns et al. *SICA*. https://github.com/MaximeRobeyns/self_improving_coding_agent
19. Agent0. https://github.com/aiming-lab/Agent0 ; arXiv:2511.16043
20. AgentEvolver. https://github.com/modelscope/AgentEvolver ; arXiv:2511.10395
21. OpenEvolve. https://github.com/codelion/openevolve
22. ShinkaEvolve. https://github.com/SakanaAI/ShinkaEvolve
23. PaperQA2. https://github.com/Future-House/paper-qa
24. GPT-Researcher. https://github.com/assafelovic/gpt-researcher
25. ResearchClawBench. https://github.com/InternScience/ResearchClawBench
26. AstaBench. https://github.com/allenai/asta-bench
