// SPDX-License-Identifier: GPL-3.0-or-later

//! The tests talk to a stand-in for QEMU on `127.0.0.1`, on ports the
//! system picks. Each port plays a script in a thread of its own, and
//! every wait of the stand-in has a limit, so a wrong script fails and
//! never hangs.

use super::*;
use crate::boot::Ports;
use crate::codes::{CODES, ErrorCode};
use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

/// Every wait of the stand-in gives up after this.
pub(crate) const LIMIT: Duration = Duration::from_secs(10);

/// One step of a script.
#[derive(Debug, Clone)]
pub(crate) enum Step {
    /// Sends the QMP greeting.
    Greet,
    /// Reads one command and keeps its `id`.
    Take,
    /// Reads one command and answers it with an empty `return`.
    Answer,
    /// Writes bytes. `{id}` becomes the `id` of the last command taken,
    /// and `{other}` another one.
    Send(String),
    /// Writes raw bytes.
    Bytes(Vec<u8>),
    /// Waits this long. Only the stand-in pauses, never a test.
    Pause(Duration),
    /// Waits until the stand-in got `n` commands named so.
    WaitCmd(&'static str, usize),
    /// Waits until a mark was set.
    WaitMark(&'static str),
    /// Sets a mark.
    Mark(&'static str),
    /// Closes the connection.
    Close,
    /// Answers every command until the peer closes.
    Serve(Serve),
    /// Reads every byte until the peer closes.
    Drain,
    /// Reads a few bytes, pauses, and again, until the mark is set or
    /// three times [`LIMIT`] passed. Then reads every byte until closed.
    Trickle(&'static str),
    /// Writes this many bytes as lines of 1 KiB, 64 KiB per write, and
    /// counts each write that went through. Stops at the first write
    /// that fails.
    Flood(usize),
    /// Reads until the bytes read on this port since the last `Expect`
    /// end with these, at most [`LIMIT`]. Keeps them as [`Step::Drain`]
    /// does, and sets the mark `expect failed` when they do not come.
    Expect(Vec<u8>),
}

/// How [`Step::Serve`] answers.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Serve {
    /// Answer this `query-status`, counted from 1, with an `error`.
    error_at: Option<usize>,
    /// Answer no command at all.
    silent: bool,
    /// Send a `STOP` event before the answer to this `query-status`.
    stop_at: Option<usize>,
    /// Go to the next step once `quit` came, without an answer.
    until_quit: bool,
}

/// What the stand-in saw, shared between its threads and the test.
#[derive(Default)]
pub(crate) struct Seen {
    pub(crate) commands: Vec<Value>,
    pub(crate) marks: Vec<&'static str>,
    pub(crate) accepted: usize,
    /// The bytes read on the PL011.
    pub(crate) pl011: Vec<u8>,
    /// The ports whose peer closed, by name.
    pub(crate) closed: Vec<&'static str>,
    /// Writes that failed while the session still ran, by port name.
    write_failed: Vec<&'static str>,
    /// Writes that failed after the port read `quit` or the end of its
    /// stream. The session closed the connection on purpose, so this is
    /// no fault. Unix often takes such a write into the buffer, Windows
    /// fails it with a reset.
    write_failed_after_end: Vec<&'static str>,
    /// The bytes [`Step::Flood`] could write.
    written: usize,
}

#[derive(Default)]
pub(crate) struct Shared {
    seen: Mutex<Seen>,
    changed: Condvar,
}

impl Shared {
    fn update(&self, f: impl FnOnce(&mut Seen)) {
        let mut seen = self.seen.lock().unwrap();
        f(&mut seen);
        self.changed.notify_all();
    }

    /// Waits until `ok` holds, at most [`LIMIT`]. Returns whether it held.
    fn wait(&self, ok: impl Fn(&Seen) -> bool) -> bool {
        let deadline = Instant::now() + LIMIT;
        let mut seen = self.seen.lock().unwrap();
        while !ok(&seen) {
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            seen = self.changed.wait_timeout(seen, deadline - now).unwrap().0;
        }
        true
    }

    fn count(seen: &Seen, name: &str) -> usize {
        seen.commands
            .iter()
            .filter(|c| c["execute"] == name)
            .count()
    }
}

/// The stand-in: three ports, each with a script or no listener.
pub(crate) struct Stand {
    pub(crate) ports: Ports,
    pub(crate) shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
}

/// A port with nothing behind it: bound once by the system, then freed.
fn free_port() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

impl Stand {
    /// `None` leaves a port with no listener.
    pub(crate) fn new(
        qmp: Option<Vec<Step>>,
        pl011: Option<Vec<Step>>,
        mini: Option<Vec<Step>>,
    ) -> Stand {
        let shared = Arc::new(Shared::default());
        let mut threads = Vec::new();
        let mut port = |name: &'static str, script: Option<Vec<Step>>| match script {
            None => free_port(),
            Some(script) => {
                let l = TcpListener::bind("127.0.0.1:0").unwrap();
                let p = l.local_addr().unwrap().port();
                let shared = Arc::clone(&shared);
                threads.push(std::thread::spawn(move || play(name, l, script, &shared)));
                p
            }
        };
        let qmp = port("qmp", qmp);
        let pl011 = port("pl011", pl011);
        let mini_uart = Some(port("mini", mini));
        Stand {
            ports: Ports {
                qmp,
                qtest: None,
                pl011,
                mini_uart,
            },
            shared,
            threads,
        }
    }

    /// QMP with this script, and two serial ports that read until closed.
    fn qmp(script: Vec<Step>) -> Stand {
        Stand::new(
            Some(script),
            Some(vec![Step::Drain]),
            Some(vec![Step::Drain]),
        )
    }

    fn wait_mark(&self, mark: &str) {
        assert!(
            self.shared.wait(|s| s.marks.contains(&mark)),
            "no mark {mark}"
        );
    }

    /// Waits until `ok` holds on what the stand-in saw.
    fn wait_mark_with(&self, ok: impl Fn(&Seen) -> bool) {
        assert!(self.shared.wait(ok), "the stand-in saw nothing");
    }

    /// Waits for every script to end, then returns what the stand-in saw.
    pub(crate) fn finish(self) -> Seen {
        for t in self.threads {
            t.join().unwrap();
        }
        std::mem::take(&mut *self.shared.seen.lock().unwrap())
    }
}

/// Accepts one connection, at most [`LIMIT`] after the start, and plays
/// the script on it.
fn play(name: &'static str, listener: TcpListener, script: Vec<Step>, shared: &Shared) {
    listener.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + LIMIT;
    let stream = loop {
        match listener.accept() {
            Ok((s, _)) => break s,
            Err(e) if e.kind() == ErrorKind::WouldBlock && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(_) => return,
        }
    };
    drop(listener);
    stream.set_nonblocking(false).unwrap();
    stream.set_read_timeout(Some(LIMIT)).unwrap();
    stream.set_write_timeout(Some(LIMIT)).unwrap();
    shared.update(|s| s.accepted += 1);
    let mut out = stream.try_clone().unwrap();
    let mut input = BufReader::new(stream);
    let mut id: u64 = 0;
    // Set once this port read `quit` or the end of its stream: the session
    // is gone, and a write that fails after it is no fault.
    let ended = std::cell::Cell::new(false);
    let take = |input: &mut BufReader<TcpStream>| -> Option<Value> {
        let mut line = String::new();
        match input.read_line(&mut line) {
            Ok(0) | Err(_) => {
                ended.set(true);
                shared.update(|s| s.closed.push(name));
                None
            }
            Ok(_) => {
                let v: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
                if v["execute"] == "quit" {
                    ended.set(true);
                }
                shared.update(|s| s.commands.push(v.clone()));
                Some(v)
            }
        }
    };
    let write = |out: &mut TcpStream, bytes: &[u8]| {
        if out.write_all(bytes).is_err() {
            if ended.get() {
                shared.update(|s| s.write_failed_after_end.push(name));
            } else {
                shared.update(|s| s.write_failed.push(name));
            }
        }
    };
    for step in script {
        match step {
            Step::Greet => write(
                &mut out,
                b"{\"QMP\": {\"version\": {\"qemu\": {\"micro\": 0, \"minor\": 1, \"major\": 10}}, \"capabilities\": []}}\r\n",
            ),
            Step::Take | Step::Answer => {
                let Some(v) = take(&mut input) else { return };
                id = v["id"].as_u64().unwrap_or(0);
                if matches!(step, Step::Answer) {
                    write(&mut out, answer(id).as_bytes());
                }
            }
            Step::Send(text) => {
                let text = text
                    .replace("{id}", &id.to_string())
                    .replace("{other}", &(id + 100).to_string());
                write(&mut out, text.as_bytes());
            }
            Step::Bytes(b) => write(&mut out, &b),
            Step::Pause(d) => std::thread::sleep(d),
            Step::WaitCmd(cmd, n) => {
                shared.wait(|s| Shared::count(s, cmd) >= n);
            }
            Step::WaitMark(m) => {
                shared.wait(|s| s.marks.contains(&m));
            }
            Step::Mark(m) => shared.update(|s| s.marks.push(m)),
            Step::Close => {
                let _ = out.shutdown(std::net::Shutdown::Both);
            }
            Step::Serve(serve) => {
                let mut status = 0;
                while let Some(v) = take(&mut input) {
                    let id = v["id"].as_u64().unwrap_or(0);
                    if v["execute"] == "query-status" {
                        status += 1;
                    }
                    if serve.until_quit && v["execute"] == "quit" {
                        break;
                    }
                    if serve.silent {
                        continue;
                    }
                    if v["execute"] == "query-status" && serve.stop_at == Some(status) {
                        write(&mut out, EVENT_STOP);
                    }
                    if v["execute"] == "query-status" && serve.error_at == Some(status) {
                        write(&mut out, error(id, "keep-alive refused").as_bytes());
                    } else {
                        write(&mut out, answer(id).as_bytes());
                    }
                }
                if !serve.until_quit {
                    return;
                }
            }
            Step::Trickle(mark) => {
                let until = Instant::now() + LIMIT * 3;
                let mut chunk = [0u8; 8192];
                while Instant::now() < until && !shared.seen.lock().unwrap().marks.contains(&mark) {
                    match input.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => std::thread::sleep(ms(5)),
                    }
                }
                let _ = std::io::copy(&mut input, &mut std::io::sink());
                shared.update(|s| s.closed.push(name));
                return;
            }
            Step::Flood(total) => {
                let mut line = vec![b'p'; 1023];
                line.push(b'\n');
                let piece = line.repeat(64);
                let mut sent = 0;
                while sent < total {
                    if out.write_all(&piece).is_err() {
                        shared.update(|s| s.write_failed.push(name));
                        break;
                    }
                    sent += piece.len();
                    shared.update(|s| s.written += piece.len());
                }
            }
            Step::Expect(want) => {
                let until = Instant::now() + LIMIT;
                let mut got = Vec::new();
                let mut byte = [0u8; 1];
                while !got.ends_with(&want) {
                    if Instant::now() >= until {
                        shared.update(|s| s.marks.push("expect failed"));
                        break;
                    }
                    match input.read(&mut byte) {
                        Ok(0) | Err(_) => {
                            shared.update(|s| s.marks.push("expect failed"));
                            break;
                        }
                        Ok(_) => got.push(byte[0]),
                    }
                }
                if name == "pl011" {
                    shared.update(|s| s.pl011.extend_from_slice(&got));
                }
            }
            Step::Drain => {
                let mut chunk = [0u8; 65536];
                loop {
                    match input.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if name == "pl011" {
                                shared.update(|s| s.pl011.extend_from_slice(&chunk[..n]));
                            }
                        }
                    }
                }
                shared.update(|s| s.closed.push(name));
                return;
            }
        }
    }
}

const EVENT_STOP: &[u8] =
    b"{\"timestamp\": {\"seconds\": 1, \"microseconds\": 2}, \"event\": \"STOP\"}\r\n";

fn answer(id: u64) -> String {
    format!("{{\"return\": {{}}, \"id\": {id}}}\r\n")
}

fn error(id: u64, desc: &str) -> String {
    format!(
        "{{\"error\": {{\"class\": \"GenericError\", \"desc\": \"{desc}\"}}, \"id\": {id}}}\r\n"
    )
}

/// The greeting and the answer to `qmp_capabilities`.
fn ready() -> Vec<Step> {
    vec![Step::Greet, Step::Answer]
}

/// The spec's limits, with others where a test names them.
fn timing() -> Timing {
    Timing::default()
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn connect_qmp(stand: &Stand, timing: Timing) -> Result<Qmp, SimError> {
    Qmp::connect(
        stand.ports.qmp,
        Instant::now() + timing.connect,
        timing.answer,
        timing.write,
    )
}

fn names(seen: &Seen) -> Vec<String> {
    seen.commands
        .iter()
        .map(|c| c["execute"].as_str().unwrap_or("?").to_string())
        .collect()
}

/// [`names`] without the keep-alive, whose count hangs on the host.
fn names_but_pings(seen: &Seen) -> Vec<String> {
    let mut n = names(seen);
    n.retain(|c| c != "query-status");
    n
}

// Commit 1: the monitor connection.

#[test]
fn qmp_greets_and_takes_capabilities() {
    let stand = Stand::new(Some(ready()), None, None);
    let qmp = connect_qmp(&stand, timing()).unwrap();
    drop(qmp);
    let seen = stand.finish();
    assert_eq!(names(&seen), ["qmp_capabilities"]);
}

#[test]
fn qmp_no_listener_is_a_start_failure() {
    let stand = Stand::new(None, None, None);
    let t = Timing {
        connect: ms(200),
        ..timing()
    };
    let e = connect_qmp(&stand, t).unwrap_err();
    assert!(matches!(e, SimError::Start(_)), "{e}");
}

#[test]
fn qmp_silent_peer_is_a_start_failure() {
    let stand = Stand::new(Some(vec![Step::Drain]), None, None);
    let t = Timing {
        connect: ms(200),
        ..timing()
    };
    let e = connect_qmp(&stand, t).unwrap_err();
    assert!(matches!(e, SimError::Start(_)), "{e}");
}

#[test]
fn qmp_closed_before_the_greeting_is_a_start_failure() {
    let stand = Stand::new(Some(vec![Step::Close]), None, None);
    let e = connect_qmp(&stand, timing()).unwrap_err();
    assert!(matches!(e, SimError::Start(_)), "{e}");
}

#[test]
fn qmp_skips_events_and_other_ids() {
    let mut script = ready();
    script.extend([
        Step::Take,
        Step::Send(
            "{\"event\": \"RESUME\", \"timestamp\": {\"seconds\": 1, \"microseconds\": 0}}\r\n"
                .into(),
        ),
        Step::Send(
            "{\"event\": \"STOP\", \"timestamp\": {\"seconds\": 2, \"microseconds\": 0}}\r\n"
                .into(),
        ),
        Step::Send("{\"return\": {\"status\": \"wrong\"}, \"id\": {other}}\r\n".into()),
        Step::Send("{\"return\": {\"status\": \"running\"}, \"id\": {id}}\r\n".into()),
        Step::Drain,
    ]);
    let stand = Stand::new(Some(script), None, None);
    let mut qmp = connect_qmp(&stand, timing()).unwrap();
    let v = qmp.command("query-status").unwrap();
    assert_eq!(v["status"], "running");
}

#[test]
fn qmp_error_answer() {
    let mut script = ready();
    script.extend([
        Step::Take,
        Step::Send(error(0, "no such thing").replace("\"id\": 0", "\"id\": {id}")),
        Step::Drain,
    ]);
    let stand = Stand::new(Some(script), None, None);
    let mut qmp = connect_qmp(&stand, timing()).unwrap();
    let e = qmp.command("query-status").unwrap_err().into_sim(false);
    match e {
        SimError::Qmp(d) => assert!(d.contains("no such thing"), "{d}"),
        e => panic!("{e}"),
    }
}

#[test]
fn qmp_no_answer_in_time() {
    let mut script = ready();
    script.push(Step::Drain);
    let stand = Stand::new(Some(script), None, None);
    let t = Timing {
        answer: ms(200),
        ..timing()
    };
    let mut qmp = connect_qmp(&stand, t).unwrap();
    let e = qmp.command("query-status").unwrap_err().into_sim(false);
    assert!(matches!(e, SimError::Qmp(_)), "{e}");
}

#[test]
fn qmp_bad_json_is_a_qmp_failure() {
    let mut script = ready();
    script.extend([
        Step::Take,
        Step::Send("this is not json\r\n".into()),
        Step::Drain,
    ]);
    let stand = Stand::new(Some(script), None, None);
    let mut qmp = connect_qmp(&stand, timing()).unwrap();
    let e = qmp.command("query-status").unwrap_err().into_sim(true);
    assert!(matches!(e, SimError::Qmp(_)), "{e}");
}

#[test]
fn qmp_a_split_line_is_one_message() {
    let mut script = ready();
    script.extend([
        Step::Take,
        Step::Send("{\"return\": {\"status\": \"run".into()),
        Step::Pause(ms(50)),
        Step::Send("ning\"}, \"id\": {id}}\r\n".into()),
        Step::Drain,
    ]);
    let stand = Stand::new(Some(script), None, None);
    let mut qmp = connect_qmp(&stand, timing()).unwrap();
    let v = qmp.command("query-status").unwrap();
    assert_eq!(v["status"], "running");
}

#[test]
fn sim_codes_are_in_the_table() {
    for e in [
        SimError::Start(String::new()),
        SimError::Died(String::new()),
        SimError::Qmp(String::new()),
    ] {
        assert!(CODES.contains(&(e.error_code(), 7)), "{}", e.error_code());
        assert_eq!(e.exit_code(), 7);
        assert!(e.to_string().starts_with(e.error_code()));
    }
}

// Commit 2: the three connections, and `cont`.

/// QMP that greets, takes `qmp_capabilities` and `cont`, then answers
/// every command.
pub(crate) fn qmp_running() -> Vec<Step> {
    let mut s = ready();
    s.extend([Step::Answer, Step::Serve(Serve::default())]);
    s
}

#[test]
fn machine_connects_to_all_three() {
    let stand = Stand::qmp(qmp_running());
    let m = Machine::connect(&stand.ports, timing()).unwrap();
    drop(m);
    let seen = stand.finish();
    assert_eq!(seen.accepted, 3);
}

#[test]
fn cont_again_sends_nothing() {
    let stand = Stand::qmp(qmp_running());
    let mut m = Machine::connect(&stand.ports, timing()).unwrap();
    m.cont().unwrap();
    m.cont().unwrap();
    drop(m);
    let seen = stand.finish();
    assert_eq!(names_but_pings(&seen), ["qmp_capabilities", "cont"]);
}

#[test]
fn machine_without_a_mini_uart() {
    let mut stand = Stand::new(Some(qmp_running()), Some(vec![Step::Drain]), None);
    stand.ports.mini_uart = None;
    let mut m = Machine::connect(&stand.ports, timing()).unwrap();
    m.cont().unwrap();
    drop(m);
    let seen = stand.finish();
    assert_eq!(seen.accepted, 2);
    assert_eq!(names_but_pings(&seen), ["qmp_capabilities", "cont"]);
}

#[test]
fn machine_missing_serial_port_is_a_start_failure() {
    let stand = Stand::new(Some(qmp_running()), None, Some(vec![Step::Drain]));
    let t = Timing {
        connect: ms(200),
        ..timing()
    };
    let e = Machine::connect(&stand.ports, t).err().unwrap();
    assert!(matches!(e, SimError::Start(_)), "{e}");
}

#[test]
fn machine_capabilities_after_the_limit_is_a_start_failure() {
    // `qmp_capabilities` is answered after the connect limit passed.
    let script = vec![
        Step::Greet,
        Step::Take,
        Step::Pause(ms(300)),
        Step::Send("{\"return\": {}, \"id\": {id}}\r\n".into()),
        Step::Drain,
    ];
    let stand = Stand::qmp(script);
    let t = Timing {
        connect: ms(100),
        ..timing()
    };
    let e = Machine::connect(&stand.ports, t).err().unwrap();
    assert!(matches!(e, SimError::Start(_)), "{e}");
    // No serial port was dialled.
    assert_eq!(stand.shared.seen.lock().unwrap().accepted, 1);
}

#[test]
fn machine_cont_is_sent_once_and_answered() {
    let stand = Stand::qmp(qmp_running());
    let mut m = Machine::connect(&stand.ports, timing()).unwrap();
    m.cont().unwrap();
    drop(m);
    let seen = stand.finish();
    assert_eq!(names_but_pings(&seen), ["qmp_capabilities", "cont"]);
}

#[test]
fn machine_keeps_alive_without_a_run() {
    let stand = Stand::qmp(qmp_running());
    let m = started(&stand, timing());
    assert!(
        stand.shared.wait(|s| Shared::count(s, "query-status") >= 3),
        "no keep-alive after cont"
    );
    drop(m);
    let seen = stand.finish();
    assert!(seen.closed.contains(&"qmp"));
}

#[test]
fn machine_cont_error_is_a_qmp_failure() {
    let mut script = ready();
    script.extend([
        Step::Take,
        Step::Send(error(0, "cannot run").replace("\"id\": 0", "\"id\": {id}")),
        Step::Drain,
    ]);
    let stand = Stand::qmp(script);
    let mut m = Machine::connect(&stand.ports, timing()).unwrap();
    let e = m.cont().unwrap_err();
    assert!(matches!(e, SimError::Qmp(_)), "{e}");
}

#[test]
fn machine_closed_before_cont_is_a_start_failure() {
    let mut script = ready();
    script.extend([Step::Take, Step::Close]);
    let stand = Stand::qmp(script);
    let mut m = Machine::connect(&stand.ports, timing()).unwrap();
    let e = m.cont().unwrap_err();
    assert!(matches!(e, SimError::Start(_)), "{e}");
}

#[test]
fn machine_send_reaches_the_pl011() {
    let stand = Stand::qmp(qmp_running());
    let mut m = Machine::connect(&stand.ports, timing()).unwrap();
    m.cont().unwrap();
    m.send(b"ab\x1b").unwrap();
    m.send(b"\x00cd\r\n").unwrap();
    drop(m);
    let seen = stand.finish();
    assert_eq!(seen.pl011, b"ab\x1b\x00cd\r\n");
}

#[test]
fn machine_send_after_the_peer_left_is_died() {
    let pl011 = vec![
        Step::WaitMark("cont returned"),
        Step::Close,
        Step::Mark("gone"),
    ];
    let stand = Stand::new(Some(qmp_running()), Some(pl011), Some(vec![Step::Drain]));
    let mut m = Machine::connect(&stand.ports, timing()).unwrap();
    m.cont().unwrap();
    stand.shared.update(|s| s.marks.push("cont returned"));
    stand.wait_mark("gone");
    // Wait until the close reached this side: a blocking peek returns
    // when the peer's FIN came.
    m.pl011.set_read_timeout(Some(LIMIT)).unwrap();
    assert_eq!(m.pl011.peek(&mut [0u8; 1]).unwrap(), 0);
    let e = match m.send(b"x") {
        Err(e) => e,
        Ok(()) => m.send(b"y").unwrap_err(),
    };
    assert!(matches!(e, SimError::Died(_)), "{e}");
}

#[test]
fn machine_quit_sends_quit() {
    let stand = Stand::qmp(qmp_running());
    let mut m = Machine::connect(&stand.ports, timing()).unwrap();
    m.cont().unwrap();
    m.quit(&mut |_| {});
    let seen = stand.finish();
    assert_eq!(names(&seen).last().map(String::as_str), Some("quit"));
    let mut closed = seen.closed.clone();
    closed.sort_unstable();
    assert_eq!(closed, ["mini", "pl011", "qmp"]);
}

#[test]
fn machine_quit_does_not_wait_for_an_answer() {
    // The stand-in answers `cont`, then never answers again, and keeps
    // its side open until `quit` returned.
    let mut script = ready();
    script.extend([
        Step::Answer,
        Step::Serve(Serve {
            silent: true,
            until_quit: true,
            ..Serve::default()
        }),
        Step::WaitMark("quit returned"),
        Step::Drain,
    ]);
    let stand = Stand::qmp(script);
    let t = Timing {
        answer: LIMIT * 6,
        ..timing()
    };
    let m = started(&stand, t);
    let (tx, rx) = std::sync::mpsc::channel();
    let quitter = std::thread::spawn(move || {
        m.quit(&mut |_| {});
        let _ = tx.send(());
    });
    assert!(rx.recv_timeout(LIMIT).is_ok(), "quit waited for an answer");
    stand.shared.update(|s| s.marks.push("quit returned"));
    quitter.join().unwrap();
    let seen = stand.finish();
    assert_eq!(names(&seen).last().map(String::as_str), Some("quit"));
}

// Commit 3: the run.

/// A run of the runner ROM that ends with `done result=exit rc=3`.
const LOG: &[u8] = include_bytes!("../../tests/fixtures/serial/run_exit_3.txt");

/// The lines of [`LOG`], each without its line end.
fn log_lines() -> Vec<Vec<u8>> {
    let mut lines = crate::serial::Lines::new();
    lines.push(LOG)
}

/// A PL011 that waits for `cont`, then plays `steps`, then reads until
/// closed.
pub(crate) fn pl011(steps: Vec<Step>) -> Vec<Step> {
    let mut s = vec![Step::WaitCmd("cont", 1)];
    s.extend(steps);
    s.push(Step::Drain);
    s
}

/// Connects and sends `cont`, then sets the mark `cont returned`.
pub(crate) fn started(stand: &Stand, timing: Timing) -> Machine {
    let mut m = Machine::connect(&stand.ports, timing).unwrap();
    m.cont().unwrap();
    stand.shared.update(|s| s.marks.push("cont returned"));
    m
}

/// Runs and keeps every line handed to `line`.
fn run_lines(
    m: &mut Machine,
    run: &mut crate::serial::Run,
    limit: Duration,
) -> (Result<Stop, SimError>, Vec<Vec<u8>>) {
    let mut got = Vec::new();
    let stop = m.run(run, limit, &mut |l| got.push(l.to_vec()));
    (stop, got)
}

fn ended(stop: &Result<Stop, SimError>) -> crate::serial::End {
    match stop {
        Ok(Stop::Ended(end)) => *end,
        other => panic!("not ended: {other:?}"),
    }
}

#[test]
fn run_reads_a_whole_log() {
    let stand = Stand::new(
        Some(qmp_running()),
        Some(pl011(vec![Step::Bytes(LOG.to_vec())])),
        Some(vec![Step::Drain]),
    );
    let mut m = started(&stand, timing());
    let mut run = crate::serial::Run::new(None);
    let (stop, got) = run_lines(&mut m, &mut run, LIMIT);
    let end = ended(&stop);
    assert_eq!(end.exit, 0);
    assert_eq!(end.tape_rc, 3);
    let want = log_lines();
    let done = want
        .iter()
        .position(|l| l.starts_with(b"@RC stage=runner ev=done"))
        .unwrap();
    assert_eq!(got, want[..=done]);
}

#[test]
fn run_stops_at_the_line_and_keeps_the_rest() {
    let stand = Stand::new(
        Some(qmp_running()),
        Some(pl011(vec![Step::Bytes(LOG.to_vec())])),
        Some(vec![Step::Drain]),
    );
    let mut m = started(&stand, timing());
    let mut run = crate::serial::Run::new(None);
    let (stop, _) = run_lines(&mut m, &mut run, LIMIT);
    ended(&stop);
    let mut next = crate::serial::Run::new(Some(b"ev=ready"));
    let (stop, got) = run_lines(&mut m, &mut next, LIMIT);
    let end = ended(&stop);
    assert_eq!(end.outcome, crate::serial::Outcome::Matched);
    let want = log_lines();
    assert_eq!(got, want[want.len() - 2..]);
}

#[test]
fn run_a_quiet_machine_is_not_dead() {
    let stand = Stand::new(
        Some(qmp_running()),
        Some(pl011(vec![Step::Pause(ms(400)), Step::Bytes(LOG.to_vec())])),
        Some(vec![Step::Drain]),
    );
    let mut m = started(&stand, timing());
    let mut run = crate::serial::Run::new(None);
    let (stop, _) = run_lines(&mut m, &mut run, LIMIT);
    assert_eq!(ended(&stop).exit, 0);
}

#[test]
fn run_bytes_in_small_pieces() {
    let mut steps = Vec::new();
    for piece in LOG.chunks(7) {
        steps.push(Step::Bytes(piece.to_vec()));
        steps.push(Step::Pause(ms(2)));
    }
    let stand = Stand::new(
        Some(qmp_running()),
        Some(pl011(steps)),
        Some(vec![Step::Drain]),
    );
    let mut m = started(&stand, timing());
    let mut run = crate::serial::Run::new(None);
    let (stop, got) = run_lines(&mut m, &mut run, LIMIT);
    assert_eq!(ended(&stop).tape_rc, 3);
    let want = log_lines();
    assert_eq!(got, want[..want.len() - 2]);
}

#[test]
fn run_times_out() {
    let stand = Stand::qmp(qmp_running());
    let mut m = started(&stand, timing());
    let mut run = crate::serial::Run::new(None);
    let (stop, got) = run_lines(&mut m, &mut run, ms(300));
    assert!(matches!(stop, Ok(Stop::Timeout)), "{stop:?}");
    assert!(got.is_empty());
}

#[test]
fn run_limit_counts_from_cont() {
    // A line waits from the start, and the limit passed before `run`, so
    // the run never judges it. The run takes it to look for a failure,
    // and hands it to `line` with the held lines.
    let stand = Stand::new(
        Some(qmp_running()),
        Some(pl011(vec![Step::Bytes(b"late\n".to_vec())])),
        Some(vec![Step::Drain]),
    );
    let mut m = started(&stand, timing());
    let waited = Instant::now() + LIMIT;
    // `cont` may have read the line itself, before the reader started.
    while m.held.load(Ordering::SeqCst) < 4 {
        assert!(Instant::now() < waited, "the line never came");
        std::thread::sleep(ms(5));
    }
    std::thread::sleep(ms(400));
    let mut run = crate::serial::Run::new(Some(b"late"));
    let (stop, got) = run_lines(&mut m, &mut run, ms(200));
    assert!(matches!(stop, Ok(Stop::Timeout)), "{stop:?}");
    assert_eq!(got, [b"late".to_vec()]);
    assert!(run.line(b"late").is_some());
}

#[test]
fn run_limit_passed_times_out_before_held_lines() {
    // The second line waits in `pending` after the first run. The limit of
    // the second run passed before the call, so it never judges that line.
    let stand = Stand::new(
        Some(qmp_running()),
        Some(pl011(vec![Step::Bytes(b"the end\nsecond\n".to_vec())])),
        Some(vec![Step::Drain]),
    );
    let mut m = started(&stand, timing());
    let mut run = crate::serial::Run::new(Some(b"the end"));
    let (stop, got) = run_lines(&mut m, &mut run, LIMIT);
    assert_eq!(ended(&stop).outcome, crate::serial::Outcome::Matched);
    assert_eq!(got, [b"the end".to_vec()]);
    std::thread::sleep(ms(400));
    let mut next = crate::serial::Run::new(Some(b"second"));
    let (stop, got) = run_lines(&mut m, &mut next, ms(200));
    assert!(matches!(stop, Ok(Stop::Timeout)), "{stop:?}");
    // Like the unfinished line, a held line goes to `line`, never to `run`.
    assert_eq!(got, [b"second".to_vec()]);
    assert!(next.line(b"second").is_some());
    let mut rest = Vec::new();
    m.quit(&mut |l| rest.push(l.to_vec()));
    assert!(rest.is_empty(), "{rest:?}");
}

#[test]
fn run_hands_over_the_unfinished_line() {
    let stand = Stand::new(
        Some(qmp_running()),
        Some(pl011(vec![Step::Bytes(b"half a li".to_vec())])),
        Some(vec![Step::Drain]),
    );
    let mut m = started(&stand, timing());
    let mut run = crate::serial::Run::new(Some(b"half"));
    let (stop, got) = run_lines(&mut m, &mut run, ms(300));
    assert!(matches!(stop, Ok(Stop::Timeout)), "{stop:?}");
    assert_eq!(got, [b"half a li".to_vec()]);
    // The run is still open: it never saw the unfinished line.
    assert!(run.line(b"half").is_some());
}

#[test]
fn quit_hands_over_the_unfinished_line_of_the_last_run() {
    let stand = Stand::new(
        Some(qmp_running()),
        Some(pl011(vec![Step::Bytes(b"the end\nhalf a li".to_vec())])),
        Some(vec![Step::Drain]),
    );
    let mut m = started(&stand, timing());
    let mut run = crate::serial::Run::new(Some(b"the end"));
    let (stop, got) = run_lines(&mut m, &mut run, LIMIT);
    assert_eq!(ended(&stop).outcome, crate::serial::Outcome::Matched);
    assert_eq!(got, [b"the end".to_vec()]);
    let mut rest = Vec::new();
    m.quit(&mut |l| rest.push(l.to_vec()));
    assert_eq!(rest, [b"half a li".to_vec()]);
}

#[test]
fn run_pl011_closed_is_died() {
    let steps = vec![
        Step::WaitMark("cont returned"),
        Step::Bytes(b"one\r\ntwo\n".to_vec()),
        Step::Close,
    ];
    let stand = Stand::new(Some(qmp_running()), Some(steps), Some(vec![Step::Drain]));
    let mut m = started(&stand, timing());
    let mut run = crate::serial::Run::new(None);
    let (stop, got) = run_lines(&mut m, &mut run, LIMIT);
    assert!(matches!(stop, Err(SimError::Died(_))), "{stop:?}");
    assert_eq!(got, [b"one".to_vec(), b"two".to_vec()]);
}

#[test]
fn run_qmp_closed_is_died() {
    let mut script = ready();
    script.extend([Step::Answer, Step::Close]);
    let stand = Stand::qmp(script);
    let mut m = started(&stand, timing());
    let mut run = crate::serial::Run::new(None);
    let (stop, _) = run_lines(&mut m, &mut run, LIMIT);
    assert!(matches!(stop, Err(SimError::Died(_))), "{stop:?}");
}

#[test]
fn run_mini_uart_closed_is_died() {
    let stand = Stand::new(
        Some(qmp_running()),
        Some(vec![Step::Drain]),
        Some(vec![Step::WaitMark("cont returned"), Step::Close]),
    );
    let mut m = started(&stand, timing());
    let mut run = crate::serial::Run::new(None);
    let (stop, _) = run_lines(&mut m, &mut run, LIMIT);
    assert!(matches!(stop, Err(SimError::Died(_))), "{stop:?}");
}

#[test]
fn run_drains_the_mini_uart() {
    let mini = vec![
        Step::WaitCmd("cont", 1),
        Step::Bytes(vec![b'm'; 1 << 20]),
        Step::Mark("mini written"),
        Step::Drain,
    ];
    let stand = Stand::new(
        Some(qmp_running()),
        Some(pl011(vec![
            Step::WaitMark("mini written"),
            Step::Bytes(LOG.to_vec()),
        ])),
        Some(mini),
    );
    let mut m = started(&stand, timing());
    let mut run = crate::serial::Run::new(None);
    let (stop, _) = run_lines(&mut m, &mut run, LIMIT);
    assert_eq!(ended(&stop).tape_rc, 3);
    m.quit(&mut |_| {});
    let seen = stand.finish();
    assert!(seen.marks.contains(&"mini written"));
    assert!(seen.write_failed.is_empty(), "{:?}", seen.write_failed);
}

#[test]
fn run_keeps_the_machine_alive() {
    let stand = Stand::qmp(qmp_running());
    let t = Timing {
        keepalive: ms(20),
        ..timing()
    };
    let mut m = started(&stand, t);
    let mut run = crate::serial::Run::new(None);
    let (stop, _) = run_lines(&mut m, &mut run, ms(100));
    assert!(matches!(stop, Ok(Stop::Timeout)), "{stop:?}");
    // The keep-alive goes on after the run. Wait for five pings, however
    // slow the host is, before the machine goes.
    stand.wait_mark_with(|s| Shared::count(s, "query-status") >= 5);
    drop(m);
    let seen = stand.finish();
    let ids: Vec<u64> = seen
        .commands
        .iter()
        .filter(|c| c["execute"] == "query-status")
        .map(|c| c["id"].as_u64().unwrap())
        .collect();
    let mut unique = ids.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), ids.len());
}

#[test]
fn run_keepalive_error_is_a_qmp_failure() {
    let mut script = ready();
    script.extend([
        Step::Answer,
        Step::Serve(Serve {
            error_at: Some(3),
            ..Serve::default()
        }),
    ]);
    let stand = Stand::qmp(script);
    let mut m = started(&stand, timing());
    let mut run = crate::serial::Run::new(None);
    let (stop, _) = run_lines(&mut m, &mut run, LIMIT);
    assert!(matches!(stop, Err(SimError::Qmp(_))), "{stop:?}");
}

#[test]
fn run_keepalive_unanswered_is_a_qmp_failure() {
    let mut script = ready();
    script.extend([
        Step::Answer,
        Step::Serve(Serve {
            silent: true,
            ..Serve::default()
        }),
    ]);
    let stand = Stand::qmp(script);
    let t = Timing {
        answer: ms(200),
        ..timing()
    };
    let mut m = started(&stand, t);
    let mut run = crate::serial::Run::new(None);
    let (stop, _) = run_lines(&mut m, &mut run, LIMIT);
    assert!(matches!(stop, Err(SimError::Qmp(_))), "{stop:?}");
}

#[test]
fn run_goes_on_while_a_keepalive_waits_for_its_answer() {
    let mut script = ready();
    script.extend([
        Step::Answer,
        Step::Serve(Serve {
            silent: true,
            ..Serve::default()
        }),
    ]);
    // The PL011 speaks only once a second `query-status` came, so the
    // keep-alive went on while the first one had no answer.
    let stand = Stand::new(
        Some(script),
        Some(pl011(vec![
            Step::WaitCmd("query-status", 2),
            Step::Bytes(b"one\r\n".to_vec()),
        ])),
        Some(vec![Step::Drain]),
    );
    let t = Timing {
        answer: LIMIT,
        ..timing()
    };
    let mut m = started(&stand, t);
    let mut run = crate::serial::Run::new(Some(b"one"));
    let (stop, got) = run_lines(&mut m, &mut run, LIMIT);
    assert_eq!(ended(&stop).outcome, crate::serial::Outcome::Matched);
    assert_eq!(got, [b"one".to_vec()]);
    // The run's own limit ends it before the answer limit.
    let mut next = crate::serial::Run::new(None);
    let (stop, _) = run_lines(&mut m, &mut next, ms(50));
    assert!(matches!(stop, Ok(Stop::Timeout)), "{stop:?}");
}

#[test]
fn run_events_between_keepalives_are_skipped() {
    let mut script = ready();
    script.extend([
        Step::Take,
        Step::Send(
            "{\"event\": \"RESUME\", \"timestamp\": {\"seconds\": 1, \"microseconds\": 0}}\r\n"
                .into(),
        ),
        Step::Send("{\"return\": {}, \"id\": {id}}\r\n".into()),
        Step::Serve(Serve {
            stop_at: Some(2),
            ..Serve::default()
        }),
    ]);
    let stand = Stand::new(
        Some(script),
        Some(pl011(vec![
            Step::WaitCmd("query-status", 3),
            Step::Bytes(LOG.to_vec()),
        ])),
        Some(vec![Step::Drain]),
    );
    let mut m = started(&stand, timing());
    let mut run = crate::serial::Run::new(None);
    let (stop, _) = run_lines(&mut m, &mut run, LIMIT);
    assert_eq!(ended(&stop).tape_rc, 3);
}

#[test]
fn run_guest_fault_ends_it() {
    let stand = Stand::new(
        Some(qmp_running()),
        Some(pl011(vec![Step::Bytes(
            b"@RC stage=pipos ev=panic msg=x\n".to_vec(),
        )])),
        Some(vec![Step::Drain]),
    );
    let mut m = started(&stand, timing());
    let mut run = crate::serial::Run::new(None);
    let (stop, _) = run_lines(&mut m, &mut run, LIMIT);
    let end = ended(&stop);
    assert_eq!(end.exit, 8);
    assert_eq!(end.code, Some("guest: fault"));
}

#[test]
fn quit_returns_when_the_monitor_stops_reading() {
    // QMP answers `cont`, then never reads again and keeps its side open.
    // Each port of the stand-in holds for up to six times `LIMIT`, then
    // reads all, so a keeper stuck in a write ends at last and the test
    // never hangs.
    let hold = || {
        let mut s = vec![Step::WaitMark("quit returned"); 6];
        s.push(Step::Drain);
        s
    };
    let mut script = ready();
    script.push(Step::Answer);
    script.extend(hold());
    // The serial ports stay open and silent as long as QMP holds.
    let stand = Stand::new(Some(script), Some(hold()), Some(hold()));
    // The keep-alive goes out with no pause and its answer limit is far
    // away, so only a full send buffer can stop it. Nothing reads, so the
    // send buffer fills for sure and a write blocks. The write limit then
    // fails the keeper with `sim: qmp`.
    let t = Timing {
        answer: LIMIT * 60,
        write: ms(50),
        keepalive: Duration::ZERO,
        ..timing()
    };
    let ports = stand.ports;
    let (tx, rx) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        let mut m = Machine::connect(&ports, t).unwrap();
        m.cont().unwrap();
        let mut run = crate::serial::Run::new(None);
        let stop = m.run(&mut run, LIMIT * 5, &mut |_| {});
        m.quit(&mut |_| {});
        let _ = tx.send(format!("{stop:?}"));
    });
    let got = rx.recv_timeout(LIMIT * 6);
    stand.shared.update(|s| s.marks.push("quit returned"));
    worker.join().unwrap();
    stand.finish();
    let got = got.expect("quit did not return");
    assert!(got.starts_with("Err(Qmp("), "{got}");
}

#[test]
fn run_keepalive_failure_before_the_limit_wins() {
    // The first `query-status` is refused soon after `cont`. The PL011
    // stays silent. The test waits until the keeper recorded that
    // failure, then until the run limit passed, and only then runs: both
    // are there, and the failure came first.
    let mut script = ready();
    script.extend([
        Step::Answer,
        Step::Serve(Serve {
            error_at: Some(1),
            ..Serve::default()
        }),
    ]);
    let stand = Stand::qmp(script);
    // The limit is far beyond the first `query-status`, 20 ms after
    // `cont`, so the failure comes first on any host.
    let limit = LIMIT;
    let mut m = started(&stand, timing());
    let deadline = m.since + limit;
    let waited = Instant::now() + LIMIT;
    while m.keeper.as_ref().unwrap().failure().is_none() {
        assert!(Instant::now() < waited, "the keeper never failed");
        std::thread::sleep(ms(5));
    }
    while Instant::now() < deadline {
        std::thread::sleep(deadline - Instant::now());
    }
    let mut run = crate::serial::Run::new(None);
    let (stop, _) = run_lines(&mut m, &mut run, limit);
    assert!(matches!(stop, Err(SimError::Qmp(_))), "{stop:?}");
}

#[test]
fn send_to_a_pl011_that_stops_reading_is_died() {
    // The PL011 never reads while the test holds it, so the send buffer
    // fills for sure. Each port of the stand-in holds for up to three
    // times `LIMIT`, then reads all, so a send stuck in a write ends at
    // last and the test never hangs.
    let hold = || {
        let mut s = vec![Step::WaitMark("send returned"); 3];
        s.push(Step::Drain);
        s
    };
    let stand = Stand::new(Some(qmp_running()), Some(hold()), Some(vec![Step::Drain]));
    let t = Timing {
        write: ms(50),
        ..timing()
    };
    let ports = stand.ports;
    let (tx, rx) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        let mut m = Machine::connect(&ports, t).unwrap();
        m.cont().unwrap();
        let sent = m.send(&vec![b'k'; 64 << 20]);
        let _ = tx.send(format!("{sent:?}"));
    });
    let got = rx.recv_timeout(LIMIT);
    stand.shared.update(|s| s.marks.push("send returned"));
    worker.join().unwrap();
    stand.finish();
    let got = got.expect("send did not return");
    assert!(got.starts_with("Err(Died("), "{got}");
}

#[test]
fn run_keepalive_answer_after_its_limit_is_a_qmp_failure() {
    // The stand-in takes the first `query-status` and answers it only on
    // a mark of the test. The test holds the monitor lock from the moment
    // that command came until well past its answer limit and until the
    // answer reached this side, so the keeper sees the late answer before
    // it looks at the limit. The next `query-status` is due long after.
    let mut script = ready();
    script.extend([
        Step::Answer,
        Step::Take,
        Step::WaitMark("answer late"),
        Step::Send("{\"return\": {}, \"id\": {id}}\r\n".into()),
        Step::Mark("answered"),
        Step::Serve(Serve::default()),
    ]);
    let stand = Stand::qmp(script);
    let t = Timing {
        answer: ms(2000),
        keepalive: ms(5000),
        ..timing()
    };
    let mut m = started(&stand, t);
    assert!(
        stand.shared.wait(|s| Shared::count(s, "query-status") >= 1),
        "no query-status"
    );
    {
        let held = m.qmp.lock().unwrap();
        // The limit counts from the write, before the stand-in saw it.
        std::thread::sleep(t.answer + ms(1000));
        stand.shared.update(|s| s.marks.push("answer late"));
        stand.wait_mark("answered");
        held.stream.set_read_timeout(Some(LIMIT)).unwrap();
        assert!(held.stream.peek(&mut [0u8; 1]).unwrap() > 0);
    }
    let mut run = crate::serial::Run::new(None);
    let (stop, _) = run_lines(&mut m, &mut run, LIMIT);
    assert!(matches!(stop, Err(SimError::Qmp(_))), "{stop:?}");
}

#[test]
fn serial_ports_are_read_between_runs() {
    // After the first run, both serial ports write several megabytes while
    // no run reads, then the PL011 writes one more line. Each write of the
    // stand-in fails after `LIMIT`, so a session that does not read makes
    // the test fail and never hang.
    let mut lines = Vec::new();
    for _ in 0..(4 << 10) {
        lines.extend_from_slice(&[b'p'; 1023]);
        lines.push(b'\n');
    }
    let stand = Stand::new(
        Some(qmp_running()),
        Some(pl011(vec![
            Step::Bytes(b"first\n".to_vec()),
            Step::WaitMark("first run over"),
            Step::Bytes(lines),
            Step::Bytes(b"last\n".to_vec()),
            Step::Mark("pl011 written"),
        ])),
        Some(vec![
            Step::WaitMark("first run over"),
            Step::Bytes(vec![b'm'; 4 << 20]),
            Step::Mark("mini written"),
            Step::Drain,
        ]),
    );
    let mut m = started(&stand, timing());
    let mut run = crate::serial::Run::new(Some(b"first"));
    let (stop, _) = run_lines(&mut m, &mut run, LIMIT);
    assert_eq!(ended(&stop).outcome, crate::serial::Outcome::Matched);
    stand.shared.update(|s| s.marks.push("first run over"));
    stand.wait_mark("pl011 written");
    stand.wait_mark("mini written");
    assert!(
        stand.shared.seen.lock().unwrap().write_failed.is_empty(),
        "the stand-in could not write"
    );
    let mut next = crate::serial::Run::new(Some(b"last"));
    let (stop, got) = run_lines(&mut m, &mut next, LIMIT * 3);
    assert_eq!(ended(&stop).outcome, crate::serial::Outcome::Matched);
    assert_eq!(got.len(), (4 << 10) + 1);
    assert_eq!(got.last().map(Vec::as_slice), Some(&b"last"[..]));
    m.quit(&mut |_| {});
    let seen = stand.finish();
    assert!(seen.write_failed.is_empty(), "{:?}", seen.write_failed);
}

#[test]
fn stand_in_write_after_quit_is_no_fault() {
    // A client reads the greeting, sends `cmd` and closes. The stand-in
    // then writes 1 MiB to the closed peer. Whether that write fails is
    // the system's choice: some take it into a buffer. The test checks
    // only where a failure lands: apart after `quit`, counted before it.
    let peer = |cmd: &'static str| {
        let stand = Stand::new(
            Some(vec![
                Step::Greet,
                Step::Take,
                Step::WaitMark("client gone"),
                Step::Bytes(vec![b'x'; 1 << 20]),
            ]),
            None,
            None,
        );
        let s = TcpStream::connect(("127.0.0.1", stand.ports.qmp)).unwrap();
        s.set_read_timeout(Some(LIMIT)).unwrap();
        let mut r = BufReader::new(s.try_clone().unwrap());
        let mut greeting = String::new();
        r.read_line(&mut greeting).unwrap();
        (&s).write_all(format!("{{\"execute\": \"{cmd}\"}}\r\n").as_bytes())
            .unwrap();
        stand.wait_mark_with(|s| !s.commands.is_empty());
        drop(r);
        drop(s);
        stand.shared.update(|s| s.marks.push("client gone"));
        stand.finish()
    };
    let quit = peer("quit");
    assert!(quit.write_failed.is_empty(), "{:?}", quit.write_failed);
    assert!(quit.write_failed_after_end.iter().all(|p| *p == "qmp"));
    let other = peer("query-status");
    assert!(other.write_failed.iter().all(|p| *p == "qmp"));
    assert!(other.write_failed_after_end.is_empty());
}

#[test]
fn serial_bytes_past_the_cap_are_died() {
    // The PL011 prints more than the cap while no run takes the bytes.
    // The reader counts the bytes that wait, so the test waits until that
    // count passed the cap, then runs.
    let stand = Stand::new(
        Some(qmp_running()),
        Some(pl011(vec![Step::Bytes(vec![b'p'; SERIAL_CAP + (1 << 20)])])),
        Some(vec![Step::Drain]),
    );
    let mut m = started(&stand, timing());
    let waited = Instant::now() + LIMIT;
    while m.held.load(Ordering::SeqCst) <= SERIAL_CAP {
        assert!(Instant::now() < waited, "the cap never passed");
        std::thread::sleep(ms(5));
    }
    let mut run = crate::serial::Run::new(None);
    let (stop, _) = run_lines(&mut m, &mut run, LIMIT);
    assert!(matches!(stop, Err(SimError::Died(_))), "{stop:?}");
    m.quit(&mut |_| {});
    stand.finish();
}

#[test]
fn run_keepalive_failure_before_the_call_beats_a_held_line() {
    // The first run ends on `first` and leaves `second` held. Only then
    // does the stand-in refuse a `query-status`. The test waits until the
    // keeper recorded that failure and runs for `second`: the failure
    // came first, so it wins over the held line.
    let mut script = ready();
    script.extend([
        Step::Answer,
        Step::WaitMark("first run over"),
        Step::Serve(Serve {
            error_at: Some(1),
            ..Serve::default()
        }),
    ]);
    let stand = Stand::new(
        Some(script),
        Some(pl011(vec![Step::Bytes(b"first\nsecond\n".to_vec())])),
        Some(vec![Step::Drain]),
    );
    let mut m = started(&stand, timing());
    let mut run = crate::serial::Run::new(Some(b"first"));
    let (stop, _) = run_lines(&mut m, &mut run, LIMIT);
    assert_eq!(ended(&stop).outcome, crate::serial::Outcome::Matched);
    stand.shared.update(|s| s.marks.push("first run over"));
    let waited = Instant::now() + LIMIT;
    while m.keeper.as_ref().unwrap().failure().is_none() {
        assert!(Instant::now() < waited, "the keeper never failed");
        std::thread::sleep(ms(5));
    }
    let mut next = crate::serial::Run::new(Some(b"second"));
    let (stop, got) = run_lines(&mut m, &mut next, LIMIT);
    assert!(matches!(stop, Err(SimError::Qmp(_))), "{stop:?}");
    assert_eq!(got, [b"second".to_vec()]);
}

#[test]
fn run_limit_passed_inside_a_chunk_stops_before_the_next_line() {
    // One write holds two lines and the second matches. The `line`
    // callback sleeps past the run limit on the first one, so the second
    // must go to `line` and never to `run`.
    let stand = Stand::new(
        Some(qmp_running()),
        Some(pl011(vec![Step::Bytes(b"one\ntwo\n".to_vec())])),
        Some(vec![Step::Drain]),
    );
    let limit = ms(500);
    let mut m = started(&stand, timing());
    let mut run = crate::serial::Run::new(Some(b"two"));
    let mut got = Vec::new();
    let stop = m.run(&mut run, limit, &mut |l| {
        if l == b"one" {
            std::thread::sleep(limit + ms(500));
        }
        got.push(l.to_vec());
    });
    assert!(matches!(stop, Ok(Stop::Timeout)), "{stop:?}");
    assert_eq!(got, [b"one".to_vec(), b"two".to_vec()]);
    assert!(run.line(b"two").is_some());
}

#[test]
fn run_next_limit_counts_after_the_flush() {
    // The first run times out with an unfinished line held, and its
    // `line` callback sleeps longer than the limit of the next run. Only
    // then does the stand-in write the line the next run waits for.
    let stand = Stand::new(
        Some(qmp_running()),
        Some(pl011(vec![
            Step::Bytes(b"held".to_vec()),
            Step::WaitMark("flushed"),
            Step::Bytes(b"\nnext\n".to_vec()),
        ])),
        Some(vec![Step::Drain]),
    );
    let next_limit = Duration::from_secs(2);
    let mut m = started(&stand, timing());
    let mut run = crate::serial::Run::new(Some(b"never"));
    let mut got = Vec::new();
    let stop = m.run(&mut run, ms(300), &mut |l| {
        std::thread::sleep(next_limit + ms(1000));
        got.push(l.to_vec());
    });
    assert!(matches!(stop, Ok(Stop::Timeout)), "{stop:?}");
    assert_eq!(got, [b"held".to_vec()]);
    stand.shared.update(|s| s.marks.push("flushed"));
    let mut next = crate::serial::Run::new(Some(b"next"));
    let (stop, _) = run_lines(&mut m, &mut next, next_limit);
    assert_eq!(ended(&stop).outcome, crate::serial::Outcome::Matched);
}

#[test]
fn send_to_a_slow_pl011_ends_at_the_write_limit() {
    // The PL011 takes a few bytes, pauses, and again, so every partial
    // write goes through. The write limit bounds the whole send. Once
    // `send` returned, the stand-in reads all, so nothing hangs.
    let stand = Stand::new(
        Some(qmp_running()),
        Some(vec![Step::Trickle("send returned")]),
        Some(vec![Step::Drain]),
    );
    let t = Timing {
        write: ms(300),
        ..timing()
    };
    let ports = stand.ports;
    let (tx, rx) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        let mut m = Machine::connect(&ports, t).unwrap();
        m.cont().unwrap();
        let sent = m.send(&vec![b'k'; 64 << 20]);
        let _ = tx.send(format!("{sent:?}"));
    });
    let got = rx.recv_timeout(LIMIT);
    stand.shared.update(|s| s.marks.push("send returned"));
    worker.join().unwrap();
    stand.finish();
    let got = got.expect("send did not return");
    assert!(got.starts_with("Err(Died("), "{got}");
}

/// Waits, at most [`LIMIT`], until the reader thread of `m` ended.
fn wait_reader_ended(m: &Machine) {
    let waited = Instant::now() + LIMIT;
    while !m
        .reader
        .as_ref()
        .and_then(|r| r.thread.as_ref())
        .is_none_or(JoinHandle::is_finished)
    {
        assert!(Instant::now() < waited, "the reader never ended");
        std::thread::sleep(ms(5));
    }
}

#[test]
fn run_after_the_limit_sees_a_serial_failure_from_before_it() {
    // The PL011 sends a line and closes. The test waits until the reader
    // ended on that close, so its failure waits in the channel. The limit
    // ends just after that instant, and the run starts once it passed.
    let stand = Stand::new(
        Some(qmp_running()),
        Some(vec![
            Step::WaitMark("cont returned"),
            Step::Bytes(b"one\n".to_vec()),
            Step::Close,
        ]),
        Some(vec![Step::Drain]),
    );
    let mut m = started(&stand, timing());
    wait_reader_ended(&m);
    let limit = Instant::now().duration_since(m.since) + ms(1);
    let deadline = m.since + limit;
    while Instant::now() <= deadline {
        std::thread::sleep(ms(5));
    }
    let mut run = crate::serial::Run::new(Some(b"one"));
    let (stop, got) = run_lines(&mut m, &mut run, limit);
    assert!(matches!(stop, Err(SimError::Died(_))), "{stop:?}");
    // The bytes before the failure reach `line`, never `run`.
    assert_eq!(got, [b"one".to_vec()]);
    assert!(run.line(b"one").is_some());
}

#[test]
fn run_two_failures_the_earlier_decides() {
    // The PL011 closes right after `cont`. The monitor refuses a
    // `query-status` only once the test saw the reader end, so the
    // reader failed first and the keeper second, both before the limit.
    let mut script = ready();
    script.extend([
        Step::Answer,
        Step::WaitMark("reader ended"),
        Step::Serve(Serve {
            error_at: Some(1),
            ..Serve::default()
        }),
    ]);
    let stand = Stand::new(
        Some(script),
        Some(vec![Step::WaitMark("cont returned"), Step::Close]),
        Some(vec![Step::Drain]),
    );
    let mut m = started(&stand, timing());
    wait_reader_ended(&m);
    stand.shared.update(|s| s.marks.push("reader ended"));
    let waited = Instant::now() + LIMIT;
    while m.keeper.as_ref().unwrap().failure().is_none() {
        assert!(Instant::now() < waited, "the keeper never failed");
        std::thread::sleep(ms(5));
    }
    let mut run = crate::serial::Run::new(None);
    let (stop, _) = run_lines(&mut m, &mut run, LIMIT);
    assert!(matches!(stop, Err(SimError::Died(_))), "{stop:?}");
}

#[test]
fn qmp_request_to_a_slow_monitor_ends_at_the_write_limit() {
    // The monitor takes a few bytes, pauses, and again, so every partial
    // write goes through. The write limit bounds the whole request. Once
    // `request` returned, the stand-in reads all, so nothing hangs.
    let mut script = ready();
    script.push(Step::Trickle("request returned"));
    let stand = Stand::new(Some(script), None, None);
    let t = Timing {
        write: ms(300),
        ..timing()
    };
    let mut qmp = connect_qmp(&stand, t).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        let sent = qmp.request(&"x".repeat(64 << 20));
        let _ = tx.send(format!("{sent:?}"));
    });
    let got = rx.recv_timeout(LIMIT);
    stand.shared.update(|s| s.marks.push("request returned"));
    worker.join().unwrap();
    stand.finish();
    let got = got.expect("request did not return");
    assert!(got.starts_with("Err(Late("), "{got}");
}

/// Which port of the session [`cont_after_a_close`] looks at.
#[derive(Clone, Copy)]
enum Port {
    Pl011,
    Mini,
}

/// Waits, at most [`LIMIT`], until a peek of `port` on the session's
/// side gives what `ok` wants, without taking a byte.
fn wait_peek(m: &Machine, port: Port, ok: impl Fn(usize) -> bool) {
    let (stream, blocking) = match port {
        Port::Pl011 => (&m.pl011, true),
        Port::Mini => (m.mini_uart.as_ref().unwrap(), false),
    };
    stream.set_nonblocking(true).unwrap();
    let waited = Instant::now() + LIMIT;
    loop {
        if let Ok(n) = stream.peek(&mut [0u8; 64])
            && ok(n)
        {
            break;
        }
        assert!(Instant::now() < waited, "the peek never came");
        std::thread::sleep(ms(5));
    }
    stream.set_nonblocking(!blocking).unwrap();
}

/// Connects and waits until the close of a serial port of the stand-in
/// reached the session, then sends `cont`, which must fail with
/// `sim: start`. The stand-in never read `cont`. With no bytes before
/// it, a peek of the closed port itself sees the close. Behind bytes it
/// cannot: then the other port sends a byte after the close, and the
/// loopback delivers in order.
fn cont_after_a_close(stand: Stand, closed: Port, flag: Option<Port>) {
    let mut m = Machine::connect(&stand.ports, timing()).unwrap();
    stand.wait_mark("closed");
    match flag {
        None => wait_peek(&m, closed, |n| n == 0),
        Some(other) => wait_peek(&m, other, |n| n > 0),
    }
    let e = m.cont().unwrap_err();
    assert!(matches!(e, SimError::Start(_)), "{e}");
    drop(m);
    let seen = stand.finish();
    assert_eq!(names(&seen), ["qmp_capabilities"]);
}

#[test]
fn cont_with_the_pl011_closed_is_a_start_failure() {
    cont_after_a_close(
        Stand::new(
            Some(qmp_running()),
            Some(vec![Step::Close, Step::Mark("closed")]),
            Some(vec![Step::Drain]),
        ),
        Port::Pl011,
        None,
    );
}

#[test]
fn cont_with_the_mini_uart_closed_is_a_start_failure() {
    cont_after_a_close(
        Stand::new(
            Some(qmp_running()),
            Some(vec![Step::Drain]),
            Some(vec![Step::Close, Step::Mark("closed")]),
        ),
        Port::Mini,
        None,
    );
}

#[test]
fn run_a_closed_port_beats_a_line_not_judged_yet() {
    // The PL011 sends the line the run waits for, then closes. The test
    // waits until the reader recorded that close, so the failure waits in
    // the channel behind the line before the run starts. A machine that
    // died is reported as died, and the line reaches `line` once.
    let stand = Stand::new(
        Some(qmp_running()),
        Some(vec![
            Step::WaitMark("cont returned"),
            Step::Bytes(b"one\ntwo\n".to_vec()),
            Step::Close,
        ]),
        Some(vec![Step::Drain]),
    );
    let mut m = started(&stand, timing());
    wait_reader_ended(&m);
    let mut run = crate::serial::Run::new(Some(b"two"));
    let (stop, got) = run_lines(&mut m, &mut run, LIMIT);
    assert!(matches!(stop, Err(SimError::Died(_))), "{stop:?}");
    assert_eq!(got, [b"one".to_vec(), b"two".to_vec()]);
    assert!(run.line(b"two").is_some());
}

#[test]
fn cont_with_the_pl011_closed_after_bytes_is_a_start_failure() {
    // The PL011 sends a line, then closes, before `cont` is sent.
    cont_after_a_close(
        Stand::new(
            Some(qmp_running()),
            Some(vec![
                Step::Bytes(b"early\n".to_vec()),
                Step::Close,
                Step::Mark("closed"),
            ]),
            Some(vec![
                Step::WaitMark("closed"),
                Step::Bytes(b"m".to_vec()),
                Step::Drain,
            ]),
        ),
        Port::Pl011,
        Some(Port::Mini),
    );
}

#[test]
fn cont_with_the_mini_uart_closed_after_bytes_is_a_start_failure() {
    cont_after_a_close(
        Stand::new(
            Some(qmp_running()),
            Some(vec![
                Step::WaitMark("closed"),
                Step::Bytes(b"p".to_vec()),
                Step::Drain,
            ]),
            Some(vec![
                Step::Bytes(b"mini\n".to_vec()),
                Step::Close,
                Step::Mark("closed"),
            ]),
        ),
        Port::Mini,
        Some(Port::Pl011),
    );
}

#[test]
fn cont_keeps_the_pl011_bytes_it_read_in_order() {
    // The PL011 sends a line and a half before `cont` is sent, and the
    // rest once `cont` returned. All reach the run, in order.
    let stand = Stand::new(
        Some(qmp_running()),
        Some(vec![
            Step::Bytes(b"early\nhal".to_vec()),
            Step::Mark("early sent"),
            Step::WaitMark("cont returned"),
            Step::Bytes(b"f\nlater\n".to_vec()),
            Step::Drain,
        ]),
        Some(vec![Step::Drain]),
    );
    let mut m = Machine::connect(&stand.ports, timing()).unwrap();
    stand.wait_mark("early sent");
    wait_peek(&m, Port::Pl011, |n| n >= 9);
    m.cont().unwrap();
    stand.shared.update(|s| s.marks.push("cont returned"));
    let mut run = crate::serial::Run::new(Some(b"later"));
    let (stop, got) = run_lines(&mut m, &mut run, LIMIT);
    assert_eq!(ended(&stop).outcome, crate::serial::Outcome::Matched);
    assert_eq!(
        got,
        [b"early".to_vec(), b"half".to_vec(), b"later".to_vec()]
    );
}

#[test]
fn qmp_answer_held_past_its_limit_is_late() {
    // The answer, behind an event, already waits in the buffer, but the
    // answer limit passed: the monitor did not answer in time.
    let mut script = ready();
    script.push(Step::Drain);
    let stand = Stand::new(Some(script), None, None);
    let mut qmp = connect_qmp(&stand, timing()).unwrap();
    qmp.answer = Duration::ZERO;
    let mut held = EVENT_STOP.to_vec();
    held.extend_from_slice(answer(qmp.next_id).as_bytes());
    qmp.buf = held;
    let got = qmp.command("cont");
    assert!(matches!(got, Err(Fail::Late(_))), "{got:?}");
}

#[test]
fn cont_again_keeps_what_the_reader_holds() {
    // A line waits in the reader's channel when `cont` comes a second
    // time. It still reaches the next run, once.
    let stand = Stand::new(
        Some(qmp_running()),
        Some(pl011(vec![Step::Bytes(b"held\n".to_vec())])),
        Some(vec![Step::Drain]),
    );
    let mut m = started(&stand, timing());
    let waited = Instant::now() + LIMIT;
    while m.held.load(Ordering::SeqCst) < 4 {
        assert!(Instant::now() < waited, "the line never came");
        std::thread::sleep(ms(5));
    }
    m.cont().unwrap();
    let mut run = crate::serial::Run::new(Some(b"held"));
    let (stop, got) = run_lines(&mut m, &mut run, LIMIT);
    assert_eq!(ended(&stop).outcome, crate::serial::Outcome::Matched);
    assert_eq!(got, [b"held".to_vec()]);
}

/// The PL011 bytes the session holds and has not handed to `line`.
fn held(m: &Machine) -> usize {
    m.held.load(Ordering::SeqCst)
}

#[test]
fn serial_cap_counts_the_lines_a_slow_caller_holds() {
    // The PL011 sends a little less than the cap, and the test waits
    // until the session holds it. A run takes those bytes into lines and
    // blocks in `line` on the first one. Only then does the PL011 send
    // twice the cap. The session must fail at the cap and stop reading,
    // so the stand-in cannot write much more than the cap in all. Its
    // write fails after `LIMIT` once nobody reads.
    let first = SERIAL_CAP - (1 << 20);
    let stand = Stand::new(
        Some(qmp_running()),
        Some(vec![
            Step::WaitCmd("cont", 1),
            Step::Flood(first),
            Step::Mark("part one"),
            Step::WaitMark("line blocked"),
            Step::Flood(2 * SERIAL_CAP),
            Step::Mark("flood over"),
            Step::Drain,
        ]),
        Some(vec![Step::Drain]),
    );
    let mut m = started(&stand, timing());
    stand.wait_mark("part one");
    let waited = Instant::now() + LIMIT;
    while held(&m) < first {
        assert!(Instant::now() < waited, "the first part never came");
        std::thread::sleep(ms(5));
    }
    let shared = Arc::clone(&stand.shared);
    let count = Arc::clone(&m.held);
    let (release, released) = std::sync::mpsc::channel::<()>();
    let worker = std::thread::spawn(move || {
        let mut run = crate::serial::Run::new(None);
        let mut blocked = false;
        let stop = m.run(&mut run, LIMIT * 12, &mut |_| {
            if !blocked {
                blocked = true;
                shared.update(|s| s.marks.push("line blocked"));
                let _ = released.recv_timeout(LIMIT * 6);
            }
        });
        (m, stop)
    });
    let over = (0..4).any(|_| stand.shared.wait(|s| s.marks.contains(&"flood over")));
    // The reader stopped at the cap, so this is the most it held, past
    // the cap by one read at most.
    let most = count.load(Ordering::SeqCst);
    let _ = release.send(());
    let (m, stop) = worker.join().unwrap();
    assert!(over, "the flood never ended");
    assert!(most <= SERIAL_CAP + (64 << 10), "held {most} bytes");
    assert!(matches!(stop, Err(SimError::Died(_))), "{stop:?}");
    m.quit(&mut |_| {});
    let seen = stand.finish();
    assert!(seen.write_failed.contains(&"pl011"), "the session read on");
    assert!(
        seen.written <= 2 * SERIAL_CAP,
        "the stand-in wrote {} MiB",
        seen.written >> 20
    );
}

#[test]
fn a_close_after_the_answer_to_cont_is_died() {
    // The monitor answers `cont` behind many events, so the session is
    // still busy with them when the PL011 closes. The PL011 closes only
    // once that answer went out: the machine ran.
    let mut script = ready();
    script.extend([
        Step::Take,
        Step::Bytes(EVENT_STOP.repeat(4000)),
        Step::Send("{\"return\": {}, \"id\": {id}}\r\n".into()),
        Step::Mark("answered"),
        Step::Serve(Serve::default()),
    ]);
    let stand = Stand::new(
        Some(script),
        Some(vec![Step::WaitMark("answered"), Step::Close]),
        Some(vec![Step::Drain]),
    );
    let mut m = Machine::connect(&stand.ports, timing()).unwrap();
    m.cont().unwrap();
    let mut run = crate::serial::Run::new(None);
    let (stop, _) = run_lines(&mut m, &mut run, LIMIT);
    assert!(matches!(stop, Err(SimError::Died(_))), "{stop:?}");
}

// The drive: a judge in place of a `serial::Run`.

/// Drives and keeps every line handed to `line`, and every line the judge
/// saw.
fn drive_lines(
    m: &mut Machine,
    limit: Duration,
    judge: &mut dyn FnMut(&[u8]) -> Reply,
) -> (Result<Driven, SimError>, Vec<Vec<u8>>) {
    let mut got = Vec::new();
    let stop = m.drive(limit, &mut |l| got.push(l.to_vec()), judge);
    (stop, got)
}

#[test]
fn drive_ends_where_the_judge_says() {
    let stand = Stand::new(
        Some(qmp_running()),
        Some(pl011(vec![Step::Bytes(b"one\ntwo\nthree\n".to_vec())])),
        Some(vec![Step::Drain]),
    );
    let mut m = started(&stand, timing());
    let mut judged = Vec::new();
    let (stop, got) = drive_lines(&mut m, LIMIT, &mut |l| {
        judged.push(l.to_vec());
        Reply {
            send: Vec::new(),
            end: l == b"two",
        }
    });
    assert_eq!(stop.unwrap(), Driven::Ended);
    assert_eq!(got, [b"one".to_vec(), b"two".to_vec()]);
    assert_eq!(judged, got);
    let mut rest = Vec::new();
    m.quit(&mut |l| rest.push(l.to_vec()));
    assert_eq!(rest, [b"three".to_vec()]);
}

#[test]
fn drive_sends_the_reply_before_the_next_line() {
    // The stand-in prints its second line only once the reply came.
    let steps = vec![
        Step::Bytes(b"ask\n".to_vec()),
        Step::Expect(b"key\r".to_vec()),
        Step::Bytes(b"answered\n".to_vec()),
    ];
    let stand = Stand::new(
        Some(qmp_running()),
        Some(pl011(steps)),
        Some(vec![Step::Drain]),
    );
    let mut m = started(&stand, timing());
    let (stop, got) = drive_lines(&mut m, LIMIT, &mut |l| Reply {
        send: if l == b"ask" {
            b"key\r".to_vec()
        } else {
            Vec::new()
        },
        end: l == b"answered",
    });
    assert_eq!(stop.unwrap(), Driven::Ended);
    assert_eq!(got, [b"ask".to_vec(), b"answered".to_vec()]);
    m.quit(&mut |_| {});
    let seen = stand.finish();
    assert_eq!(seen.pl011, b"key\r");
    assert!(!seen.marks.contains(&"expect failed"));
}

#[test]
fn drive_sends_the_bytes_of_the_line_that_ends_it() {
    let steps = vec![Step::Bytes(b"last\n".to_vec()), Step::Expect(b"x".to_vec())];
    let stand = Stand::new(
        Some(qmp_running()),
        Some(pl011(steps)),
        Some(vec![Step::Drain]),
    );
    let mut m = started(&stand, timing());
    let (stop, _) = drive_lines(&mut m, LIMIT, &mut |_| Reply {
        send: b"x".to_vec(),
        end: true,
    });
    assert_eq!(stop.unwrap(), Driven::Ended);
    m.quit(&mut |_| {});
    let seen = stand.finish();
    assert_eq!(seen.pl011, b"x");
}

#[test]
fn drive_times_out_and_hands_over_the_rest() {
    let stand = Stand::new(
        Some(qmp_running()),
        Some(pl011(vec![Step::Bytes(b"one\nhalf".to_vec())])),
        Some(vec![Step::Drain]),
    );
    let mut m = started(&stand, timing());
    let (stop, got) = drive_lines(&mut m, ms(300), &mut |_| Reply::default());
    assert_eq!(stop.unwrap(), Driven::Timeout);
    assert_eq!(got.last(), Some(&b"half".to_vec()));
}

#[test]
fn drive_a_closed_pl011_is_died() {
    let steps = vec![
        Step::WaitMark("cont returned"),
        Step::Bytes(b"one\n".to_vec()),
        Step::Close,
    ];
    let stand = Stand::new(Some(qmp_running()), Some(steps), Some(vec![Step::Drain]));
    let mut m = started(&stand, timing());
    let (stop, got) = drive_lines(&mut m, LIMIT, &mut |_| Reply::default());
    assert!(matches!(stop, Err(SimError::Died(_))), "{stop:?}");
    assert_eq!(got, [b"one".to_vec()]);
}
