# Development

How to build, run, test and change Verity. For what the product is, see [README.md](../README.md). For where it is going and what is done, see [implementation-plan.md](implementation-plan.md). For the design, see [architecture.md](architecture.md).

## Prerequisites (Windows 10/11)

- [Rust](https://rustup.rs/) stable toolchain
- [Node.js](https://nodejs.org/) 20+ (CI uses 24)
- [pnpm](https://pnpm.io/installation)
- Visual Studio C++ Build Tools ("Desktop development with C++")
- [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) (already present on Windows 11)
- [Git for Windows](https://git-scm.com/download/win). Verity shells out to `git`, and the Git tests create real repositories.

Windows is the only supported platform for now. The core crates are portable in principle, but nothing else is tested.

## Run the app

```sh
pnpm install
pnpm tauri dev      # desktop app with hot reload
pnpm tauri build    # production build and installer
```

| You change | What happens |
|---|---|
| `src/` (frontend) | Hot-reloads through Vite (port 1420), with no restart |
| Rust code | `tauri dev` rebuilds and restarts the app window |
| `migrations/` | Triggers a rebuild, because `storage` embeds them at compile time |
| `tauri.conf.json`, `capabilities/` | Restart `pnpm tauri dev` yourself |

`pnpm dev` alone runs only the Vite frontend in a browser. The IPC commands do not exist there, so most screens will fail. Use `pnpm tauri dev`.

### Where the app keeps data

Everything lives under `%LOCALAPPDATA%\Verity\`. The SQLite database is `verity.db`, with `-wal` and `-shm` sidecar files while it is open. Logs go to stderr; set `RUST_LOG` (for example `RUST_LOG=debug`) to change the level. The default is `info`.

To reset local state, close the app and delete `%LOCALAPPDATA%\Verity\`.

To try a branch without touching your own data (for example one that adds a migration), point the app at another folder with `VERITY_DATA_DIR`:

```powershell
$env:VERITY_DATA_DIR = "$env:TEMP\verity-try"; pnpm tauri dev
```

## Checks

CI (`.github/workflows/ci.yml`, `windows-latest`) runs all of these on every pull request. Run them locally before pushing:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pnpm build          # tsc type check + production frontend build
pnpm test           # Vitest
```

Useful narrower runs:

```sh
cargo test -p verity-git                    # one crate
cargo test -p verity-git --test inspect     # one integration test file
pnpm typecheck                              # tsc --noEmit
```

## Repository layout

```text
crates/              Rust core, independent of Tauri
  domain/              entities and rules; no I/O, no Tokio, no SQLite
  application/         use cases and the ports (traits) they depend on
  storage/             SQLite connection, migrations, repositories
  git/                 Git CLI wrapper behind the GitInspector trait
  filesystem/          file watching
  agents/              agent adapters
  process_runner/      safe process execution
  verification/        verification engine
  evidence/            evidence and hashing
  reporting/           proof reports
src-tauri/           Tauri shell: setup, app state, commands, DTOs
src/                 React frontend
contract/            IPC contract fixtures shared by Rust and TypeScript
migrations/          SQLite migrations (repository root)
docs/                architecture, development guide, implementation plan (the progress tracker)
```

The architecture doc's tree (§2) matches this layout.

### Dependency rules

- `domain` depends on no infrastructure: no Tauri, SQLite, Tokio or OS APIs. It validates lexically (for example, "path is absolute"); anything that touches the filesystem happens in the application layer.
- Core crates never import Tauri. `src-tauri` wires them together.
- `application` defines the traits it needs (for example `ProjectStore`); `storage` and `git` implement them.
- The frontend never touches the filesystem, spawns processes, or queries SQLite. It calls typed Tauri commands, and the Rust side validates everything.

## Changing the IPC surface

Commands, DTOs and error codes are mirrored by hand between Rust and TypeScript, and shared fixtures in [`contract/`](../contract/) keep the two sides honest:

| Check | Verifies |
|---|---|
| `cargo test` (`src-tauri/src/contract.rs`) | DTOs serialize to exactly the fixtures; command and error-code lists match |
| `pnpm build` (`tsc`, via `src/lib/contract.check.ts`) | TS types accept the fixtures, with no missing or extra keys |
| `pnpm test` (`src/lib/contract.test.ts`) | TS command and error-code lists match |

To add or change a command:

1. Implement the use case in `application` (and any storage or Git support it needs).
2. Add the DTO in `src-tauri/src/dto.rs` and the command in `src-tauri/src/commands/`, then register it in `lib.rs`.
3. Add or update the fixture in `contract/`, including `commands.json` and `error-codes.json` when relevant.
4. Update `src/lib/types.ts` and the wrapper in `src/lib/ipc.ts`.
5. Run all five checks above.

Conventions: DTOs are separate from domain entities; fields are `camelCase` (`#[serde(rename_all = "camelCase")]`); entity references are UUID strings; errors are structured `{ code, message, details? }`. Unexpected errors are logged and replaced with a generic message at the IPC boundary so internals do not leak. Long-running work returns immediately and reports progress through events.

## Database and migrations

- Migrations are numbered SQL files in `migrations/` and are embedded into `storage` at compile time.
- **Never edit a migration that has been applied or merged.** sqlx stores a checksum and refuses to start if it changes. Add a new numbered migration instead. During local development you can reset by deleting `%LOCALAPPDATA%\Verity\`.
- The database runs in WAL mode with foreign keys on. Use transactions for multi-row writes.
- sqlx 0.9 accepts only static SQL strings, so write queries as literals with bound parameters. Never build SQL with `format!`.
- Root paths are compared case-insensitively (`COLLATE NOCASE`), because Windows paths are.
- Add a table in the phase that first needs it, not before.

## Working with Git in code

Git is driven through the CLI, never `git2`, behind the `GitInspector` trait so the implementation can be swapped.

- Always pass arguments as an array. Never build a command string or go through PowerShell or `cmd.exe`.
- Every invocation passes `-c core.fsmonitor=false`. A repository's own config can name a program for `git status` to run, and repositories are untrusted. A regression test (`repository_fsmonitor_config_is_never_executed`) fails if the flag is removed.
- Commands have a timeout and are killed on drop, never prompt, and run with `LC_ALL=C` so error text can be matched.
- Tests create throwaway repositories with `tempfile`. Cover paths with spaces and non-ASCII characters.

## Testing conventions

- Test against real things where it is cheap: temporary SQLite files, temporary Git repositories.
- Every `DomainError` variant has a test.
- A security control should have a test that **fails when the control is removed**. Verify that by removing it once.
- Tick plan boxes in the same pull request that delivers the work, once it is tested (and, for UI, run in the app). The rules, including the `Pending:` convention for partly finished items, are at the top of [implementation-plan.md](implementation-plan.md).

## Workflow

- Branch from `dev`; never commit to `dev` directly. Open a pull request into `dev` and squash-merge it once checks pass.
- Commit messages follow Conventional Commits: `feat:`, `feat(git):`, `fix:`, `build:`, `ci:`, `chore:`, `docs:`.
- Keep a pull request to one step of the plan. In the description, note limits and anything you chose not to do.
- If the implementation contradicts the architecture doc, update the doc in the same pull request.
- Several tools or sessions may share one working directory. Prefer a separate worktree per branch (`git worktree add ..\verity-<topic> -b <branch> dev`), and stage files by path rather than `git add -A`.

## Troubleshooting

| Symptom | Likely cause |
|---|---|
| `git_not_installed` error in the app | `git` is not on `PATH`; install Git for Windows and restart the terminal |
| App fails at startup with a migration error | A migration changed after being applied; add a new one, or delete `%LOCALAPPDATA%\Verity\` |
| `pnpm dev` shows errors about missing commands | Run `pnpm tauri dev` instead; the IPC layer exists only inside Tauri |
| Rust build fails linking on Windows | The Visual Studio C++ Build Tools are missing |
| Blank window | WebView2 Runtime is missing (Windows 10) |
| Git error about "dubious ownership" | Git refuses repositories owned by another user; it surfaces as `CommandFailed` with Git's own message |
| Rust changes not picked up in `tauri dev` | Restart the dev command |
