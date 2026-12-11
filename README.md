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

## Design Principles

| Principle | Description |
| :--- | :--- |
| **Lightweight** | Minimal dependencies and memory footprint |
| **Native** | Rust-powered, no Python or Node.js runtime |
| **Mobile First** | Designed for iOS and Android |
| **Embeddable** | Library, not a standalone application |
| **Model Agnostic** | Local and cloud-based LLMs |
| **Modular** | Independent, replaceable components |
| **General Purpose** | Beyond coding agents |
| **Privacy Friendly** | On-device processing whenever possible |

## Architecture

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

## Roadmap

### Agent Core

- [ ] Unified model interface
- [ ] Local and cloud model adapters
- [ ] Streaming and multi-turn conversations
- [ ] Tool calling and registry
- [ ] Agent loop
- [ ] Cancellation and error handling

### Context & Memory

- [ ] Context management
- [ ] Token budget and compaction
- [ ] Session management
- [ ] Persistent memory
- [ ] RAG integration

### Native Integration

- [ ] Swift bindings
- [ ] Kotlin bindings
- [ ] iOS SDK
- [ ] Android SDK
- [ ] On-device model integration
- [ ] Performance optimization

### Extended Capabilities

- [ ] MCP
- [ ] Skills
- [ ] Observability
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

## License

[MIT License](LICENSE)

---

<div align="center">

**Quill**

Small in footprint. Powerful in capability.

</div>
