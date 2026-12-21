# Quill 开发路线图

Quill 以移动端和边缘设备的嵌入需求逐步验证 Agent Harness。当前交付版本为 **v0.3.0**，功能基线与 NativeHarness 的 v0.1–v0.3 对齐。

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

## 后续待评审

1. **NavLink 原生宿主接入。** 使用 C ABI 替换 NativeHarness；复用现有模型适配器、业务工具、网络、UI 与持久化，在 iPhone 上完成真实场景验收。
2. **执行与上下文管理。** 按需求评审工具错误回传策略、运行事件、Token 预算与压缩、会话管理和持久化策略。
3. **更多原生宿主。** 基于真实集成需求评估 Swift/Kotlin 封装、Android SDK、本地推理适配及端云协同。
4. **扩展能力。** 评审并行工具、授权、Checkpoint/Resume、Skills、Memory、RAG 接口、可观测性与评测。

内置 Shell、Coding Tools、JavaScript Runtime、Multi-Agent 和 Scheduler 暂无实现计划。

## NavLink 验证路径

NavLink 是面向《塞尔达传说：时之笛》的 AI 攻略助手及 Quill 的首个计划集成应用。它将逐步验证多轮攻略问答、游戏知识检索、IoT 工具、MCP 工具和本地模型推理。游戏知识、状态和界面位于 NavLink。

在实际设备上使用相同的模型、任务和数据逐项比较功能覆盖、回答质量、工具调用结果、Token 消耗、内存、启动时间和 SDK 体积。性能结论以设备实测为准。
