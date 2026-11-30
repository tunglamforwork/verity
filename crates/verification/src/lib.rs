//! Verification plans, check scheduling and result evaluation.

mod detect;
mod paths;

pub use detect::{Suggestion, suggest};
pub use paths::{PathError, check_program, resolve_working_dir};
