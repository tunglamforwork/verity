//! A minimal view of running processes, via `sysinfo`.

use std::ffi::OsStr;
use std::path::PathBuf;

use chrono::{DateTime, Utc};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

use crate::{AgentError, AgentResult};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    /// Read from the process itself; `None` when the OS refuses (another
    /// user's or an elevated process).
    pub cwd: Option<PathBuf>,
    pub started_at: DateTime<Utc>,
}

/// Running processes, either the given `pids` or all of them, kept when
/// `keep` accepts their executable name. The working directory is read only
/// for the kept ones, and only when `with_cwd` is set, since reading it means
/// opening each process.
///
/// Blocking: call from `spawn_blocking`.
pub(crate) fn list(
    pids: Option<&[u32]>,
    keep: impl Fn(&OsStr) -> bool,
    with_cwd: bool,
) -> AgentResult<Vec<ProcessInfo>> {
    let mut sys = System::new().map_err(|e| AgentError::Processes(e.to_string()))?;
    let wanted: Vec<Pid> = pids
        .unwrap_or_default()
        .iter()
        .map(|&p| Pid::from_u32(p))
        .collect();
    let scope = match pids {
        Some(_) => ProcessesToUpdate::Some(&wanted),
        None => ProcessesToUpdate::All,
    };
    sys.refresh_processes_specifics(scope, true, ProcessRefreshKind::nothing());

    let kept: Vec<Pid> = sys
        .processes()
        .iter()
        .filter(|(_, p)| keep(p.name()))
        .map(|(pid, _)| *pid)
        .collect();
    if with_cwd && !kept.is_empty() {
        sys.refresh_processes_specifics(
            ProcessesToUpdate::Some(&kept),
            false,
            ProcessRefreshKind::nothing().with_cwd(UpdateKind::Always),
        );
    }

    Ok(kept
        .iter()
        .filter_map(|pid| sys.process(*pid))
        .map(|p| ProcessInfo {
            pid: p.pid().as_u32(),
            name: p.name().to_string_lossy().into_owned(),
            cwd: p
                .cwd()
                .filter(|c| !c.as_os_str().is_empty())
                .map(PathBuf::from),
            started_at: DateTime::from_timestamp(p.start_time() as i64, 0).unwrap_or_default(),
        })
        .collect())
}

/// `opencode.exe` → `opencode`, compared case-insensitively.
pub(crate) fn name_stem_is(name: &OsStr, stem: &str) -> bool {
    let name = name.to_string_lossy();
    let base = name
        .strip_suffix(".exe")
        .or_else(|| name.strip_suffix(".EXE"))
        .unwrap_or(&name);
    base.eq_ignore_ascii_case(stem)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_this_test_process_with_its_working_directory() {
        let me = std::process::id();
        let found = list(Some(&[me]), |_| true, true).unwrap();
        let p = found.iter().find(|p| p.pid == me).expect("own process");
        assert!(!p.name.is_empty());
        let cwd = std::env::current_dir().unwrap();
        assert!(
            crate::same_dir(p.cwd.as_deref().expect("own cwd is readable"), &cwd),
            "{p:?} vs {cwd:?}"
        );
        assert!(p.started_at <= Utc::now());
        assert!(p.started_at > Utc::now() - chrono::Duration::hours(1));
    }

    #[test]
    fn unknown_pids_are_simply_absent() {
        // Pids are multiples of 4 on Windows; this one is not a valid pid.
        assert!(
            list(Some(&[u32::MAX - 2]), |_| true, false)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn name_stems_match_with_or_without_exe() {
        assert!(name_stem_is(OsStr::new("opencode.exe"), "opencode"));
        assert!(name_stem_is(OsStr::new("OpenCode.EXE"), "opencode"));
        assert!(name_stem_is(OsStr::new("opencode"), "opencode"));
        assert!(!name_stem_is(OsStr::new("opencode-helper.exe"), "opencode"));
    }
}
