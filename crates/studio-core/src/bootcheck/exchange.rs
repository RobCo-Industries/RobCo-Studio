// SPDX-License-Identifier: GPL-3.0-or-later

//! The input exchanges of "Console input a tool may rely on" in
//! `BOOT_PROTOCOL.md`, each a small state machine: what it waits for, what
//! it sends, what it then reads, and the cases of "Exchanges that do not
//! run" in `STUDIO_CLI.md`.

use super::Login;
use crate::card::State;
use crate::serial::{self, Marker};

/// The byte of the BIOS exchange: one printable ASCII byte.
pub const BIOS_KEY: &[u8] = b"k";

/// The command of the BIOS exchange and its line end.
pub const BIOS_CONTINUE: &[u8] = b"CONTINUE\r";

/// The character of the Pip-OS exchange: position 1 of the mode selector,
/// with no line end.
pub const PIPOS_TAB: &[u8] = b"2";

/// The prefix of the start line of Deitrix.
const START: &[u8] = b"deitrix: start tab=";

/// The prefix of the line of a new tab.
const TAB: &[u8] = b"deitrix: tab=";
/// The whole line Deitrix prints for the position the tool asks for.
const TAB_INV: &[u8] = b"deitrix: tab=INV";

/// The last line of the Pip-Boy chain.
pub(super) const DEITRIX_READY: &[u8] = b"deitrix: ready";

/// How an exchange stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Status {
    /// It waits for its first line.
    Waiting,
    /// Its first line came, and it waits for the next.
    Running,
    /// It ended: held, failed or not run, with the detail.
    Done(State, String),
}

/// What an exchange does with one line.
#[derive(Debug, Default)]
pub(super) struct Out {
    /// Bytes to send now.
    pub send: Vec<u8>,
    /// The line is the `shell` marker of the BIOS exchange, which `clean`
    /// allows.
    pub shell: bool,
}

/// The steps of the BIOS exchange after its key went out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Bios {
    Wait,
    Request,
    WindowEnd,
    Shell,
    Continue,
}

impl Bios {
    /// The line this step waits for, as the spec writes it.
    fn expected(self) -> &'static str {
        match self {
            Bios::Wait => "key_window",
            Bios::Request => "shell_request source=console",
            Bios::WindowEnd => "key_window_end key=1",
            Bios::Shell => "shell reason=key",
            Bios::Continue => "shell_cmd name=continue rc=0",
        }
    }
}

/// The events of the BIOS exchange. Any of them out of order fails it.
const BIOS_EVENTS: [&[u8]; 6] = [
    b"key_window",
    b"shell_request",
    b"key_window_end",
    b"shell",
    b"shell_cmd",
    b"jump",
];

/// The steps of the UOS exchange.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Uos {
    User,
    Pass,
    Result,
}

/// The steps of the Pip-OS exchange.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Pipos {
    Start,
    /// The start line came with this tab name.
    Ready(Vec<u8>),
    Tab,
}

/// One exchange of a chain.
#[derive(Debug, Clone)]
pub(super) enum Exchange {
    /// The key window of RETROS-BIOS.
    Bios { step: Bios, status: Status },
    /// A refused login of UOS, with the name and the password it sends.
    Uos {
        step: Uos,
        status: Status,
        name: Vec<u8>,
        password: Vec<u8>,
    },
    /// The mode selector of Pip-OS with Deitrix.
    Pipos { step: Pipos, status: Status },
}

impl Exchange {
    /// The exchanges of the terminal chain, in order.
    pub fn terminal(login: &Login) -> Vec<Exchange> {
        vec![
            Exchange::Bios {
                step: Bios::Wait,
                status: Status::Waiting,
            },
            Exchange::Uos {
                step: Uos::User,
                status: Status::Waiting,
                name: login.name.as_bytes().to_vec(),
                password: login.password.as_bytes().to_vec(),
            },
        ]
    }

    /// The exchanges of the Pip-Boy chain.
    pub fn pipboy() -> Vec<Exchange> {
        vec![Exchange::Pipos {
            step: Pipos::Start,
            status: Status::Waiting,
        }]
    }

    /// How the exchange stands.
    pub fn status(&self) -> &Status {
        match self {
            Exchange::Bios { status, .. }
            | Exchange::Uos { status, .. }
            | Exchange::Pipos { status, .. } => status,
        }
    }

    /// Ends an exchange that has not ended, as failed.
    pub fn fail(&mut self, why: &str) {
        let status = match self {
            Exchange::Bios { status, .. }
            | Exchange::Uos { status, .. }
            | Exchange::Pipos { status, .. } => status,
        };
        if !matches!(status, Status::Done(..)) {
            *status = Status::Done(State::Failed, why.to_string());
        }
    }

    /// Takes one line, with its marker when it is one. `last` is set once
    /// the last line of the chain came, before this line.
    pub fn line(&mut self, m: Option<&Marker<'_>>, line: &[u8], last: bool) -> Out {
        match self {
            Exchange::Bios { step, status } => bios(step, status, m, line),
            // The login screen opens only after the last line of the chain.
            Exchange::Uos {
                step,
                status,
                name,
                password,
            } if last => uos(step, status, name, password, m, line),
            Exchange::Uos { .. } => Out::default(),
            Exchange::Pipos { step, status } => pipos(step, status, line),
        }
    }
}

fn bios(step: &mut Bios, status: &mut Status, m: Option<&Marker<'_>>, line: &[u8]) -> Out {
    let mut out = Out::default();
    let Some(m) = m else { return out };
    if matches!(status, Status::Done(..)) {
        return out;
    }
    let ev = m.ev().unwrap_or_default();
    let is = |key: &str, value: &[u8]| m.get(key) == Some(value);
    if m.stage() != Some(b"bios".as_slice()) {
        if *status == Status::Running {
            *status = fail(*step, line);
        }
        return out;
    }
    match (*step, ev) {
        (Bios::Wait, b"key_window") => match m.get("ms") {
            Some(b"0") => {
                *status = Status::Done(State::NotRun, "key window closed".to_string());
            }
            Some(ms) if !ms.is_empty() && ms.iter().all(u8::is_ascii_digit) => {
                out.send = BIOS_KEY.to_vec();
                *step = Bios::Request;
                *status = Status::Running;
            }
            _ => *status = fail(*step, line),
        },
        (Bios::Wait, _) => {}
        (Bios::Request, b"key_window_end") if is("key", b"0") => {
            *status = Status::Done(State::NotRun, "key came late".to_string());
        }
        (Bios::Request, b"shell_request") if is("source", b"console") => {
            *step = Bios::WindowEnd;
        }
        (Bios::WindowEnd, b"key_window_end") if is("key", b"1") => *step = Bios::Shell,
        (Bios::Shell, b"shell") if is("reason", b"key") => {
            out.send = BIOS_CONTINUE.to_vec();
            out.shell = true;
            *step = Bios::Continue;
        }
        (Bios::Continue, b"shell_cmd") if is("name", b"continue") && is("rc", b"0") => {
            *status = Status::Done(State::Held, String::new());
        }
        (_, ev) if BIOS_EVENTS.contains(&ev) => *status = fail(*step, line),
        _ => {}
    }
    out
}

/// A failed exchange that waited for the line of `step` and read `line`.
fn fail(step: Bios, line: &[u8]) -> Status {
    Status::Done(
        State::Failed,
        format!("expected {}, read {}", step.expected(), serial::text(line)),
    )
}

/// Each of `name` and `password` goes out with the line end `\r`.
fn uos(
    step: &mut Uos,
    status: &mut Status,
    name: &[u8],
    password: &[u8],
    m: Option<&Marker<'_>>,
    line: &[u8],
) -> Out {
    let mut out = Out::default();
    let Some(m) = m else { return out };
    if matches!(status, Status::Done(..))
        || m.stage() != Some(b"uos".as_slice())
        || m.ev() != Some(b"login".as_slice())
    {
        return out;
    }
    let is = |key: &str, value: &[u8]| m.get(key) == Some(value);
    match *step {
        Uos::User if is("state", b"user") && is("rc", b"0") => {
            out.send = [name, b"\r"].concat();
            *step = Uos::Pass;
            *status = Status::Running;
        }
        Uos::Pass if is("state", b"pass") && is("rc", b"0") => {
            out.send = [password, b"\r"].concat();
            *step = Uos::Result;
        }
        Uos::Result if m.get("result").is_some() => {
            *status = if is("user", name) && is("result", b"bad") {
                Status::Done(State::Held, String::new())
            } else {
                Status::Done(
                    State::Failed,
                    format!(
                        "expected user={} result=bad, read {}",
                        serial::text(name),
                        serial::text(line)
                    ),
                )
            };
        }
        _ => {}
    }
    out
}

/// The tab name of a Deitrix line after `prefix`, up to the first space.
fn tab_name<'a>(line: &'a [u8], prefix: &[u8]) -> Option<&'a [u8]> {
    let rest = line.strip_prefix(prefix)?;
    Some(rest.split(|&b| b == b' ').next().unwrap_or_default())
}

fn pipos(step: &mut Pipos, status: &mut Status, line: &[u8]) -> Out {
    let mut out = Out::default();
    if matches!(status, Status::Done(..)) {
        return out;
    }
    match step {
        Pipos::Start => {
            if let Some(tab) = tab_name(line, START) {
                *step = Pipos::Ready(tab.to_vec());
                *status = Status::Running;
            } else if line == DEITRIX_READY {
                *status = Status::Done(
                    State::Failed,
                    format!(
                        "expected {}, read {}",
                        serial::text(START),
                        serial::text(line)
                    ),
                );
            }
        }
        Pipos::Ready(tab) if line == DEITRIX_READY => {
            if tab.as_slice() == b"INV" {
                *status = Status::Done(State::NotRun, "starts on INV".to_string());
            } else {
                out.send = PIPOS_TAB.to_vec();
                *step = Pipos::Tab;
            }
        }
        Pipos::Ready(_) => {}
        Pipos::Tab => {
            if tab_name(line, TAB).is_some() {
                // The spec gives the whole answer line, so the line is
                // compared whole: only the start line may carry more text.
                *status = if line == TAB_INV {
                    Status::Done(State::Held, String::new())
                } else {
                    Status::Done(
                        State::Failed,
                        format!("expected deitrix: tab=INV, read {}", serial::text(line)),
                    )
                };
            }
        }
    }
    out
}
