// SPDX-License-Identifier: GPL-3.0-or-later

//! A session with a QEMU that waits to be started.
//!
//! Implements RobCo-Core `docs/spec/STUDIO_CLI.md`, "Starting QEMU", steps
//! 5 to 7 and its table of failures, and `docs/spec/TESTING.md`, "QEMU
//! keep-alive". This module talks to QMP, the QEMU monitor protocol. Each
//! message is one JSON object on one line. It starts no process. From
//! the answer to `cont` until the session ends, it runs two threads: the
//! keeper, which sends the keep-alive on the monitor, and the reader,
//! which reads both serial ports. It joins both when the session ends.

use std::collections::VecDeque;
use std::fmt;
use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::serial::Lines;

/// Why the simulator failed. Each names one code of the spec's table.
#[derive(Debug)]
pub enum SimError {
    /// `sim: start`: QEMU was not reached, or went away, before `cont` was answered.
    Start(String),
    /// `sim: died`: QEMU exited, or a connection closed, after `cont` was answered.
    Died(String),
    /// `sim: qmp`: QMP answered a command with an error, or did not answer in time.
    Qmp(String),
}

impl fmt::Display for SimError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let detail = match self {
            Self::Start(d) | Self::Died(d) | Self::Qmp(d) => d,
        };
        write!(f, "{}: {detail}", crate::codes::ErrorCode::error_code(self))
    }
}

impl std::error::Error for SimError {}

impl crate::codes::ErrorCode for SimError {
    fn error_code(&self) -> &'static str {
        match self {
            Self::Start(_) => "sim: start",
            Self::Died(_) => "sim: died",
            Self::Qmp(_) => "sim: qmp",
        }
    }
}

/// The time limits of a session. The defaults are the spec's.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// To make every connection and read the greeting: 10 s.
    pub connect: Duration,
    /// For QMP to answer one command: 10 s.
    pub answer: Duration,
    /// For QMP to take one command, or the PL011 one [`Machine::send`]:
    /// 10 s. A QMP write that cannot go out in time counts as a monitor
    /// that does not answer, and a PL011 write as a closed connection.
    pub write: Duration,
    /// Between two `query-status` commands while the machine runs: 20 ms.
    pub keepalive: Duration,
    /// The longest one read of a serial port waits, and the longest a
    /// run waits for bytes before it looks at the keeper again: 5 ms.
    pub poll: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(10),
            answer: Duration::from_secs(10),
            write: Duration::from_secs(10),
            keepalive: Duration::from_millis(20),
            poll: Duration::from_millis(5),
        }
    }
}

/// What went wrong on one connection, before the caller knows the phase.
#[derive(Debug, Clone)]
enum Fail {
    /// The peer closed the connection, or it broke.
    Closed(String),
    /// The limit passed with no whole message.
    Late(String),
    /// A message that is no JSON object, or an answer of the wrong shape.
    Bad(String),
    /// QMP answered with `error`.
    Error(String),
    /// More PL011 bytes than [`SERIAL_CAP`] were held.
    Full(String),
}

impl Fail {
    /// The error of the spec's table. A closed connection is `sim: start`
    /// before `cont` was answered and `sim: died` after. Too many held
    /// bytes are `sim: died` at any time.
    fn into_sim(self, running: bool) -> SimError {
        match self {
            Fail::Full(d) => SimError::Died(d),
            Fail::Closed(d) if running => SimError::Died(d),
            Fail::Closed(d) => SimError::Start(d),
            Fail::Late(d) | Fail::Bad(d) | Fail::Error(d) => SimError::Qmp(d),
        }
    }
}

/// Whether a read error only says that no byte came in time. Unix
/// reports `WouldBlock` and Windows `TimedOut`.
fn is_wait(kind: ErrorKind) -> bool {
    matches!(kind, ErrorKind::WouldBlock | ErrorKind::TimedOut)
}

/// The time left until `deadline`, at least 1 ms, since a read timeout
/// of zero is refused.
fn left(deadline: Instant) -> Duration {
    deadline
        .saturating_duration_since(Instant::now())
        .max(Duration::from_millis(1))
}

/// Connects to `127.0.0.1:port` before `deadline`. A refused connection
/// is tried again, since QEMU may not listen yet.
fn dial(port: u16, deadline: Instant, what: &str) -> Result<TcpStream, SimError> {
    let addr: SocketAddr = match format!("{}:{port}", crate::boot::HOST).parse() {
        Ok(a) => a,
        Err(e) => return Err(SimError::Start(format!("{what}: {e}"))),
    };
    loop {
        match TcpStream::connect_timeout(&addr, left(deadline)) {
            Ok(s) => {
                let _ = s.set_nodelay(true);
                return Ok(s);
            }
            Err(e) if Instant::now() >= deadline => {
                return Err(SimError::Start(format!(
                    "no connection to the {what} on port {port}: {e}"
                )));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(5).min(left(deadline))),
        }
    }
}

/// Fails with `sim: start` once `deadline` passed, before the `what`
/// connection is made.
fn in_time(deadline: Instant, what: &str) -> Result<(), SimError> {
    match Instant::now() >= deadline {
        true => Err(SimError::Start(format!(
            "no connection to the {what} in time"
        ))),
        false => Ok(()),
    }
}

/// Whether the peer of `stream` closed its side, seen without taking a
/// byte. Bytes that wait to be read say that it did not.
fn peer_left(stream: &TcpStream) -> bool {
    if stream.set_nonblocking(true).is_err() {
        return true;
    }
    let left = match stream.peek(&mut [0u8; 1]) {
        Ok(0) => true,
        Ok(_) => false,
        Err(e) => !is_wait(e.kind()) && e.kind() != ErrorKind::Interrupted,
    };
    let _ = stream.set_nonblocking(false);
    left
}

/// Reads what waits on `stream`, without blocking, until it would block
/// or ends, and hands each piece to `keep`. It stops after [`SERIAL_CAP`]
/// bytes, or when `keep` fails. An end or a broken read fails as a
/// closed `what`, which `when` ends. It leaves the stream blocking when
/// `blocking` says it was.
fn read_now(
    stream: &mut TcpStream,
    blocking: bool,
    chunk: &mut [u8],
    what: &str,
    when: &str,
    keep: &mut dyn FnMut(&[u8]) -> Result<(), Fail>,
) -> Result<(), Fail> {
    let closed = |e: String| Fail::Closed(format!("{what} {e} {when}"));
    stream
        .set_nonblocking(true)
        .map_err(|e| closed(format!("broke: {e}")))?;
    let mut taken = 0;
    let read = loop {
        if taken > SERIAL_CAP {
            break Ok(());
        }
        match stream.read(chunk) {
            Ok(0) => break Err(closed("closed".into())),
            Ok(n) => {
                taken += n;
                if let Err(f) = keep(chunk.get(..n).unwrap_or_default()) {
                    break Err(f);
                }
            }
            Err(e) if is_wait(e.kind()) => break Ok(()),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => break Err(closed(format!("broke: {e}"))),
        }
    };
    stream
        .set_nonblocking(!blocking)
        .map_err(|e| closed(format!("broke: {e}")))?;
    read
}

/// The QMP connection, after the greeting and `qmp_capabilities`.
#[derive(Debug)]
struct Qmp {
    stream: TcpStream,
    /// Bytes read after the last whole line.
    buf: Vec<u8>,
    next_id: u64,
    answer: Duration,
    /// The longest one request may take to go out.
    write: Duration,
}

impl Qmp {
    /// Connects, reads the greeting before `deadline`, and sends
    /// `qmp_capabilities`. Every failure is `sim: start`, apart from an
    /// answer that is late, wrong or an error, which is `sim: qmp`. Every
    /// write on the connection waits at most `write`.
    fn connect(
        port: u16,
        deadline: Instant,
        answer: Duration,
        write: Duration,
    ) -> Result<Qmp, SimError> {
        let stream = dial(port, deadline, "QMP monitor")?;
        stream
            .set_write_timeout(Some(write.max(Duration::from_millis(1))))
            .map_err(|e| SimError::Start(format!("QMP connection: {e}")))?;
        let mut qmp = Qmp {
            stream,
            buf: Vec::new(),
            next_id: 1,
            answer,
            write,
        };
        let greeting = match qmp.message(deadline) {
            Ok(g) => g,
            Err(Fail::Late(d)) => return Err(SimError::Start(format!("no QMP greeting: {d}"))),
            Err(f) => return Err(f.into_sim(false)),
        };
        if greeting.get("QMP").is_none() {
            return Err(SimError::Qmp(format!("not a QMP greeting: {greeting}")));
        }
        qmp.command("qmp_capabilities")
            .map_err(|f| f.into_sim(false))?;
        Ok(qmp)
    }

    /// Reads the next whole line before `deadline`, as a JSON object.
    fn message(&mut self, deadline: Instant) -> Result<Value, Fail> {
        loop {
            let line = self.line(deadline)?;
            let text = line.trim_ascii();
            if text.is_empty() {
                continue;
            }
            return match serde_json::from_slice::<Value>(text) {
                Ok(v) if v.is_object() => Ok(v),
                _ => Err(Fail::Bad(format!(
                    "QMP sent a line that is no JSON object: {}",
                    String::from_utf8_lossy(text)
                ))),
            };
        }
    }

    /// Reads up to the next line feed before `deadline`. Once `deadline`
    /// passed, even a line that waits in the buffer is late.
    fn line(&mut self, deadline: Instant) -> Result<Vec<u8>, Fail> {
        let mut chunk = [0u8; 4096];
        loop {
            if Instant::now() >= deadline {
                return Err(Fail::Late("QMP did not answer in time".into()));
            }
            if let Some(at) = self.buf.iter().position(|&b| b == b'\n') {
                let mut line: Vec<u8> = self.buf.drain(..=at).collect();
                line.pop();
                return Ok(line);
            }
            if let Err(e) = self.stream.set_read_timeout(Some(left(deadline))) {
                return Err(Fail::Closed(format!("QMP connection: {e}")));
            }
            match self.stream.read(&mut chunk) {
                Ok(0) => return Err(Fail::Closed("QMP connection closed".into())),
                Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
                Err(e) if is_wait(e.kind()) || e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(Fail::Closed(format!("QMP connection: {e}"))),
            }
        }
    }

    /// Sends `name` with a new `id` and returns that `id`. It does not
    /// wait for the answer. A write that cannot go out within the write
    /// limit is a monitor that does not answer.
    fn request(&mut self, name: &str) -> Result<u64, Fail> {
        let id = self.next_id;
        self.next_id += 1;
        let request = format!("{{\"execute\": \"{name}\", \"id\": {id}}}\r\n");
        let deadline = Instant::now() + self.write;
        match write_by(&mut self.stream, request.as_bytes(), deadline) {
            Ok(()) => Ok(id),
            Err(WriteFail::Late) => Err(Fail::Late(format!("QMP did not take `{name}` in time"))),
            Err(WriteFail::Zero) => Err(Fail::Closed("QMP connection closed".into())),
            Err(WriteFail::Broke(e)) => Err(Fail::Closed(format!("QMP connection: {e}"))),
        }
    }

    /// Sends `name` with a new `id` and returns the `return` value of its
    /// answer. It skips every event and every answer with another `id`,
    /// and stops once the `answer` limit passed.
    fn command(&mut self, name: &str) -> Result<Value, Fail> {
        let deadline = Instant::now() + self.answer;
        let id = self.request(name)?;
        loop {
            let message = self.message(deadline).map_err(|f| match f {
                Fail::Late(_) => Fail::Late(format!("QMP did not answer `{name}` in time")),
                f => f,
            })?;
            if message.get("event").is_some() || message.get("id") != Some(&Value::from(id)) {
                continue;
            }
            return judge(name, &message);
        }
    }

    /// Reads the answers that came in, without waiting, and takes each
    /// one off `waiting`. Every other message is skipped. An `error`
    /// answer fails, and so does an answer limit in `waiting` that passed,
    /// even when its answer is among those read now.
    fn collect(&mut self, name: &str, waiting: &mut VecDeque<(u64, Instant)>) -> Result<(), Fail> {
        let closed = |e: std::io::Error| Fail::Closed(format!("QMP connection: {e}"));
        self.stream.set_nonblocking(true).map_err(closed)?;
        let mut chunk = [0u8; 4096];
        let read = loop {
            match self.stream.read(&mut chunk) {
                Ok(0) => break Err(Fail::Closed("QMP connection closed".into())),
                Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
                Err(e) if is_wait(e.kind()) => break Ok(()),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => break Err(closed(e)),
            }
        };
        self.stream.set_nonblocking(false).map_err(closed)?;
        while let Some(at) = self.buf.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.buf.drain(..=at).collect();
            let text = line.trim_ascii();
            if text.is_empty() {
                continue;
            }
            let message = match serde_json::from_slice::<Value>(text) {
                Ok(v) if v.is_object() => v,
                _ => {
                    return Err(Fail::Bad(format!(
                        "QMP sent a line that is no JSON object: {}",
                        String::from_utf8_lossy(text)
                    )));
                }
            };
            if message.get("event").is_some() {
                continue;
            }
            let Some(at) = waiting
                .iter()
                .position(|(id, _)| message.get("id") == Some(&Value::from(*id)))
            else {
                continue;
            };
            // An answer that came after its limit is no answer in time.
            if waiting
                .get(at)
                .is_some_and(|(_, limit)| Instant::now() >= *limit)
            {
                return Err(Fail::Late(format!("QMP did not answer `{name}` in time")));
            }
            waiting.remove(at);
            judge(name, &message)?;
        }
        read?;
        match waiting.front() {
            Some((_, limit)) if Instant::now() >= *limit => {
                Err(Fail::Late(format!("QMP did not answer `{name}` in time")))
            }
            _ => Ok(()),
        }
    }
}

/// The `return` value of `message`, the answer to `name`.
fn judge(name: &str, message: &Value) -> Result<Value, Fail> {
    if let Some(v) = message.get("return") {
        return Ok(v.clone());
    }
    let desc = match message.get("error") {
        Some(e) => e
            .get("desc")
            .and_then(Value::as_str)
            .unwrap_or("no description"),
        None => return Err(Fail::Bad(format!("QMP answered `{name}` with {message}"))),
    };
    Err(Fail::Error(format!("QMP refused `{name}`: {desc}")))
}

/// How [`Machine::run`] stopped without a failure of the simulator.
#[derive(Debug)]
pub enum Stop {
    /// A line ended the run, by the rules of `serial::Run`.
    Ended(crate::serial::End),
    /// The time limit passed: `run: timeout`, exit code 6.
    Timeout,
}

/// What a judge of [`Machine::drive`] says after one line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reply {
    /// Bytes to write to the PL011 now. Empty when nothing goes out.
    pub send: Vec<u8>,
    /// The line ends the drive.
    pub end: bool,
}

/// How [`Machine::drive`] stopped without a failure of the simulator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Driven {
    /// The judge ended the drive at a line.
    Ended,
    /// The time limit passed.
    Timeout,
}

/// The judge of the private loop: the bytes to send after a line, and
/// what ends the loop at that line.
type Judging<'a, T> = dyn FnMut(&[u8]) -> (Vec<u8>, Option<T>) + 'a;

/// The time limit passed, in the private loop.
#[derive(Debug)]
struct Timeout;

/// How the private loop stopped: a judge's end, or the limit.
#[derive(Debug)]
enum Got<T> {
    Ended(T),
    Timeout,
}

impl<T> From<Timeout> for Got<T> {
    fn from(_: Timeout) -> Self {
        Got::Timeout
    }
}

/// A QEMU that this process is connected to.
#[derive(Debug)]
pub struct Machine {
    /// Shared with the keep-alive thread. Each holder of the lock owns
    /// the monitor connection for one command.
    qmp: Arc<Mutex<Qmp>>,
    pl011: TcpStream,
    mini_uart: Option<TcpStream>,
    timing: Timing,
    /// Splits the PL011 into lines.
    lines: Lines,
    /// Whole lines read and not judged yet.
    pending: VecDeque<Vec<u8>>,
    /// The bytes of the lines in `pending`.
    pending_bytes: usize,
    /// The PL011 bytes the session holds and has not handed to `line`:
    /// in the reader's channel, in `pending` and in the unfinished line.
    /// Shared with the reader. [`hold`] alone decides the cap on it.
    held: Arc<AtomicUsize>,
    /// The instant the limit of the next run counts from: the sending of
    /// `cont`, then the return of the last run.
    since: Instant,
    /// The instant the last run or drive stopped, before it handed the
    /// held lines to `line`.
    stopped: Instant,
    /// The keep-alive thread, from the answer to `cont` until `quit` or
    /// the drop of the machine.
    keeper: Option<Keeper>,
    /// The thread that reads both serial ports, for the same time.
    reader: Option<Reader>,
    /// Why the reader stopped, and when, once a run saw it: a later run
    /// fails alike.
    serial_failure: Option<(Fail, Instant)>,
    /// Whether `cont` was answered.
    running: bool,
}

/// The thread that sends `query-status` while the machine runs.
#[derive(Debug)]
struct Keeper {
    /// Dropping it stops the thread.
    stop: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
    /// Why the thread stopped by itself, and when: the monitor closed,
    /// refused a `query-status`, or did not answer one in time.
    failure: Arc<Mutex<Option<(Fail, Instant)>>>,
}

impl Keeper {
    /// Starts the thread. Its first `query-status` goes out `every` from now.
    fn start(qmp: Arc<Mutex<Qmp>>, every: Duration, answer: Duration) -> Result<Keeper, Fail> {
        let (stop, stopped) = mpsc::channel();
        let failure = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&failure);
        let thread = std::thread::Builder::new()
            .name("qmp keep-alive".into())
            .spawn(move || {
                if let Err(f) = keep_alive(&qmp, every, answer, &stopped)
                    && let Ok(mut s) = slot.lock()
                {
                    *s = Some((f, Instant::now()));
                }
            })
            .map_err(|e| Fail::Closed(format!("no keep-alive thread: {e}")))?;
        Ok(Keeper {
            stop: Some(stop),
            thread: Some(thread),
            failure,
        })
    }

    /// Why the thread stopped by itself, and when, if it did.
    fn failure(&self) -> Option<(Fail, Instant)> {
        match self.failure.lock() {
            Ok(s) => s.clone(),
            Err(_) => Some((
                Fail::Closed("the keep-alive thread broke".into()),
                Instant::now(),
            )),
        }
    }

    /// Stops the thread and waits for it to end.
    fn stop(&mut self) {
        drop(self.stop.take());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Dropping a keeper stops and joins its thread, so no thread outlives
/// the machine.
impl Drop for Keeper {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Takes the lock of the monitor connection. A thread that panicked
/// with the lock left it broken, which counts as a closed connection.
fn lock(qmp: &Mutex<Qmp>) -> Result<MutexGuard<'_, Qmp>, Fail> {
    qmp.lock()
        .map_err(|_| Fail::Closed("the QMP connection broke".into()))
}

/// The keep-alive loop. Sends `query-status` every `every`, never waits
/// for its answer, and fails once an answer is an error or passes the
/// `answer` limit, or the connection closes. It returns `Ok` once the
/// sender of `stopped` is dropped.
fn keep_alive(
    qmp: &Mutex<Qmp>,
    every: Duration,
    answer: Duration,
    stopped: &mpsc::Receiver<()>,
) -> Result<(), Fail> {
    let mut waiting: VecDeque<(u64, Instant)> = VecDeque::new();
    let mut next = Instant::now() + every;
    loop {
        let now = Instant::now();
        let mut wait = next.saturating_duration_since(now);
        if let Some((_, limit)) = waiting.front() {
            wait = wait.min(limit.saturating_duration_since(now));
        }
        match stopped.recv_timeout(wait) {
            Err(RecvTimeoutError::Timeout) => {}
            Ok(()) | Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
        let mut q = lock(qmp)?;
        q.collect("query-status", &mut waiting)?;
        let now = Instant::now();
        if now >= next {
            // The next ping goes out even while an earlier one waits for
            // its answer.
            next = now + every;
            let id = q.request("query-status")?;
            waiting.push_back((id, now + answer));
        }
    }
}

/// The most PL011 bytes the session may hold before it hands them to
/// `line`: 16 MiB. A guest that prints more while no run takes its lines
/// fails the session with `sim: died`, since the machine cannot go on.
const SERIAL_CAP: usize = 16 << 20;

/// Counts `n` more PL011 bytes on `held`, and fails once more than
/// [`SERIAL_CAP`] are held. This is the one place that decides the cap.
fn hold(held: &AtomicUsize, n: usize) -> Result<(), Fail> {
    if held.fetch_add(n, Ordering::SeqCst) + n > SERIAL_CAP {
        return Err(Fail::Full(format!(
            "more than {} MiB of the PL011 waited for a run",
            SERIAL_CAP >> 20
        )));
    }
    Ok(())
}

/// The most bytes one write of [`write_by`] takes: 1 KiB, below the room
/// a blocked write waits for, so it waits once at most.
const PIECE: usize = 1 << 10;

/// Why [`write_by`] stopped short.
#[derive(Debug)]
enum WriteFail {
    /// The deadline passed before every byte went out.
    Late,
    /// The socket took no byte: the connection closed.
    Zero,
    /// The connection broke.
    Broke(std::io::Error),
}

/// Writes all of `bytes` to `stream` before `deadline`. The write
/// timeout of a socket restarts on each wait for room inside one write,
/// so a peer that takes bytes slowly can stretch a large write far past
/// it. Each write here is small enough to need one wait at most, and
/// that wait gets only the time left.
fn write_by(stream: &mut TcpStream, bytes: &[u8], deadline: Instant) -> Result<(), WriteFail> {
    let mut rest = bytes;
    while !rest.is_empty() {
        if Instant::now() >= deadline {
            return Err(WriteFail::Late);
        }
        stream
            .set_write_timeout(Some(left(deadline)))
            .map_err(WriteFail::Broke)?;
        let piece = rest.get(..rest.len().min(PIECE)).unwrap_or(rest);
        match stream.write(piece) {
            Ok(0) => return Err(WriteFail::Zero),
            Ok(n) => rest = rest.get(n..).unwrap_or_default(),
            Err(e) if is_wait(e.kind()) || e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(WriteFail::Broke(e)),
        }
    }
    stream.flush().map_err(WriteFail::Broke)
}

/// What the reader hands to the session.
#[derive(Debug)]
enum Serial {
    /// Bytes of the PL011, in order.
    Bytes(Vec<u8>),
    /// A serial port closed or broke, or too many bytes waited, and when.
    /// It is the last message.
    Failed(Fail, Instant),
}

/// The thread that reads the PL011 and the mini UART while the machine
/// runs, so QEMU never waits on a full socket between two runs.
#[derive(Debug)]
struct Reader {
    /// Dropping it stops the thread.
    stop: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
    /// The PL011 bytes and the failure, in the order they came.
    bytes: mpsc::Receiver<Serial>,
}

impl Reader {
    /// Starts the thread on clones of the read side of both ports. Each
    /// read of the PL011 waits at most `poll`, so the thread sees its stop.
    /// It counts each PL011 byte it reads on `held`.
    fn start(
        pl011: &TcpStream,
        mini: Option<&TcpStream>,
        poll: Duration,
        held: &Arc<AtomicUsize>,
    ) -> Result<Reader, Fail> {
        let pl011 = pl011
            .try_clone()
            .and_then(|s| {
                s.set_read_timeout(Some(poll.max(Duration::from_millis(1))))
                    .map(|()| s)
            })
            .map_err(|e| Fail::Closed(format!("the PL011 serial port: {e}")))?;
        let mini = match mini {
            Some(m) => Some(
                m.try_clone()
                    .map_err(|e| Fail::Closed(format!("the mini UART: {e}")))?,
            ),
            None => None,
        };
        let (stop, stopped) = mpsc::channel();
        let (out, bytes) = mpsc::channel();
        let count = Arc::clone(held);
        let thread = std::thread::Builder::new()
            .name("serial reader".into())
            .spawn(move || {
                let mut pl011 = pl011;
                let mut mini = mini;
                if let Err(f) = read_serial(&mut pl011, mini.as_mut(), &stopped, &out, &count) {
                    let _ = out.send(Serial::Failed(f, Instant::now()));
                }
            })
            .map_err(|e| Fail::Closed(format!("no serial reader thread: {e}")))?;
        Ok(Reader {
            stop: Some(stop),
            thread: Some(thread),
            bytes,
        })
    }

    /// Stops the thread, waits for it to end, and returns the PL011
    /// bytes that still waited, in order.
    fn finish(&mut self) -> Vec<u8> {
        drop(self.stop.take());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        let mut held = Vec::new();
        for message in self.bytes.try_iter() {
            if let Serial::Bytes(b) = message {
                held.extend_from_slice(&b);
            }
        }
        held
    }
}

/// Dropping a reader stops and joins its thread.
impl Drop for Reader {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// The reader loop. Throws away what the mini UART prints and sends the
/// PL011 bytes on `out`. It returns `Ok` once the sender of `stopped` is
/// dropped or nobody takes the bytes any more.
fn read_serial(
    pl011: &mut TcpStream,
    mut mini: Option<&mut TcpStream>,
    stopped: &mpsc::Receiver<()>,
    out: &mpsc::Sender<Serial>,
    held: &AtomicUsize,
) -> Result<(), Fail> {
    let mut chunk = vec![0u8; 65536];
    loop {
        match stopped.try_recv() {
            Err(TryRecvError::Empty) => {}
            Ok(()) | Err(TryRecvError::Disconnected) => return Ok(()),
        }
        if let Some(m) = mini.as_deref_mut() {
            drain_mini_uart(m, &mut chunk)?;
        }
        match pl011.read(&mut chunk) {
            Ok(0) => return Err(Fail::Closed("the PL011 serial port closed".into())),
            Ok(n) => {
                hold(held, n)?;
                if out.send(Serial::Bytes(chunk[..n].to_vec())).is_err() {
                    return Ok(());
                }
            }
            Err(e) if is_wait(e.kind()) || e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(Fail::Closed(format!("the PL011 serial port: {e}"))),
        }
    }
}

/// Reads what waits on the mini UART, which does not block, and throws
/// it away. Its closing is a closed connection.
fn drain_mini_uart(mini: &mut TcpStream, chunk: &mut [u8]) -> Result<(), Fail> {
    // A bound, so a fast writer cannot hold the loop.
    for _ in 0..64 {
        match mini.read(chunk) {
            Ok(0) => return Err(Fail::Closed("the mini UART closed".into())),
            Ok(_) => {}
            Err(e) if is_wait(e.kind()) => return Ok(()),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(Fail::Closed(format!("the mini UART: {e}"))),
        }
    }
    Ok(())
}

impl Machine {
    /// Connects to QMP and to the serial ports of a QEMU that waits,
    /// started with `-S`. Any failure is `sim: start`, apart from a wrong
    /// or late answer to `qmp_capabilities`, which is `sim: qmp`.
    ///
    /// Every connection is made, and the greeting read, within
    /// `timing.connect`, counted once for all of them. Once that limit
    /// passed, no further connection is tried. `ports.qtest` is
    /// not used: the spec attaches no qtest for a run. `ports.mini_uart`
    /// of `None` gives a machine with two connections.
    pub fn connect(ports: &crate::boot::Ports, timing: Timing) -> Result<Machine, SimError> {
        let deadline = Instant::now() + timing.connect;
        let qmp = Qmp::connect(ports.qmp, deadline, timing.answer, timing.write)?;
        in_time(deadline, "PL011 serial port")?;
        let pl011 = dial(ports.pl011, deadline, "PL011 serial port")?;
        pl011
            .set_write_timeout(Some(timing.write.max(Duration::from_millis(1))))
            .map_err(|e| SimError::Start(format!("the PL011 serial port: {e}")))?;
        let mini_uart = match ports.mini_uart {
            Some(port) => {
                in_time(deadline, "mini UART")?;
                let s = dial(port, deadline, "mini UART")?;
                s.set_nonblocking(true)
                    .map_err(|e| SimError::Start(format!("the mini UART: {e}")))?;
                Some(s)
            }
            None => None,
        };
        Ok(Machine {
            qmp: Arc::new(Mutex::new(qmp)),
            pl011,
            mini_uart,
            timing,
            lines: Lines::new(),
            pending: VecDeque::new(),
            pending_bytes: 0,
            held: Arc::new(AtomicUsize::new(0)),
            since: Instant::now(),
            stopped: Instant::now(),
            keeper: None,
            reader: None,
            serial_failure: None,
            running: false,
        })
    }

    /// Sends `cont`. When it returns `Ok`, the machine runs. Until
    /// [`Machine::quit`] or the drop of the machine, between runs too, a
    /// thread of the session sends `query-status` every `keepalive`, and
    /// another reads both serial ports. A closed monitor is `sim: start`,
    /// and an `error` answer or none in time is `sim: qmp`.
    ///
    /// Before it sends `cont`, while the machine is still stopped, it
    /// reads what each serial port has, and a port found closed there is
    /// `sim: start`, even behind bytes, while the PL011 bytes read so
    /// wait ahead of the reader's. Once `cont` is answered the machine
    /// runs and the reader starts, so every close from then on is
    /// `sim: died`.
    ///
    /// On a machine that already runs it sends nothing and takes no
    /// lock: it only starts a thread that failed to start.
    pub fn cont(&mut self) -> Result<(), SimError> {
        // A serial port that closed while the machine was stopped never ran.
        if !self.running {
            self.read_before_running()
                .map_err(|f| f.into_sim(self.running))?;
            // The boot counts from the sending of `cont`, not its answer:
            // a slow monitor must not shorten the times or the limit.
            let sent = Instant::now();
            lock(&self.qmp)
                .and_then(|mut q| q.command("cont"))
                .map_err(|f| f.into_sim(self.running))?;
            self.running = true;
            self.since = sent;
        }
        // A second `cont` keeps both threads, with the bytes and the
        // failure they hold.
        if self.keeper.is_none() {
            let keeper = Keeper::start(
                Arc::clone(&self.qmp),
                self.timing.keepalive,
                self.timing.answer,
            )
            .map_err(|f| f.into_sim(self.running))?;
            self.keeper = Some(keeper);
        }
        if self.reader.is_none() {
            let reader = Reader::start(
                &self.pl011,
                self.mini_uart.as_ref(),
                self.timing.poll,
                &self.held,
            )
            .map_err(|f| f.into_sim(self.running))?;
            self.reader = Some(reader);
        }
        Ok(())
    }

    /// Reads what each serial port has, without blocking, until it would
    /// block or ends. An end is a port that closed before `cont` was
    /// sent. The PL011 bytes become held lines, in order, ahead of
    /// what the reader sends later. The mini UART bytes are thrown away.
    /// It reads at most [`SERIAL_CAP`] bytes of each port, so a fast
    /// writer cannot hold it: the reader takes the rest. The PL011 bytes
    /// count toward the cap.
    fn read_before_running(&mut self) -> Result<(), Fail> {
        const WHEN: &str = "before `cont` was sent";
        let mut chunk = vec![0u8; 65536];
        let mut bytes = Vec::new();
        let held = Arc::clone(&self.held);
        let pl011 = read_now(
            &mut self.pl011,
            true,
            &mut chunk,
            "the PL011 serial port",
            WHEN,
            &mut |b| {
                bytes.extend_from_slice(b);
                hold(&held, b.len())
            },
        );
        self.split(&bytes);
        pl011?;
        if let Some(m) = self.mini_uart.as_mut() {
            read_now(m, false, &mut chunk, "the mini UART", WHEN, &mut |_| Ok(()))?;
        }
        Ok(())
    }

    /// Splits PL011 bytes already counted on `held` into held lines, in
    /// order. The line ends dropped on the way are no longer held.
    fn split(&mut self, bytes: &[u8]) {
        let before = self.pending_bytes + self.tail_len();
        let whole = self.lines.push(bytes);
        self.pending_bytes += whole.iter().map(Vec::len).sum::<usize>();
        self.pending.extend(whole);
        let after = self.pending_bytes + self.tail_len();
        let dropped = (before + bytes.len()).saturating_sub(after);
        self.held.fetch_sub(dropped, Ordering::SeqCst);
    }

    /// The bytes of the unfinished line. It takes them out of the
    /// splitter and puts them back: they hold no line feed and fit in one
    /// line, so the splitter ends as it was.
    fn tail_len(&mut self) -> usize {
        let tail = std::mem::take(&mut self.lines).finish().unwrap_or_default();
        let _ = self.lines.push(&tail);
        tail.len()
    }

    /// Takes the next held line, which is no longer held once the caller
    /// hands it to `line`.
    fn next_line(&mut self) -> Option<Vec<u8>> {
        let whole = self.pending.pop_front()?;
        self.pending_bytes -= whole.len();
        self.held.fetch_sub(whole.len(), Ordering::SeqCst);
        Some(whole)
    }

    /// Takes the unfinished line, which is no longer held once the caller
    /// hands it to `line`.
    fn rest(&mut self) -> Option<Vec<u8>> {
        let rest = std::mem::take(&mut self.lines).finish()?;
        self.held.fetch_sub(rest.len(), Ordering::SeqCst);
        Some(rest)
    }

    /// Writes bytes to the PL011, as a key or a line typed on the console.
    /// A closed connection is `sim: died` once `cont` was answered, and
    /// `sim: start` before. So is a send that cannot go out whole within
    /// `timing.write`, counted once for all its bytes: a serial port that
    /// stopped taking bytes, or takes them too slowly, is a connection
    /// that broke.
    pub fn send(&mut self, bytes: &[u8]) -> Result<(), SimError> {
        let result = match peer_left(&self.pl011) {
            true => Err(Fail::Closed("the PL011 serial port closed".into())),
            false => self.write_pl011(bytes, Instant::now() + self.timing.write),
        };
        result.map_err(|f| f.into_sim(self.running))
    }

    /// Writes all of `bytes` to the PL011 before `deadline`, by
    /// [`write_by`].
    fn write_pl011(&mut self, bytes: &[u8], deadline: Instant) -> Result<(), Fail> {
        let broke = |e: std::io::Error| Fail::Closed(format!("the PL011 serial port: {e}"));
        match write_by(&mut self.pl011, bytes, deadline) {
            Ok(()) => Ok(()),
            Err(WriteFail::Late) => Err(Fail::Closed(
                "the PL011 serial port did not take the bytes in time".into(),
            )),
            Err(WriteFail::Zero) => Err(Fail::Closed("the PL011 serial port closed".into())),
            Err(WriteFail::Broke(e)) => Err(broke(e)),
        }
    }

    /// Takes the PL011 bytes from the reader until a line ends the run or
    /// `limit` passes. Hands each whole line to `line` first, then to
    /// `run`. The reader that `cont` started reads both ports for the whole
    /// time the machine runs, throws the bytes of the mini UART away, and
    /// keeps the PL011 bytes for the next run, so QEMU never waits on a
    /// port. At most 16 MiB of them may be held, in the reader's channel
    /// and in lines not handed to `line` yet: past that the session fails
    /// with `sim: died`. A port that closes is `sim: died` too. The keeper
    /// that `cont` started sends the keep-alive, and the run fails as soon
    /// as that thread failed.
    ///
    /// As the spec says, the limit of the first run counts from the
    /// instant `cont` was sent, not from this call. The limit of a
    /// later run counts from the instant the run before it returned. Call
    /// [`Machine::cont`] first. A silent machine is not a dead one: only a closed
    /// connection is `sim: died`. A late or `error` answer to
    /// `query-status` is `sim: qmp`. No one waits for that answer: the
    /// next `query-status` goes out meanwhile.
    ///
    /// Before each read, and again before it judges each line, held or
    /// new, the run checks in this order:
    ///
    /// 1. A failure of the keeper or the reader recorded before the
    ///    limit passed: the run fails with it. Of two such failures, the
    ///    earlier in time decides. Each time, the run first takes what
    ///    waits from the reader, without waiting, so a failure that waits
    ///    behind bytes is known. The bytes taken so become held lines, in
    ///    order, and reach `line` once.
    /// 2. The limit: once it passed, the run gives `Timeout`.
    /// 3. Only then the line, which may end the run.
    ///
    /// So a serial port that closed already beats a line that came before
    /// the close but was not judged yet: a machine that died is reported
    /// as died.
    ///
    /// So a limit that passed already gives `Timeout`, or the failure from
    /// before it, without a wait and before any held line is judged, and a slow `line` cannot let a
    /// line past the limit end the run.
    ///
    /// On `Timeout` or a failure, the whole lines still held, then the
    /// bytes of the unfinished line, go to `line` once and never to `run`. After `Ended`
    /// or `Timeout` this may be called again with a new `Run`: the lines
    /// read after the one that ended the run come first. After the last
    /// run, [`Machine::quit`] hands over what is still held.
    pub fn run(
        &mut self,
        run: &mut crate::serial::Run,
        limit: Duration,
        line: &mut dyn FnMut(&[u8]),
    ) -> Result<Stop, SimError> {
        let got = self.read_for(limit, line, &mut |l| (Vec::new(), run.line(l)));
        got.map(|g| match g {
            Got::Ended(end) => Stop::Ended(end),
            Got::Timeout => Stop::Timeout,
        })
    }

    /// Whether QMP answered `cont`. A failure of [`Machine::cont`] on a
    /// running machine came after the boot started.
    pub fn running(&self) -> bool {
        self.running
    }

    /// The instant the limit of the next run or drive counts from: the
    /// sending of `cont`, then the return of the last run. A caller that
    /// stamps the serial lines of a boot takes its clock from here, so
    /// the stamps and the limit count from the same instant.
    pub fn since(&self) -> Instant {
        self.since
    }

    /// The instant the last run or drive stopped: at the line that ended
    /// it, at the limit, or at the failure. It comes before the held lines
    /// go to `line`, so a slow `line` does not stretch the boot.
    pub fn stopped(&self) -> Instant {
        self.stopped
    }

    /// Takes the PL011 lines as [`Machine::run`] does, by the same rules
    /// and in the same order, but hands each whole line to `judge` in
    /// place of a `serial::Run`. The bytes of the [`Reply`] go to the
    /// PL011 at once, before the next line is judged and before the call
    /// returns, as [`Machine::send`] sends them. A send that fails ends
    /// the drive with its error. A reply with `end` set ends it with
    /// [`Driven::Ended`], after its bytes went out.
    ///
    /// So a judge can answer a line of the machine with a key, and the
    /// boot of a card can end at a line no `serial::Run` knows.
    pub fn drive(
        &mut self,
        limit: Duration,
        line: &mut dyn FnMut(&[u8]),
        judge: &mut dyn FnMut(&[u8]) -> Reply,
    ) -> Result<Driven, SimError> {
        let got = self.read_for(limit, line, &mut |l| {
            let reply = judge(l);
            (reply.send, reply.end.then_some(()))
        });
        got.map(|g| match g {
            Got::Ended(()) => Driven::Ended,
            Got::Timeout => Driven::Timeout,
        })
    }

    /// The body of [`Machine::run`] and [`Machine::drive`].
    fn read_for<T>(
        &mut self,
        limit: Duration,
        line: &mut dyn FnMut(&[u8]),
        judge: &mut Judging<'_, T>,
    ) -> Result<Got<T>, SimError> {
        let deadline = self.since + limit;
        let stop = self.read_run(deadline, line, judge);
        self.stopped = Instant::now();
        if !matches!(stop, Ok(Got::Ended(_))) {
            while let Some(whole) = self.next_line() {
                line(&whole);
            }
            if let Some(rest) = self.rest() {
                line(&rest);
            }
        }
        // The next limit counts from the return, after the slow `line`.
        self.since = Instant::now();
        stop
    }

    fn read_run<T>(
        &mut self,
        deadline: Instant,
        line: &mut dyn FnMut(&[u8]),
        judge: &mut Judging<'_, T>,
    ) -> Result<Got<T>, SimError> {
        loop {
            if let Some(stop) = self.verdict(deadline) {
                return stop.map(Got::from);
            }
            if let Some(whole) = self.next_line() {
                line(&whole);
                // `line` may be slow: look again before the line is judged.
                if let Some(stop) = self.verdict(deadline) {
                    return stop.map(Got::from);
                }
                let (send, end) = judge(&whole);
                if !send.is_empty() {
                    self.send(&send)?;
                }
                if let Some(end) = end {
                    return Ok(Got::Ended(end));
                }
                continue;
            }
            let wait = self.timing.poll.min(left(deadline));
            // Before `cont` nothing reads: a machine that waits prints nothing.
            let Some(reader) = &self.reader else {
                std::thread::sleep(wait);
                continue;
            };
            match reader.bytes.recv_timeout(wait) {
                Ok(message) => self.take(message),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => self.reader_gone(),
            }
        }
    }

    /// Keeps one message of the reader: bytes become lines, in order, and
    /// a failure is kept with its instant.
    fn take(&mut self, message: Serial) {
        match message {
            Serial::Bytes(b) => self.split(&b),
            Serial::Failed(f, at) => self.serial_failure = Some((f, at)),
        }
    }

    /// Records a reader that ended without a word as a closed port.
    fn reader_gone(&mut self) {
        if self.serial_failure.is_none() {
            self.serial_failure = Some((
                Fail::Closed("the serial reader stopped".into()),
                Instant::now(),
            ));
        }
    }

    /// Takes every message that waits from the reader, without waiting,
    /// up to its failure. It takes at most [`SERIAL_CAP`] bytes, so a
    /// reader that keeps sending cannot hold it.
    fn take_waiting(&mut self) {
        let mut taken = 0;
        while self.serial_failure.is_none() && taken <= SERIAL_CAP {
            let Some(reader) = &self.reader else { return };
            match reader.bytes.try_recv() {
                Ok(message) => {
                    if let Serial::Bytes(b) = &message {
                        taken += b.len();
                    }
                    self.take(message);
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => self.reader_gone(),
            }
        }
    }

    /// What ends the run now, if anything, in the order of [`Machine::run`]:
    /// a failure of the keeper or the reader that came before `deadline`,
    /// then `deadline` itself. `None` lets the run judge a line or read.
    fn verdict(&mut self, deadline: Instant) -> Option<Result<Timeout, SimError>> {
        // A failure of the reader may still wait in the channel behind
        // bytes. Take what waits first, so it is known before a line is
        // judged.
        self.take_waiting();
        let keeper = self.keeper.as_ref().and_then(Keeper::failure);
        let failures = [keeper, self.serial_failure.clone()];
        // A failure at or after the deadline came with the deadline
        // passed, so it falls to `Timeout` below. Of two failures, the
        // earlier decides.
        if let Some((f, _)) = failures
            .into_iter()
            .flatten()
            .filter(|(_, at)| *at < deadline)
            .min_by_key(|(_, at)| *at)
        {
            return Some(Err(f.into_sim(self.running)));
        }
        match Instant::now() >= deadline {
            true => Some(Ok(Timeout)),
            false => None,
        }
    }

    /// Ends the session. First it hands to `line` every whole line read
    /// and not judged yet, then the PL011 bytes that waited for a run, then
    /// the bytes of the unfinished line as one last line. These lines never
    /// go to a `Run`. It stops and joins both threads, sends `quit` and
    /// closes every connection.
    /// It does not wait for the answer, so a dead monitor cannot hold it.
    /// It reports nothing: the caller stops the process itself.
    pub fn quit(mut self, line: &mut dyn FnMut(&[u8])) {
        self.stop_keeper();
        let held = self
            .reader
            .take()
            .map(|mut r| r.finish())
            .unwrap_or_default();
        self.split(&held);
        while let Some(whole) = self.next_line() {
            line(&whole);
        }
        if let Some(rest) = self.rest() {
            line(&rest);
        }
        if let Ok(mut q) = lock(&self.qmp) {
            let _ = q.request("quit");
            let _ = q.stream.shutdown(Shutdown::Both);
        }
        let _ = self.pl011.shutdown(Shutdown::Both);
        if let Some(m) = &self.mini_uart {
            let _ = m.shutdown(Shutdown::Both);
        }
    }
}

impl Machine {
    /// Stops and joins the keep-alive thread, if it runs.
    fn stop_keeper(&mut self) {
        if let Some(mut k) = self.keeper.take() {
            k.stop();
        }
    }
}

/// Dropping the machine stops and joins both threads, so no thread
/// outlives the session, and closes every connection.
impl Drop for Machine {
    fn drop(&mut self) {
        self.stop_keeper();
        drop(self.reader.take());
    }
}

#[cfg(test)]
pub(crate) mod tests;
