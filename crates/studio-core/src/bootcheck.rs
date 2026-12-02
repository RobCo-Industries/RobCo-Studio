// SPDX-License-Identifier: GPL-3.0-or-later

//! Judges the boot of a card from the lines of its PL011.

pub use crate::card::{Chain, Check, State, Verdict};

/// Who else may print an event, beside the stages of its row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Also {
    /// No one else.
    None,
    /// Any image, under its own name.
    AnyImage,
    /// Any image, with `code=unsupported_board`.
    UnsupportedBoard,
    /// Any image, for a screen dump.
    Dump,
}

/// One row of the Events table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    /// The event, such as `boot`.
    pub event: &'static str,
    /// The stages that `Printed by` names, in its order.
    pub printed_by: &'static [&'static str],
    /// Who else may print it.
    pub also: Also,
}

const ALL_SIX: &[&str] = &["bios", "bootagent", "uos", "maint", "diag", "pipos"];
const BIOS: &[&str] = &["bios"];
const BIOS_DIAG: &[&str] = &["bios", "diag"];
const PIPOS: &[&str] = &["pipos"];
const UOS: &[&str] = &["uos"];
const RUNNER: &[&str] = &["runner"];

const fn row(event: &'static str, printed_by: &'static [&'static str]) -> Row {
    Row {
        event,
        printed_by,
        also: Also::None,
    }
}

/// The Events table of "Events" in `BOOT_PROTOCOL.md`, row for row and
/// in its order. A test compares it with the pinned spec.
pub const EVENTS: &[Row] = &[
    row("boot", ALL_SIX),
    row("handoff", &["bootagent", "uos", "maint", "diag"]),
    row("mount", &["bios", "bootagent", "uos", "maint", "pipos"]),
    row("card", PIPOS),
    row("load", &["bios", "bootagent", "pipos"]),
    row("fallback", BIOS),
    Row {
        event: "error",
        printed_by: &["bios", "bootagent", "maint", "pipos"],
        also: Also::UnsupportedBoard,
    },
    row("jump", &["bios", "bootagent", "pipos"]),
    row("ready", &["bootagent", "uos", "maint", "diag", "pipos"]),
    row("shell", BIOS),
    row("halt", &["uos", "pipos"]),
    Row {
        event: "exception",
        printed_by: ALL_SIX,
        also: Also::AnyImage,
    },
    row("panic", &["pipos", "uos"]),
    row("rom", PIPOS),
    row("rom_exit", PIPOS),
    row("rom_kill", PIPOS),
    row("holo_start", PIPOS),
    row("holo_error", PIPOS),
    row("holo_exit", PIPOS),
    row("holo_kill", PIPOS),
    row("run", RUNNER),
    row("done", RUNNER),
    row("init", BIOS),
    row("input", ALL_SIX),
    row("post", BIOS),
    row("post_done", BIOS),
    row("config", &["bios", "bootagent", "uos", "maint", "pipos"]),
    row("settings", BIOS),
    row("beep", BIOS),
    row("key_window", BIOS),
    row("shell_request", BIOS),
    row("key_window_end", BIOS),
    row("bootinfo", &["bios", "bootagent"]),
    row("idle", &["bios", "bootagent", "uos"]),
    row("reboot", ALL_SIX),
    row("shell_cmd", BIOS),
    row("diag", BIOS_DIAG),
    row("diag_done", BIOS_DIAG),
    row("video_pattern", BIOS_DIAG),
    row("fault_hook", BIOS_DIAG),
    Row {
        event: "screen",
        printed_by: &["bootagent", "uos", "maint", "diag"],
        also: Also::Dump,
    },
    row("selfcheck", &["bios", "bootagent", "uos", "maint", "diag"]),
    row("entries", &["bootagent"]),
    row("countdown", &["bootagent", "uos"]),
    row("select", &["bootagent", "maint", "diag"]),
    row("choose", &["bootagent"]),
    row("maint_req", &["bootagent", "uos"]),
    row("maint_open", &["bootagent"]),
    row("tool", &["maint"]),
    row("uaf", UOS),
    row("login", UOS),
    row("lockout", UOS),
    row("cmd", UOS),
    row("tui", UOS),
    row("hack", UOS),
    row("dev", UOS),
    row("wdog", UOS),
    row("holo", &["uos", "pipos"]),
    row("keyboard", &["bios", "bootagent", "maint", "diag", "uos"]),
];

/// The row of `event`, or `None` when the table has no such row.
pub fn row_of(event: &str) -> Option<&'static Row> {
    EVENTS.iter().find(|r| r.event == event)
}

#[cfg(test)]
mod tests;
