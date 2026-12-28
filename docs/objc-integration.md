# Quill Objective-C / iOS 接入指南

Quill 是宿主驱动的原生库。Rust API 使用 `Harness`、`Runtime` 和 `Session`，C ABI 将同一套状态机暴露为同步的 JSON 命令与动作。OC 调用 C ABI 时，每次调用只推进当前状态；宿主可继续使用异步模型、工具以及 NSURLSession。

## 构建和独立验证

```sh
cargo test --locked
cargo run --example basic_agent
cargo build --release --locked

# macOS 上通过实际 Objective-C 代码和 Rust 静态库验证 C ABI
xcrun clang -fobjc-arc -Iinclude examples/objc_host.m \
  target/release/libquill.a -framework Foundation -framework Security -liconv \
  -o target/objc_host
target/objc_host

# 使用 v0.4 上下文计量、工具错误回传及运行事件
target/objc_host --v04

# 可选，通过公开 Open-Meteo MCP 工具查询城市（需要联网）
target/objc_host --v04 --live
```

示例文件 [`examples/objc_host.m`](../examples/objc_host.m) 使用 Foundation、C ABI、确定性假模型和宿主工具。默认运行验证两轮对话及历史提交；`--live` 使用 NSURLSession 传输，验证真实 MCP 握手、工具发现、工具调用与结构化结果。`--v04` 还会令模型先提交一次无效工具参数、接收错误并修正，然后显示工具事件和最终预算。示例的模型回复及计量由确定性逻辑提供，实际模型适配由 App 提供。

在安装了 Xcode 的 macOS 上可构建 iOS XCFramework：

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
./scripts/build-ios.sh
```

产物位于 `target/Quill.xcframework`（真机 arm64、Apple Silicon 模拟器 arm64），包含 `libquill.a`、头文件和 module map。在 Xcode 的宿主 target 中链接该静态 XCFramework，添加 Security.framework 和 `libiconv.tbd`，使用 `#include <quill.h>`（或通过模块 `Quill` 导入）。头文件和 Rust ABI 的版本应保持一致。Intel 模拟器构建可以在后续实际需要时加入。


## 发布 Apple 构建产物

GitHub Actions 在 PR 和 `main` 的推送上运行 Linux 与 Windows 测试，并构建 Android AAR。将工作流合入 `main` 后，从检出的发布提交创建和推送版本 tag。`Cargo.toml` 和 `CHANGELOG.md` 应包含对应版本。

```sh
git tag -a v0.5.0 -m 'Quill v0.5.0'
git push origin v0.5.0
```

tag 触发测试及三份原生包的构建。测试、打包和 Objective-C 示例验证通过后，工作流将 iOS XCFramework、macOS arm64 静态库和 [Android AAR](android-integration.md) 加入 GitHub Release 草稿。在仓库的 Releases 页面核对附件后即可发布。

在安装 Xcode 的 Mac 上也可使用同一份脚本打包。压缩包保存在 `target/release-assets/<tag>/`。

```sh
rustup target add aarch64-apple-darwin aarch64-apple-ios aarch64-apple-ios-sim
./scripts/package-apple-release.sh v0.5.0
```

## C ABI 和生命周期

参见 [`include/quill.h`](../include/quill.h)。

```objc
QuillHandle *handle = quill_create();
NSDictionary *command = @{@"type": @"status"};
NSData *input = [NSJSONSerialization dataWithJSONObject:command options:0 error:NULL];
QuillBuffer buffer = quill_execute(handle, input.bytes, input.length);
NSData *output = [NSData dataWithBytes:buffer.data length:buffer.len];
quill_buffer_free(buffer);
NSDictionary *response = [NSJSONSerialization JSONObjectWithData:output options:0 error:NULL];
quill_destroy(handle);
```

响应的 `ok` 表示命令是否成功处理，`actions` 是本次状态转换返回的有序动作，`data` 用于预留的请求、会话/配置快照等查询结果。命令失败时返回 `error`；终止本轮的失败通过 `turn_finished.error` 返回。可恢复的工具错误会进入下一次模型请求。所有 JSON buffer 由 Rust 分配，需要使用 `quill_buffer_free` 归还（原始地址和长度，恰好一次）。输入字节仅在同步调用期间借用，返回内容应由 OC 复制或在释放之前解码。`quill_version()` 返回静态版本字符串，无需释放。

一个 handle 可由主线程或独立串行队列持有。每个 handle 同时只允许一个运行或回放；回调先切回该队列再调用 `quill_execute`。宿主执行返回的动作，并把对应操作 ID 绑定到实际的异步请求、工具任务或定时器。销毁前先取消当前运行并停止或隔离后续回调，然后 `quill_destroy(handle)`。独立 handle 可以分别运行。

## 会话和模型执行

下图以模型直接回答为例，展示如何预留轮次和提交历史。启用上下文预算时，`generate` 前先完成计量。多步工具执行见[架构文档](../ARCHITECTURE.md#一轮执行的数据流)。

```mermaid
sequenceDiagram
    participant OC as OC 宿主
    participant Q as Quill handle
    OC->>Q: session_begin(input)
    Q-->>OC: data = TurnRequest
    Note over OC: 准备 context 和 toolNames
    OC->>Q: start(request)
    Q-->>OC: generate(operationId, request)
    Note over OC: 适配器生成文本或工具请求
    OC->>Q: model_partial / model_completed
    Q-->>OC: turn_finished(result)
    OC->>Q: session_commit(result)
    Q-->>OC: 新的会话快照
```

会话接口 `session_begin` 预留轮次并返回 `TurnRequest`，宿主可填入 `context` 和本轮 `toolNames`。`start` 也可以直接接收宿主已有会话系统构造的完整请求。使用 Quill 的会话预留时，在 `turn_finished` 成功后调用 `session_commit`，或在失败、取消、准备失败、宿主拒绝结果时 `session_discard`。这允许宿主在提交前整理结果。会话快照与 OC v2 的 `version`、`sessionId`、`history` 相同，可恢复 v1 的 `sessionID`、`id`、`callId` 并补齐轮次关联。不包含 App 存储位置；由宿主持久化快照。

模型请求的 `messages`、`context` 和 `tools` 对应 `NLModelRequest.snapshot`，模型回复对应 `NLModelReply` 和可选 `NLToolCall`：

```json
{
  "type": "model_completed",
  "operationId": "模型动作中的 ID",
  "reply": {
    "text": "",
    "toolCall": {
      "toolCallId": "模型调用 ID",
      "name": "route_minutes",
      "arguments": {"route": "viewpoint"}
    }
  },
  "diagnostics": {"outputTokens": 12}
}
```

普通回答使用 `reply: {"text":"..."}`，流式 `model_partial` 传入完整草稿快照。模型或本地工具完成时必须提供二选一的成功数据或 `error` 对象（`kind` 和 `message`）。错误类型见 [`src/error.rs`](../src/error.rs)，宿主可以映射到 `NSError`。`replay` 仅调用模型，返回 `replay_finished`；宿主不得派发该回复建议的工具。

## 启用 v0.4 能力

可恢复的工具失败按原 `toolCallId` 回传。`tool_call` 消息之后的 `tool` 消息包含以下 `data`。无效参数、未开放工具、执行失败和无效结果分别使用 `invalid_arguments`、`tool_unavailable`、`tool_failed` 和 `invalid_tool_result`。这些尝试计入工具预算。

```json
{"isError": true, "error": {"code": "invalid_arguments", "message": "Tool arguments do not match the parameter schema."}}
```

`tool_completed.error.kind` 为 `cancelled` 或 `tool_timeout` 时结束本轮。宿主可以把原生取消及超时映射到这两个错误类型。其他执行错误使用固定的错误摘要给模型，内部错误详情可由宿主在诊断日志中处理。显式返回的业务及 MCP 结果仍由对应工具定义。

新动作由 `start.options` 按轮显式启用。已有 NaviLink 桥接可以沿用 `start` 的原始结构，接入新动作后再传选项。

```json
{
  "type": "start",
  "request": {"sessionId": "会话 ID", "turnId": "轮次 ID", "history": [], "input": "查找路线", "toolNames": ["route_minutes"]},
  "options": {
    "turnEvents": true,
    "contextBudget": {"contextTokens": 4096, "reservedOutputTokens": 512, "usesEstimatedInput": false}
  }
}
```

- `turnEvents` 开启后，`turn_event.event` 提供 `kind`、`sessionId`、`turnId`、`toolCallId`、`toolName`。实际派发的工具依次收到 `tool_started` 和一个结束事件（`tool_succeeded`、`tool_failed`、`tool_timed_out` 或 `tool_cancelled`）。事件独立于诊断日志。
- `contextBudget` 开启后，宿主对 `measure_context.request` 使用与 `generate` 一致的输入格式计量，其中 `currentTurnMessageCount` 标出请求尾部属于本轮的消息数。用 `context_measured` 返回 `inputTokens`、`exceedsLimit: true` 或 `error`，三者选一。候选包含的完整历史轮次越多，适配器计数应当不减少。`cancel_operation` 同样适用于计量任务。
- 生成结束后可通过 `model_completed.actualInputTokens` 上报实测值。`turn_finished.result.finalContextBudget` 包含实际或估算输入、输出预留及留存历史轮次。NavLink 可以按 `turnId` 将明细保存到会话文件的 `contextBudgets` 字段。使用 `session_restore` / `session_snapshot` 时，宿主负责单独保留并合并此字段；Quill 快照继续包含版本、会话 ID 和历史。

## 命令一览

除 `type` 外，字段名采用 camelCase。带可选字段的命令可省略该字段；数据结构见公开 Rust 类型及测试。

| 命令 `type` | 参数 | 返回 |
| --- | --- | --- |
| `status` | — | busy、sessionBusy、config |
| `configure` | `config`（maxToolCalls、toolTimeoutMs、loggingEnabled、consoleLoggingEnabled） | 空；仅空闲时可调用 |
| `replace_tools` | `tools` 数组（name、description、parameters） | 空；仅空闲时可调用 |
| `session_new` / `session_snapshot` | — | session 快照 |
| `session_restore` | `snapshot` | session 快照 |
| `session_begin` | `input` | TurnRequest |
| `session_commit` / `session_discard` | `result` / `turnId` | session 快照 / 是否丢弃 |
| `start` | `request`（TurnRequest），可选 `options`（`turnEvents`、`contextBudget`） | 执行动作 |
| `model_partial` | `operationId`, `text` | 草稿动作 |
| `model_completed` | `operationId`, `reply` 或 `error`, 可选 `diagnostics`、`actualInputTokens` | 继续执行或完成 |
| `context_measured` | `operationId`，`inputTokens`、`exceedsLimit: true` 或 `error` | 继续计量、执行生成或完成 |
| `tool_completed` | `operationId`, `data` 或 `error` | 继续执行或完成 |
| `cancel` | `runId`（turnId、replayId 或 discoveryId） | 取消与完成动作 |
| `timeout` | `operationId` | 超时处理动作 |
| `replay` | `request`（ModelRequest） | `data.runId` 与执行动作 |
| `mcp_store` / `mcp_restore` | — / `servers` 数组 | MCP 配置快照 |
| `mcp_add` / `mcp_remove` | `name`, `endpoint` / `serverId` | 新服务器 / 是否删除 |
| `mcp_select` | `serverId`, `toolNames` | MCP 配置快照 |
| `mcp_discover` | `serverId` | `data.runId` 与 HTTP 动作 |
| `http_head` | `operationId`, `status`, `headers` | HTTP 或后续动作 |
| `http_data` | `operationId`, `data`（字节数组） | HTTP 或后续动作；建议使用原始字节 C API |
| `http_finished` / `http_failed` | `operationId`, `error`（仅失败） | HTTP 或后续动作 |

## Action 一览

| 动作 `type` | 宿主职责 |
| --- | --- |
| `measure_context` | 计量 `request` 的完整输入，通过 `operationId` 发送计量结果 |
| `generate` | 将 `request` 传给当前模型，以 `operationId` 交回草稿/完成 |
| `execute_tool` | 按 `call.name` 执行宿主工具，传入 `call.arguments` 与原始 `request`；安排 `timeoutMs` 定时器，在工具完成时取消计时 |
| `partial` / `replay_partial` | 根据 `turnId` / `replayId` 更新草稿 |
| `cancel_operation` | 根据 `operationId` 停止实际计量、模型、工具或 HTTP 任务；迟到回调无需继续处理 |
| `schedule_timeout` / `cancel_timer` | 按 `operationId` 创建/取消 `timeoutMs` 一次性定时器，发生超时时发送 `timeout` |
| `http` | 启动 `request` 描述的 HTTP 请求；`DELETE` 为尽力结束服务端会话的请求，回调可以被 Quill 忽略 |
| `turn_event` | 按会话、轮次及工具调用 ID 投递实时工具事件 |
| `log` | `event` 为结构化日志；由宿主决定记录的位置和保存周期 |
| `turn_finished` | 根据 `result` 或 `error` 更新界面，提交或丢弃会话预留 |
| `replay_finished` | 返回模型 `reply` 或 `error` |
| `mcp_discovery_finished` | 显示新工具列表或错误；成功的 schema 已缓存到 `mcp_store` |

宿主应串行处理动作并在启动异步任务之前记录操作 ID；若任务同步完成，也应在处理完先前动作后交回完成事件。工具超时/取消可能发生在任务已有副作用之后，Rust 的取消不撤销外部设备命令或网络操作。

## MCP 接入

服务器配置是可序列化的列表，元素包含 `serverId`、`name`、`endpoint`、`tools`（选定远程原始工具名）和可选 `cachedToolDefinitions`。与 OC 的选定工具名称和缓存 schema 一致；若 OC 将 schema 作为 `definitionData` 保存于 NSUserDefaults，可由宿主把该 NSData 解码成 JSON 数组导入。默认服务器配置和存储由 App 决定。工具模型别名兼容 OC 的 SHA-256 前四字节命名规则。

Quill 启动 `http` 动作后，宿主使用 `request.method`、`url`、`headers`、`body` 和 `timeoutMs` 创建 NSURLSession 请求。确保 TLS 校验开启、禁止重定向，使用限定的请求超时。收到头部先发送 `http_head`。收到每个 `NSData` 分片后，调用 `quill_http_data(handle, id.bytes, id.length, data.bytes, data.length)`，同样解码并释放响应。对 SSE 而言，收到匹配的 JSON-RPC 消息之后 Rust 可能要求立即取消 HTTP 流并推进到下一次请求。EOF 发送 `http_finished`，连接或超时失败发送 `http_failed`，过期 HTTP 事件会被忽略。响应限制为 2 MiB，工具分页次数和工具总数也有限制。

目前支持公开 HTTPS、协议版本 2025-03-26、2025-06-18、2025-11-25，文本及结构化结果。支持协议工具错误作为 `isError` 数据传回模型、发现超时后继续本地工具。OAuth、stdio、服务端发起的请求及完整 MCP 其他能力留待后续评审。

## NavLink 接入映射

| OC 组件 | 对应 Quill / 宿主工作 |
| --- | --- |
| `NLNativeHarness` | C handle 与 `start`、`model_completed`、`tool_completed`、`cancel`、`replay` 等命令 |
| `NLHarnessSession` | `session_begin`、`session_commit`、`session_discard` 及历史快照；保留准备和结果整理 Block |
| `NLTurnOperation` | 根据操作 ID 取消宿主任务，使用 turnId/replayId 请求取消 |
| `NLLanguageModel`、Qwen、DeepSeek Adapter | 宿主现有模型接口驱动 `generate` 与 `measure_context`，发送草稿、回复和实测 Token |
| `NLExternalTool` | 将 descriptor 注册到 `replace_tools`，宿主执行原有 handler |
| `NLMCPClient`、`NLMCPToolProvider` | NavLink 继续使用 OC 的 MCP 提供器，将发现的工具通过 `replace_tools` 交给 Quill。使用 Quill 自带的 MCP Client 时，由 Rust 处理协议，宿主执行 `http` 动作 |
| `NLMCPServerStore`、`NLNaviConversationStore` | 导入导出服务器与会话快照，采用原 App 的持久化 |
| UI、攻略和 BLE 设备工具 | 现有宿主逻辑，通过同一模型/工具接口接入 |

桥接支持新动作后，在开轮时显式启用计量和事件。NavLink 可以使用同一份会话记录切换两个 Harness，对照核对工具活动、历史连续性和预算明细。

## v0.4.0 验证记录

- 22 项 Rust 集成测试和 Clippy 通过，涵盖工具失败回传、事件、预算计量、C ABI 和 OC v2 快照切换。
- macOS Objective-C 示例的默认模式和 `--v04` 模式均通过。`--v04 --live` 成功调用 Open-Meteo MCP，收到工具生命周期事件及预算明细。示例通过固定规则计量，真实模型计量留到宿主接入时验证。
- iOS 真机 arm64 和 Apple Silicon 模拟器 arm64 的静态库及 XCFramework 均已生成。Objective-C 示例已分别链接。此记录覆盖独立库构建与链接。NavLink 设备验收由宿主项目记录。

## v0.3.0 验证记录

2026-12-21，macOS arm64，Rust stable 1.100.1。

| 验证项 | 结果 |
| --- | --- |
| `cargo test --locked --offline` | 14 项集成测试通过（基础会话 3、Agent Loop 4、MCP 6、C ABI 1） |
| `cargo clippy --locked --offline --all-targets -- -D warnings` | 通过 |
| `cargo run --example basic_agent` | 本地工具返回 25 分钟，多轮历史追问成功 |
| macOS OC 示例 | Rust 静态库实际链接；基础工具、流式回调、两轮会话历史提交通过 |
| OC 示例 `--live` | Open-Meteo MCP 初始化、工具发现和 `openmeteo_search_locations` 查询成功 |
| iOS 真机/Apple Silicon 模拟器 | Release 静态库及 XCFramework 生成，OC 示例分别完成链接 |

该次构建的 XCFramework 约 44 MiB（两种架构切片各约 22 MiB）；链接后的 iOS OC 示例可执行文件约 3.6 MiB。该数值包含 Rust 标准库、Quill 及示例代码，实际 App 增量、启动时间和内存需在 NavLink 集成时测量。本次尚未运行 iOS 真机或模拟器上的 App，也尚未执行 NavLink 现有模型和设备场景的端到端验收。
