//! Collects and stores logs, test results, diffs, hashes and artifacts.
//!
//! Evidence lives in Verity's own folder (`%LOCALAPPDATA%/Verity/evidence`),
//! never in the repository. Every file is written once, hashed as it is
//! written, and re-hashed when it is read back. A matching hash shows the
//! file is the one captured; it does not show that what produced it was
//! trustworthy.

mod layout;
mod manifest;
mod store;

pub use layout::{change_set_patch, check_file, manifest_file, run_folder};
pub use manifest::{MANIFEST_NOTE, Manifest};
pub use store::{EvidenceError, EvidenceResult, EvidenceStore, StoredFile, sha256_hex};
