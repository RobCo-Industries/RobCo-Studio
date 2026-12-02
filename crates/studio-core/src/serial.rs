// SPDX-License-Identifier: GPL-3.0-or-later

//! The lines of a machine's serial port.
//!
//! Implements RobCo-Core `docs/spec/STUDIO_CLI.md`, "Serial lines", and
//! `docs/spec/SDK_PACKAGE.md`, "Runner markers" and "When a run is over".
//! [`Lines`] turns bytes into lines, and [`kind`] sorts a line into a
//! runner line, a kernel marker or text, and [`Run`] says when a run is
//! over, by "What ends a run" of `STUDIO_CLI.md`. This module opens no
//! port and has no clock: a caller feeds it the bytes it read.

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

/// What a whole line is, by "When a run is over".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind<'a> {
    /// A line in the exact shape of one of the runner ROM's three lines.
    Runner(RunnerLine<'a>),
    /// A line that holds `@RC `. The marker runs from there to the end.
    Marker(Marker<'a>),
    /// Every other line.
    Text,
}

/// One of the runner ROM's three lines, by "Runner markers".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunnerLine<'a> {
    /// `@RC stage=runner ev=run tape=<file> key=<key>`
    Run {
        /// The file name of the tape.
        tape: &'a [u8],
        /// The key of the run, 16 lower case hex digits.
        key: &'a [u8],
    },
    /// `@RC stage=runner ev=done result=<result> rc=<rc> key=<key>`
    Done {
        /// How the tape ended.
        result: TapeResult,
        /// What `holo_launch` returned.
        rc: i64,
        /// The key of the run, 16 lower case hex digits.
        key: &'a [u8],
    },
    /// A `done` line with a key whose result is a word this tool does not
    /// know: 1 to 16 bytes from `a` to `z`, other than a known word and
    /// `config`. A later spec may add a result, and this still finds it.
    Unknown {
        /// The word of `result`.
        result: Unknown,
        /// What `holo_launch` returned.
        rc: i64,
        /// The key of the run, 16 lower case hex digits.
        key: &'a [u8],
    },
    /// `@RC stage=runner ev=done result=config rc=<rc> why=<why>`
    Config {
        /// The error the runner met.
        rc: i64,
        /// Which step failed.
        why: Why,
    },
}

/// `result` of a `done` line that carries a key. These are the words this
/// tool knows. Any other word of the right form is an [`Unknown`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TapeResult {
    /// The tape ran and ended. `rc` is its exit status.
    Exit,
    /// The kernel killed the tape after a fault.
    Fault,
    /// No such tape on the card.
    Missing,
    /// The file failed a validation step, or it is a data tape.
    Bad,
    /// A read of the card failed.
    Io,
    /// The slot card was pulled while its tape ran.
    Eject,
    /// The mode selector ended the tape.
    Mode,
    /// Any other error.
    Error,
}

impl TapeResult {
    /// Every result, in the order of the spec's table.
    pub const ALL: [TapeResult; 8] = [
        TapeResult::Exit,
        TapeResult::Fault,
        TapeResult::Missing,
        TapeResult::Bad,
        TapeResult::Io,
        TapeResult::Eject,
        TapeResult::Mode,
        TapeResult::Error,
    ];

    /// The spec's word for this result, such as `exit`.
    pub fn word(self) -> &'static str {
        match self {
            TapeResult::Exit => "exit",
            TapeResult::Fault => "fault",
            TapeResult::Missing => "missing",
            TapeResult::Bad => "bad",
            TapeResult::Io => "io",
            TapeResult::Eject => "eject",
            TapeResult::Mode => "mode",
            TapeResult::Error => "error",
        }
    }

    fn from_word(word: &[u8]) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.word().as_bytes() == word)
    }
}

/// A `result` word this tool does not know, by "When a run is over":
/// 1 to 16 bytes from `a` to `z`, other than a [`TapeResult`] word and
/// `config`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unknown {
    bytes: [u8; 16],
    len: usize,
}

impl Unknown {
    /// The word, or `None` when `word` breaks the form or is a known word.
    fn new(word: &[u8]) -> Option<Self> {
        if !(1..=16).contains(&word.len())
            || !word.iter().all(u8::is_ascii_lowercase)
            || word == b"config"
            || TapeResult::from_word(word).is_some()
        {
            return None;
        }
        let mut bytes = [0; 16];
        bytes[..word.len()].copy_from_slice(word);
        Some(Self {
            bytes,
            len: word.len(),
        })
    }

    /// The word as the runner printed it.
    pub fn word(&self) -> &str {
        std::str::from_utf8(&self.bytes[..self.len]).unwrap_or_default()
    }
}

/// `why` of a `done result=config` line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// `RUNNER.CFG` could not be opened.
    Open,
    /// `RUNNER.CFG` could not be read.
    Read,
    /// `RUNNER.CFG` has the wrong size.
    Size,
    /// `RUNNER.CFG` could not be parsed.
    Parse,
    /// The tape name is not valid.
    Name,
    /// `rand` failed.
    Rand,
}

impl Why {
    /// Every reason, in the order of the spec.
    pub const ALL: [Why; 6] = [
        Why::Open,
        Why::Read,
        Why::Size,
        Why::Parse,
        Why::Name,
        Why::Rand,
    ];

    /// The spec's word for this reason, such as `open`.
    pub fn word(self) -> &'static str {
        match self {
            Why::Open => "open",
            Why::Read => "read",
            Why::Size => "size",
            Why::Parse => "parse",
            Why::Name => "name",
            Why::Rand => "rand",
        }
    }

    fn from_word(word: &[u8]) -> Option<Self> {
        Self::ALL.into_iter().find(|w| w.word().as_bytes() == word)
    }
}

/// The `key=value` pairs of a marker, the first pair of each name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Marker<'a> {
    pairs: Vec<(&'a [u8], &'a [u8])>,
}

impl<'a> Marker<'a> {
    /// Splits the marker that starts at `@RC ` at single spaces. A part
    /// with an `=` is a pair, cut at its first `=`.
    fn parse(marker: &'a [u8]) -> Self {
        let mut pairs: Vec<(&'a [u8], &'a [u8])> = Vec::new();
        for part in marker.split(|&b| b == b' ') {
            if let Some(at) = part.iter().position(|&b| b == b'=') {
                let (name, value) = (&part[..at], &part[at + 1..]);
                if !pairs.iter().any(|(n, _)| *n == name) {
                    pairs.push((name, value));
                }
            }
        }
        Self { pairs }
    }

    /// The value of the first pair named `name`.
    pub fn get(&self, name: &str) -> Option<&'a [u8]> {
        self.pairs
            .iter()
            .find(|(n, _)| *n == name.as_bytes())
            .map(|(_, v)| *v)
    }

    /// The value of `stage`.
    pub fn stage(&self) -> Option<&'a [u8]> {
        self.get("stage")
    }

    /// The value of `ev`.
    pub fn ev(&self) -> Option<&'a [u8]> {
        self.get("ev")
    }
}

/// The four bytes that start a marker.
const AT_RC: &[u8] = b"@RC ";

/// Sorts a whole line, by "When a run is over". The table is read from
/// the top: a runner line first, then a kernel marker, then text.
///
/// Two readings of the spec. A line whose marker has the stage `runner`
/// and that is no exact runner line is text, whatever comes before its
/// first `@RC `. A `done result=config` line with a key is no runner
/// line, so it is text.
pub fn kind(line: &[u8]) -> Kind<'_> {
    if let Some(runner) = runner_line(line) {
        return Kind::Runner(runner);
    }
    let Some(at) = line.windows(AT_RC.len()).position(|w| w == AT_RC) else {
        return Kind::Text;
    };
    let marker = Marker::parse(&line[at..]);
    if marker.stage() == Some(b"runner".as_slice()) {
        return Kind::Text;
    }
    Kind::Marker(marker)
}

/// The value of `part` after `name=`, when `part` starts with it.
fn value<'a>(part: &'a [u8], name: &[u8]) -> Option<&'a [u8]> {
    part.strip_prefix(name)?.strip_prefix(b"=")
}

/// A tape name: 1 to 12 bytes from `0x21` to `0x7E`.
fn is_tape(v: &[u8]) -> bool {
    (1..=12).contains(&v.len()) && v.iter().all(|&b| (0x21..=0x7E).contains(&b))
}

/// A key: 16 lower case hex digits.
fn is_key(v: &[u8]) -> bool {
    v.len() == 16
        && v.iter()
            .all(|&b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// An `rc`: an optional `-` and 1 to 10 decimal digits.
fn rc(v: &[u8]) -> Option<i64> {
    let (neg, digits) = match v.strip_prefix(b"-") {
        Some(d) => (true, d),
        None => (false, v),
    };
    if !(1..=10).contains(&digits.len()) || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let n = digits
        .iter()
        .fold(0i64, |n, &d| n * 10 + i64::from(d - b'0'));
    Some(if neg { -n } else { n })
}

/// The runner line that `line` is, from its first byte to its last.
fn runner_line(line: &[u8]) -> Option<RunnerLine<'_>> {
    let parts: Vec<&[u8]> = line.split(|&b| b == b' ').collect();
    match parts.as_slice() {
        [b"@RC", b"stage=runner", b"ev=run", tape, key] => {
            let tape = value(tape, b"tape").filter(|v| is_tape(v))?;
            let key = value(key, b"key").filter(|v| is_key(v))?;
            Some(RunnerLine::Run { tape, key })
        }
        [b"@RC", b"stage=runner", b"ev=done", result, code, last] => {
            let result = value(result, b"result")?;
            let rc = rc(value(code, b"rc")?)?;
            if result == b"config" {
                let why = Why::from_word(value(last, b"why")?)?;
                Some(RunnerLine::Config { rc, why })
            } else {
                let key = value(last, b"key").filter(|v| is_key(v))?;
                match TapeResult::from_word(result) {
                    Some(result) => Some(RunnerLine::Done { result, rc, key }),
                    None => Some(RunnerLine::Unknown {
                        result: Unknown::new(result)?,
                        rc,
                        key,
                    }),
                }
            }
        }
        _ => None,
    }
}

/// How a run ended, by "What ends a run".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// A line held the text of `--expect`.
    Matched,
    /// The runner's `done` line came.
    Ended,
    /// The guest failed: a fault, or the runner did not report.
    Guest,
}

/// The result word of the line that ended a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// A `done` line with the key of the run.
    Tape(TapeResult),
    /// A `done` line with the key of the run and a result word this tool
    /// does not know. It ends the run like any result but `exit`.
    Unknown(Unknown),
    /// A `done result=config` line before any `run` line.
    Config,
}

/// The end of a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct End {
    /// How the run ended.
    pub outcome: Outcome,
    /// The exit code of the command.
    pub exit: u8,
    /// The error code of the spec's table, or `None` for exit code 0.
    pub code: Option<&'static str>,
    /// The result of the runner's `done` line, when that line ended the run.
    pub tape_result: Option<Ended>,
    /// `rc` of that line, else 0.
    pub tape_rc: i64,
}

/// Follows one run of a tape and says when it is over.
///
/// It keeps the key of the run, by "When a run is over", and applies the
/// rules of "What ends a run" from rule 2 on. Writing each line out is the
/// caller's job, and so are the time limit and a dead simulator: this type
/// has no clock.
#[derive(Debug, Clone)]
pub struct Run {
    expect: Option<Vec<u8>>,
    key: Option<Vec<u8>>,
    over: bool,
}

impl Run {
    /// `expect` is the text of `--expect`, when given.
    pub fn new(expect: Option<&[u8]>) -> Self {
        Self {
            expect: expect.map(<[u8]>::to_vec),
            key: None,
            over: false,
        }
    }

    /// Takes one whole line. Returns the end of the run when this line ends
    /// it, and `None` for every line after that.
    pub fn line(&mut self, line: &[u8]) -> Option<End> {
        if self.over {
            return None;
        }
        let end = self.judge(line);
        self.over = end.is_some();
        end
    }

    fn judge(&mut self, line: &[u8]) -> Option<End> {
        let mut done: Option<(Ended, i64)> = None;
        let mut marker: Option<Marker<'_>> = None;
        match kind(line) {
            Kind::Runner(RunnerLine::Run { key, .. }) => {
                if self.key.is_none() {
                    self.key = Some(key.to_vec());
                }
            }
            Kind::Runner(RunnerLine::Done { result, rc, key }) => {
                if self.key.as_deref() == Some(key) {
                    done = Some((Ended::Tape(result), rc));
                }
            }
            Kind::Runner(RunnerLine::Unknown { result, rc, key }) => {
                if self.key.as_deref() == Some(key) {
                    done = Some((Ended::Unknown(result), rc));
                }
            }
            Kind::Runner(RunnerLine::Config { rc, .. }) => {
                if self.key.is_none() {
                    done = Some((Ended::Config, rc));
                }
            }
            Kind::Marker(m) => marker = Some(m),
            Kind::Text => {}
        }
        let (tape_result, tape_rc) = match done {
            Some((r, rc)) => (Some(r), rc),
            None => (None, 0),
        };
        let end = |outcome, exit, code| {
            Some(End {
                outcome,
                exit,
                code,
                tape_result,
                tape_rc,
            })
        };
        if let Some(expect) = &self.expect
            && contains(line, expect)
        {
            return end(Outcome::Matched, 0, None);
        }
        if let Some(m) = &marker
            && matches!(m.ev(), Some(b"exception" | b"panic"))
        {
            return end(Outcome::Guest, 8, Some("guest: fault"));
        }
        match done {
            Some((Ended::Config, _)) => return end(Outcome::Guest, 8, Some("guest: runner")),
            Some((Ended::Tape(_) | Ended::Unknown(_), _)) if self.expect.is_some() => {
                return end(Outcome::Ended, 1, Some("run: unmatched"));
            }
            Some((Ended::Tape(TapeResult::Exit), _)) => return end(Outcome::Ended, 0, None),
            Some((Ended::Tape(_) | Ended::Unknown(_), _)) => {
                return end(Outcome::Ended, 1, Some("run: tape"));
            }
            None => {}
        }
        // The runner's `done` line ends the run, so it never came before.
        if let Some(m) = &marker
            && m.stage() == Some(b"pipos".as_slice())
            && m.ev() == Some(b"ready".as_slice())
        {
            return end(Outcome::Guest, 8, Some("guest: runner"));
        }
        None
    }
}

/// Whether the bytes of `needle` occur in `hay`. An empty needle occurs
/// in every line.
fn contains(hay: &[u8], needle: &[u8]) -> bool {
    needle.is_empty() || hay.windows(needle.len()).any(|w| w == needle)
}

#[cfg(test)]
mod tests;
