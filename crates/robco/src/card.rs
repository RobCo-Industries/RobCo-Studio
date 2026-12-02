// SPDX-License-Identifier: GPL-3.0-or-later

//! `robco card check`, by "robco card check" of RobCo-Core
//! `docs/spec/STUDIO_CLI.md`. It reads the card and the file of each
//! option, calls [`studio_core::card::check`] and writes one line per
//! verdict, in the order the library gives them.
//!
//! The three files are read by [`studio_core::untrusted`]: the tool did
//! not write them. So a link at the last component of a path, a folder
//! or a pipe is refused with `io: read`, as is a file over its bound.

use std::path::Path;

use studio_core::card::{self, Named, Report, State, Verdict};
use studio_core::untrusted::{self, ReadError};

use crate::Failure;
use crate::lines::{Out, Val, one_line};

/// The most bytes of a card image the command reads: 1 GiB. The spec
/// does not check the size of a card, and the nightly cards are 64 MiB.
/// The check holds the card and a copy of it in memory, so the bound
/// keeps that to 2 GiB.
pub const CARD_LIMIT: u64 = 1 << 30;

/// The most bytes of a manifest or a sums file: 1 MiB.
pub const TEXT_LIMIT: u64 = 1 << 20;

/// What the command line gave.
pub struct Request<'a> {
    /// The path of the card image.
    pub card: &'a str,
    /// The path of the suite manifest.
    pub manifest: Option<&'a str>,
    /// The path of the sums file.
    pub sums: Option<&'a str>,
}

/// Reads the files, runs the checks and writes the lines. Returns the
/// report, or the `io: read` failure of a file the host did not let the
/// tool read. No check runs then.
pub fn run(out: &mut Out<'_>, req: &Request<'_>) -> Result<Report, Failure> {
    let bytes = read(req.card, CARD_LIMIT)?;
    let manifest = req.manifest.map(|m| read(m, TEXT_LIMIT)).transpose()?;
    let sums = req.sums.map(|s| read(s, TEXT_LIMIT)).transpose()?;
    // The sums file names the card by the last component of its path.
    let card_name = Path::new(req.card)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let report = card::check(
        &bytes,
        req.manifest
            .zip(manifest.as_deref())
            .map(|(name, bytes)| Named { name, bytes }),
        sums.as_deref().map(|bytes| Named {
            name: &card_name,
            bytes,
        }),
    );
    for v in &report.verdicts {
        verdict(out, v);
    }
    summary(
        out,
        report.count(State::Held),
        report.count(State::Failed),
        report.count(State::NotRun),
    );
    Ok(report)
}

/// Writes one `verdict` line, or its text: the check, the subject, the
/// state and the detail. `card check` and `card boot` write them alike.
pub fn verdict(out: &mut Out<'_>, v: &Verdict) {
    let mut words = v.check.name().to_owned();
    if !v.subject.is_empty() {
        words.push(' ');
        words.push_str(&one_line(&v.subject));
    }
    let mut text = format!("{words}: {}", v.state);
    if !v.detail.is_empty() {
        text.push_str(", ");
        text.push_str(&one_line(&v.detail));
    }
    out.line(
        "verdict",
        vec![
            ("check", Val::s(v.check.name())),
            ("subject", Val::s(v.subject.clone())),
            ("state", Val::s(v.state.name())),
            ("detail", Val::s(v.detail.clone())),
        ],
        &text,
    );
}

/// The text line that ends both commands: the three counts.
pub fn summary(out: &mut Out<'_>, held: usize, failed: usize, not_run: usize) {
    out.text(&format!("{held} held, {failed} failed, {not_run} not run"));
}

/// The keys the `result` line of `card check` adds, always: the chain
/// and the three counts. With no report, after `usage` or `io: read`,
/// the chain is empty and every count 0.
pub fn counts(report: Option<&Report>) -> Vec<(&'static str, Val)> {
    let chain = report.and_then(|r| r.chain).map_or("", |c| c.name());
    let count = |s: State| Val::Int(report.map_or(0, |r| r.count(s) as u64));
    vec![
        ("chain", Val::s(chain)),
        ("held", count(State::Held)),
        ("failed", count(State::Failed)),
        ("not_run", count(State::NotRun)),
    ]
}

/// The detail of `card: failed`: the checks that failed and those not run.
pub fn failed_detail(report: &Report) -> String {
    let failed = report.count(State::Failed);
    format!(
        "{failed} {} failed, {} not run",
        if failed == 1 { "check" } else { "checks" },
        report.count(State::NotRun)
    )
}

/// Reads one file by [`untrusted::read`]. Every refusal is `io: read`,
/// and its detail names the path.
fn read(path: &str, limit: u64) -> Result<Vec<u8>, Failure> {
    untrusted::read(Path::new(path), limit).map_err(|e| {
        let why = match e {
            ReadError::Link => "a link, which the command does not follow".to_owned(),
            ReadError::NotFile => "not a regular file".to_owned(),
            ReadError::TooLarge => format!("larger than {limit} bytes"),
            ReadError::Io(e) => e.kind().to_string(),
        };
        Failure::new("io: read", format!("{path}: {why}"))
    })
}
