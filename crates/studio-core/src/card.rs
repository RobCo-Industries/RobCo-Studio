// SPDX-License-Identifier: GPL-3.0-or-later

//! Judges the image of a released card, as a second reader beside the
//! suite's own tools. [`check`] takes the bytes of a card and gives back one
//! [`Verdict`] per check and subject, in the order of the spec's table of
//! checks. It never changes the card: it works on a copy.

use std::fmt;

pub use studio_sys::CardEntry;

/// A check of a card. The text form is the fixed word of the spec.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Check {
    /// The MBR, the partition and the FAT32 volume.
    Layout,
    /// The card holds exactly one chain.
    Chain,
    /// One file of the chain passes its validation steps.
    Image,
    /// One holotape item: its kind, title and icon.
    Item,
    /// No firmware file is on the card.
    Firmware,
    /// The suite manifest parses and keeps its shape.
    Manifest,
    /// One image seals the version the manifest names.
    Version,
    /// The version table of the card agrees with the manifest.
    Commits,
    /// The sums file holds the right SHA-256 of the card.
    Sums,
}

impl Check {
    /// Every check, in the order of the spec's table.
    pub const ALL: [Check; 9] = [
        Check::Layout,
        Check::Chain,
        Check::Image,
        Check::Item,
        Check::Firmware,
        Check::Manifest,
        Check::Version,
        Check::Commits,
        Check::Sums,
    ];

    /// The word of the spec, such as `layout`.
    pub fn name(self) -> &'static str {
        match self {
            Check::Layout => "layout",
            Check::Chain => "chain",
            Check::Image => "image",
            Check::Item => "item",
            Check::Firmware => "firmware",
            Check::Manifest => "manifest",
            Check::Version => "version",
            Check::Commits => "commits",
            Check::Sums => "sums",
        }
    }
}

impl fmt::Display for Check {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The state of a verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum State {
    /// The check held.
    Held,
    /// The check failed.
    Failed,
    /// The check could not run, because an earlier one failed.
    NotRun,
}

impl State {
    /// The word of the spec: `held`, `failed` or `not run`.
    pub fn name(self) -> &'static str {
        match self {
            State::Held => "held",
            State::Failed => "failed",
            State::NotRun => "not run",
        }
    }
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The chain a card holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Chain {
    /// The terminal chain: `/RETROS.IMG` and no `/PIPOS.IMG`.
    Terminal,
    /// The Pip-Boy chain: `/PIPOS.IMG` and no `/RETROS.IMG`.
    Pipboy,
}

impl Chain {
    /// The word of the spec: `terminal` or `pipboy`.
    pub fn name(self) -> &'static str {
        match self {
            Chain::Terminal => "terminal",
            Chain::Pipboy => "pipboy",
        }
    }
}

impl fmt::Display for Chain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// One check of a card on one subject.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    /// The check.
    pub check: Check,
    /// What the check looked at, such as `/ROBCO/UOS.SYS`. Empty for a check
    /// of the whole card, and when the chain is not known.
    pub subject: String,
    /// Held, failed or not run.
    pub state: State,
    /// Text for a person, on one line. Empty when there is nothing to name.
    pub detail: String,
}

impl Verdict {
    fn new(
        check: Check,
        subject: impl Into<String>,
        state: State,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            check,
            subject: subject.into(),
            state,
            detail: detail.into(),
        }
    }

    /// A check of the whole card, or of a chain that is not known, that
    /// could not run.
    fn not_run(check: Check, detail: &str) -> Self {
        Self::new(check, "", State::NotRun, detail)
    }

    /// A verdict that held or failed by `res`.
    fn of(check: Check, subject: impl Into<String>, res: Result<String, String>) -> Self {
        match res {
            Ok(d) => Self::new(check, subject, State::Held, d),
            Err(d) => Self::new(check, subject, State::Failed, d),
        }
    }
}

/// What [`check`] found: the chain, when `chain` held, and every verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// The chain of the card, or `None` when `chain` did not hold.
    pub chain: Option<Chain>,
    /// Every verdict, in the order of the spec's table of checks.
    pub verdicts: Vec<Verdict>,
}

impl Report {
    /// How many verdicts have the state `state`.
    pub fn count(&self, state: State) -> usize {
        self.verdicts.iter().filter(|v| v.state == state).count()
    }
}

/// Judges the image of a released card. `card` is the bytes of the image
/// file. It returns every verdict, in the order of the spec's table: a
/// check runs also after another failed, and a check that an earlier
/// failure blocks is `not run`. Bytes that are no card at all fail
/// `layout`. The function never changes `card`: it mounts a copy.
pub fn check(card: &[u8]) -> Report {
    let mut copy = card.to_vec();
    let mut out = Vec::new();
    let entries = match layout(&mut copy) {
        Ok(e) => {
            out.push(Verdict::new(Check::Layout, "", State::Held, ""));
            Some(e)
        }
        Err(d) => {
            out.push(Verdict::new(Check::Layout, "", State::Failed, d));
            None
        }
    };
    let chain = match &entries {
        None => {
            out.push(Verdict::not_run(Check::Chain, "layout failed"));
            None
        }
        Some(e) => {
            let c = chain_of(e);
            out.push(Verdict::of(
                Check::Chain,
                "",
                c.clone().map(|c| c.name().to_string()),
            ));
            c.ok()
        }
    };
    Report {
        chain,
        verdicts: out,
    }
}

/// The partition type of FAT32 with LBA.
const PART_FAT32_LBA: u8 = 0x0C;
/// The first sector of the partition of a released card.
const PART_FIRST: u32 = 2048;

/// Checks the MBR by the spec's table of the layout of a released card.
/// The MBR is read here in Rust: the library has no call that reads it.
/// The entry at `0x1BE` is 16 bytes: the type at byte 4, the first sector
/// at bytes 8 to 11 and the sector count at bytes 12 to 15, little endian.
fn mbr(img: &[u8]) -> Result<(), String> {
    let sector = img
        .get(..512)
        .ok_or("the file is shorter than one sector")?;
    if sector[510..512] != [0x55, 0xAA] {
        return Err("sector 0 is no MBR: bytes 510 and 511 are not 55 AA".into());
    }
    let entry = &sector[0x1BE..0x1CE];
    if entry[4] != PART_FAT32_LBA {
        return Err(format!(
            "the first partition has the type 0x{:02X}, not 0x0C",
            entry[4]
        ));
    }
    let word = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let first = word(&entry[8..12]);
    let count = word(&entry[12..16]);
    if first != PART_FIRST {
        return Err(format!(
            "the first partition starts at sector {first}, not 2048"
        ));
    }
    if count == 0 {
        return Err("the first partition has no sectors".into());
    }
    if (u64::from(first) + u64::from(count)) * 512 > img.len() as u64 {
        return Err("the first partition passes the end of the file".into());
    }
    if sector[0x1CE..0x1FE].iter().any(|b| *b != 0) {
        return Err("a partition entry other than the first is not all 0".into());
    }
    Ok(())
}

/// Checks the layout and lists the volume. `copy` may change: the library
/// probes the FAT type through a mount that can write.
fn layout(copy: &mut [u8]) -> Result<Vec<CardEntry>, String> {
    mbr(copy)?;
    let (_, fat) = studio_sys::card_types(copy)
        .map_err(|e| format!("the volume does not mount: {}", e.text))?;
    if fat != 32 {
        return Err(format!("the volume is FAT{fat}, not FAT32"));
    }
    studio_sys::card_entries(copy).map_err(|e| format!("the volume cannot be listed: {}", e.text))
}

/// The entry of a file at `path`, a path from the root without the first
/// `/`, in any case, as FAT finds names.
fn file<'a>(entries: &'a [CardEntry], path: &str) -> Option<&'a CardEntry> {
    entries
        .iter()
        .find(|e| !e.is_dir && e.path.eq_ignore_ascii_case(path))
}

/// The chain of a card, by the first-stage image it holds: `/RETROS.IMG`
/// alone is a terminal card, `/PIPOS.IMG` alone a Pip-Boy card. Both or
/// neither is an error that says which.
pub fn chain_of(entries: &[CardEntry]) -> Result<Chain, String> {
    match (
        file(entries, "RETROS.IMG").is_some(),
        file(entries, "PIPOS.IMG").is_some(),
    ) {
        (true, false) => Ok(Chain::Terminal),
        (false, true) => Ok(Chain::Pipboy),
        (true, true) => Err("the card holds both /RETROS.IMG and /PIPOS.IMG".into()),
        (false, false) => Err("the card holds neither /RETROS.IMG nor /PIPOS.IMG".into()),
    }
}

#[cfg(test)]
mod tests;
