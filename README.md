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

Quill brings AI agent capabilities directly into native applications — without the weight of a traditional runtime.

Inspired by the feather quill, Quill is designed to be small, fast, and independent.

Quill is an open-source learning project. It explores how an agent runtime is built, how to embed a Rust library in iOS and Android apps, and how to combine on-device inference with cloud models. The development process pairs human architecture review with AI-assisted implementation. The long-term goal is a reusable core for multiple AI applications and a public reference for agent runtimes on resource-constrained devices.

## Design Principles

| Principle | Description |
| :--- | :--- |
| **Lightweight** | Minimal dependencies and memory footprint |
| **Native** | Rust-powered, no Python or Node.js runtime |
| **Mobile First** | Designed for iOS and Android |
| **Embeddable** | Library, not a standalone application |
| **Performance First** | Measure startup time, memory usage, and runtime overhead on target devices |
| **Model Agnostic** | Local and cloud-based LLMs |
| **Modular** | Independent, replaceable components |
| **General Purpose** | Beyond coding agents |
| **Privacy Friendly** | On-device processing whenever possible |

## Architecture

This diagram shows the target architecture. See [Architecture](ARCHITECTURE.md) for current module boundaries and the [migration design](docs/native-harness-migration.md) for the v0.1–v0.3 implementation decisions. See the [v0.4 sync design](docs/v0.4-navilink-sync.md) for the latest changes.

```mermaid
flowchart TD
    A[iOS / Swift] <--> C[Native Bindings]
    B[Android / Kotlin] <--> C

    C <--> D

    subgraph D[Quill Core · Rust]
        E[Agent Loop]
        F[Tool Registry]
        G[Context Manager]
        H[Session & Memory]
        I[Model Adapter]
    end

    D <--> J[Local LLM]
    D <--> K[Cloud LLM]
    D <--> L[Application Tools]
```

## Getting Started

Install Rust stable, then run the offline example and integration tests.

```sh
cargo run --example basic_agent
cargo test --locked
```

Quill v0.4.0 exposes the Rust `Harness` / `Runtime` API and a C ABI for host-driven model, tool and HTTP execution. For Objective-C and iOS, see the [native integration guide](docs/objc-integration.md) and [C header](include/quill.h).

## Roadmap

See the [development roadmap](ROADMAP.md) for the proposed order, acceptance criteria, and the role of NavLink as the first application.

### Agent Core

- [x] Unified model interface
- [ ] Local and cloud model adapters
- [x] Streaming and multi-turn conversations
- [x] Tool calling and registry
- [x] Agent loop
- [x] Cancellation, budgets and timeouts
- [x] Recoverable tool errors and opt-in tool lifecycle events

### Context & Memory

- [x] Whole-turn history selection and host-measured token budgets
- [ ] Context compaction
- [x] Session history and snapshot restoration
- [ ] Persistent memory
- [ ] RAG integration

### Native Integration

- [x] C ABI and iOS static-library build
- [ ] Swift bindings
- [ ] Kotlin bindings
- [ ] iOS SDK
- [ ] Android SDK
- [ ] On-device model integration
- [ ] Performance optimization

### Extended Capabilities

- [x] MCP tools over Streamable HTTP
- [ ] Skills
- [x] Structured logs and model request replay
- [ ] Evaluation
- [ ] Performance benchmarks

## Use Cases

- On-device AI assistants
- Mobile AI applications
- Intelligent wearable devices
- AI-powered IoT devices
- Domain-specific agents
- Hybrid local and cloud AI

## Development Status

Quill is currently in early development. Its architecture, APIs, and roadmap are subject to change.

Current version **v0.4.0**. Rust integration tests, the macOS Objective-C example, and iOS device and Apple Silicon simulator builds cover the standalone library. NavLink’s v0.4 bridge update and device acceptance are pending. See the [collaboration guide](AGENTS.md) and [changelog](CHANGELOG.md).

## License

[MIT License](LICENSE)

---

<div align="center">

**Quill**

Small in footprint. Powerful in capability.

</div>
