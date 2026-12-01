// SPDX-License-Identifier: GPL-3.0-or-later

//! The lines of a machine's serial port.
//!
//! Implements RobCo-Core `docs/spec/STUDIO_CLI.md`, "Serial lines". This
//! module opens no port: a caller feeds it the bytes it read.

/// The longest line, in bytes. A longer one is cut here.
pub const LINE_MAX: usize = 4096;

/// Splits the bytes of a serial port into lines.
#[derive(Debug, Default)]
pub struct Lines {
    /// The bytes of the unfinished line. Never more than [`LINE_MAX`].
    tail: Vec<u8>,
}

impl Lines {
    /// A splitter with no bytes waiting.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds bytes as they came from the port. Returns the lines they
    /// complete, in order, each without its line end.
    ///
    /// A line of more than [`LINE_MAX`] bytes is cut there, and the rest
    /// starts a new line. A line of exactly [`LINE_MAX`] bytes and then a
    /// line feed is one line.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        for &b in bytes {
            if b == b'\n' {
                let mut line = std::mem::take(&mut self.tail);
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                out.push(line);
                continue;
            }
            if self.tail.len() == LINE_MAX {
                out.push(std::mem::take(&mut self.tail));
            }
            self.tail.push(b);
        }
        out
    }

    /// The bytes still waiting when the port closes: the last, unfinished
    /// line, or `None` when nothing waits. A caller writes it out and
    /// never matches it.
    pub fn finish(self) -> Option<Vec<u8>> {
        if self.tail.is_empty() {
            None
        } else {
            Some(self.tail)
        }
    }
}

/// A line as text: UTF-8, with U+FFFD in place of each byte that is not
/// valid. A broken sequence of three bytes gives three U+FFFD.
pub fn text(line: &[u8]) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    loop {
        match std::str::from_utf8(rest) {
            Ok(s) => {
                out.push_str(s);
                return out;
            }
            Err(e) => {
                let (good, bad) = rest.split_at(e.valid_up_to());
                out.push_str(std::str::from_utf8(good).unwrap_or_default());
                out.push(char::REPLACEMENT_CHARACTER);
                rest = bad.get(1..).unwrap_or_default();
            }
        }
    }
}

#[cfg(test)]
mod tests;
