# NativeHarness 迁移方案（v0.1–v0.3）

状态为已确认、已实施至 v0.3.0。以 Objective-C NativeHarness 的当前能力作为 Rust 实现的功能基线，版本号与该实现保持一致。

## 版本与验收范围

| 版本 | Quill 模块与职责 | 验收 |
| --- | --- | --- |
| v0.1 | `message`、`model`、`tool`、`agent`、`session`、`error`。模型输入输出契约、流式草稿、会话历史、基本工具派发、取消 | 离线假模型验证直接回答、工具调用、多轮历史、恢复会话及取消 |
| v0.2 | 有界顺序 Agent Loop、JSON Schema 参数校验、执行预算、工具超时、结构化日志、模型请求回放 | 默认最多 4 次工具调用、30 秒工具超时；验证调用关联、错误、迟到响应、历史一致性和回放 |
| v0.3 | `mcp` 模块、动态工具注册、服务器配置与发现缓存、协议日志 | Mock HTTP/SSE 测试版本协商、会话头、分页、调用、取消、选择与缓存；在同一会话中使用本地和 MCP 工具 |

## 执行模型提案

由宿主串行驱动 Rust 状态机。Rust 接收模型、工具和计时器的完成事件，返回下一步要执行的动作。每次外部请求带独立的操作标识，用于拒绝来自过期操作的回调。宿主可以使用现有的 Objective-C Block、GCD 与 NSURLSession 驱动动作。

```mermaid
sequenceDiagram
    participant H as 宿主执行器
    participant Q as Quill
    participant M as 模型适配器
    participant T as 宿主或 MCP 工具
    H->>Q: 开始一轮（历史，上下文，允许的工具）
    Q-->>H: ModelRequest + 操作 ID
    H->>M: 异步生成
    M-->>H: 草稿 / ToolCall
    H->>Q: 草稿 / ModelReply
    Q-->>H: ToolCall + 操作 ID + 超时时间
    H->>T: 执行工具
    T-->>H: 结构化结果
    H->>Q: ToolResult
    Q-->>H: 下一次 ModelRequest
    H->>M: 异步生成
    M-->>H: 最终回答
    H->>Q: ModelReply
    Q-->>H: TurnResult
    Note over H,Q: 会话成功后提交历史，宿主持久化
```

备选方案是在 Rust 内使用异步 trait 和 Tokio 执行器。这样 Rust 调用者可直接 `await`，并可配合 Rust HTTP 客户端；OC 需要额外桥接线程、任务取消与异步生命周期。本项目采用状态机方案，核心由宿主已有的执行机制驱动。

## 数据与接口

| 原 NativeHarness 接口 | Quill 提议接口 |
| --- | --- |
| `NLTurnContext` / `NLTurnRequest` / `NLTurnResult` | `TurnContext` / `TurnRequest` / `TurnResult` |
| `NLLanguageModel` / `NLModelRequest` / `NLModelReply` | `ModelRequest` / `ModelReply`；宿主响应模型生成动作 |
| `NLExternalTool` / `NLToolCall` | `ToolDescriptor` / `ToolCall`；宿主响应工具执行动作，或 Quill 驱动 MCP 请求 |
| `NLNativeHarness` | `Harness`；开始、推进、取消、查询忙碌状态、替换工具、模型请求回放 |
| `NLHarnessSession` | `Session`；历史恢复、准备上下文、提交成功的 TurnResult |
| `NLTurnOperation` | 操作 ID、取消动作、迟到事件识别 |

持久化的数据采用与 OC 一致的 camelCase JSON 字段，例如 `sessionId`、`turnId`、`messageId`、`toolCallId`，并保留 `user`、`assistant`、`tool_call`、`tool` 四种消息角色。宿主负责存储介质，可复用现有历史快照。工具请求和模型请求快照均可序列化。每轮工作消息由 Quill 持有，成功后一次性提交；用户取消、工具错误、超时或模型失败均不提交该轮消息。v0.2 的普通工具错误仍使本轮终止，MCP 返回的 `isError` 作为工具数据交回模型。实际工具的外部副作用由工具自身负责。

初始实现采用一个 `quill` Cargo library package。C ABI 使用 opaque handle 及 JSON/UTF-8 数据交换，通过请求标识匹配异步响应。宿主串行调用同一个 handle，负责主线程回调、网络请求与定时器。Rust 输出的缓冲区通过 Quill 提供的释放接口归还。后续可按需要为 Swift 或 Kotlin 封装。

## MCP 边界

```mermaid
flowchart LR
    H[宿主] --> Q[Quill Agent Loop]
    Q --> M[宿主模型适配器]
    Q --> T[宿主本地工具]
    subgraph Rust[Quill Rust]
        Q --> R[MCP 工具映射]
        R --> C[MCP Client]
        S[服务器配置与 schema 缓存] --> R
    end
    C --> X[宿主 HTTP 传输]
    X --> E[MCP Server]
```

Rust 负责 JSON-RPC、协议版本协商（2025-03-26、2025-06-18、2025-11-25）、`notifications/initialized`、MCP session ID、`tools/list` 分页、`tools/call`、结束远程会话，以及 Streamable HTTP 的 JSON/SSE 响应解析。传输接口需要能返回状态、头部、增量字节、完成及错误事件。收到匹配的 SSE 结果后 Quill 可以要求宿主终止该 HTTP 流。宿主负责 TLS、连接、取消及 HTTP 重定向策略。

服务器配置、所选工具和缓存 schema 可导入导出 JSON。MCP 工具采用与 OC 一致的稳定名称 `mcp_<清理后的工具名>_<SHA-256 前四字节>`，将原始名称与参数发送到对应服务器。缓存命中时可以在工具真正被调用时建立连接；首次发现失败时本地工具仍可用。远程与本地工具进入同一个注册表，并共享调用预算。宿主提供服务器默认配置、用户交互、持久化和真实网络传输。

## 已确认的依赖

| 依赖 | 必要性及替代方案 |
| --- | --- |
| `serde`、`serde_json` | 序列化会话、诊断、模型快照与 MCP JSON-RPC；手写 JSON 解析及编码的维护成本较高 |
| `uuid` | 与 OC 使用一致的 UUID；也可由宿主注入 ID 生成器，降低依赖但增加宿主接口 |
| `sha2` | 保持 OC 的稳定 MCP 工具命名；也可改用宿主提供的散列实现，但降低跨平台一致性 |
| `url` | 解析和校验配置的 HTTPS 端点；也可让每个宿主校验 URL，但会产生不同的校验语义 |

由宿主提供 I/O 时，核心无需内置网络客户端及异步执行器。依赖体积、启动和内存开销需要在后续设备集成中实测。

## 当前基线

OC v0.1 与 v0.2 已在参考项目中有版本实现。v0.3 包含尚未提交的 MCP 和统一工具入口代码，已通过原项目的自动化测试以及真实 MCP 调用。本仓库已按 v0.1、v0.2、v0.3 依次实现和测试。C ABI 及 Objective-C 示例可用于独立验证，实际 NavLink 应用的接入在宿主验证阶段进行。参见[原生接入指南](objc-integration.md)。
