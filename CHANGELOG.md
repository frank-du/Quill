# 变更记录

## v0.3.0

- 实现 MCP Streamable HTTP 协议、JSON-RPC、会话协商、分页发现、工具调用、JSON/SSE 解析。
- 增加服务器配置及选择、schema 缓存、动态工具注册和本地工具降级。
- 增加宿主驱动的 `Runtime`、C ABI、Objective-C 示例、iOS 静态库和 XCFramework 构建脚本。
- 通过模拟传输集成测试及 Objective-C 宿主的真实 MCP 公开服务调用验证。NavLink 应用侧替换在后续集成阶段进行。

## v0.2.0

- 实现有界顺序 Agent Loop，默认工具调用上限 4 次、超时 30 秒。
- 实现常用 JSON Schema 参数校验、工具取消和迟到回调过滤。
- 增加结构化日志、模型诊断和单次模型输入回放。

## v0.1.0

- 建立 Rust library package，以及宿主驱动的单轮执行状态机。
- 实现模型和消息协议、流式草稿、基础工具调用、取消、会话历史和恢复。
- 提供离线示例及集成测试。

## 初始设计

- 初始化项目协作约定、架构文档与开发路线图。
- 提出第一阶段 Agent Runtime 的接口、执行流程和 Demo 验收标准。
