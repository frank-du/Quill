# Quill 架构

本文描述目标边界和当前设计提案。第一阶段的接口、执行流程与验收标准见 [Phase 1 运行时设计](docs/phase-1-runtime.md)，演进顺序见 [路线图](ROADMAP.md)。当前仓库处于设计阶段。

## 系统边界

宿主应用负责界面、业务状态和工具实现。Quill Core 管理一轮 Agent 执行，接收会话上下文，通过模型接口获得回答或工具调用请求，再把执行结果交回宿主。NavLink 通过这些接口接入游戏知识、玩家进度和游戏工具，保持独立的应用生命周期。

模型适配器负责在 Quill 的消息与具体模型协议之间转换。云模型的网络请求、本地推理引擎及模型资源管理由适配器或宿主承担。未来的 Swift、Kotlin 接口建立在 Rust 核心之上，原生绑定承担跨语言的数据转换、对象生命周期和回调桥接。

```mermaid
flowchart LR
    Host[宿主应用] --> Core[Quill Core]
    Mobile[Swift / Kotlin 宿主] --> Bindings[原生绑定]
    Bindings --> Core
    Core --> Model[模型接口]
    Cloud[云模型适配器] -. 实现 .-> Model
    Local[本地推理适配器] -. 实现 .-> Model
    Core --> Tool[工具接口]
    Tools[宿主业务工具] -. 实现 .-> Tool
```

## 核心职责

| 模块 | 职责 | 演进方式 |
| --- | --- | --- |
| Agent Loop | 驱动模型调用与工具调用，决定何时结束一轮执行 | 第一阶段实现 |
| Model Interface / Adapter | 定义模型请求和响应，由适配器完成协议转换和推理调用 | 第一阶段定义最小接口并实现确定性假模型 |
| Tool Registry / Dispatcher | 注册工具和输入描述，按调用请求找到工具并执行 | 第一阶段合在一个 `tool` 模块 |
| Context Manager | 按模型约束组织输入，管理裁剪、预算与压缩 | 第一阶段由 Loop 使用宿主传入的完整历史，后续提取独立模块 |
| Session Manager / Memory | Session 管理会话与历史，Memory 提供跨会话的存储和检索 | 第一阶段由宿主在内存中保留会话历史 |
| Error Handling | 向宿主报告失败阶段、原因和必要的关联信息 | 第一阶段提供结构化错误 |
| Cancellation / Event System | 支持中断进行中的执行，并通知宿主执行进度 | 根据真实 I/O 和客户端集成需求演进 |
| Native Bindings | 向 Swift 和 Kotlin 暴露可嵌入接口 | 核心调用路径与移动端需求明确后引入 |

## 依赖方向

Agent Loop 依赖模型、工具和会话数据类型。模型与工具接口共享必要的请求和结果类型，各自可以独立实现。模型只接收可用工具的描述和会话历史，工具调度由 Loop 驱动。具体适配器、宿主工具和未来的原生绑定依赖核心公开接口。

```mermaid
flowchart TD
    Agent[agent / Agent Loop] --> Model[model / 模型接口]
    Agent --> Tool[tool / 注册与派发]
    Agent --> Message[message / 会话数据]
    Agent --> Error[error / 执行错误]
    Model --> Message
    Tool --> Message
```
