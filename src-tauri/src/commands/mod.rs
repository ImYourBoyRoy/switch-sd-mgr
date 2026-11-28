// ./src-tauri/src/commands/mod.rs
//! Domain-specific command aggregators for Switch SD environment manager.
//! Operational Notes: Exposes and registers SSH, paths, UI, blacklist, updates, configs, sources, homebrew, workspace, and firmware commands.
pub mod app_update;
pub mod blacklist;
pub mod care;
pub mod configs;
pub mod firmware;
pub mod games;
pub mod homebrew;
pub mod keys;
pub mod paths;
pub mod setup;
pub mod sources;
pub mod ssh;
pub mod sysmodules;
pub mod ui;
pub mod updates;
pub mod utilities;
pub mod workspace;
