//! Claude Code: read its live-session registry.
//!
//! While running, Claude Code writes `<config dir>/sessions/<pid>.json`
//! holding at least `pid`, `sessionId`, `cwd` and `startedAt` (milliseconds
//! since the epoch). The config dir is `%CLAUDE_CONFIG_DIR%`, else
//! `~/.claude`; profiles kept in `~/.claude-<name>` are read too, because an
//! app launched from the desktop does not inherit a terminal's
//! `CLAUDE_CONFIG_DIR`.
//!
//! A file can outlive its process (a crash), and Windows reuses pids. An
//! entry counts only if a process with that pid is running and started no
//! later than the session did.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::Deserialize;
use verity_domain::AgentType;

use crate::process::{self, ProcessInfo};
use crate::{AgentAdapter, AgentResult, DetectedSession, home_dir};

/// Registry files read per config dir, and the largest one read. Both are
/// far above what a real registry holds; they bound a hostile or broken one.
const MAX_FILES: usize = 256;
const MAX_FILE_BYTES: u64 = 64 * 1024;

/// Slack for clocks and for the gap between process start and the
/// registry's own timestamp.
const START_SLACK_SECS: i64 = 5;

#[derive(Debug, Clone)]
pub struct ClaudeCodeAdapter {
    config_dirs: Vec<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RegistryEntry {
    pub pid: u32,
    pub session_id: Option<String>,
    pub cwd: PathBuf,
    /// Milliseconds since the epoch.
    pub started_at: Option<i64>,
}

impl ClaudeCodeAdapter {
    /// Read registries from exactly these config dirs.
    pub fn new(config_dirs: Vec<PathBuf>) -> Self {
        Self { config_dirs }
    }

    /// `%CLAUDE_CONFIG_DIR%`, `~/.claude` and every `~/.claude-*` folder.
    pub fn for_current_user() -> Self {
        let mut dirs = Vec::new();
        if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from) {
            dirs.push(dir);
        }
        if let Some(home) = home_dir() {
            dirs.push(home.join(".claude"));
            if let Ok(entries) = std::fs::read_dir(&home) {
                for e in entries.flatten() {
                    let name = e.file_name();
                    if name.to_string_lossy().starts_with(".claude-")
                        && e.file_type().is_ok_and(|t| t.is_dir())
                    {
                        dirs.push(e.path());
                    }
                }
            }
        }
        let mut seen = HashSet::new();
        dirs.retain(|d| seen.insert(d.to_string_lossy().to_lowercase()));
        Self::new(dirs)
    }

    fn detect_blocking(&self) -> AgentResult<Vec<DetectedSession>> {
        let entries: Vec<RegistryEntry> = self
            .config_dirs
            .iter()
            .flat_map(|d| read_registry(&d.join("sessions")))
            .collect();
        if entries.is_empty() {
            return Ok(vec![]);
        }
        let pids: Vec<u32> = entries.iter().map(|e| e.pid).collect();
        let running = process::list(Some(&pids), |_| true, false)?;
        Ok(match_registry(entries, &running))
    }
}

impl AgentAdapter for ClaudeCodeAdapter {
    fn agent_type(&self) -> AgentType {
        AgentType::ClaudeCode
    }

    async fn detect(&self) -> AgentResult<Vec<DetectedSession>> {
        let this = self.clone();
        tokio::task::spawn_blocking(move || this.detect_blocking()).await?
    }
}

/// Every well-formed `<pid>.json` in `dir`. Anything unreadable is skipped:
/// the registry belongs to another program and may be mid-write.
pub(crate) fn read_registry(dir: &Path) -> Vec<RegistryEntry> {
    let Ok(listing) = std::fs::read_dir(dir) else {
        return vec![];
    };
    listing
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter(|e| {
            e.metadata()
                .is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE_BYTES)
        })
        .take(MAX_FILES)
        .filter_map(|e| std::fs::read(e.path()).ok())
        .filter_map(|bytes| serde_json::from_slice::<RegistryEntry>(&bytes).ok())
        .filter(|entry| entry.cwd.is_absolute())
        .collect()
}

/// Keep entries whose process is still the one that registered them.
pub(crate) fn match_registry(
    entries: Vec<RegistryEntry>,
    running: &[ProcessInfo],
) -> Vec<DetectedSession> {
    let mut seen = HashSet::new();
    entries
        .into_iter()
        .filter_map(|entry| {
            let proc = running.iter().find(|p| p.pid == entry.pid)?;
            let started = entry
                .started_at
                .and_then(DateTime::<Utc>::from_timestamp_millis);
            if let Some(started) = started
                && proc.started_at.timestamp() > started.timestamp() + START_SLACK_SECS
            {
                // The pid now belongs to a process younger than the session.
                return None;
            }
            if !seen.insert(entry.pid) {
                return None;
            }
            Some(DetectedSession {
                agent_type: AgentType::ClaudeCode,
                pid: entry.pid,
                working_directory: entry.cwd,
                external_id: entry.session_id.filter(|s| !s.trim().is_empty()),
                started_at: started.or(Some(proc.started_at)),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use chrono::Duration;

    use super::*;

    fn abs(name: &str) -> PathBuf {
        if cfg!(windows) {
            format!(r"D:\work\{name}").into()
        } else {
            format!("/work/{name}").into()
        }
    }

    fn proc(pid: u32, started_at: DateTime<Utc>) -> ProcessInfo {
        ProcessInfo {
            pid,
            name: "claude.exe".into(),
            cwd: None,
            started_at,
        }
    }

    fn entry(pid: u32, started_at: DateTime<Utc>) -> RegistryEntry {
        RegistryEntry {
            pid,
            session_id: Some(format!("sess-{pid}")),
            cwd: abs("repo"),
            started_at: Some(started_at.timestamp_millis()),
        }
    }

    #[test]
    fn live_entries_are_detected_and_stale_or_reused_pids_are_not() {
        let now = Utc::now();
        let entries = vec![
            entry(1, now),                      // alive, process started first
            entry(2, now),                      // process gone
            entry(3, now - Duration::hours(1)), // pid reused by a newer process
            entry(1, now),                      // same pid in a second config dir
        ];
        let running = [
            proc(1, now - Duration::seconds(3)),
            proc(3, now - Duration::minutes(5)),
        ];

        let found = match_registry(entries, &running);

        assert_eq!(found.len(), 1);
        assert_eq!(found[0].pid, 1);
        assert_eq!(found[0].external_id.as_deref(), Some("sess-1"));
        assert_eq!(found[0].working_directory, abs("repo"));
        assert_eq!(found[0].agent_type, AgentType::ClaudeCode);
    }

    #[test]
    fn registry_reading_skips_junk_relative_paths_and_huge_files() {
        let dir = tempfile::tempdir().unwrap();
        let good = serde_json::json!({
            "pid": 10, "sessionId": "abc", "cwd": abs("my repo ü"),
            "startedAt": 1_795_948_866_627_i64, "status": "busy", "extra": [1, 2]
        });
        std::fs::write(dir.path().join("10.json"), good.to_string()).unwrap();
        std::fs::write(dir.path().join("11.json"), "{ not json").unwrap();
        std::fs::write(
            dir.path().join("12.json"),
            r#"{"pid": 12, "cwd": "relative/dir"}"#,
        )
        .unwrap();
        std::fs::write(dir.path().join("13.json"), "x".repeat(70 * 1024)).unwrap();
        std::fs::write(dir.path().join("14.key"), "{}").unwrap();

        let entries = read_registry(dir.path());

        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].pid, 10);
        assert_eq!(entries[0].session_id.as_deref(), Some("abc"));
        assert_eq!(entries[0].cwd, abs("my repo ü"));
        assert!(read_registry(&dir.path().join("missing")).is_empty());
    }

    #[tokio::test]
    async fn detects_a_registered_live_process_end_to_end() {
        let config = tempfile::tempdir().unwrap();
        let sessions = config.path().join("sessions");
        std::fs::create_dir(&sessions).unwrap();
        let me = std::process::id();
        let cwd = std::env::current_dir().unwrap();
        let file = serde_json::json!({
            "pid": me, "sessionId": "live-1", "cwd": cwd,
            "startedAt": Utc::now().timestamp_millis(),
        });
        std::fs::write(sessions.join(format!("{me}.json")), file.to_string()).unwrap();

        let found = ClaudeCodeAdapter::new(vec![config.path().into(), "nowhere".into()])
            .detect()
            .await
            .unwrap();

        assert_eq!(found.len(), 1);
        assert_eq!(found[0].pid, me);
        assert_eq!(found[0].external_id.as_deref(), Some("live-1"));
    }
}
