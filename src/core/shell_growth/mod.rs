//! `forjar shell-growth`: refuse new bash files and more bash lines.
//!
//! This module is the comparison of the bash files of two commits; `contracts/shell-growth-v1.yaml`.

mod kinds;
pub use kinds::{candidate, line_count, shell_shebang, Kind};
