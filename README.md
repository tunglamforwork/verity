# Verity

**Don't trust the claim. Verify the work.**

Verity is a local-first Windows desktop app that independently checks what a coding agent actually did. You tell Verity what you asked for, as a task with explicit acceptance criteria. When the agent says it is finished, Verity inspects the changes, runs your project's own checks, and produces a **proof report** that shows, criterion by criterion, what passed, what failed, and what is still unverified.

It works offline, needs no account, and never sends your code anywhere.

> **Status: early development.** Registering and inspecting Git projects is implemented. Tasks, change tracking, verification and proof reports are not built yet. See [ROADMAP.md](ROADMAP.md).

## Why

Coding agents are good at reporting success and less reliable at achieving it. "All tests pass" may mean the agent ran a different test, skipped one, or never ran any. An agent's summary is context, not evidence.

Verity treats the claim as untrusted and gathers its own proof, so you can see what is established and what is only asserted.

## How it works

```text
Register project  →  Create task  →  Capture changes  →  Run verification  →  Proof report
```

1. **Register a project.** Point Verity at a local Git repository.
2. **Create a task.** Describe the work and list acceptance criteria. Each criterion is verified automatically, by manual review, or by evidence you must supply.
3. **Capture changes.** Verity records a Git baseline and tracks the resulting diff, ideally in an isolated Git worktree so changes can be attributed to the task.
4. **Run verification.** Verity runs checks you have configured or approved (typecheck, lint, tests, build, custom commands), streams the output live, and stores it.
5. **Read the proof report.** Every criterion is `Passed`, `Failed`, `Unverified` or `Inconclusive`, with links to the evidence behind it. Reports export as Markdown and JSON.

A report is **Verified** only when every required criterion has supporting evidence and none is failed, unverified or inconclusive. A passing build does not by itself prove a criterion is met.

## Principles

- **Verification is independent.** Agent summaries are not evidence.
- **Acceptance criteria are central.** The product is about outcomes, not token counts or activity analytics.
- **LLMs are not the final authority.** An uncertain result is never marked `Passed`.
- **Provenance is preserved.** A report explains the request, session, changes, checks and evidence.
- **Local-first is real.** Everything works offline, and evidence is hashed (SHA-256) to detect later tampering.
- **Untrusted by default.** Repositories, scripts and agent output are untrusted input. Verity only runs commands you have configured or approved, and it does not claim sandbox-level isolation.

## Built with

Tauri 2, a Rust core (Tokio, SQLite via sqlx, Git CLI), and a React 19 + TypeScript frontend (Vite, Tailwind CSS, shadcn/ui, TanStack Query, Zustand). The Rust core crates are independent of Tauri, so they can later power a CLI or CI integration.

## Getting started

You need Windows 10/11, Rust, Node.js 20+, pnpm, the Visual Studio C++ Build Tools, WebView2 and Git. Then:

```sh
pnpm install
pnpm tauri dev
```

Full setup, checks and contributor conventions are in [DEVELOPMENT.md](DEVELOPMENT.md).

## Documentation

| Document | Contents |
|---|---|
| [ROADMAP.md](ROADMAP.md) | What is built, what is next, and what is deliberately out of scope |
| [DEVELOPMENT.md](DEVELOPMENT.md) | Setup, running, checks, repository layout, conventions |
| [verity-technical-architecture.md](verity-technical-architecture.md) | Architecture, domain model, IPC contracts, security boundaries |
| [docs/implementation-plan.md](docs/implementation-plan.md) | Working checklist, tracked task by task |

## License

Not yet licensed. All rights reserved. "Verity" is a working name and has not been checked for trademark or domain availability.
