// SPDX-License-Identifier: GPL-3.0-or-later

//! Boots the image of a released card in QEMU and judges its PL011.
//!
//! Implements RobCo-Core `docs/spec/STUDIO_CLI.md`, "robco card boot": its
//! six steps, with "Starting QEMU" of `robco run`, which it follows by
//! reference. [`boot`] runs every step a library can run. It joins the
//! parts the core already has: [`crate::boot`] reads `boot.json` and
//! builds the command line, [`crate::card`] judges the card,
//! [`crate::guard`] starts QEMU so that it dies with the tool,
//! [`crate::child_env`] builds its environment, [`crate::sim`] talks to
//! it, and [`crate::bootcheck`] judges the lines.
//!
//! The parts split by what they need:
//!
//! - [`prepare`] runs steps 2 to 5. It reads files and the cache, and
//!   starts nothing.
//! - [`drive`] runs a connected machine to the end of the boot. It knows
//!   nothing of processes, so a test drives a stand-in for QEMU.
//! - [`boot`] joins them, with the start of the process between, which
//!   is thin.
//!
//! The caller writes every line through [`Report`], as the boot goes.

use std::fs;
use std::io::{ErrorKind, Read};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::boot::{self, BootFile, BootRequest, Machine, Mode, Ports};
use crate::bootcheck::{self, Case, Cut, Judge, Judgement};
use crate::card::{self, Chain, State, Verdict};
use crate::codes::ErrorCode;
use crate::install::{self, Cached};
use crate::sim::{self, Driven, Reply, SimError, Timing};
use crate::untrusted::{self, ReadError};

/// The default time limit of a boot: 120 s, the limit of the nightly boot.
pub const TIMEOUT: Duration = Duration::from_secs(120);

/// The most bytes of a card image the command reads: 1 GiB, as for
/// `robco card check`. The nightly cards are 64 MiB.
pub const CARD_LIMIT: u64 = 1 << 30;

/// The most bytes of a `boot.json`: 4 MiB, by "Limits" of
/// `SDK_PACKAGE.md`.
pub const BOOT_LIMIT: u64 = 4 << 20;

/// How long QEMU has to end after `quit` before it is killed.
const GRACE: Duration = Duration::from_secs(2);

/// Where the lines of a boot go, as the boot goes.
pub trait Report {
    /// A `step` line: `card` or `boot`, its item, and `start` or `done`.
    fn step(&mut self, step: &str, item: &str, state: &str);
    /// One PL011 line, without its line end, `t_ms` after `cont`.
    fn serial(&mut self, t_ms: u64, line: &[u8]);
    /// One verdict, of the card or of the boot.
    fn verdict(&mut self, verdict: &Verdict);
    /// One line QEMU printed.
    fn diagnostic(&mut self, line: &str);
}

/// What the command line gave, and where the tool looks.
#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    /// `CARD`, the card image file.
    pub card: &'a Path,
    /// `FILE` of `--boot`.
    pub boot: &'a Path,
    /// `--board`, when given.
    pub board: Option<&'a str>,
    /// The time limit of the boot.
    pub timeout: Duration,
    /// `--input`: run the exchanges.
    pub input: bool,
    /// The cache folder, by "The cache folder".
    pub cache: &'a Path,
    /// The host name of the running system, as the index spells it.
    pub host: Option<&'a str>,
    /// The system's temporary folder, which holds the run's folder.
    pub temp: &'a Path,
}

/// The one failure of a boot: a code of the spec's table and its detail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// The code, such as `run: board`.
    pub code: &'static str,
    /// Text for a person.
    pub detail: String,
}

impl Failure {
    fn new(code: &'static str, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: detail.into(),
        }
    }

    fn of<E: ErrorCode + std::fmt::Display>(e: &E) -> Self {
        let code = e.error_code();
        let text = e.to_string();
        let detail = text
            .strip_prefix(code)
            .and_then(|t| t.strip_prefix(": "))
            .unwrap_or(&text)
            .to_owned();
        Self::new(code, detail)
    }

    /// The exit code of the code. A code the table lacks is `internal`.
    pub fn exit(&self) -> u8 {
        crate::codes::exit_code(self.code).unwrap_or(10)
    }
}

/// How a boot ended: what the `result` line and the exit code need.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Boot {
    /// The chain of the card, or `None` when `chain` did not hold or the
    /// card was not read.
    pub chain: Option<Chain>,
    /// The board of the boot. Empty when no board was chosen.
    pub board: String,
    /// Every verdict handed to [`Report::verdict`], in order.
    pub verdicts: Vec<Verdict>,
    /// Milliseconds from `cont` to the end of the boot. 0 when the boot
    /// did not start.
    pub ms: u64,
    /// The failure, or `None` for exit code 0.
    pub failure: Option<Failure>,
}

impl Boot {
    /// How many verdicts have the state `state`.
    pub fn count(&self, state: State) -> usize {
        self.verdicts.iter().filter(|v| v.state == state).count()
    }

    /// The exit code: 0 without a failure.
    pub fn exit(&self) -> u8 {
        self.failure.as_ref().map_or(0, Failure::exit)
    }

    fn give(&mut self, report: &mut dyn Report, v: Verdict) {
        report.verdict(&v);
        self.verdicts.push(v);
    }
}

/// What steps 2 to 5 found: everything the start of QEMU needs.
#[derive(Debug, Clone)]
pub struct Ready {
    /// `FILE`, read.
    pub file: BootFile,
    /// The chain of the card.
    pub chain: Chain,
    /// The chosen board.
    pub board: Machine,
    /// The bytes of `CARD`.
    pub card: Vec<u8>,
    /// The file name of the first-stage image, such as `RETROS.IMG`, and
    /// its bytes.
    pub image: (String, Vec<u8>),
    /// The QEMU program of the board, in `bin/` of the `qemu` tool.
    pub program: PathBuf,
    /// The firmware stub, `boot/fwstub.bin` beside `FILE`, absolute.
    pub stub: PathBuf,
}

/// Runs the six steps of "robco card boot" after the command line: reads
/// `FILE` and `CARD`, judges the card, chooses the board, finds QEMU and
/// the stub, starts QEMU, drives the boot and judges it. It hands every
/// line to `report` as it comes, and returns what the `result` line and
/// the exit code need. QEMU is stopped and the run's folder removed
/// before it returns, however the boot ended.
pub fn boot(req: &Request<'_>, report: &mut dyn Report) -> Boot {
    let mut out = Boot {
        chain: None,
        board: String::new(),
        verdicts: Vec::new(),
        ms: 0,
        failure: None,
    };
    let ready = match prepare(req, report, &mut out) {
        Ok(Some(r)) => r,
        Ok(None) => return out,
        Err(f) => {
            out.failure = Some(f);
            return out;
        }
    };
    let judge = match Judge::new(
        ready.chain,
        req.input.then(bootcheck::random_login).as_ref(),
    ) {
        Ok(j) => j,
        Err(e) => {
            out.failure = Some(Failure::new("internal", format!("the login: {e}")));
            return out;
        }
    };
    let mut started = match start(req, &ready, report) {
        Ok(s) => s,
        Err(Start::Refused(f)) => {
            out.failure = Some(f);
            return out;
        }
        Err(Start::Machine(e, mut process)) => {
            process.end(report);
            let judgement = did_not_start(ready.chain, req.input);
            return judged(out, report, judgement, Some(e), 0);
        }
        Err(Start::Cut(e, machine, mut process)) => {
            let drove = cut(*machine, judge, e, report);
            process.end(report);
            return judged(out, report, drove.judgement, drove.sim, drove.ms);
        }
    };
    let drove = match started.machine.take() {
        Some(m) => drive(m, judge, req.timeout, report),
        None => Drove {
            judgement: did_not_start(ready.chain, req.input),
            sim: Some(SimError::Start("no machine".into())),
            ms: 0,
        },
    };
    started.process.end(report);
    judged(out, report, drove.judgement, drove.sim, drove.ms)
}

/// Writes the verdicts of the boot and sets the failure by the table of
/// "What ends a boot".
fn judged(
    mut out: Boot,
    report: &mut dyn Report,
    judgement: Judgement,
    sim: Option<SimError>,
    ms: u64,
) -> Boot {
    out.ms = ms;
    for v in judgement.verdicts {
        out.give(report, v);
    }
    out.failure = match judgement.case {
        Case::Failed => Some(failed(&out)),
        Case::Machine => Some(match &sim {
            Some(e) => Failure::of(e),
            None => Failure::new("sim: died", "QEMU failed"),
        }),
        Case::TimeLimit => Some(Failure::new(
            "run: timeout",
            "the boot did not end within the time limit",
        )),
        Case::Held => None,
    };
    out
}

/// `boot: failed`, whose detail counts the checks that failed and those
/// not run.
fn failed(out: &Boot) -> Failure {
    let n = out.count(State::Failed);
    Failure::new(
        "boot: failed",
        format!(
            "{n} {} failed, {} not run",
            if n == 1 { "check" } else { "checks" },
            out.count(State::NotRun)
        ),
    )
}

/// The verdicts of a boot that QEMU never started: every check of the
/// boot `not run`, and the case of a machine failure.
fn did_not_start(chain: Chain, input: bool) -> Judgement {
    let mut j = bootcheck::not_started(Some(chain), input);
    for v in &mut j.verdicts {
        "QEMU did not start".clone_into(&mut v.detail);
    }
    j.case = Case::Machine;
    j
}

/// Steps 2 to 5. Hands the verdicts of the card to `report` and records
/// them in `out`, with the chain and the board. `Ok(None)` when a check
/// of the card failed: the verdicts of the boot are then written too,
/// every one `not run`, and the failure is `boot: failed`. `Err` for a
/// refused input: no verdict of the boot is written then.
///
/// # Errors
///
/// `io: read` for a file the host does not let the tool read,
/// `package: manifest` and `package: format` for `FILE`, `run: board`,
/// `sdk: no tool`, `tool: program`, and `package: manifest` for the stub.
pub fn prepare(
    req: &Request<'_>,
    report: &mut dyn Report,
    out: &mut Boot,
) -> Result<Option<Ready>, Failure> {
    // 2. FILE, and a --board it does not list.
    let file = read_boot(req.boot)?;
    if let Some(b) = req.board {
        listed(&file, b)?;
    }
    // 3. CARD and its checks.
    let bytes = untrusted::read(req.card, CARD_LIMIT).map_err(|e| io_read(req.card, &e))?;
    let first = card::first_stage(&bytes);
    out.chain = first.chain;
    for v in &first.verdicts {
        out.give(report, v.clone());
    }
    let (Some(chain), Some((path, image)), true) = (first.chain, first.image.clone(), first.held())
    else {
        for v in bootcheck::not_started(first.chain, req.input).verdicts {
            out.give(report, v);
        }
        out.failure = Some(failed(out));
        return Ok(None);
    };
    // 4. The board.
    let name = req.board.unwrap_or(match chain {
        Chain::Terminal => "raspi2b",
        Chain::Pipboy => "raspi0",
    });
    let board = listed(&file, name)?;
    board.name().clone_into(&mut out.board);
    // 5. The qemu tool, the program and the stub.
    let tool = qemu_tool(req.cache, req.host)?;
    let entry = file
        .boards
        .get(&board)
        .ok_or_else(|| Failure::new("internal", "a listed board has no entry"))?;
    let exe = if cfg!(windows) { ".exe" } else { "" };
    let program = tool.join("bin").join(format!("{}{exe}", entry.qemu.name()));
    if !program.is_file() {
        return Err(Failure::new(
            "tool: program",
            format!("{} is not in the qemu tool", program.display()),
        ));
    }
    let stub = stub_of(req.boot)?;
    let name = path.trim_start_matches('/').to_owned();
    Ok(Some(Ready {
        file,
        chain,
        board,
        card: bytes,
        image: (name, image),
        program,
        stub,
    }))
}

/// Reads `FILE` by step 1 of "Starting QEMU".
fn read_boot(path: &Path) -> Result<BootFile, Failure> {
    let bytes = untrusted::read(path, BOOT_LIMIT).map_err(|e| match e {
        ReadError::TooLarge => Failure::new(
            "package: manifest",
            format!("{}: larger than {BOOT_LIMIT} bytes", path.display()),
        ),
        e => io_read(path, &e),
    })?;
    let text = std::str::from_utf8(&bytes).map_err(|_| {
        Failure::new(
            "package: manifest",
            format!("{}: not UTF-8 text", path.display()),
        )
    })?;
    boot::parse(text).map_err(|e| {
        let f = Failure::of(&e);
        Failure::new(f.code, format!("{}: {}", path.display(), f.detail))
    })
}

/// The board of `name`, when `file` lists it. Else `run: board`, and the
/// detail lists the boards.
fn listed(file: &BootFile, name: &str) -> Result<Machine, Failure> {
    match Machine::from_name(name).filter(|m| file.boards.contains_key(m)) {
        Some(m) => Ok(m),
        None => {
            let boards: Vec<&str> = file.boards.keys().map(|m| m.name()).collect();
            Err(Failure::new(
                "run: board",
                format!(
                    "the boot file lists no board {name}; it lists {}",
                    boards.join(", ")
                ),
            ))
        }
    }
}

/// `io: read`, with the path and the reason.
fn io_read(path: &Path, e: &ReadError) -> Failure {
    let why = match e {
        ReadError::Link => "a link, which the command does not follow".to_owned(),
        ReadError::NotFile => "not a regular file".to_owned(),
        ReadError::TooLarge => "too large".to_owned(),
        ReadError::Io(e) => e.kind().to_string(),
    };
    Failure::new("io: read", format!("{}: {why}", path.display()))
}

/// The one `qemu` tool the cache holds for `host`: a folder
/// `<cache>/tools/qemu/<version>/<host>/` with a valid record. None, or
/// more than one, is `sdk: no tool`, and the detail names the versions.
pub fn qemu_tool(cache: &Path, host: Option<&str>) -> Result<PathBuf, Failure> {
    let Some(host) = host else {
        return Err(Failure::new(
            "sdk: no tool",
            "the index has no host name for this system, so no qemu tool fits it",
        ));
    };
    let root = cache.join("tools").join("qemu");
    let mut found: Vec<(String, PathBuf)> = Vec::new();
    let entries = match fs::read_dir(&root) {
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => {
            return Err(Failure::new(
                "io: read",
                format!("{}: {}", root.display(), e.kind()),
            ));
        }
        Ok(it) => Some(it),
    };
    for entry in entries.into_iter().flatten() {
        let entry = entry
            .map_err(|e| Failure::new("io: read", format!("{}: {}", root.display(), e.kind())))?;
        let Ok(version) = entry.file_name().into_string() else {
            continue;
        };
        if !crate::resolve::is_tool_version(&version) {
            continue;
        }
        let Some(dir) = install::tool_dir(cache, "qemu", &version, host) else {
            continue;
        };
        match install::cached(&dir) {
            Ok(Cached::Holds(_)) => found.push((version, dir)),
            Ok(_) => {}
            Err(e) => return Err(Failure::of(&e)),
        }
    }
    found.sort();
    match found.as_slice() {
        [(_, dir)] => Ok(dir.clone()),
        [] => Err(Failure::new(
            "sdk: no tool",
            format!("the cache holds no qemu tool for {host}"),
        )),
        many => {
            let versions: Vec<&str> = many.iter().map(|(v, _)| v.as_str()).collect();
            Err(Failure::new(
                "sdk: no tool",
                format!(
                    "the cache holds more than one qemu tool for {host}: {}",
                    versions.join(", ")
                ),
            ))
        }
    }
}

/// `boot/fwstub.bin` in the folder of `FILE`: a regular file, reached
/// through no link below that folder. Else `package: manifest`.
fn stub_of(boot: &Path) -> Result<PathBuf, Failure> {
    let dir = match boot.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let folder = dir.join("boot");
    let stub = folder.join("fwstub.bin");
    let bad = || {
        Failure::new(
            "package: manifest",
            format!("{} is missing or is no regular file", stub.display()),
        )
    };
    match fs::symlink_metadata(&folder) {
        Ok(m) if m.is_dir() => {}
        _ => return Err(bad()),
    }
    match fs::symlink_metadata(&stub) {
        Ok(m) if m.is_file() => {}
        _ => return Err(bad()),
    }
    std::path::absolute(&stub).map_err(|_| bad())
}

/// What [`drive`] found.
#[derive(Debug)]
pub struct Drove {
    /// Every verdict of the boot and the case of its end.
    pub judgement: Judgement,
    /// The failure of QEMU, when the machine ended the boot.
    pub sim: Option<SimError>,
    /// Milliseconds from the sending of `cont` to the end of the boot.
    pub ms: u64,
}

/// Drives a machine that answered `cont` until the boot ends. Every PL011
/// line goes to `report` and then to `judge`. The bytes the judge asks
/// for go to the PL011 at once, before the next line. The boot ends when
/// the judge says so, when `limit` passes, counted from `cont`, or when
/// the machine fails. Then it sends `quit` and hands the lines that are
/// still held to `report`, never to the judge. It stops no process.
pub fn drive(
    mut machine: sim::Machine,
    mut judge: Judge,
    limit: Duration,
    report: &mut dyn Report,
) -> Drove {
    // The limit counts from the sending of `cont`. The stamps do too, not
    // from this call: a slow step line before it would hide that time.
    let since = machine.since();
    let ms = |at: Instant| u64::try_from(at.duration_since(since).as_millis()).unwrap_or(u64::MAX);
    let mut serial = |line: &[u8]| report.serial(ms(Instant::now()), line);
    let driven = machine.drive(limit, &mut serial, &mut |line| {
        let step = judge.line(line);
        Reply {
            send: step.send,
            end: step.ended,
        }
    });
    // The boot ends where the drive stopped, before the held lines went to
    // a slow report.
    let end = ms(machine.stopped());
    machine.quit(&mut serial);
    let (cut, sim) = match driven {
        Ok(Driven::Ended) => (None, None),
        Ok(Driven::Timeout) => (Some(Cut::TimeLimit), None),
        Err(e) => (Some(Cut::Machine), Some(e)),
    };
    Drove {
        judgement: judge.finish(cut),
        sim,
        ms: end,
    }
}

/// Ends a boot whose machine failed after the answer to `cont`: a
/// machine cut, timed from the sending of `cont`. It sends `quit` and hands the
/// lines still held to `report`.
fn cut(machine: sim::Machine, judge: Judge, e: SimError, report: &mut dyn Report) -> Drove {
    let since = machine.since();
    let ms = |at: Instant| u64::try_from(at.duration_since(since).as_millis()).unwrap_or(u64::MAX);
    let end = ms(Instant::now());
    machine.quit(&mut |line| report.serial(ms(Instant::now()), line));
    Drove {
        judgement: judge.finish(Some(Cut::Machine)),
        sim: Some(e),
        ms: end,
    }
}

/// A started QEMU and its run's folder. [`Process::end`] stops the one
/// and removes the other.
struct Process {
    guarded: Option<crate::guard::Guarded>,
    output: Option<JoinHandle<Vec<String>>>,
    folder: Option<PathBuf>,
}

impl Process {
    /// Stops QEMU, hands what it printed to `report`, and removes the
    /// run's folder.
    fn end(&mut self, report: &mut dyn Report) {
        if let Some(mut g) = self.guarded.take() {
            let _ = g.stop(GRACE);
        }
        if let Some(t) = self.output.take()
            && let Ok(lines) = t.join()
        {
            for l in lines {
                report.diagnostic(&l);
            }
        }
        if let Some(f) = self.folder.take() {
            let _ = fs::remove_dir_all(f);
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if let Some(mut g) = self.guarded.take() {
            let _ = g.stop(Duration::ZERO);
        }
        if let Some(f) = self.folder.take() {
            let _ = fs::remove_dir_all(f);
        }
    }
}

/// A QEMU that answered `cont`.
struct Started {
    machine: Option<sim::Machine>,
    process: Process,
}

/// Why the start stopped.
enum Start {
    /// Before QEMU: `io: write` or `internal`. Nothing runs.
    Refused(Failure),
    /// QEMU did not start or did not answer. The process, if any, is
    /// still to stop.
    Machine(SimError, Box<Process>),
    /// QMP answered `cont`, then the machine failed. The boot started.
    Cut(SimError, Box<sim::Machine>, Box<Process>),
}

/// Step 6 up to `cont`: the run's folder in a `card` step, then QEMU in
/// a `boot` step.
fn start(req: &Request<'_>, ready: &Ready, report: &mut dyn Report) -> Result<Started, Start> {
    let mut process = Process {
        guarded: None,
        output: None,
        folder: None,
    };
    report.step("card", "", "start");
    let folder = run_folder(req.temp).map_err(Start::Refused)?;
    process.folder = Some(folder.clone());
    let sd = folder.join("sd.img");
    let image = folder.join(&ready.image.0);
    for (path, bytes) in [(&sd, &ready.card), (&image, &ready.image.1)] {
        write_new(path, bytes).map_err(Start::Refused)?;
    }
    report.step("card", "", "done");
    let board = ready.board.name();
    report.step("boot", board, "start");
    let ports = free_ports().map_err(|e| Start::Machine(e, take(&mut process)))?;
    let command = boot::command(
        &ready.file,
        &BootRequest {
            board,
            mode: Mode::Default,
            stub: &ready.stub,
            image: &image,
            card: Some(&sd),
            ports,
        },
    )
    .map_err(|e| Start::Refused(Failure::of(&e)))?;
    let mut c = crate::child_env::command(&ready.program);
    c.args(&command.args);
    let mut guarded =
        crate::guard::spawn_closed(&c, Stdio::piped(), Stdio::piped()).map_err(|e| {
            Start::Machine(
                SimError::Start(format!("QEMU did not start: {e}")),
                take(&mut process),
            )
        })?;
    let stderr = guarded.take_stderr();
    let stdout = guarded.take_stdout();
    // The lines go out after the boot ends, as one list.
    process.output = Some(std::thread::spawn(move || {
        let empty = || Box::new(std::io::empty()) as Box<dyn Read + Send>;
        collect_output(
            stderr.map_or_else(empty, |s| Box::new(s) as Box<dyn Read + Send>),
            stdout.map_or_else(empty, |s| Box::new(s) as Box<dyn Read + Send>),
        )
    }));
    process.guarded = Some(guarded);
    let mut machine = sim::Machine::connect(&ports, Timing::default())
        .map_err(|e| Start::Machine(e, take(&mut process)))?;
    if let Err(e) = machine.cont() {
        if !machine.running() {
            return Err(Start::Machine(e, take(&mut process)));
        }
        report.step("boot", board, "done");
        return Err(Start::Cut(e, Box::new(machine), take(&mut process)));
    }
    report.step("boot", board, "done");
    Ok(Started {
        machine: Some(machine),
        process,
    })
}

/// The most bytes kept of QEMU's standard error and standard output
/// together. A line end counts as one byte. The rest is read and dropped,
/// so QEMU never blocks on a full pipe.
const OUTPUT_CAP: usize = 1 << 20;

/// The most bytes kept of one line that QEMU printed. The rest of the line
/// is read and dropped.
const OUTPUT_LINE: usize = 4 << 10;

/// Reads QEMU's standard error and standard output to their ends, each on
/// its own thread, and returns their lines: the lines of standard error
/// first, then the lines of standard output, each stream in its own order.
/// Both streams share [`OUTPUT_CAP`] bytes, and a line keeps at most
/// [`OUTPUT_LINE`]. When either stream drops bytes, one last line says
/// that the output was cut.
fn collect_output(stderr: impl Read + Send, stdout: impl Read + Send) -> Vec<String> {
    let kept = AtomicUsize::new(0);
    let ((mut lines, err_cut), (out, out_cut)) = std::thread::scope(|s| {
        let err = s.spawn(|| collect_stream(stderr, &kept));
        let out = collect_stream(stdout, &kept);
        (err.join().unwrap_or_default(), out)
    });
    lines.extend(out);
    if err_cut || out_cut {
        lines.push(format!(
            "QEMU's output was cut: at most {OUTPUT_CAP} bytes are kept, \
             and {OUTPUT_LINE} bytes in a line"
        ));
    }
    lines
}

/// Takes one byte of the shared cap, or says that none is left.
fn claim(kept: &AtomicUsize) -> bool {
    kept.try_update(Ordering::Relaxed, Ordering::Relaxed, |k| {
        (k < OUTPUT_CAP).then_some(k + 1)
    })
    .is_ok()
}

/// Reads one stream to its end and returns its lines and whether it
/// dropped bytes. `kept` counts the bytes kept of both streams.
fn collect_stream(mut s: impl Read, kept: &AtomicUsize) -> (Vec<String>, bool) {
    let mut lines = Vec::new();
    let mut line = Vec::new();
    let mut cut = false;
    let mut chunk = [0u8; 8 << 10];
    let finish = |line: &mut Vec<u8>, lines: &mut Vec<String>| {
        let l = line.strip_suffix(b"\r").unwrap_or(line);
        lines.push(crate::serial::text(l));
        line.clear();
    };
    loop {
        let n = match s.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        for &b in &chunk[..n] {
            if b == b'\n' {
                // A line end costs one byte of the cap, so blank lines
                // cannot grow the list without a bound.
                if claim(kept) {
                    finish(&mut line, &mut lines);
                } else {
                    if !line.is_empty() {
                        finish(&mut line, &mut lines);
                    }
                    cut = true;
                }
            } else if line.len() < OUTPUT_LINE && claim(kept) {
                line.push(b);
            } else {
                cut = true;
            }
        }
    }
    if !line.is_empty() {
        finish(&mut line, &mut lines);
    }
    (lines, cut)
}

/// Moves the parts out of `p`, so the caller stops them.
fn take(p: &mut Process) -> Box<Process> {
    Box::new(Process {
        guarded: p.guarded.take(),
        output: p.output.take(),
        folder: p.folder.take(),
    })
}

/// Three ports on `127.0.0.1` that the system picked and freed: QMP, the
/// PL011 and the mini UART. QEMU listens on them.
fn free_ports() -> Result<Ports, SimError> {
    let bind = || {
        TcpListener::bind((boot::HOST, 0))
            .map_err(|e| SimError::Start(format!("no free port on {}: {e}", boot::HOST)))
    };
    // All three are held at once, so they differ.
    let held = [bind()?, bind()?, bind()?];
    let mut ports = [0u16; 3];
    for (p, l) in ports.iter_mut().zip(&held) {
        *p = l
            .local_addr()
            .map_err(|e| SimError::Start(format!("no free port: {e}")))?
            .port();
    }
    drop(held);
    Ok(Ports {
        qmp: ports[0],
        qtest: None,
        pl011: ports[1],
        mini_uart: Some(ports[2]),
    })
}

/// Makes a new, empty folder for the run in `temp`, and never takes one
/// that was there. Its path is absolute and valid Unicode text, or the
/// step fails with `io: write`.
fn run_folder(temp: &Path) -> Result<PathBuf, Failure> {
    let temp = std::path::absolute(temp)
        .map_err(|e| Failure::new("io: write", format!("{}: {}", temp.display(), e.kind())))?;
    if temp.to_str().is_none() {
        return Err(Failure::new(
            "io: write",
            format!(
                "{}: the temporary folder's path is not valid Unicode text",
                temp.display()
            ),
        ));
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    for n in 0..100u32 {
        let dir = temp.join(format!(
            "robco-card-boot-{}-{nanos}-{n}",
            std::process::id()
        ));
        match fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => {
                return Err(Failure::new(
                    "io: write",
                    format!("{}: {}", dir.display(), e.kind()),
                ));
            }
        }
    }
    Err(Failure::new(
        "io: write",
        format!("{}: no new folder for the run", temp.display()),
    ))
}

/// Writes `bytes` to a new file at `path`.
fn write_new(path: &Path, bytes: &[u8]) -> Result<(), Failure> {
    use std::io::Write;
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .and_then(|mut f| f.write_all(bytes))
        .map_err(|e| Failure::new("io: write", format!("{}: {}", path.display(), e.kind())))
}

#[cfg(test)]
mod tests;
