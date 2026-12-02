// SPDX-License-Identifier: GPL-3.0-or-later

//! `robco card boot`, by "robco card boot" of RobCo-Core
//! `docs/spec/STUDIO_CLI.md`. It calls [`studio_core::cardboot::boot`] and
//! writes each line as the boot goes: the verdicts of the card, the
//! `card` and `boot` steps, the serial lines, the lines QEMU printed, and
//! the verdicts of the boot.
//!
//! Without `--json` it writes the serial lines on standard output as they
//! come, by "Serial lines", and the verdicts as `card check` writes them.
//! The spec makes only `robco run --headless` an exception to text for a
//! person, so the verdicts are printed here.

use std::path::Path;
use std::time::Duration;

use studio_core::card::{State, Verdict};
use studio_core::cardboot::{self, Boot, Report};

use crate::card;
use crate::lines::{Out, Val};

/// What the command line gave.
pub struct Request<'a> {
    /// `CARD`.
    pub card: &'a str,
    /// `FILE` of `--boot`.
    pub boot: &'a str,
    /// `--board`.
    pub board: Option<&'a str>,
    /// `--timeout`, in seconds.
    pub timeout: u64,
    /// `--input`.
    pub input: bool,
}

/// Writes the lines of a boot to the run's writer.
struct Lines<'o, 'a> {
    out: &'o mut Out<'a>,
}

impl Report for Lines<'_, '_> {
    fn step(&mut self, step: &str, item: &str, state: &str) {
        self.out.step(step, item, state);
    }

    fn serial(&mut self, t_ms: u64, line: &[u8]) {
        let text = studio_core::serial::text(line);
        self.out.line(
            "serial",
            vec![("t_ms", Val::Int(t_ms)), ("text", Val::s(text.clone()))],
            &text,
        );
    }

    fn verdict(&mut self, v: &Verdict) {
        card::verdict(self.out, v);
    }

    fn diagnostic(&mut self, line: &str) {
        self.out.diagnostic("qemu", line);
    }
}

/// Runs the boot and writes every line but the `error` and `result`
/// lines. `cache` is the cache folder, already checked.
pub fn run(out: &mut Out<'_>, cache: &Path, req: &Request<'_>) -> Boot {
    let temp = std::env::temp_dir();
    let core = cardboot::Request {
        card: Path::new(req.card),
        boot: Path::new(req.boot),
        board: req.board,
        timeout: Duration::from_secs(req.timeout),
        input: req.input,
        cache,
        host: studio_core::resolve::running_host(),
        temp: &temp,
    };
    let boot = cardboot::boot(&core, &mut Lines { out });
    if !boot.verdicts.is_empty() {
        card::summary(
            out,
            boot.count(State::Held),
            boot.count(State::Failed),
            boot.count(State::NotRun),
        );
    }
    boot
}

/// The keys the `result` line of `card boot` adds, always. With no boot,
/// after `usage` or `cache: path`, every value is empty or 0.
pub fn keys(boot: Option<&Boot>) -> Vec<(&'static str, Val)> {
    let count = |s: State| Val::Int(boot.map_or(0, |b| b.count(s) as u64));
    vec![
        (
            "chain",
            Val::s(boot.and_then(|b| b.chain).map_or("", |c| c.name())),
        ),
        ("board", Val::s(boot.map_or("", |b| b.board.as_str()))),
        ("held", count(State::Held)),
        ("failed", count(State::Failed)),
        ("not_run", count(State::NotRun)),
        ("ms", Val::Int(boot.map_or(0, |b| b.ms))),
    ]
}
