# Quill 架构

本文描述 Quill v0.5.0 的实现。Android AAR 中的 `QuillRuntime` 通过 JNI 调用现有 C ABI。Android 宿主使用同一套 JSON 命令和动作协议。参见 [Android 接入指南](docs/android-integration.md)、[路线图](ROADMAP.md)、[v0.1–v0.3 迁移设计](docs/native-harness-migration.md)和 [v0.4 同步设计](docs/v0.4-navilink-sync.md)。

## 系统边界

```mermaid
flowchart TD
    OC["Objective-C 等原生宿主"]
    Rust["Rust 宿主"]
    subgraph Quill["Quill · Rust 库"]
        ABI["C ABI · QuillHandle"]
        Runtime["Runtime · 本地工具与 MCP 路由"]
        Session["Session · 单会话历史"]
        Harness["Harness · 单轮状态机"]
        MCP["MCP Client / Store"]
        ABI --> Runtime
        ABI --> Session
        Runtime --> Harness
        Runtime --> MCP
    end
    OC -->|"JSON 命令"| ABI
    ABI -->|"动作与结果"| OC
    Rust -->|"Rust 方法"| Runtime
    Rust -->|"Rust 方法"| Session
    Runtime -->|"动作与结果"| Rust
```

C ABI 的 `QuillHandle` 持有一个 `Runtime` 和一个 `Session`。Rust 宿主可直接调用这两个类型，只需模型与本地工具的集成也可直接使用 `Harness`。`Runtime` 负责准备和路由 MCP 工具，将具体协议请求作为 HTTP 动作交给宿主。

每次 Quill 调用都同步推进状态并返回一组有序动作。宿主在自己的执行队列上调度模型生成、Token 计量、业务工具、HTTP 请求和定时器。宿主还负责加载及保存会话快照、显示流式草稿和处理用户交互。NavLink 的模型适配器、攻略检索、BLE 设备工具和界面都位于应用层。

## 模块职责

| 模块 | 主要入口及职责 |
| --- | --- |
| `message` / `model` | `TurnRequest`、`TurnResult`、`ModelRequest`、`ModelReply`。OC 兼容 JSON 和快照 |
| `agent` | `Harness`，执行单轮 Agent Loop 和模型回放，按操作 ID 匹配回调并执行工具预算与超时 |
| `context` | `ContextBudget`、`ContextBudgetReport`。通过宿主计量选取完整历史轮次 |
| `tool` | `ToolDescriptor`、`ToolCall`、注册表、常用 JSON Schema 参数校验 |
| `session` | `Session`，保留已提交的历史、预留一轮、提交或丢弃。快照可导入导出 |
| `diagnostics` / `error` | 可选诊断日志与结构化错误 |
| `mcp` | `McpClient`、`McpStore`。JSON-RPC、协议协商、HTTP/SSE 解析、工具发现、缓存、名称映射 |
| `runtime` | `Runtime`，组织 MCP 发现及本地/远程工具统一执行。对宿主提供同一 Action 流 |
| `ffi` | `QuillHandle`、JSON 命令编解码和跨语言缓冲区管理 |

## 一轮执行的数据流

下图以使用 Quill `Session` 的宿主为例。有会话系统的宿主可以直接提供历史和本轮 `TurnRequest`。

```mermaid
sequenceDiagram
    participant H as 宿主驱动层
    participant S as Session
    participant Q as Runtime / Harness
    H->>S: begin(input)
    S-->>H: TurnRequest，含已提交历史
    H->>Q: start(request, options)
    opt 所选 MCP 工具缺少缓存
        Q-->>H: Http，发现工具
        H->>Q: 交回 HTTP 响应
    end
    loop 每次模型往返
        opt 启用上下文预算
            loop 测量候选请求
                Q-->>H: MeasureContext
                H->>Q: context_measured
            end
        end
        Q-->>H: Generate，选定模型请求
        opt 流式草稿
            H->>Q: model_partial
            Q-->>H: Partial
        end
        H->>Q: model_completed
        alt 派发工具
            Q-->>H: ExecuteTool 或 Http
            H->>Q: tool_completed 或 HTTP 回调
        else 工具请求被拒绝且可恢复
            Note over Q: 工作消息追加成对的调用与错误结果
        else 模型返回最终回答
            Q-->>H: TurnFinished，含新增消息
        end
    end
    H->>S: commit(result)
    Note over H,S: 宿主保存会话快照
```

`Harness` 同一时间等待一个计量、模型或工具操作。宿主使用操作 ID 交回响应，过期的完成、草稿和超时事件会被忽略。取消时 Quill 结束等待并返回取消动作，宿主据此停止实际任务。工具超时默认 30 秒，每轮默认有 4 次工具尝试。预算耗尽时，模型可在工具列表为空的请求中生成最终回答。再次请求工具会以执行上限错误终止。

`Harness` 持有本轮工作消息。成功后宿主通过 `Session.commit` 追加 `TurnResult.newMessages`，并决定何时持久化。失败、取消或宿主拒绝结果时，调用 `Session.discard` 释放本轮预留。工具的外部副作用由工具实现管理。`Session` 支持恢复 OC v1/v2 快照，保留宿主消息元数据并补齐缺失的关联 ID。

## 工具错误、事件与上下文预算

可恢复的工具失败占用一次预算。Quill 将 `tool_call` 与同一 `toolCallId` 的错误结果成对加入工作消息，模型可以修正参数、换工具或直接回答。`RunOptions.turn_events` 为实际派发的工具启用 `TurnEvent`，以 `sessionId`、`turnId` 和 `toolCallId` 关联执行进度。事件独立于日志，派发前被拒绝的请求通过工具结果和诊断日志报告。超时、取消和无法关联的调用会终止本轮。

`RunOptions.context_budget` 启用预算后，`Harness` 在每次生成前发布 `MeasureContext` 动作。宿主按本次适配器的实际输入格式计量，并通过 `context_measured` 返回。`context` 模块按完整历史轮次筛选候选，保留本轮用户消息和工具对，最终以 `Generate` 提交满足预算的候选。计量和生成各用独立操作 ID。宿主取消时收到当前计量或生成的取消动作。

预算作用于当次模型请求，已提交历史保留完整内容。仅包含本轮消息、上下文和可用工具描述的请求超过输入限额时，以 `context_limit` 错误结束。成功结果的 `finalContextBudget` 描述末次模型调用，宿主可以按轮次保存到会话库。每个 `Session` 管理一段对话，多会话列表、切换和文件迁移由宿主负责。

## MCP

`Runtime` 在开轮时检查所选 MCP 工具的 schema 缓存。缺失的列表由各 `McpClient` 发起发现，整个准备阶段有 5 秒预算，超时或失败时可以继续使用可用的宿主工具。缓存中的选定工具直接进入注册表，实际被选中时才建立连接。MCP 工具和本地工具共享 Agent Loop 预算。初始化/协商、分页、JSON-RPC、SSE 分片、会话头及工具结果转换在 Rust 内完成，HTTPS 与流式字节由宿主提供。实际 HTTP 传输必须校验 TLS、拒绝重定向并落实请求超时。

上面的流程使用 Quill 的 MCP 客户端。NavLink 的 OC 桥接复用应用自己的 MCP 提供器，将已发现的远程工具作为宿主工具注册给 Quill。这些调用走 `ExecuteTool`，由 NavLink 执行远程请求。

当前实现支持公开 HTTPS 的 Streamable HTTP 工具路径、三种协议版本和文本/结构化输出。工具参数使用常见 JSON Schema 子集。OAuth、stdio、服务端发起的请求、资源与提示词接口留待后续评审。协议参考 [MCP Streamable HTTP](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports)、[Lifecycle](https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle) 和 [Tools](https://modelcontextprotocol.io/specification/2025-11-25/server/tools)。

## 原生调用

[`include/quill.h`](include/quill.h) 暴露 opaque handle、UTF-8 JSON 命令和返回缓冲区，原始 HTTP 数据也可直接按字节传入。宿主通过串行队列持有 handle，在 Rust 调用返回后处理动作。每个返回缓冲区解码或复制后，由宿主调用 `quill_buffer_free` 释放。详细命令、内存所有权及 Objective-C 示例见[原生接入指南](docs/objc-integration.md)。
