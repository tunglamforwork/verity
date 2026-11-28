# Verity: notes for Claude Code

Verity is a local-first Windows desktop app (Tauri 2, Rust, React) that independently verifies what a coding agent did. Read [README.md](README.md) for the product in two minutes.

## Where things live

| You need | Read |
|---|---|
| What to build next, what is done, priorities, scope limits, open decisions | [docs/implementation-plan.md](docs/implementation-plan.md), the **only** tracking doc |
| Design, domain model, IPC, security rules | [docs/architecture.md](docs/architecture.md) |
| Setup, checks, conventions, Git workflow | [docs/development.md](docs/development.md) |

## Implementing a phase

1. Open `docs/implementation-plan.md`. Follow its **How to use and update this file** section: it says how to find the current phase and next item, and which architecture sections to read first.
2. Build the item. Respect the dependency rules in `docs/development.md` (core crates never import Tauri; `domain` has no I/O; argument arrays only, never shell strings).
3. Run the checks in `docs/development.md#checks`.
4. **Before you finish, update the plan in the same change:** tick every box the work completes, add `**Pending:** <condition>` to anything only partly done, and edit item text if you built something different from what it says. Do not tick stubs, untested code, or UI you did not run.
5. If you changed behaviour the architecture doc describes, update `docs/architecture.md` too.

## Rules

- Never write status ("done", "in progress", "next") anywhere except the plan. Link to it instead.
- Branch from `dev`; never commit to `dev` directly. Conventional Commits; one plan step per pull request.
- Add a new numbered migration for schema changes; never edit one that has been merged.
