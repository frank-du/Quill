# Quill 架构

当前版本为 v0.4.0。Quill 是可嵌入的 Rust Agent Harness，由宿主驱动异步执行，提供 Rust API 和 C ABI。开发阶段及验收标准见[路线图](ROADMAP.md)，迁移决策见 [NativeHarness 迁移设计](docs/native-harness-migration.md)与 [v0.4 同步设计](docs/v0.4-navilink-sync.md)。

## 系统边界

```mermaid
flowchart LR
    Host[原生宿主] --> ABI[C ABI]
    RustHost[Rust 宿主] --> Runtime
    ABI --> Runtime
    subgraph Quill[Quill · Rust]
        Runtime --> Agent[Agent Loop]
        ABI --> Session[Session]
        Agent --> Registry[Tool Registry]
        Runtime --> MCP[MCP Client]
        Store[MCP Store] --> Runtime
        Agent --> Context[上下文选择]
        Agent --> Logs[运行事件、诊断与回放]
    end
    Runtime --> Model[宿主模型适配器]
    Runtime --> Tool[宿主业务工具]
    MCP --> HTTP[宿主 HTTP 传输]
    HTTP --> Server[MCP Server]
```

宿主提供模型推理、业务工具、网络传输、线程调度、定时器与持久化，并在原生界面显示草稿和最终结果。Quill 管理消息、模型与工具的交互、每轮的执行状态及预算、取消、诊断和 MCP 协议。通过 C ABI，Objective-C、Swift 等可以使用 Rust 状态机；NavLink 的模型、攻略检索、设备工具和 UI 仍归宿主。

## 模块职责

| 模块 | 主要入口及职责 |
| --- | --- |
| `message` / `model` | `TurnRequest`、`TurnResult`、`ModelRequest`、`ModelReply`。OC 兼容 JSON 和快照 |
| `agent` | `Harness`，执行单轮 Agent Loop、模型回放、通过 ID 匹配回调、工具次数及超时 |
| `context` | `ContextBudget`、`ContextBudgetReport`。通过宿主计量选取完整历史轮次 |
| `tool` | `ToolDescriptor`、`ToolCall`、注册表、常用 JSON Schema 参数校验 |
| `session` | `Session`，保留已提交的历史、预留一轮、提交或丢弃。快照可导入导出 |
| `diagnostics` / `error` | JSON 日志和结构化错误；宿主可选择记录、显示和保存 |
| `mcp` | `McpClient`、`McpStore`。JSON-RPC、协议协商、HTTP/SSE 解析、工具发现、缓存、名称映射 |
| `runtime` | `Runtime`，组织 MCP 发现及本地/远程工具统一执行。对宿主提供同一 Action 流 |
| `ffi` | `quill_create`、`quill_execute`、`quill_http_data`、`quill_buffer_free`、`quill_destroy`。串行 C ABI |

## 一轮执行的数据流

```mermaid
sequenceDiagram
    participant H as 宿主
    participant S as Session
    participant R as Runtime / Harness
    participant M as 模型
    participant T as 工具
    H->>S: begin(input)
    S-->>H: TurnRequest（已提交历史）
    H->>R: start(request)
    R-->>H: Generate(opId, ModelRequest)
    H->>M: 异步生成
    M-->>H: 完整草稿 / ModelReply
    H->>R: model_partial / model_completed
    R-->>H: ExecuteTool(opId, ToolCall) 或 MCP HTTP 动作
    H->>T: 执行及定时
    T-->>H: 结构化结果
    H->>R: tool_completed 或 HTTP 回调
    R-->>H: Generate（新增工具消息）
    H->>M: 生成最终回答
    M-->>H: 回答
    H->>R: model_completed
    R-->>H: TurnFinished
    H->>S: commit(result)
```

`Harness` 每轮只允许一个待完成的模型或工具操作。每次调用都具有独立的操作 ID，宿主在同一执行队列上交回事件。到达预算时，下一次模型请求的工具列表为空，允许模型给出最终回答。如果模型继续请求工具，返回执行上限错误。默认每轮最多 4 次工具调用，工具超时为 30 秒。取消立即结束等待并返回取消动作；宿主停止实际 I/O。迟到的完成、草稿和超时事件由 ID 匹配忽略。

Session 的工作消息在 Harness 中独立持有。宿主收到成功的 `TurnResult` 后可整理或拒绝结果，调用 `commit` 时才更新历史。失败或取消则调用 `discard`，这会释放会话的待执行状态。工具产生的外部副作用由工具实现管理。OC v1/v2 会话快照兼容，恢复时补齐缺失的消息及轮次 ID，保留宿主消息元数据。

## 工具错误、事件与上下文预算

具备有效关联 ID 的工具失败占用一次预算，其调用与结构化错误结果成对写入工作消息。模型可以修正参数、换工具或直接回答。实际派发的工具可通过 `RunOptions.turn_events` 产生独立于日志的 `TurnEvent`，按 `sessionId`、`turnId` 和 `toolCallId` 关联。超时、取消和无法关联的调用依旧终止本轮。

`RunOptions.context_budget` 启用预算后，`Harness` 在每次生成前发布 `MeasureContext` 动作。宿主按本次适配器的实际输入格式计量，并通过 `context_measured` 返回。`context` 模块按完整历史轮次筛选候选，保留本轮用户消息和工具对，最终以 `Generate` 提交满足预算的候选。计量和生成各用独立操作 ID。宿主取消时收到当前计量或生成的取消动作。

预算只作用于模型请求，持久化历史保留完整内容。成功结果的 `finalContextBudget` 描述最终回答对应的模型调用，宿主可以关联轮次并保存在自己的会话库。每个 `Session` 继续管理一段对话，NavLink 负责选择、存储及迁移多个会话。

## MCP

`Runtime` 在开轮时检查所选 MCP 工具的 schema 缓存。缺失的列表由各 `McpClient` 发起发现，整个准备阶段有 5 秒预算，超时或失败时可以继续使用可用的宿主工具。缓存中的选定工具直接进入注册表，实际被选中时才建立连接。MCP 工具和本地工具共享 Agent Loop 预算。初始化/协商、分页、JSON-RPC、SSE 分片、会话头及工具结果转换在 Rust 内完成，HTTPS 与流式字节由宿主提供。实际 HTTP 传输必须校验 TLS、拒绝重定向并落实请求超时。

当前实现支持公开 HTTPS 的 Streamable HTTP 工具路径、三种协议版本和文本/结构化输出。完整 JSON Schema 解析、OAuth、stdio、服务端发起的请求、资源与提示词接口尚未纳入 v0.3。协议参考 [MCP Streamable HTTP](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports)、[Lifecycle](https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle) 和 [Tools](https://modelcontextprotocol.io/specification/2025-11-25/server/tools)。

## 原生调用

[`include/quill.h`](include/quill.h) 暴露 opaque handle、UTF-8 JSON 命令和返回缓冲区，原始 HTTP 数据也可直接按字节传入。宿主采用一个串行队列持有 handle，并在 Rust 调用返回后处理动作。详细命令、内存所有权及 Objective-C 示例见[原生接入指南](docs/objc-integration.md)。
