// SPDX-License-Identifier: GPL-3.0-or-later

//! The drive runs against the stand-in for QEMU of the tests of `sim`.
//! The steps before QEMU run on cards and caches the tests build. No test
//! starts a process.

use super::*;
use crate::bootcheck::Login;
use crate::sim::tests::{LIMIT, Serve, Stand, Step, pl011, qmp_running, started};
use std::sync::atomic::{AtomicUsize, Ordering};
use studio_sys::{Entry, PackOpts, SealOpts, build_card, rimg_pack};

const TERMINAL: &[u8] = include_bytes!("../../tests/fixtures/boot/terminal-raspi2b.log");
const PIPBOY: &[u8] = include_bytes!("../../tests/fixtures/boot/pipboy-raspi0.log");
const BOOT_JSON: &str = include_str!("../../tests/fixtures/boot.json");

/// What a report saw, line by line.
#[derive(Default)]
struct Seen {
    lines: Vec<String>,
    serial: Vec<Vec<u8>>,
}

impl Report for Seen {
    fn step(&mut self, step: &str, item: &str, state: &str) {
        self.lines.push(format!("step {step} {item} {state}"));
    }
    fn serial(&mut self, _: u64, line: &[u8]) {
        self.serial.push(line.to_vec());
    }
    fn verdict(&mut self, v: &Verdict) {
        self.lines
            .push(format!("verdict {} {} {}", v.check, v.subject, v.state));
    }
    fn diagnostic(&mut self, line: &str) {
        self.lines.push(format!("diagnostic {line}"));
    }
}

fn test_login() -> Login {
    Login {
        name: "NOBODY7".into(),
        password: "pw!x".into(),
    }
}

/// Drives a stand-in whose PL011 plays `steps` after `cont`.
fn drive_stand(
    steps: Vec<Step>,
    chain: Chain,
    input: Option<&Login>,
    limit: Duration,
) -> (Drove, Seen, crate::sim::tests::Seen) {
    let stand = Stand::new(
        Some(qmp_running()),
        Some(pl011(steps)),
        Some(vec![Step::Drain]),
    );
    let m = started(&stand, Timing::default());
    let judge = Judge::new(chain, input).unwrap();
    let mut seen = Seen::default();
    let drove = drive(m, judge, limit, &mut seen);
    (drove, seen, stand.finish())
}

fn states(j: &Judgement) -> Vec<(String, String, State)> {
    j.verdicts
        .iter()
        .map(|v| (v.check.name().to_owned(), v.subject.clone(), v.state))
        .collect()
}

fn all_held(j: &Judgement) {
    assert!(
        j.verdicts.iter().all(|v| v.state == State::Held),
        "{:?}",
        states(j)
    );
    assert_eq!(j.case, Case::Held);
}

#[test]
fn the_terminal_log_holds_every_check() {
    let (drove, seen, _) = drive_stand(
        vec![Step::Bytes(TERMINAL.to_vec())],
        Chain::Terminal,
        None,
        LIMIT,
    );
    all_held(&drove.judgement);
    assert!(drove.sim.is_none());
    assert_eq!(drove.judgement.verdicts.len(), 6);
    // Every line reached the report, the last of the chain included.
    let lines = crate::serial::Lines::new().push(TERMINAL);
    assert_eq!(seen.serial, lines);
}

#[test]
fn the_pipboy_log_holds_every_check() {
    let (drove, seen, _) = drive_stand(
        vec![Step::Bytes(PIPBOY.to_vec())],
        Chain::Pipboy,
        None,
        LIMIT,
    );
    all_held(&drove.judgement);
    assert_eq!(drove.judgement.verdicts.len(), 4);
    assert_eq!(seen.serial.last().unwrap(), b"deitrix: ready");
}

#[test]
fn a_log_cut_short_ends_by_the_time_limit() {
    let cut = TERMINAL.len() / 2;
    let (drove, seen, _) = drive_stand(
        vec![Step::Bytes(TERMINAL[..cut].to_vec())],
        Chain::Terminal,
        None,
        Duration::from_millis(500),
    );
    assert_eq!(drove.judgement.case, Case::TimeLimit);
    assert!(drove.sim.is_none());
    assert!(!seen.serial.is_empty());
}

#[test]
fn a_closed_port_ends_as_a_machine_failure() {
    let steps = vec![
        Step::WaitMark("cont returned"),
        Step::Bytes(PIPBOY[..PIPBOY.len() / 2].to_vec()),
        Step::Close,
    ];
    let stand = Stand::new(Some(qmp_running()), Some(steps), Some(vec![Step::Drain]));
    let m = started(&stand, Timing::default());
    let judge = Judge::new(Chain::Pipboy, None).unwrap();
    let mut seen = Seen::default();
    let drove = drive(m, judge, LIMIT, &mut seen);
    assert_eq!(drove.judgement.case, Case::Machine);
    assert!(
        matches!(drove.sim, Some(SimError::Died(_))),
        "{:?}",
        drove.sim
    );
}

#[test]
fn the_pipos_exchange_answers_after_the_ready_line() {
    // The stand-in reads `2` only after it printed `deitrix: ready`, and
    // answers with the line of the INV tab.
    let steps = vec![
        Step::Bytes(PIPBOY.to_vec()),
        Step::Expect(b"2".to_vec()),
        Step::Bytes(b"deitrix: tab=INV\n".to_vec()),
    ];
    let (drove, seen, stand) = drive_stand(steps, Chain::Pipboy, Some(&test_login()), LIMIT);
    all_held(&drove.judgement);
    assert_eq!(stand.pl011, b"2");
    assert!(!stand.marks.contains(&"expect failed"));
    let last = states(&drove.judgement).pop().unwrap();
    assert_eq!(last, ("input".into(), "pipos".into(), State::Held));
    assert_eq!(seen.serial.last().unwrap(), b"deitrix: tab=INV");
}

#[test]
fn the_terminal_exchanges_answer_in_order() {
    // The real log closes the key window with no key, so the BIOS
    // exchange is `not run`. The UOS login is refused as the spec says.
    let login = test_login();
    let steps = vec![
        Step::Bytes(TERMINAL.to_vec()),
        Step::Expect(b"k".to_vec()),
        Step::Expect(b"NOBODY7\r".to_vec()),
        Step::Bytes(b"@RC stage=uos ev=login state=pass rc=0\n".to_vec()),
        Step::Expect(b"pw!x\r".to_vec()),
        Step::Bytes(b"@RC stage=uos ev=login user=NOBODY7 result=bad left=2\n".to_vec()),
    ];
    let (drove, _, stand) = drive_stand(steps, Chain::Terminal, Some(&login), LIMIT);
    assert!(!stand.marks.contains(&"expect failed"));
    assert_eq!(stand.pl011, b"kNOBODY7\rpw!x\r");
    let got = states(&drove.judgement);
    assert_eq!(
        got[got.len() - 2..],
        [
            ("input".into(), "bios".into(), State::NotRun),
            ("input".into(), "uos".into(), State::Held),
        ]
    );
    assert_eq!(drove.judgement.case, Case::Held);
}

/// A report whose step output is slow, as a full pipe makes it.
#[derive(Default)]
struct Slow {
    times: Vec<u64>,
}

const SLOW: Duration = Duration::from_millis(300);

impl Report for Slow {
    fn step(&mut self, _: &str, _: &str, _: &str) {
        std::thread::sleep(SLOW);
    }
    fn serial(&mut self, t_ms: u64, _: &[u8]) {
        self.times.push(t_ms);
    }
    fn verdict(&mut self, _: &Verdict) {}
    fn diagnostic(&mut self, _: &str) {}
}

/// How long the stand-in QMP waits before it answers `cont`.
const LATE_ANSWER: Duration = Duration::from_millis(600);

#[test]
fn the_times_count_from_the_sending_of_cont() {
    // QMP answers `cont` late, and the PL011 writes only after that answer.
    let qmp = vec![
        Step::Greet,
        Step::Answer,
        Step::Take,
        Step::Pause(LATE_ANSWER),
        Step::Send("{\"return\": {}, \"id\": {id}}\r\n".into()),
        Step::Mark("answered"),
        Step::Serve(Serve::default()),
    ];
    let stand = Stand::new(
        Some(qmp),
        Some(vec![
            Step::WaitMark("answered"),
            Step::Bytes(PIPBOY.to_vec()),
            Step::Drain,
        ]),
        Some(vec![Step::Drain]),
    );
    let m = started(&stand, Timing::default());
    let mut slow = Slow::default();
    // `start` writes `boot done` after `cont` returns.
    slow.step("boot", "raspi0", "done");
    let judge = Judge::new(Chain::Pipboy, None).unwrap();
    let drove = drive(m, judge, LIMIT, &mut slow);
    all_held(&drove.judgement);
    let floor = u64::try_from((LATE_ANSWER + SLOW).as_millis()).unwrap();
    assert!(!slow.times.is_empty());
    assert!(slow.times.iter().all(|&t| t >= floor), "{:?}", slow.times);
    assert!(drove.ms >= floor, "{}", drove.ms);
}

/// A report whose serial output is slow, as a full pipe makes it.
struct SlowSerial;

const SLOW_LINE: Duration = Duration::from_millis(200);

impl Report for SlowSerial {
    fn step(&mut self, _: &str, _: &str, _: &str) {}
    fn serial(&mut self, _: u64, _: &[u8]) {
        std::thread::sleep(SLOW_LINE);
    }
    fn verdict(&mut self, _: &Verdict) {}
    fn diagnostic(&mut self, _: &str) {}
}

#[test]
fn the_boot_time_stops_before_the_held_lines_go_out() {
    // Twenty lines come at once and none ends the boot. The slow report
    // takes four seconds for all of them, far past the limit.
    let stand = Stand::new(
        Some(qmp_running()),
        Some(pl011(vec![Step::Bytes(b"noise\n".repeat(20))])),
        Some(vec![Step::Drain]),
    );
    let m = started(&stand, Timing::default());
    let limit = Duration::from_millis(500);
    let judge = Judge::new(Chain::Pipboy, None).unwrap();
    let drove = drive(m, judge, limit, &mut SlowSerial);
    assert_eq!(
        drove.judgement.case,
        Case::TimeLimit,
        "{:?}",
        drove.judgement.case
    );
    // The boot stops at the limit, give or take one slow line and a slow
    // host, far below the time the held lines take.
    let most =
        u64::try_from((limit + SLOW_LINE + Duration::from_millis(1500)).as_millis()).unwrap();
    assert!(drove.ms < most, "{}", drove.ms);
}

/// A reader that gives `left` bytes of `fill`, a newline every `every`
/// bytes when set, then the end.
struct Endless {
    left: usize,
    every: Option<usize>,
    at: usize,
}

impl std::io::Read for Endless {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = buf.len().min(self.left);
        for b in &mut buf[..n] {
            self.at += 1;
            *b = match self.every {
                Some(e) if self.at.is_multiple_of(e) => b'\n',
                _ => b'x',
            };
        }
        self.left -= n;
        Ok(n)
    }
}

#[test]
fn output_keeps_short_output_whole() {
    let got = collect_output(&b"one\r\ntwo\nlast"[..], std::io::empty());
    assert_eq!(got, ["one", "two", "last"]);
}

#[test]
fn output_past_the_cap_is_cut_and_read_to_the_end() {
    let total = OUTPUT_CAP * 4;
    let mut r = Endless {
        left: total,
        every: Some(80),
        at: 0,
    };
    let got = collect_output(&mut r, std::io::empty());
    assert_eq!(r.left, 0, "the reader was not drained");
    let kept: usize = got.iter().map(String::len).sum();
    assert!(kept <= OUTPUT_CAP + 256, "kept {kept} bytes");
    assert!(got.last().unwrap().contains("cut"), "{:?}", got.last());
}

#[test]
fn output_one_endless_line_is_cut() {
    let mut r = Endless {
        left: OUTPUT_CAP * 2,
        every: None,
        at: 0,
    };
    let got = collect_output(&mut r, std::io::empty());
    assert_eq!(r.left, 0, "the reader was not drained");
    assert!(got.iter().all(|l| l.len() <= OUTPUT_LINE.max(256)));
    assert_eq!(got[0].len(), OUTPUT_LINE);
    assert!(got.last().unwrap().contains("cut"), "{:?}", got.last());
}

#[test]
fn output_blank_lines_count_against_the_cap() {
    // A line end costs one byte of the cap, so blank lines without end
    // cannot grow the list without a bound.
    let blank = vec![b'\n'; OUTPUT_CAP * 3];
    let got = collect_output(&blank[..], std::io::empty());
    assert!(got.len() <= OUTPUT_CAP + 1, "{} lines", got.len());
    assert!(got.last().unwrap().contains("cut"), "{:?}", got.last());
}

#[test]
fn output_reports_standard_output_after_standard_error() {
    let got = collect_output(&b"err one\nerr two"[..], &b"out one\nout two\n"[..]);
    assert_eq!(got, ["err one", "err two", "out one", "out two"]);
}

#[test]
fn output_both_streams_share_the_cap() {
    let mut err = Endless {
        left: OUTPUT_CAP * 2,
        every: Some(80),
        at: 0,
    };
    let mut out = Endless {
        left: OUTPUT_CAP * 2,
        every: Some(80),
        at: 0,
    };
    let got = collect_output(&mut err, &mut out);
    assert_eq!(err.left + out.left, 0, "a reader was not drained");
    // Each kept line costs its bytes and one line end.
    let kept: usize = got.iter().map(|l| l.len() + 1).sum();
    assert!(kept <= OUTPUT_CAP + 512, "kept {kept} bytes");
    let notes = got.iter().filter(|l| l.contains("was cut")).count();
    assert_eq!(notes, 1, "{notes} cut notes");
    assert!(got.last().unwrap().contains("was cut"), "{:?}", got.last());
}

// The steps before QEMU.

/// A folder of the test's own, removed on drop.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Scratch {
    fn new(tag: &str) -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!(
            "studio-cardboot-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        Self(d)
    }

    fn put(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let p = self.0.join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, bytes).unwrap();
        p
    }
}

fn boot_image(subtype: i64) -> Vec<u8> {
    rimg_pack(
        &[0u8; 64],
        &PackOpts {
            seal: SealOpts {
                image_version: Some(0x100),
                ..SealOpts::default()
            },
            magic: "BOOT",
            subtype,
            load_addr: 0x8000,
            ..PackOpts::default()
        },
    )
    .unwrap()
}

/// A Pip-Boy card with its first-stage image alone.
fn pipboy_card() -> Vec<u8> {
    let image = boot_image(6);
    build_card(
        64,
        &[Entry {
            path: "PIPOS.IMG",
            data: Some(&image),
        }],
    )
    .unwrap()
}

/// The file name of the QEMU program of the fixture's boards.
fn arm() -> String {
    format!("qemu-system-arm{}", if cfg!(windows) { ".exe" } else { "" })
}

/// A cache with one `qemu` tool per version, each holding the program.
fn cache_with(d: &Scratch, versions: &[&str]) -> PathBuf {
    let cache = d.0.join("cache");
    for v in versions {
        let tool = cache.join("tools").join("qemu").join(v).join("macos-arm64");
        fs::create_dir_all(tool.join("bin")).unwrap();
        fs::write(tool.join("bin").join(arm()), b"").unwrap();
        fs::write(tool.join(".robco-archive"), format!("{}\n", "a".repeat(64))).unwrap();
    }
    fs::create_dir_all(&cache).unwrap();
    cache
}

/// A scratch with `boot.json`, its stub, a Pip-Boy card and a cache with
/// one `qemu` tool.
fn layout(tag: &str) -> (Scratch, PathBuf, PathBuf, PathBuf) {
    let d = Scratch::new(tag);
    let boot = d.put("sdk/boot.json", BOOT_JSON.as_bytes());
    d.put("sdk/boot/fwstub.bin", b"stub");
    let card = d.put("card.img", &pipboy_card());
    let cache = cache_with(&d, &["10.1.0-1"]);
    (d, boot, card, cache)
}

fn request<'a>(card: &'a Path, boot: &'a Path, cache: &'a Path, temp: &'a Path) -> Request<'a> {
    Request {
        card,
        boot,
        board: None,
        timeout: TIMEOUT,
        input: false,
        cache,
        host: Some("macos-arm64"),
        temp,
    }
}

fn empty() -> Boot {
    Boot {
        chain: None,
        board: String::new(),
        verdicts: Vec::new(),
        ms: 0,
        failure: None,
    }
}

/// Runs steps 2 to 5 and returns the code of the failure, or `ok`.
fn prepared(req: &Request<'_>) -> (&'static str, Boot, Seen) {
    let mut seen = Seen::default();
    let mut out = empty();
    let code = match prepare(req, &mut seen, &mut out) {
        Ok(Some(_)) => "ok",
        Ok(None) => out.failure.as_ref().unwrap().code,
        Err(f) => f.code,
    };
    (code, out, seen)
}

#[test]
fn a_good_layout_is_ready() {
    let (d, boot, card, cache) = layout("ready");
    let req = request(&card, &boot, &cache, &d.0);
    let mut seen = Seen::default();
    let mut out = empty();
    let ready = prepare(&req, &mut seen, &mut out).unwrap().unwrap();
    assert_eq!(ready.board, Machine::Raspi0);
    assert_eq!(ready.image.0, "PIPOS.IMG");
    assert_eq!(ready.image.1, boot_image(6));
    assert!(ready.stub.is_absolute());
    assert!(ready.program.ends_with(Path::new("bin").join(arm())));
    assert_eq!(
        seen.lines,
        [
            "verdict layout  held",
            "verdict chain  held",
            "verdict image /PIPOS.IMG held"
        ]
    );
    assert_eq!(out.board, "raspi0");
}

#[test]
fn a_file_that_does_not_exist_is_io_read() {
    let (d, _, card, cache) = layout("nofile");
    let boot = d.0.join("missing.json");
    let (code, out, seen) = prepared(&request(&card, &boot, &cache, &d.0));
    assert_eq!(code, "io: read");
    assert!(seen.lines.is_empty() && out.verdicts.is_empty());
}

#[test]
fn a_board_the_file_does_not_list_fails_before_the_card() {
    let (d, boot, _, cache) = layout("board");
    let card = d.0.join("not-read.img");
    let mut req = request(&card, &boot, &cache, &d.0);
    req.board = Some("raspi9");
    let (code, _, seen) = prepared(&req);
    assert_eq!(code, "run: board");
    assert!(seen.lines.is_empty());
}

#[test]
fn a_board_left_out_of_the_file_is_run_board_after_the_card() {
    let (d, _, card, cache) = layout("board-late");
    let mut json: serde_json::Value = serde_json::from_str(BOOT_JSON).unwrap();
    json["boards"].as_object_mut().unwrap().remove("raspi0");
    let boot = d.put("sdk/boot.json", json.to_string().as_bytes());
    let (code, out, _) = prepared(&request(&card, &boot, &cache, &d.0));
    assert_eq!(code, "run: board");
    assert_eq!(out.verdicts.len(), 3);
    assert_eq!(out.board, "");
}

#[test]
fn a_card_that_is_no_card_starts_nothing() {
    let (d, boot, _, cache) = layout("nocard");
    let card = d.put("junk.img", b"no card at all");
    let mut req = request(&card, &boot, &cache, &d.0);
    req.input = true;
    let (code, out, seen) = prepared(&req);
    assert_eq!(code, "boot: failed");
    assert_eq!(
        seen.lines,
        [
            "verdict layout  failed",
            "verdict chain  not run",
            "verdict image  not run",
            "verdict stage  not run",
            "verdict end  not run",
            "verdict marker  not run",
            "verdict clean  not run",
            "verdict input  not run",
        ]
    );
    assert_eq!(out.chain, None);
    assert_eq!(out.board, "");
}

#[test]
fn a_cache_with_no_qemu_tool_is_no_tool() {
    let (d, boot, card, _) = layout("notool");
    let cache = cache_with(&d, &[]);
    let cache = cache.join("empty");
    let (code, _, _) = prepared(&request(&card, &boot, &cache, &d.0));
    assert_eq!(code, "sdk: no tool");
}

#[test]
fn a_cache_with_two_qemu_tools_is_no_tool_and_names_both() {
    let (d, boot, card, _) = layout("twotools");
    let both = cache_with(&d, &["10.2.0-1"]);
    let mut seen = Seen::default();
    let mut out = empty();
    let f = prepare(&request(&card, &boot, &both, &d.0), &mut seen, &mut out).unwrap_err();
    assert_eq!(f.code, "sdk: no tool");
    assert!(f.detail.contains("10.1.0-1, 10.2.0-1"), "{}", f.detail);
}

#[test]
fn a_tool_folder_without_a_record_is_no_tool() {
    let (d, boot, card, cache) = layout("norecord");
    fs::remove_file(
        cache
            .join("tools/qemu/10.1.0-1/macos-arm64")
            .join(".robco-archive"),
    )
    .unwrap();
    let (code, _, _) = prepared(&request(&card, &boot, &cache, &d.0));
    assert_eq!(code, "sdk: no tool");
}

#[test]
fn a_tool_without_the_program_is_tool_program() {
    let (d, boot, card, cache) = layout("noprogram");
    fs::remove_file(
        cache
            .join("tools/qemu/10.1.0-1/macos-arm64/bin")
            .join(arm()),
    )
    .unwrap();
    let (code, _, _) = prepared(&request(&card, &boot, &cache, &d.0));
    assert_eq!(code, "tool: program");
}

#[test]
fn a_missing_stub_is_package_manifest() {
    let (d, boot, card, cache) = layout("nostub");
    fs::remove_file(d.0.join("sdk/boot/fwstub.bin")).unwrap();
    let (code, out, _) = prepared(&request(&card, &boot, &cache, &d.0));
    assert_eq!(code, "package: manifest");
    assert_eq!(out.board, "raspi0");
}

#[test]
fn a_file_that_is_no_boot_json_is_package_manifest() {
    let (d, _, card, cache) = layout("badjson");
    let boot = d.put("sdk/boot.json", b"{ not json");
    let (code, _, _) = prepared(&request(&card, &boot, &cache, &d.0));
    assert_eq!(code, "package: manifest");
}

#[test]
fn the_whole_command_before_qemu_writes_no_folder() {
    let (d, file, card, cache) = layout("whole");
    fs::remove_file(d.0.join("sdk/boot/fwstub.bin")).unwrap();
    let temp = d.0.join("temp");
    fs::create_dir_all(&temp).unwrap();
    let mut seen = Seen::default();
    let b = boot(&request(&card, &file, &cache, &temp), &mut seen);
    assert_eq!(b.failure.unwrap().code, "package: manifest");
    assert_eq!(fs::read_dir(&temp).unwrap().count(), 0);
    assert!(!seen.lines.iter().any(|l| l.starts_with("step")));
}

#[test]
fn a_failure_after_the_cont_answer_is_a_cut_boot() {
    let stand = Stand::new(
        Some(qmp_running()),
        Some(pl011(vec![Step::Drain])),
        Some(vec![Step::Drain]),
    );
    let m = started(&stand, Timing::default());
    assert!(m.running());
    std::thread::sleep(Duration::from_millis(50));
    let judge = Judge::new(Chain::Pipboy, None).unwrap();
    let mut seen = Seen::default();
    let drove = cut(
        m,
        judge,
        SimError::Died("no reader thread".into()),
        &mut seen,
    );
    assert_eq!(drove.judgement.case, Case::Machine);
    assert!(
        matches!(drove.sim, Some(SimError::Died(_))),
        "{:?}",
        drove.sim
    );
    assert!(drove.ms >= 50, "{}", drove.ms);
    assert!(
        drove
            .judgement
            .verdicts
            .iter()
            .all(|v| v.detail != "QEMU did not start"),
        "{:?}",
        states(&drove.judgement)
    );
}
