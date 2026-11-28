# HAOPaper

单窗口本地 AI 科研工作台：从研究意图与 PDF 文献出发，自动推进到选题、理论、远程仿真与科研资料导出。

## 整合与产品形态

**融合替代**：
将 Agentero 的用户可见能力分批吸收进 HAOPaper，最终只保留 HAOPaper 一个产品。
_Avoid_: 并存互补、整合、对接

**红线（3.2 自包含原则）**：
交付产物在用户机器上不依赖外部 Agent、MCP 服务进程或外部工具 CLI；所有能力内置编译。
_Avoid_: 集成、进程依赖

**P0–P3 能力分层**：
Agentero 能力进入 HAOPaper 的批次划分：P0 数据与导入（首版）、P1 学术雷达、P2 翻译深化、P3 双链笔记与 Agent 接口。
_Avoid_: 里程碑、阶段（Phase 留给总纲开发阶段）

## 文献与阅读

**轻量批注阅读器**：
HAOPaper 内置的 PDF 阅读组件，提供页码跳转、划选高亮、文字批注与批注侧栏。
_Avoid_: PDF 预览器、EmbedPDF 阅读器

**批注记录**：
用户在 PDF 上划选产生的证据记录（kind=annotation），含页码、位置、引文与批注文本，进入证据链与导出。
_Avoid_: 批注、marks、annotations.json

**划词翻译**：
在阅读器中划选文本后经用户自配模型（BYOK）即时翻译，失败提示但不阻塞阅读。
_Avoid_: 全文翻译、对照翻译

**论文标签**：
用户在文献列表上给论文附加的标签及收藏/已读状态，与科研证据无关。
_Avoid_: 目录、分类

**证据跳转**：
从证据记录打开对应 PDF 并定位到出处页码/区块。
_Avoid_: 原文定位、PDF 外链

## 笔记与 Agent 接口

**双链笔记**：
项目 notes/ 目录中的 Markdown 笔记，以 `[[链接]]` 互相引用并可与文献关联。
_Avoid_: wiki 笔记、知识库

**学术雷达**：
内置的 RSS 订阅与 Cool Papers 浏览发现模块。
_Avoid_: 文献发现、discovery

**内置 MCP server**：
HAOPaper 提供的本地只读查询服务，允许外部客户端检索研究状态与证据；默认关闭。
_Avoid_: MCP 依赖、外部服务

**ACP 接入**：
用户自带外部 Agent（BYOA）通过 ACP 协议接入 HAOPaper 的可选集成，不是任何功能的运行依赖。
_Avoid_: 外部 Agent 依赖
