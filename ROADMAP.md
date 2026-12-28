# Quill 开发路线图

Quill 以移动端和边缘设备的嵌入需求逐步验证 Agent Harness。当前源码构建版本为 **v0.5.0**，覆盖 Objective-C NativeHarness v0.1–v0.4 的通用运行时能力，并提供 Android AAR。

## v0.1 · 基础 Harness（完成）

- [x] 模型输入输出协议、用户与助手消息。
- [x] 流式草稿、基础工具调用、单轮执行及取消。
- [x] 多轮会话和 OC 历史快照恢复。
- [x] 确定性模型与离线工具示例及测试。

## v0.2 · Agent Loop 与诊断（完成）

- [x] 多步顺序工具调用、每轮预算与工具超时。
- [x] 常用 JSON Schema 参数校验，调用和消息标识关联。
- [x] 结构化运行日志、模型诊断及仅模型请求回放。
- [x] 失败、超时、取消及迟到回调验证。

## v0.3 · MCP 与原生接入（完成）

- [x] 公开 HTTPS Streamable HTTP MCP Client，协议协商、分页发现、工具调用、会话与 SSE。
- [x] MCP Server 管理、工具选择、schema 缓存及动态工具注册。
- [x] 本地工具与 MCP 工具统一 Agent Loop，离线降级及协议日志。
- [x] Rust API、C ABI、Objective-C 示例与 iOS arm64 静态库构建路径。
- [x] 模拟传输测试及公开 MCP 的实际调用验证。

## v0.4 · 工具恢复、运行事件与上下文预算（完成）

- [x] 将可关联的工具错误回传模型并计入工具预算。
- [x] 提供独立于诊断日志、由宿主按轮启用的工具运行事件。
- [x] 按模型预算选取完整历史轮次，每次生成前经宿主计量，返回最终预算明细。
- [x] 验证 OC 会话快照恢复、切换和工具调用关联。会话文件与预算明细由宿主管理。

## v0.5 · Android AAR

- Kotlin 宿主通过 JNI 使用现有 C ABI。首版支持 Android `arm64-v8a`，最低 API 24。
- 发布流程为同一版本生成 Android AAR、iOS XCFramework 和 macOS arm64 静态库包。
- 使用独立 Android 宿主和 NaviLink 验证 AAR 接入。验证命令见 [Android 接入指南](docs/android-integration.md)。

## 后续待评审

1. **NavLink v0.4 验收。** 在 iPhone 上验证模型计量、工具事件、预算明细，以及两种 Harness 切换时的会话连续性。
2. **长对话与持久化。** 按需求评审上下文压缩及持久化策略。
3. **更多原生宿主。** 基于真实集成需求评估其他 Android ABI、其他平台的原生包、本地推理适配及端云协同。
4. **扩展能力。** 评审并行工具、授权、Checkpoint/Resume、Skills、Memory、RAG 接口、可观测性与评测。

内置 Shell、Coding Tools、JavaScript Runtime、Multi-Agent 和 Scheduler 暂无实现计划。

## NavLink 验证路径

NavLink 是面向《塞尔达传说：时之笛》的 AI 攻略助手及 Quill 的首个计划集成应用。它将逐步验证多轮攻略问答、游戏知识检索、IoT 工具、MCP 工具和本地模型推理。游戏知识、状态和界面位于 NavLink。

在实际设备上使用相同的模型、任务和数据逐项比较功能覆盖、回答质量、工具调用结果、Token 消耗、内存、启动时间和 SDK 体积。性能结论以设备实测为准。
