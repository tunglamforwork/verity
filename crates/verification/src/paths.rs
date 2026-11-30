//! Keeping a command's working directory and program inside the checkout it
//! verifies.
//!
//! The domain already rejects absolute paths and `..` lexically; this
//! resolves the real filesystem (junctions, symbolic links, 8.3 names) and
//! checks again, at the moment a run is planned.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use thiserror::Error;
use verity_process_runner::{ProcessSpec, resolve_spec_program};

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PathError {
    #[error("the checkout folder is not available: {0}")]
    CheckoutMissing(String),

    #[error("working directory {0:?} does not exist in the checkout")]
    WorkingDirectoryMissing(String),

    #[error("{0:?} resolves outside the checkout (through a link or junction)")]
    OutsideCheckout(String),
}

/// The folder a command runs in: `relative` under `checkout`, which must
/// exist and, with every link resolved, still be inside `checkout`.
///
/// Returns the plain (non-canonical) path: `cmd.exe`, which runs `.cmd`
/// shims, refuses `\\?\` working directories.
pub fn resolve_working_dir(checkout: &Path, relative: Option<&str>) -> Result<PathBuf, PathError> {
    let root = std::fs::canonicalize(checkout)
        .map_err(|_| PathError::CheckoutMissing(checkout.display().to_string()))?;
    let Some(relative) = relative else {
        return Ok(checkout.to_path_buf());
    };
    let target = checkout.join(relative);
    let real = std::fs::canonicalize(&target)
        .ok()
        .filter(|p| p.is_dir())
        .ok_or_else(|| PathError::WorkingDirectoryMissing(relative.to_owned()))?;
    if !real.starts_with(&root) {
        return Err(PathError::OutsideCheckout(relative.to_owned()));
    }
    Ok(target)
}

/// A program given as a relative path must, once found, be inside the
/// checkout. Bare names (looked up on `PATH`) and absolute paths name
/// installed tools and are approved as written. A program that cannot be
/// found is left for the run to report.
pub fn check_program(checkout: &Path, cwd: &Path, program: &str) -> Result<(), PathError> {
    let relative_path =
        !Path::new(program).is_absolute() && (program.contains('/') || program.contains('\\'));
    if !relative_path {
        return Ok(());
    }
    let root = std::fs::canonicalize(checkout)
        .map_err(|_| PathError::CheckoutMissing(checkout.display().to_string()))?;
    let spec = ProcessSpec::new(OsStr::new(program), cwd);
    match resolve_spec_program(&spec) {
        Ok(found) => {
            let real = std::fs::canonicalize(&found)
                .map_err(|_| PathError::OutsideCheckout(program.to_owned()))?;
            if real.starts_with(&root) {
                Ok(())
            } else {
                Err(PathError::OutsideCheckout(program.to_owned()))
            }
        }
        // Not found (or not runnable): the run itself reports it.
        Err(_) => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::process::Command;

    use super::*;

    /// A directory junction (no privileges needed, unlike symlinks).
    fn junction(link: &Path, target: &Path) {
        let out = Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    }

    #[test]
    fn folders_inside_the_checkout_resolve() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("repo ü");
        fs::create_dir_all(root.join("packages").join("web")).unwrap();

        assert_eq!(resolve_working_dir(&root, None).unwrap(), root);
        assert_eq!(
            resolve_working_dir(&root, Some("packages/web")).unwrap(),
            root.join("packages/web")
        );
        assert_eq!(
            resolve_working_dir(&root, Some("missing")),
            Err(PathError::WorkingDirectoryMissing("missing".into()))
        );
        assert!(matches!(
            resolve_working_dir(&dir.path().join("gone"), None),
            Err(PathError::CheckoutMissing(_))
        ));
    }

    #[test]
    fn a_junction_out_of_the_checkout_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("repo");
        let outside = dir.path().join("outside");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("evil.cmd"), "@echo off\r\n").unwrap();
        junction(&root.join("escape"), &outside);

        assert_eq!(
            resolve_working_dir(&root, Some("escape")),
            Err(PathError::OutsideCheckout("escape".into()))
        );
        assert_eq!(
            check_program(&root, &root, r"escape\evil.cmd"),
            Err(PathError::OutsideCheckout(r"escape\evil.cmd".into()))
        );
    }

    #[test]
    fn programs_inside_the_checkout_or_on_path_are_fine() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("repo");
        fs::create_dir_all(root.join("scripts")).unwrap();
        fs::write(root.join("scripts").join("check.cmd"), "@echo off\r\n").unwrap();

        assert_eq!(check_program(&root, &root, r"scripts\check"), Ok(()));
        assert_eq!(check_program(&root, &root, "pnpm"), Ok(()));
        assert_eq!(
            check_program(&root, &root, r"C:\Windows\System32\where.exe"),
            Ok(())
        );
        // Not found: the run reports it.
        assert_eq!(check_program(&root, &root, r"scripts\missing"), Ok(()));
    }
}
