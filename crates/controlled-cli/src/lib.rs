//! `controlled` — CLI companion for the Controlled daemon.
//!
//! Library half of the binary so the matching, switching, config and
//! benchmark logic is unit-testable.

pub mod benchmark;
pub mod cli;
pub mod client;
pub mod commands;
pub mod config;
pub mod output;
pub use controlled_watcher as watcher;
