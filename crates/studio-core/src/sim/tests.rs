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
const LIMIT: Duration = Duration::from_secs(10);

/// One step of a script.
#[derive(Debug, Clone)]
enum Step {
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
}

/// How [`Step::Serve`] answers.
#[derive(Debug, Clone, Copy, Default)]
struct Serve {
    /// Answer this `query-status`, counted from 1, with an `error`.
    error_at: Option<usize>,
    /// Answer no command at all.
    silent: bool,
    /// Send a `STOP` event before the answer to this `query-status`.
    stop_at: Option<usize>,
}

/// What the stand-in saw, shared between its threads and the test.
#[derive(Default)]
struct Seen {
    commands: Vec<Value>,
    marks: Vec<&'static str>,
    accepted: usize,
    /// The bytes read on the PL011.
    pl011: Vec<u8>,
    /// The ports whose peer closed, by name.
    closed: Vec<&'static str>,
    /// Writes that failed, by port name.
    write_failed: Vec<&'static str>,
}

#[derive(Default)]
struct Shared {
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
struct Stand {
    ports: Ports,
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
}

/// A port with nothing behind it: bound once by the system, then freed.
fn free_port() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

impl Stand {
    /// `None` leaves a port with no listener.
    fn new(qmp: Option<Vec<Step>>, pl011: Option<Vec<Step>>, mini: Option<Vec<Step>>) -> Stand {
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

    /// Waits for every script to end, then returns what the stand-in saw.
    fn finish(self) -> Seen {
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
    let take = |input: &mut BufReader<TcpStream>| -> Option<Value> {
        let mut line = String::new();
        match input.read_line(&mut line) {
            Ok(0) | Err(_) => {
                shared.update(|s| s.closed.push(name));
                None
            }
            Ok(_) => {
                let v: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
                shared.update(|s| s.commands.push(v.clone()));
                Some(v)
            }
        }
    };
    let write = |out: &mut TcpStream, bytes: &[u8]| {
        if out.write_all(bytes).is_err() {
            shared.update(|s| s.write_failed.push(name));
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
                return;
            }
            Step::Serve(serve) => {
                let mut status = 0;
                while let Some(v) = take(&mut input) {
                    let id = v["id"].as_u64().unwrap_or(0);
                    if v["execute"] == "query-status" {
                        status += 1;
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
                return;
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
    )
}

fn names(seen: &Seen) -> Vec<String> {
    seen.commands
        .iter()
        .map(|c| c["execute"].as_str().unwrap_or("?").to_string())
        .collect()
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
