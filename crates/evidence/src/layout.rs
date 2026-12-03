//! Where each kind of evidence is stored, relative to the evidence folder:
//!
//! ```text
//! {task-id}/{run-id}/01-git-diff.patch
//! {task-id}/{run-id}/03-cargo-test.stdout.log
//! {task-id}/{run-id}/manifest.json
//! {task-id}/change-sets/{change-set-id}.patch
//! ```

use uuid::Uuid;

/// Longest slug taken from a check name.
const MAX_SLUG: usize = 40;

/// The folder holding one run's evidence.
pub fn run_folder(task_id: Uuid, run_id: Uuid) -> String {
    format!("{task_id}/{run_id}")
}

/// A file produced by one check: `{position}-{name}.{suffix}`. The position
/// keeps names unique within a run, whatever the check names are.
pub fn check_file(task_id: Uuid, run_id: Uuid, position: u32, name: &str, suffix: &str) -> String {
    format!(
        "{}/{:02}-{}.{suffix}",
        run_folder(task_id, run_id),
        position + 1,
        slug(name)
    )
}

pub fn manifest_file(task_id: Uuid, run_id: Uuid) -> String {
    format!("{}/manifest.json", run_folder(task_id, run_id))
}

pub fn change_set_patch(task_id: Uuid, change_set_id: Uuid) -> String {
    format!("{task_id}/change-sets/{change_set_id}.patch")
}

/// Lowercase ASCII letters and digits, anything else collapsed to `-`.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
        if out.len() >= MAX_SLUG {
            break;
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "check".into()
    } else {
        trimmed.into()
    }
}

#[cfg(test)]
mod tests {
    use verity_domain::validate_storage_path;

    use super::*;

    #[test]
    fn paths_are_valid_storage_paths() {
        let (t, r) = (Uuid::new_v4(), Uuid::new_v4());
        for name in [
            "Git diff",
            "",
            "..",
            "  cargo test -- --nocapture ",
            "ü ß",
            "a\\b:c",
        ] {
            let p = check_file(t, r, 0, name, "stdout.log");
            validate_storage_path(&p).unwrap();
        }
        validate_storage_path(&manifest_file(t, r)).unwrap();
        validate_storage_path(&change_set_patch(t, r)).unwrap();
    }

    #[test]
    fn check_files_are_numbered_and_slugged() {
        let (t, r) = (Uuid::new_v4(), Uuid::new_v4());
        assert_eq!(
            check_file(t, r, 2, "Cargo Test (all)", "stdout.log"),
            format!("{t}/{r}/03-cargo-test-all.stdout.log")
        );
        assert_eq!(
            check_file(t, r, 0, "..", "patch"),
            format!("{t}/{r}/01-check.patch")
        );
        assert!(slug(&"x".repeat(200)).len() <= MAX_SLUG);
    }
}
