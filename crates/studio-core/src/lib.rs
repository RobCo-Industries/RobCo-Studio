// SPDX-License-Identifier: GPL-3.0-or-later

//! The headless core of Studio.
//!
//! This crate will hold projects, SDK install, builds, asset packing, card
//! images, simulator sessions, the serial monitor and debug sessions. The
//! `robco` command and the window both call it, and every feature lands
//! here with a test before the window shows it. Today it holds the version
//! [`guard`], which starts a child process that dies with Studio, and
//! [`manifest`], which finds and reads `NAME.robco`, [`plan`], which lists the
//! commands of a build, [`resolve`], which picks packages and tools, and
//! [`install`], which downloads, checks and installs them into the cache,
//! and [`serial`], which splits, sorts and judges the serial lines of a run,
//! and [`sim`], which talks to a waiting QEMU over QMP and its serial ports.
//! [`suite`] reads the manifest of a suite release.
//! [`card`] judges the image of a released card.
//! [`bootcheck`] judges the boot of a card from the lines of its PL011.
//! [`new_project`] writes a new project from a template.
//! [`cache`] finds the cache folder from the environment.
//! [`untrusted`] is the one way to read a file that Studio did not write.
//! It must never depend on a window or toolkit crate, nor on the two
//! programs. It holds no `unsafe` code.
#![forbid(unsafe_code)]

pub mod boot;
pub mod bootcheck;
pub mod cache;
pub mod card;
pub mod cardboot;
pub mod child_env;
pub mod codes;
pub mod guard;
pub mod install;
pub mod json;
pub mod manifest;
pub mod new_project;
pub mod plan;
#[cfg(test)]
mod quick;
pub mod resolve;
pub mod serial;
pub mod sim;
pub mod suite;
pub mod templates;
pub mod untrusted;

/// The version of Studio, from `workspace.package.version` in the root
/// `Cargo.toml`. Every program prints this one value.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

// The core sits on the two libraries below it. Nothing calls them yet;
// these lines keep the dependency direction in the build from day one.
use studio_disk as _;
use studio_sys as _;
