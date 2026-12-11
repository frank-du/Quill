# Quill
<img width="54" height="54" alt="image" src="https://github.com/user-attachments/assets/94dbd97c-068f-4053-a38f-72d440a6ba65" />

**Lightweight. Native. Intelligent.**

Quill is a lightweight, embeddable AI agent harness written in Rust, designed for mobile and edge devices.

Inspired by the feather quill, Quill aims to bring powerful agent capabilities to resource-constrained environments without unnecessary complexity or runtime overhead.

> Small in footprint. Powerful in capability.

## Vision

Most existing AI agent harnesses are designed for desktop or server environments.

Quill takes a different approach: bringing the agent runtime directly into native applications, where intelligence can run closer to the user.

## Design Principles

- **Lightweight** — Minimal dependencies, low memory footprint.
- **Native** — Powered by Rust, without requiring a Python or Node.js runtime.
- **Mobile First** — Designed for iOS and Android.
- **Embeddable** — Integrates as a library rather than a standalone application.
- **Model Agnostic** — Designed to support both local and cloud-based LLMs.
- **Modular** — Independent, replaceable components.
- **General Purpose** — Not limited to coding agents or specific business domains.
- **Privacy Friendly** — Enables on-device processing whenever possible.

## Architecture

```mermaid
flowchart TD
    A[iOS / SwiftUI] <--> C[Native Bindings]
    B[Android / Compose] <--> C

    C <--> D

    subgraph D[Quill Core - Rust]
        E[Agent Loop]
        F[Tool Registry]
        G[Context Manager]
        H[Session and Memory]
        I[Model Adapter]
    end

    D <--> J[Local LLM]
    D <--> K[Cloud LLM]
    D <--> L[Application Tools]
```

## Roadmap

### Phase 1 — Agent Core

- [ ] Unified LLM interface
- [ ] Local and cloud model adapters
- [ ] Streaming responses
- [ ] Multi-turn conversations
- [ ] Tool calling
- [ ] Tool registry and dispatcher
- [ ] Agent loop
- [ ] Task cancellation and error handling

### Phase 2 — Context and Memory

- [ ] Context management
- [ ] Token budget management
- [ ] Context compaction
- [ ] Session management
- [ ] Persistent memory
- [ ] RAG integration

### Phase 3 — Native Integration

- [ ] Swift bindings
- [ ] Kotlin bindings
- [ ] iOS SDK
- [ ] Android SDK
- [ ] On-device model integration
- [ ] Memory and performance optimization

### Phase 4 — Extended Capabilities

- [ ] MCP support
- [ ] Skills
- [ ] Agent events and observability
- [ ] Evaluation framework
- [ ] Performance benchmarks

## Use Cases

- On-device AI assistants
- Mobile AI applications
- Intelligent wearable devices
- AI-powered IoT applications
- Domain-specific agents
- Privacy-focused personal assistants
- Hybrid local and cloud AI applications

## Ecosystem

| Project | Description |
| --- | --- |
| `quill-harness` | Quill agent harness |
| `quill-core` | Native Rust agent runtime |
| `QuillKit` | Planned iOS SDK |
| `quill-android` | Planned Android SDK |
| `NavLink` | First planned reference application |

## Philosophy

Quill is built around a simple belief:

AI agents do not necessarily need a heavy runtime, a dedicated server, or a complex infrastructure.

Sometimes, all you need is a small, well-designed core that runs directly on the device.

Quill aims to be that core.

## Development Status

Quill is currently in the early design and development stage.

The architecture, APIs, and roadmap are subject to change.

## License

MIT License (planned).

---

**Quill — Intelligence without the weight.**
