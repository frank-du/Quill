<div align="center">

<img src="assets/logo.svg" width="120" alt="Quill Logo" />

<h1>Quill</h1>

<p><b>Intelligence without the weight.</b></p>

![Rust](https://img.shields.io/badge/Language-Rust-b7410e?style=flat-square)
![License](https://img.shields.io/badge/License-MIT-green?style=flat-square)
![Status](https://img.shields.io/badge/Status-Early%20Development-orange?style=flat-square)

A lightweight, embeddable AI agent harness written in Rust,<br>
designed for mobile and edge devices.

[简体中文](README.zh-CN.md)

</div>

---

## Overview

Quill is a Rust library for running AI agent turns inside native apps. It coordinates model requests, tool calls, and conversation history. The host application provides the model adapter, tools, HTTP transport, storage, and UI.

Quill is an open-source learning project focused on embedding agent runtimes in mobile and edge applications. iOS and Android are design targets. The current native build and link checks cover macOS and iOS. The project prioritizes a small dependency footprint. Startup time, memory use, and integration size are measured during device integration.

## Architecture

The diagram shows the v0.4 integration boundary. Quill advances the turn synchronously and returns actions. The host schedules the work and feeds the responses back to Quill.

```mermaid
flowchart TB
    subgraph HostPlane["Native host · scheduling and I/O"]
        Driver("Host driver<br/>Action dispatch"):::hostDriver
        Model("Model adapter<br/>Local / cloud"):::host
        AppTools("Application tools"):::host
        Http("HTTP transport<br/>TLS and streaming"):::host
        Storage("Session storage"):::host
        Driver --- Model & AppTools & Http & Storage
    end

    subgraph Quill["Quill · Rust library"]
        API("Rust API / C ABI"):::gateway
        Runtime("Runtime<br/>Tool routing"):::engine
        Session("Session<br/>History snapshots"):::engine
        Harness("Harness<br/>Agent loop"):::engine
        MCP("MCP client<br/>Discovery · calls"):::engine
        Context("Context selection<br/>Whole-turn history"):::module
        Registry("Tool registry<br/>Schema validation"):::module
        Events("Events and logs<br/>Model replay"):::module

        API --> Session & Runtime
        Runtime --> Harness & MCP
        Harness --> Context & Registry & Events
    end

    HostPlane <-->|"Requests and actions"| Quill

    classDef hostDriver fill:#25486E,color:#FFFFFF,stroke:#38638C,stroke-width:1.5px
    classDef host fill:#E8F1FA,color:#1E3852,stroke:#7899B9
    classDef gateway fill:#67472B,color:#FFFFFF,stroke:#9C7448,stroke-width:1.5px
    classDef engine fill:#F2DFC5,color:#422D1C,stroke:#AD8357
    classDef module fill:#FAF1E3,color:#53391F,stroke:#C3A17A
    style HostPlane fill:#F3F8FD,color:#25486E,stroke:#7899B9,stroke-width:1.2px
    style Quill fill:#FFFAF2,color:#67472B,stroke:#BA976F,stroke-width:1.2px
    linkStyle default stroke:#788595
```

See the [architecture guide](ARCHITECTURE.md) for the module relationships and turn sequence, and the [v0.4 sync design](docs/v0.4-navilink-sync.md) for the Objective-C compatibility decisions.

## What v0.4 Supports

- Streaming drafts, multi-step tool calls, cancellation, timeouts, and recoverable tool errors.
- Session snapshots and whole-turn history selection using token counts supplied by the model adapter.
- MCP tool discovery and calls over Streamable HTTP, using the host transport.
- Structured logs, model request replay, and tool lifecycle events that the host enables per turn.
- A Rust API, a C ABI, and an iOS XCFramework build for arm64 devices and Apple Silicon simulators.

## Getting Started

With Rust stable installed, run the example and integration tests. The example uses a deterministic model and a local tool. Cargo may download dependencies on the first run.

```sh
cargo run --locked --example basic_agent
cargo test --locked
```

For the Objective-C example, C header, and Xcode build instructions, see the [native integration guide](docs/objc-integration.md).

## Roadmap

NavLink is the first application used to validate Quill with real models and tools. The [roadmap](ROADMAP.md) tracks delivered milestones, device acceptance, and future work such as context compaction and additional native bindings.

## Use Cases

- On-device AI assistants
- Mobile AI applications
- Intelligent wearable devices
- AI-powered IoT devices
- Domain-specific agents
- Hybrid local and cloud AI

## Development Status

Quill is in early development. The current version is **v0.4.0**. Standalone verification includes Rust tests, the macOS Objective-C example, a live MCP call, and iOS builds and link checks. See the [verification record](docs/objc-integration.md#v040-验证记录), [changelog](CHANGELOG.md), and [collaboration guide](AGENTS.md).

## License

[MIT License](LICENSE)

---

<div align="center">

**Quill**

Small in footprint. Powerful in capability.

</div>
