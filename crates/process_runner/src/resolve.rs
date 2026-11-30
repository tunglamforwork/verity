//! Finding the executable a command names, without ever looking in the
//! folder the command runs in.
//!
//! `CreateProcess` searches the current directory before `PATH`, so a
//! repository could plant `npm.cmd` next to its sources and have it run in
//! place of the real one. Verity therefore resolves every program to a full
//! path itself: a bare name only through absolute `PATH` entries, and an
//! explicit relative path only against the working directory.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use crate::error::RunnerError;

/// Extensions Verity will launch. Other `PATHEXT` entries (`.ps1`, `.vbs`,
/// `.js`) need a script host and are never run implicitly.
const RUNNABLE: [&str; 4] = [".com", ".exe", ".bat", ".cmd"];

/// The program to launch, as a full path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedProgram {
    pub path: PathBuf,
    /// A `.bat` or `.cmd` file, which Windows runs through `cmd.exe`.
    pub is_batch: bool,
}

/// Resolve `program` for a command running in `cwd`.
///
/// - A bare name (`npm`) is looked up in each absolute directory of
///   `path_var`, trying the `PATHEXT` extensions Verity runs. Relative `PATH`
///   entries (such as `.`) are skipped, and `cwd` is never searched.
/// - A relative path (`scripts\check.cmd`) is taken relative to `cwd`.
/// - An absolute path is used as given.
pub fn resolve_program(
    program: &OsStr,
    cwd: &Path,
    path_var: Option<&OsStr>,
    pathext: Option<&OsStr>,
) -> Result<ResolvedProgram, RunnerError> {
    let not_found = || RunnerError::ProgramNotFound(program.to_owned());
    if program.is_empty() {
        return Err(not_found());
    }
    let exts = extensions(pathext);
    let as_path = Path::new(program);
    let has_dir = as_path.is_absolute() || as_path.components().count() > 1 || {
        let s = program.to_string_lossy();
        s.contains('/') || s.contains('\\')
    };

    if has_dir {
        let full = if as_path.is_absolute() {
            as_path.to_path_buf()
        } else {
            cwd.join(as_path)
        };
        return candidates(&full, &exts)
            .into_iter()
            .find(|p| p.is_file())
            .map(resolved)
            .ok_or_else(not_found);
    }

    let dirs = path_var.map(std::env::split_paths).into_iter().flatten();
    for dir in dirs.filter(|d| d.is_absolute()) {
        if let Some(found) = candidates(&dir.join(as_path), &exts)
            .into_iter()
            .find(|p| p.is_file())
        {
            return Ok(resolved(found));
        }
    }
    Err(not_found())
}

/// `base` itself when it already ends in a runnable extension, then `base`
/// with each extension appended.
fn candidates(base: &Path, exts: &[String]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if extension_of(base).is_some_and(|e| exts.contains(&e)) {
        out.push(base.to_path_buf());
    }
    for ext in exts {
        let mut name: OsString = base.as_os_str().to_owned();
        name.push(ext);
        out.push(PathBuf::from(name));
    }
    out
}

/// `PATHEXT` filtered to what Verity runs, lower-cased, in `PATHEXT` order.
fn extensions(pathext: Option<&OsStr>) -> Vec<String> {
    let listed = pathext
        .map(|v| v.to_string_lossy().to_lowercase())
        .unwrap_or_else(|| ".com;.exe;.bat;.cmd".into());
    let mut exts: Vec<String> = listed
        .split(';')
        .map(str::trim)
        .filter(|e| RUNNABLE.contains(e))
        .map(str::to_owned)
        .collect();
    exts.dedup();
    if exts.is_empty() {
        exts = RUNNABLE.iter().map(|e| (*e).to_owned()).collect();
    }
    exts
}

fn extension_of(path: &Path) -> Option<String> {
    path.extension()
        .map(|e| format!(".{}", e.to_string_lossy().to_lowercase()))
}

fn resolved(path: PathBuf) -> ResolvedProgram {
    let is_batch = matches!(extension_of(&path).as_deref(), Some(".bat" | ".cmd"));
    ResolvedProgram { path, is_batch }
}

/// Characters `cmd.exe` interprets even inside quotes, or that end a command
/// line. A `.bat`/`.cmd` shim receives its arguments through `cmd.exe`, so an
/// argument containing one is refused rather than escaped. (The standard
/// library also escapes batch arguments; this is a second, stricter line.)
const BATCH_UNSAFE: [char; 10] = ['%', '!', '"', '^', '&', '|', '<', '>', '\r', '\n'];

/// Refuse arguments that `cmd.exe` could reinterpret.
pub fn check_batch_args(args: &[OsString]) -> Result<(), RunnerError> {
    for (index, arg) in args.iter().enumerate() {
        let text = arg.to_string_lossy();
        if let Some(c) = text
            .chars()
            .find(|c| BATCH_UNSAFE.contains(c) || *c == '\0')
        {
            return Err(RunnerError::UnsafeBatchArgument {
                index,
                character: c,
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn touch(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }

    #[test]
    fn bare_names_come_from_path_with_pathext() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin ü");
        touch(&bin.join("tool.CMD"));
        let cwd = dir.path().join("repo");
        fs::create_dir_all(&cwd).unwrap();

        let found = resolve_program(
            OsStr::new("tool"),
            &cwd,
            Some(bin.as_os_str()),
            Some(OsStr::new(".COM;.EXE;.BAT;.CMD;.PS1")),
        )
        .unwrap();
        // Windows file names compare case-insensitively.
        assert!(
            found
                .path
                .to_string_lossy()
                .eq_ignore_ascii_case(&bin.join("tool.CMD").to_string_lossy())
        );
        assert!(found.is_batch);
    }

    #[test]
    fn exe_wins_over_cmd_in_pathext_order() {
        let dir = tempfile::tempdir().unwrap();
        touch(&dir.path().join("tool.cmd"));
        touch(&dir.path().join("tool.exe"));
        let found = resolve_program(
            OsStr::new("tool"),
            dir.path(),
            Some(dir.path().as_os_str()),
            None,
        )
        .unwrap();
        assert_eq!(found.path, dir.path().join("tool.exe"));
        assert!(!found.is_batch);
    }

    #[test]
    fn the_working_directory_is_never_searched_for_bare_names() {
        let dir = tempfile::tempdir().unwrap();
        let cwd = dir.path().join("repo");
        touch(&cwd.join("npm.cmd"));
        let empty = dir.path().join("empty");
        fs::create_dir_all(&empty).unwrap();
        // Neither the working directory nor a relative `.` PATH entry counts.
        let path = std::env::join_paths([PathBuf::from("."), empty]).unwrap();

        let err = resolve_program(OsStr::new("npm"), &cwd, Some(&path), None).unwrap_err();
        assert!(matches!(err, RunnerError::ProgramNotFound(_)));
    }

    #[test]
    fn script_hosts_are_not_implicitly_runnable() {
        let dir = tempfile::tempdir().unwrap();
        touch(&dir.path().join("tool.ps1"));
        let err = resolve_program(
            OsStr::new("tool"),
            dir.path(),
            Some(dir.path().as_os_str()),
            Some(OsStr::new(".PS1;.EXE")),
        )
        .unwrap_err();
        assert!(matches!(err, RunnerError::ProgramNotFound(_)));
    }

    #[test]
    fn explicit_relative_paths_resolve_against_the_working_directory() {
        let dir = tempfile::tempdir().unwrap();
        touch(&dir.path().join("scripts").join("check.bat"));
        let found = resolve_program(OsStr::new(r"scripts\check"), dir.path(), None, None).unwrap();
        assert_eq!(found.path, dir.path().join("scripts").join("check.bat"));
        let found =
            resolve_program(OsStr::new("scripts/check.bat"), dir.path(), None, None).unwrap();
        assert!(found.is_batch);
    }

    #[test]
    fn missing_programs_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        for program in ["", "nope", r"sub\nope", r"C:\definitely\not\here.exe"] {
            assert!(
                matches!(
                    resolve_program(
                        OsStr::new(program),
                        dir.path(),
                        Some(dir.path().as_os_str()),
                        None
                    ),
                    Err(RunnerError::ProgramNotFound(_))
                ),
                "{program:?}"
            );
        }
    }

    #[test]
    fn batch_arguments_with_cmd_metacharacters_are_refused() {
        assert!(
            check_batch_args(&["run".into(), "test".into(), "a b".into(), r"c:\x".into()]).is_ok()
        );
        for bad in [
            "a&b",
            "%PATH%",
            "x|y",
            "say \"hi\"",
            "!v!",
            "a^b",
            "<in",
            "out>",
            "a\nb",
        ] {
            let err = check_batch_args(&["ok".into(), bad.into()]).unwrap_err();
            assert!(
                matches!(err, RunnerError::UnsafeBatchArgument { index: 1, .. }),
                "{bad:?}"
            );
        }
    }
}
