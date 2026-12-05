// SPDX-License-Identifier: GPL-3.0-or-later

//! The list of recent projects and its file, `recent.toml`, beside
//! `settings.toml` in the settings folder.
//!
//! The list holds at most ten projects, newest first: the root folder as
//! an absolute path, and the time of its last open in whole seconds since
//! 1970. The caller gives the time, and nothing here looks at the disk for
//! a listed folder.
//!
//! The file is Studio's own cache, read as untrusted text by the rules of
//! [`crate::store`]: the size first, then the TOML reader, then every key.
//! An entry that breaks a rule is dropped and the rest is kept. A path is
//! private: it goes into the file and onto the screen, and never into a
//! note or an error text.

use crate::kit::Level;
use crate::store::{self, Note, Version};
use std::path::Path;
use toml::{Table, Value};

/// The list file, in the settings folder.
pub const RECENT: &str = "recent.toml";
/// The most entries of the list.
pub const MAX_ENTRIES: usize = 10;
/// The most bytes of a listed path.
pub const PATH_MAX: usize = 4096;
/// The most bytes Studio reads or writes of the list file. A listed path
/// holds no control character, so each byte of it escapes to at most two
/// bytes of TOML. Ten paths of 4096 bytes so take about 80 KiB, and the
/// bound leaves room to spare.
pub const RECENT_MAX: u64 = 128 * 1024;

/// One project of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The project's root folder, an absolute path.
    pub path: String,
    /// The time of its last open, in whole seconds since 1970.
    pub opened: u64,
}

/// Why a path is not listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// The path is not absolute.
    NotAbsolute,
    /// The path is not valid Unicode text.
    NotUnicode,
    /// The path is over [`PATH_MAX`] bytes.
    TooLong,
    /// The path holds a control character.
    Control,
}

/// The text of `path` when the list may hold it.
fn listable(path: &Path) -> Result<&str, Refused> {
    let text = path.to_str().ok_or(Refused::NotUnicode)?;
    if text.len() > PATH_MAX {
        return Err(Refused::TooLong);
    }
    if !path.is_absolute() {
        return Err(Refused::NotAbsolute);
    }
    if text.chars().any(char::is_control) {
        return Err(Refused::Control);
    }
    Ok(text)
}

/// The list of recent projects, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Recent {
    entries: Vec<Entry>,
    /// A newer Studio wrote the file: no write in this run.
    frozen: bool,
}

impl Recent {
    /// The entries, newest first.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Studio writes no list in this run, since a newer Studio wrote the
    /// file.
    pub fn frozen(&self) -> bool {
        self.frozen
    }

    /// `path` was opened at `now`: it goes to the top with that time. A
    /// listed path moves, and the eleventh entry falls off. A path the
    /// list may not hold changes nothing, and the error says why.
    pub fn opened(&mut self, path: &Path, now: u64) -> Result<(), Refused> {
        let text = listable(path)?;
        self.entries.retain(|e| e.path != text);
        self.entries.insert(
            0,
            Entry {
                path: text.to_owned(),
                opened: now,
            },
        );
        self.entries.truncate(MAX_ENTRIES);
        Ok(())
    }

    /// Empty the list.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Take `path` out of the list. True when it was listed.
    pub fn remove(&mut self, path: &Path) -> bool {
        let Some(text) = path.to_str() else {
            return false;
        };
        let before = self.entries.len();
        self.entries.retain(|e| e.path != text);
        self.entries.len() != before
    }

    /// Read `recent.toml` of `dir`. A missing file is an empty list. A
    /// file Studio cannot use gives an empty list and the line for the
    /// status line.
    pub fn read(dir: &Path) -> (Recent, Option<Note>) {
        let bytes = match store::read_plain(&dir.join(RECENT), RECENT_MAX) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Recent::default(), None),
            Err(e) => return (Recent::default(), Some(unreadable(&e.to_string()))),
        };
        if bytes.len() as u64 > RECENT_MAX {
            return (Recent::default(), Some(unreadable("it is over 128 KiB")));
        }
        match Self::parse(&bytes) {
            Ok(r) if r.frozen => (r, Some(newer())),
            Ok(r) => (r, None),
            Err(why) => (Recent::default(), Some(unreadable(&why))),
        }
    }

    /// The list in `bytes`, with the size checked already. The error is
    /// the line and kind of fault. A newer version gives an empty list
    /// that Studio does not write. A missing version is 1.
    pub fn parse(bytes: &[u8]) -> Result<Recent, String> {
        let table = store::parse(bytes)?;
        match store::version(table.get("version")) {
            Version::Missing | Version::Known => {}
            Version::Newer(_) => {
                return Ok(Recent {
                    entries: Vec::new(),
                    frozen: true,
                });
            }
            Version::Bad => return Err(format!("version is not {}", store::FORMAT)),
        }
        let mut out = Recent::default();
        let Some(Value::Array(items)) = table.get("project") else {
            return Ok(out);
        };
        for item in items {
            if out.entries.len() == MAX_ENTRIES {
                break;
            }
            let Some(e) = entry(item) else { continue };
            if out.entries.iter().any(|k| k.path == e.path) {
                continue;
            }
            out.entries.push(e);
        }
        Ok(out)
    }

    /// The file's text: the version and the entries, newest first.
    pub fn text(&self) -> Result<String, toml::ser::Error> {
        let mut t = Table::new();
        t.insert("version".into(), Value::Integer(store::FORMAT));
        let items = self
            .entries
            .iter()
            .map(|e| {
                let mut p = Table::new();
                p.insert("path".into(), Value::String(e.path.clone()));
                // A time past the end of `i64` is not one a clock gives.
                p.insert(
                    "opened".into(),
                    Value::Integer(i64::try_from(e.opened).unwrap_or(i64::MAX)),
                );
                Value::Table(p)
            })
            .collect();
        t.insert("project".into(), Value::Array(items));
        toml::to_string(&t)
    }

    /// Write the file to `dir`, through a temporary file and a rename.
    /// False when the list is frozen and nothing was written. A text over
    /// [`RECENT_MAX`] is an error and writes nothing, since the reader
    /// would refuse it.
    pub fn write(&self, dir: &Path) -> std::io::Result<bool> {
        if self.frozen {
            return Ok(false);
        }
        let text = self.text().map_err(std::io::Error::other)?;
        if text.len() as u64 > RECENT_MAX {
            return Err(std::io::Error::other("the list is over 128 KiB"));
        }
        #[cfg(test)]
        store::writes::record(&text)?;
        store::write_file(dir, RECENT, text.as_bytes())?;
        Ok(true)
    }
}

/// One entry of the file, or none when it breaks a rule. Unknown keys are
/// ignored.
fn entry(item: &Value) -> Option<Entry> {
    let Value::Table(t) = item else { return None };
    let Some(Value::String(path)) = t.get("path") else {
        return None;
    };
    let Some(Value::Integer(opened)) = t.get("opened") else {
        return None;
    };
    let opened = u64::try_from(*opened).ok()?;
    listable(Path::new(path)).ok()?;
    Some(Entry {
        path: path.clone(),
        opened,
    })
}

fn unreadable(why: &str) -> Note {
    Note {
        level: Level::Warning,
        text: format!(
            "%STUDIO-W-RECENTREAD, could not read {RECENT}: {why}. The list of recent projects starts empty and Studio writes it again at the next change."
        ),
    }
}

fn newer() -> Note {
    Note {
        level: Level::Warning,
        text: format!(
            "%STUDIO-W-RECENTNEW, {RECENT} was written by a newer Studio. The list of recent projects starts empty and Studio leaves the file untouched in this run."
        ),
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "a test; a failed unwrap is a failed test"
)]
pub(crate) mod tests;
