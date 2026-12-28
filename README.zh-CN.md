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

Quill 将 AI Agent 能力直接集成到原生应用中，降低引入运行时的开销。

Quill 的名字源于羽毛笔，设计追求轻量、快速和独立。

Quill 是一个开源学习项目，探索如何构建 Agent 运行时、如何将 Rust 库嵌入 iOS 和 Android 应用，以及如何结合端侧推理与云端模型。项目由维护者评审架构，AI 辅助实现。长期目标是为多种 AI 应用提供可复用的核心，并为资源受限设备上的 Agent 运行时提供公开参考。

## 设计原则

| 原则 | 说明 |
| :--- | :--- |
| **轻量** | 尽量减少依赖与内存占用 |
| **原生** | 使用 Rust 实现，无需 Python 或 Node.js 运行时 |
| **移动端优先** | 面向 iOS 和 Android 设计 |
| **可嵌入** | 以库的形式集成到宿主应用 |
| **性能优先** | 在目标设备上实测启动时间、内存占用和运行开销 |
| **模型无关** | 支持本地和云端大语言模型 |
| **模块化** | 各组件独立，可替换 |
| **通用** | 适用于编程助手等多种 Agent 应用 |
| **隐私友好** | 条件允许时优先在设备上处理数据 |

## 架构

下图展示目标架构。当前模块边界见[架构文档](ARCHITECTURE.md)，v0.1–v0.3 的实现决策见[迁移设计](docs/native-harness-migration.md)，本次更新见 [v0.4 同步设计](docs/v0.4-navilink-sync.md)。

```mermaid
flowchart TD
    A[iOS / Swift] <--> C[原生绑定]
    B[Android / Kotlin] <--> C

    C <--> D

    subgraph D[Quill 核心 · Rust]
        E[Agent 执行循环]
        F[工具注册表]
        G[上下文管理]
        H[会话与记忆]
        I[模型适配器]
    end

    D <--> J[本地大语言模型]
    D <--> K[云端大语言模型]
    D <--> L[宿主应用工具]
```

## 快速开始

安装 Rust stable 后，可运行离线示例及集成测试。

```sh
cargo run --example basic_agent
cargo test --locked
```

Quill v0.4.0 提供 Rust `Harness` / `Runtime` 接口及 C ABI。模型、工具和 HTTP 请求由宿主驱动。Objective-C 与 iOS 的使用方式见[原生接入指南](docs/objc-integration.md)及 [C 头文件](include/quill.h)。

## 路线图

[开发路线图](ROADMAP.md)记录了拟定的开发顺序、验收标准，以及 NavLink 作为首个验证应用的角色。

### Agent 核心

- [x] 统一模型接口
- [ ] 本地和云端模型适配器
- [x] 流式响应和多轮对话
- [x] 工具调用与注册
- [x] Agent 执行循环
- [x] 取消、执行预算与超时
- [x] 可恢复的工具错误和可选运行事件

### 上下文与记忆

- [x] 完整轮次筛选与宿主计量的 Token 预算
- [ ] 上下文压缩
- [x] 会话历史与快照恢复
- [ ] 记忆持久化
- [ ] RAG 集成

### 原生集成

- [x] C ABI 与 iOS 静态库构建
- [ ] Swift 绑定
- [ ] Kotlin 绑定
- [ ] iOS SDK
- [ ] Android SDK
- [ ] 端侧模型集成
- [ ] 性能优化

### 扩展能力

- [x] MCP Streamable HTTP 工具
- [ ] Skills
- [x] 结构化日志与模型请求回放
- [ ] 评测
- [ ] 性能基准测试

## 应用场景

- 端侧 AI 助手
- 移动端 AI 应用
- 智能可穿戴设备
- 搭载 AI 的物联网设备
- 面向特定领域的 Agent
- 端云协同 AI 应用

## 开发状态

Quill 处于早期开发阶段，架构、API 和路线图可能调整。

当前版本为 **v0.4.0**。独立库已通过 Rust 集成测试、macOS Objective-C 示例，以及 iOS 真机和 Apple Silicon 模拟器构建。NavLink v0.4 桥接升级和真机验收留待接入阶段。参见[开发约定](AGENTS.md)和[变更记录](CHANGELOG.md)。

## 许可证

[MIT 许可证](LICENSE)

---

<div align="center">

**Quill**

占用小，能力强。

</div>
