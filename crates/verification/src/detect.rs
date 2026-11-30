//! Suggesting a profile from a repository's own manifests.
//!
//! Detection only reads `package.json` and `Cargo.toml` at the top level and
//! proposes commands. It never runs anything: a suggestion becomes a profile
//! only when the user saves it, and each command still needs approval
//! before its first run.

use std::path::Path;

use verity_domain::{CheckKind, CommandDraft};

/// Manifests larger than this are ignored rather than parsed.
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;

const QUICK_SECS: u32 = 10 * 60;
const LONG_SECS: u32 = 30 * 60;

/// A proposed profile. Nothing in it is approved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub name: String,
    pub commands: Vec<CommandDraft>,
    /// What each part was derived from, for showing the user
    /// (`package.json scripts (pnpm)`, `Cargo.toml`).
    pub sources: Vec<String>,
}

/// Look at `root` and propose commands. Returns an empty suggestion when
/// nothing is recognized.
pub fn suggest(root: &Path) -> Suggestion {
    let mut commands = Vec::new();
    let mut sources = Vec::new();
    let mut names = Vec::new();

    if let Some(manifest) = read_small(&root.join("package.json"))
        && let Ok(json) = serde_json::from_str::<serde_json::Value>(&manifest)
    {
        let pm = package_manager(root, &json);
        let scripts = json.get("scripts").and_then(|s| s.as_object());
        let mut found = 0;
        for (kind, candidates, timeout) in [
            (
                CheckKind::Typecheck,
                &["typecheck", "type-check", "tsc"][..],
                QUICK_SECS,
            ),
            (CheckKind::Lint, &["lint"][..], QUICK_SECS),
            (CheckKind::Test, &["test"][..], LONG_SECS),
            (CheckKind::Build, &["build"][..], LONG_SECS),
        ] {
            let Some(script) = candidates
                .iter()
                .find(|c| scripts.is_some_and(|s| s.contains_key(**c)))
            else {
                continue;
            };
            found += 1;
            commands.push(draft(
                &format!("{pm} {script}"),
                kind,
                pm,
                &["run", script],
                timeout,
            ));
        }
        if found > 0 {
            sources.push(format!("package.json scripts ({pm})"));
            names.push(pm);
        }
    }

    if root.join("Cargo.toml").is_file() {
        commands.push(draft(
            "cargo check",
            CheckKind::Typecheck,
            "cargo",
            &["check", "--workspace", "--all-targets"],
            LONG_SECS,
        ));
        commands.push(draft(
            "cargo clippy",
            CheckKind::Lint,
            "cargo",
            &[
                "clippy",
                "--workspace",
                "--all-targets",
                "--",
                "-D",
                "warnings",
            ],
            LONG_SECS,
        ));
        commands.push(draft(
            "cargo test",
            CheckKind::Test,
            "cargo",
            &["test", "--workspace"],
            LONG_SECS,
        ));
        sources.push("Cargo.toml".into());
        names.push("cargo");
    }

    // Plans order by kind; keep the suggestion in that order too.
    commands.sort_by_key(|c| c.kind);
    let name = if names.is_empty() {
        "Checks".to_owned()
    } else {
        format!("Default ({})", names.join(" + "))
    };
    Suggestion {
        name,
        commands,
        sources,
    }
}

/// `packageManager` (`pnpm@9…`) first, then the lockfile, else npm.
fn package_manager(root: &Path, manifest: &serde_json::Value) -> &'static str {
    let declared = manifest
        .get("packageManager")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    for pm in ["pnpm", "yarn", "bun", "npm"] {
        if declared.starts_with(&format!("{pm}@")) {
            return pm;
        }
    }
    if root.join("pnpm-lock.yaml").is_file() {
        "pnpm"
    } else if root.join("yarn.lock").is_file() {
        "yarn"
    } else if root.join("bun.lockb").is_file() || root.join("bun.lock").is_file() {
        "bun"
    } else {
        "npm"
    }
}

fn read_small(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_MANIFEST_BYTES {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

fn draft(
    name: &str,
    kind: CheckKind,
    program: &str,
    args: &[&str],
    timeout_secs: u32,
) -> CommandDraft {
    CommandDraft {
        id: None,
        name: name.into(),
        kind,
        program: program.into(),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
        working_dir: None,
        timeout_secs,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn programs(s: &Suggestion) -> Vec<String> {
        s.commands
            .iter()
            .map(|c| format!("{} {}", c.program, c.args.join(" ")))
            .collect()
    }

    #[test]
    fn package_scripts_become_run_commands_with_the_right_manager() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("package.json"),
            r#"{ "scripts": { "build": "vite build", "test": "vitest run", "typecheck": "tsc", "dev": "vite" } }"#,
        )
        .unwrap();
        fs::write(dir.path().join("pnpm-lock.yaml"), "").unwrap();

        let s = suggest(dir.path());
        assert_eq!(
            programs(&s),
            ["pnpm run typecheck", "pnpm run test", "pnpm run build"]
        );
        assert_eq!(s.sources, ["package.json scripts (pnpm)"]);
        assert_eq!(s.name, "Default (pnpm)");
        assert!(s.commands.iter().all(|c| c.id.is_none()));
    }

    #[test]
    fn the_declared_package_manager_wins() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("package.json"),
            r#"{ "packageManager": "yarn@4.1.0", "scripts": { "lint": "eslint ." } }"#,
        )
        .unwrap();
        fs::write(dir.path().join("pnpm-lock.yaml"), "").unwrap();
        assert_eq!(programs(&suggest(dir.path())), ["yarn run lint"]);
    }

    #[test]
    fn npm_is_the_fallback_and_cargo_is_detected() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("package.json"),
            r#"{ "scripts": { "test": "jest" } }"#,
        )
        .unwrap();
        fs::write(dir.path().join("Cargo.toml"), "[workspace]\n").unwrap();
        let s = suggest(dir.path());
        assert_eq!(
            programs(&s),
            [
                "cargo check --workspace --all-targets",
                "cargo clippy --workspace --all-targets -- -D warnings",
                "npm run test",
                "cargo test --workspace",
            ]
        );
        assert_eq!(s.name, "Default (npm + cargo)");
    }

    #[test]
    fn nothing_recognized_suggests_nothing() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("package.json"), "{ not json").unwrap();
        let s = suggest(dir.path());
        assert!(s.commands.is_empty());
        assert!(s.sources.is_empty());
    }

    #[test]
    fn suggestions_are_valid_profile_commands() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("package.json"),
            r#"{ "scripts": { "lint": "x", "test": "x", "build": "x", "tsc": "x" } }"#,
        )
        .unwrap();
        fs::write(dir.path().join("Cargo.toml"), "").unwrap();
        let s = suggest(dir.path());
        verity_domain::VerificationProfile::new(uuid::Uuid::new_v4(), s.name, s.commands).unwrap();
    }
}
