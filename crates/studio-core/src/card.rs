// SPDX-License-Identifier: GPL-3.0-or-later

//! Judges the image of a released card, as a second reader beside the
//! suite's own tools. [`check`] takes the bytes of a card and gives back one
//! [`Verdict`] per check and subject, in the order of the spec's table of
//! checks. It never changes the card: it works on a copy.

use std::fmt;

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

#[cfg(test)]
mod tests;
