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

## 设计原则

| 原则 | 说明 |
| :--- | :--- |
| **轻量** | 尽量减少依赖与内存占用 |
| **原生** | 使用 Rust 实现，无需 Python 或 Node.js 运行时 |
| **移动端优先** | 面向 iOS 和 Android 设计 |
| **可嵌入** | 以库的形式集成到宿主应用 |
| **模型无关** | 支持本地和云端大语言模型 |
| **模块化** | 各组件独立，可替换 |
| **通用** | 适用于编程助手等多种 Agent 应用 |
| **隐私友好** | 条件允许时优先在设备上处理数据 |

## 架构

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

## 路线图

### Agent 核心

- [ ] 统一模型接口
- [ ] 本地和云端模型适配器
- [ ] 流式响应和多轮对话
- [ ] 工具调用与注册
- [ ] Agent 执行循环
- [ ] 取消与错误处理

### 上下文与记忆

- [ ] 上下文管理
- [ ] Token 预算与上下文压缩
- [ ] 会话管理
- [ ] 记忆持久化
- [ ] RAG 集成

### 原生集成

- [ ] Swift 绑定
- [ ] Kotlin 绑定
- [ ] iOS SDK
- [ ] Android SDK
- [ ] 端侧模型集成
- [ ] 性能优化

### 扩展能力

- [ ] MCP
- [ ] Skills
- [ ] 可观测性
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

## 许可证

[MIT 许可证](LICENSE)

---

<div align="center">

**Quill**

占用小，能力强。

</div>
