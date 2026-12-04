// SPDX-License-Identifier: GPL-3.0-or-later

//! Judges the boot of a card from the lines of its PL011.
//!
//! Implements RobCo-Core `docs/spec/STUDIO_CLI.md`, "robco card boot":
//! "Checks of a boot", "Exchanges that do not run" and "What ends a boot",
//! with "Serial markers", "Events" and "Console input a tool may rely on"
//! of `docs/spec/BOOT_PROTOCOL.md`. A [`Judge`] takes the PL011 lines of
//! one boot, in order, and says for each what to send and whether the boot
//! ended. [`Judge::finish`] then gives every verdict. The module opens no
//! port, starts nothing and has no clock: the caller reads the lines, sends
//! the bytes and keeps the time limit.

use crate::card::{Chain, Check, State, Verdict};
use crate::serial::{self, Kind, Marker};

mod exchange;
mod login;

pub use exchange::{BIOS_CONTINUE, BIOS_KEY, PIPOS_TAB};
use exchange::{DEITRIX_READY, Exchange, Status};
pub use login::{BadLogin, Login, random_login};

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
    row("reset", PIPOS),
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
    row("hang", PIPOS),
    row("rescue", PIPOS),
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
    row("wdog", &["uos", "pipos"]),
    row("holo", &["uos", "pipos"]),
    row("keyboard", &["bios", "bootagent", "maint", "diag", "uos"]),
];

/// The row of `event`, or `None` when the table has no such row.
pub fn row_of(event: &str) -> Option<&'static Row> {
    EVENTS.iter().find(|r| r.event == event)
}

/// The stages of a chain, by their `@RC` names, in order.
pub fn stages(chain: Chain) -> &'static [&'static str] {
    match chain {
        Chain::Terminal => &["bios", "bootagent", "uos"],
        Chain::Pipboy => &["pipos"],
    }
}

/// The subject of `end` for a chain: `uos` or `deitrix`.
pub fn end_subject(chain: Chain) -> &'static str {
    match chain {
        Chain::Terminal => "uos",
        Chain::Pipboy => "deitrix",
    }
}

/// The stages that must print `handoff trusted=1` after their `boot`, as
/// the nightly run asks.
const TRUSTED: &[&str] = &["bootagent", "uos"];

/// The events that fail `clean`. None comes in a clean boot by design.
const CLEAN: [&str; 6] = ["error", "panic", "exception", "shell", "halt", "rom_kill"];

/// What the caller does after one line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Step {
    /// Bytes to send to the machine now. Empty when nothing is to go out.
    pub send: Vec<u8>,
    /// The boot ended at this line. The caller stops the machine and calls
    /// [`Judge::finish`].
    pub ended: bool,
}

/// Why the caller ended a boot that the judge had not ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cut {
    /// The time limit passed.
    TimeLimit,
    /// QEMU did not start, died or did not answer.
    Machine,
}

/// The row of the table of "What ends a boot" that applies. The command
/// takes its exit code and its error from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Case {
    /// At least one check failed, of the boot or of the card before it.
    Failed,
    /// QEMU did not start, died or did not answer, and no check failed.
    Machine,
    /// The time limit passed, and no check failed.
    TimeLimit,
    /// Every check held, or held but for `input` lines that did not run by
    /// "Exchanges that do not run".
    Held,
}

/// Every verdict of a boot and the case of its end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judgement {
    /// The verdicts in the order of the spec's table "Checks of a boot".
    pub verdicts: Vec<Verdict>,
    /// The row of "What ends a boot" that applies.
    pub case: Case,
}

impl Judgement {
    /// How many verdicts have the state `state`.
    pub fn count(&self, state: State) -> usize {
        self.verdicts.iter().filter(|v| v.state == state).count()
    }
}

fn verdict(check: Check, subject: &str, state: State, detail: impl Into<String>) -> Verdict {
    Verdict {
        check,
        subject: subject.to_string(),
        state,
        detail: detail.into(),
    }
}

/// The detail of a check that did not run because a check before the boot
/// failed.
const NOT_STARTED: &str = "a check before the boot failed";

/// The verdicts of a boot that did not start, because a check of the card
/// before it failed. `chain` is `None` when `chain` did not hold: each
/// check per stage or per exchange then writes one line with an empty
/// subject. `input` adds the `input` lines. The case is [`Case::Failed`].
pub fn not_started(chain: Option<Chain>, input: bool) -> Judgement {
    let mut verdicts = Vec::new();
    let not_run = |check, subject: &str| verdict(check, subject, State::NotRun, NOT_STARTED);
    match chain {
        Some(c) => verdicts.extend(stages(c).iter().map(|s| not_run(Check::Stage, s))),
        None => verdicts.push(not_run(Check::Stage, "")),
    }
    verdicts.push(not_run(Check::End, chain.map_or("", end_subject)));
    verdicts.push(not_run(Check::Marker, ""));
    verdicts.push(not_run(Check::Clean, ""));
    if input {
        match chain {
            Some(c) => verdicts.extend(exchanges(c).iter().map(|s| not_run(Check::Input, s))),
            None => verdicts.push(not_run(Check::Input, "")),
        }
    }
    Judgement {
        verdicts,
        case: Case::Failed,
    }
}

/// The subjects of `input` for a chain, one per exchange, in order.
pub fn exchanges(chain: Chain) -> &'static [&'static str] {
    match chain {
        Chain::Terminal => &["bios", "uos"],
        Chain::Pipboy => &["pipos"],
    }
}

/// What the judge knows of one stage of the chain.
#[derive(Debug, Clone)]
struct Stage {
    name: &'static str,
    /// The stage printed a marker.
    marked: bool,
    /// `handoff trusted=1` came after the `boot`.
    trusted: bool,
    /// Why `stage` failed, the first reason.
    failed: Option<String>,
}

impl Stage {
    fn fail(&mut self, why: String) {
        if self.failed.is_none() {
            self.failed = Some(why);
        }
    }
}

/// Judges one boot from its PL011 lines.
#[derive(Debug, Clone)]
pub struct Judge {
    chain: Chain,
    input: bool,
    stages: Vec<Stage>,
    /// The last line of the chain came.
    last: bool,
    /// The line that failed `end`.
    end_failed: Option<String>,
    /// The first line that failed `marker`.
    marker_failed: Option<String>,
    /// The first line that failed `clean`.
    clean_failed: Option<String>,
    /// The exchanges, in the order of [`exchanges`]. Empty without input.
    exchanges: Vec<Exchange>,
    /// The boot ended at a line.
    ended: bool,
}

impl Judge {
    /// A judge for a boot of `chain`. With `input` it runs the exchanges of
    /// "Console input a tool may rely on", and the refused login of UOS
    /// sends that name and password. [`random_login`] makes one.
    ///
    /// # Errors
    ///
    /// [`BadLogin`] when the login is not of the form the spec gives, for
    /// either chain.
    pub fn new(chain: Chain, input: Option<&Login>) -> Result<Self, BadLogin> {
        if let Some(login) = input {
            login.check()?;
        }
        Ok(Self {
            chain,
            input: input.is_some(),
            stages: stages(chain)
                .iter()
                .map(|&name| Stage {
                    name,
                    marked: false,
                    trusted: false,
                    failed: None,
                })
                .collect(),
            last: false,
            end_failed: None,
            marker_failed: None,
            clean_failed: None,
            exchanges: match (input, chain) {
                (None, _) => Vec::new(),
                (Some(login), Chain::Terminal) => Exchange::terminal(login),
                (Some(_), Chain::Pipboy) => Exchange::pipboy(),
            },
            ended: false,
        })
    }

    /// Whether the boot ended at a line. Every later line is ignored.
    pub fn ended(&self) -> bool {
        self.ended
    }

    /// Takes one whole PL011 line, without its line end, as
    /// [`serial::Lines`] gives it. Returns the bytes to send now and
    /// whether the boot ended at this line.
    pub fn line(&mut self, line: &[u8]) -> Step {
        if self.ended {
            return Step::default();
        }
        let kind = serial::kind(line);
        let marker = match &kind {
            Kind::Marker(m) => Some(m),
            _ => None,
        };
        let mut send = Vec::new();
        let mut shell = false;
        let last = self.last;
        for ex in &mut self.exchanges {
            let out = ex.line(marker, line, last);
            send.extend(out.send);
            shell |= out.shell;
        }
        if let Some(m) = marker {
            self.stage_line(m, line);
            let bad_marker = self.marker_line(m, line);
            let bad_clean = self.clean_line(m, line, shell);
            if bad_marker || bad_clean {
                self.ended = true;
            }
        }
        if !self.last && self.end_line(marker, line) {
            if self.end_failed.is_some() {
                self.ended = true;
            } else {
                // Only the last exchange may run on after the last line.
                let before = self.exchanges.len().saturating_sub(1);
                for ex in self.exchanges.iter_mut().take(before) {
                    ex.fail("the last line of the chain came first");
                }
            }
        }
        if self.last
            && self
                .exchanges
                .last()
                .is_none_or(|ex| matches!(ex.status(), Status::Done(..)))
        {
            self.ended = true;
        }
        if self.ended {
            send.clear();
        }
        Step {
            send,
            ended: self.ended,
        }
    }

    /// Follows the stages: the first marker of each, its handoff, and the
    /// lines of the stage before it.
    fn stage_line(&mut self, m: &Marker<'_>, line: &[u8]) {
        let Some(i) = self
            .stages
            .iter()
            .position(|s| Some(s.name.as_bytes()) == m.stage())
        else {
            return;
        };
        let ev = m.ev().unwrap_or_default();
        let name = self.stages[i].name;
        if let Some(next) = self.stages.get_mut(i + 1)
            && next.marked
        {
            next.fail(format!(
                "{name} printed after the boot: {}",
                serial::text(line)
            ));
        }
        let st = &mut self.stages[i];
        if !st.marked {
            st.marked = true;
            if ev != b"boot" {
                st.fail(format!(
                    "the first marker is {}, not boot",
                    serial::text(ev)
                ));
            }
            return;
        }
        if ev == b"handoff" && TRUSTED.contains(&st.name) && !st.trusted {
            match m.get("trusted") {
                Some(b"1") => st.trusted = true,
                other => st.fail(format!(
                    "handoff trusted={}",
                    serial::text(other.unwrap_or_default())
                )),
            }
        }
    }

    /// Whether this marker fails `marker`: its event is a row of the
    /// Events table, and the row does not name its stage.
    fn marker_line(&mut self, m: &Marker<'_>, line: &[u8]) -> bool {
        let Some(row) = m
            .ev()
            .and_then(|ev| std::str::from_utf8(ev).ok())
            .and_then(row_of)
        else {
            return false;
        };
        let stage = m.stage().unwrap_or_default();
        let named = row.printed_by.iter().any(|s| s.as_bytes() == stage);
        let also = match row.also {
            Also::None => false,
            Also::AnyImage => true,
            Also::UnsupportedBoard => m.get("code") == Some(b"unsupported_board".as_slice()),
            Also::Dump => m.get("cx").is_some(),
        };
        if named || also {
            return false;
        }
        if self.marker_failed.is_none() {
            self.marker_failed = Some(serial::text(line));
        }
        true
    }

    /// Whether this marker fails `clean`: one of the six events of a fault,
    /// a shell or a halt. `shell` is set for the `shell` marker of the BIOS
    /// exchange, which `clean` allows.
    fn clean_line(&mut self, m: &Marker<'_>, line: &[u8], shell: bool) -> bool {
        let Some(ev) = m.ev() else { return false };
        if shell || !CLEAN.iter().any(|c| c.as_bytes() == ev) {
            return false;
        }
        if self.clean_failed.is_none() {
            self.clean_failed = Some(serial::text(line));
        }
        true
    }

    /// Whether this line ends the boot by `end`: the last line of the
    /// chain, or a `ready` of `uos` with another screen than the login.
    fn end_line(&mut self, m: Option<&Marker<'_>>, line: &[u8]) -> bool {
        match self.chain {
            Chain::Terminal => {
                let Some(m) = m else { return false };
                if m.stage() != Some(b"uos".as_slice()) || m.ev() != Some(b"ready".as_slice()) {
                    return false;
                }
                if m.get("screen") == Some(b"login".as_slice()) {
                    self.last = true;
                } else {
                    self.end_failed = Some(serial::text(line));
                }
                true
            }
            Chain::Pipboy => {
                self.last = line == DEITRIX_READY;
                self.last
            }
        }
    }

    /// Ends the boot and gives every verdict. `cut` says why the caller
    /// ended a boot that the judge had not ended. It is ignored when the
    /// judge ended the boot, and `None` for a boot the judge did not end
    /// counts as the time limit.
    pub fn finish(self, cut: Option<Cut>) -> Judgement {
        let cut = if self.ended {
            None
        } else {
            Some(cut.unwrap_or(Cut::TimeLimit))
        };
        let why = match cut {
            None => "a check failed first",
            Some(Cut::TimeLimit) => "the time limit passed first",
            Some(Cut::Machine) => "QEMU failed first",
        };
        let mut verdicts = Vec::new();
        for st in &self.stages {
            let mut failed = st.failed.clone();
            if failed.is_none() && st.marked && TRUSTED.contains(&st.name) && !st.trusted {
                failed = Some("no handoff trusted=1".to_string());
            }
            if failed.is_none() && !st.marked && self.last {
                failed = Some("no boot".to_string());
            }
            verdicts.push(match failed {
                Some(d) => verdict(Check::Stage, st.name, State::Failed, d),
                None if st.marked => verdict(Check::Stage, st.name, State::Held, ""),
                None => verdict(Check::Stage, st.name, State::NotRun, why),
            });
        }
        let subject = end_subject(self.chain);
        verdicts.push(match &self.end_failed {
            Some(line) => verdict(Check::End, subject, State::Failed, line.clone()),
            None if self.last => verdict(Check::End, subject, State::Held, ""),
            None => verdict(Check::End, subject, State::NotRun, why),
        });
        for (check, failed) in [
            (Check::Marker, &self.marker_failed),
            (Check::Clean, &self.clean_failed),
        ] {
            verdicts.push(match failed {
                Some(line) => verdict(check, "", State::Failed, line.clone()),
                None => verdict(check, "", State::Held, ""),
            });
        }
        if self.input {
            for (ex, subject) in self.exchanges.iter().zip(exchanges(self.chain)) {
                verdicts.push(match ex.status() {
                    Status::Done(state, d) => verdict(Check::Input, subject, *state, d.clone()),
                    Status::Running => verdict(
                        Check::Input,
                        subject,
                        State::Failed,
                        "the boot ended during the exchange",
                    ),
                    Status::Waiting if self.last => verdict(
                        Check::Input,
                        subject,
                        State::Failed,
                        "the boot ended before the exchange began",
                    ),
                    Status::Waiting => verdict(Check::Input, subject, State::NotRun, why),
                });
            }
        }
        let case = if verdicts.iter().any(|v| v.state == State::Failed) {
            Case::Failed
        } else {
            match cut {
                Some(Cut::Machine) => Case::Machine,
                Some(Cut::TimeLimit) => Case::TimeLimit,
                None => Case::Held,
            }
        };
        Judgement { verdicts, case }
    }
}

#[cfg(test)]
mod tests;
