<div align="center">

<img src="assets/logo.svg" width="120" alt="Quill 标志" />

<h1>Quill</h1>

<p><b>轻量智能，原生嵌入。</b></p>

![语言：Rust](https://img.shields.io/badge/%E8%AF%AD%E8%A8%80-Rust-b7410e?style=flat-square)
![许可证：MIT](https://img.shields.io/badge/%E8%AE%B8%E5%8F%AF%E8%AF%81-MIT-green?style=flat-square)
![状态：早期开发](https://img.shields.io/badge/%E7%8A%B6%E6%80%81-%E6%97%A9%E6%9C%9F%E5%BC%80%E5%8F%91-orange?style=flat-square)

面向移动端与边缘设备的轻量级 AI Agent Harness，<br>
以 Rust 编写，可作为原生库嵌入宿主应用。

[English](README.md)

</div>

---

## 项目概览

Quill 是嵌入原生应用的 Rust 库，用于执行一轮 AI Agent 对话。Quill 协调模型请求、工具调用和会话历史。模型适配器、业务工具、HTTP 传输、存储和界面由宿主应用提供。

这是一个面向移动端与边缘设备的开源学习项目。原生包覆盖 iOS、arm64 Android 和 Apple Silicon macOS。项目优先控制依赖，启动时间、内存占用和集成体积以设备实测为准。

## 架构

Quill 同步推进轮次状态并返回动作，宿主调度实际任务并交回结果。

```mermaid
flowchart TB
    subgraph HostPlane["原生宿主 · 调度与 I/O"]
        Driver("宿主驱动<br/>动作派发与回调"):::hostDriver
        Model("模型适配器<br/>端侧或云端模型"):::host
        AppTools("业务工具"):::host
        Http("HTTP 传输<br/>TLS 与流式响应"):::host
        Storage("会话存储"):::host
        Driver --- Model & AppTools & Http & Storage
    end

    subgraph Quill["Quill · Rust 库"]
        API("Rust API / C ABI"):::gateway
        Runtime("Runtime<br/>工具准备与路由"):::engine
        Session("Session<br/>历史与快照"):::engine
        Harness("Harness<br/>Agent Loop"):::engine
        MCP("MCP 客户端<br/>工具发现与调用"):::engine
        Context("上下文选择<br/>整轮历史与预算"):::module
        Registry("工具注册表<br/>参数校验"):::module
        Events("事件与诊断<br/>日志及模型回放"):::module

        API --> Session & Runtime
        Runtime --> Harness & MCP
        Harness --> Context & Registry & Events
    end

    HostPlane <-->|"请求与动作"| Quill

    classDef hostDriver fill:#25486E,color:#FFFFFF,stroke:#38638C,stroke-width:1.5px
    classDef host fill:#E8F1FA,color:#1E3852,stroke:#7899B9
    classDef gateway fill:#67472B,color:#FFFFFF,stroke:#9C7448,stroke-width:1.5px
    classDef engine fill:#F2DFC5,color:#422D1C,stroke:#AD8357
    classDef module fill:#FAF1E3,color:#53391F,stroke:#C3A17A
    style HostPlane fill:#F3F8FD,color:#25486E,stroke:#7899B9,stroke-width:1.2px
    style Quill fill:#FFFAF2,color:#67472B,stroke:#BA976F,stroke-width:1.2px
    linkStyle default stroke:#788595
```

模块关系和执行时序见[架构文档](ARCHITECTURE.md)，与 Objective-C 版的兼容决策见 [v0.4 同步设计](docs/v0.4-navilink-sync.md)。

## v0.5 已实现能力

- 流式草稿、多步工具调用、取消、超时及可恢复的工具错误回传。
- 会话快照，以及按模型适配器报告的 Token 数筛选完整历史轮次。
- 通过宿主传输发现和调用 Streamable HTTP MCP 工具。
- 结构化日志、模型请求回放，以及由宿主按轮启用的工具运行事件。
- Rust API、C ABI，以及面向 arm64 真机与 Apple Silicon 模拟器的 iOS XCFramework 构建。
- 面向 `arm64-v8a`、API 24 及以上设备的 Android AAR，通过 Kotlin 接口接入同一套 C ABI。

## 快速开始

安装 Rust stable 后运行示例和集成测试。示例使用确定性假模型和本地工具，首次运行时 Cargo 可能需要下载依赖。

```sh
cargo run --locked --example basic_agent
cargo test --locked
```

Android 构建和使用见 [AAR 接入指南](docs/android-integration.md)。Objective-C 示例、C 头文件和 Xcode 构建步骤见 [Apple 接入指南](docs/objc-integration.md)。

## 路线图

NavLink 是首个使用真实模型和业务工具验证 Quill 的应用。已完成的里程碑、真机验收路径，以及上下文压缩、更多原生绑定等后续事项见[开发路线图](ROADMAP.md)。

## 应用场景

- 端侧 AI 助手
- 移动端 AI 应用
- 智能可穿戴设备
- 搭载 AI 的物联网设备
- 面向特定领域的 Agent
- 端云协同 AI 应用

## 开发状态

Quill 处于早期开发阶段。当前源码构建版本为 **v0.5.0**。参见[变更记录](CHANGELOG.md)、[路线图](ROADMAP.md)和[开发约定](AGENTS.md)。

## 许可证

[MIT 许可证](LICENSE)

---

<div align="center">

**Quill**

占用小，能力强。

</div>
