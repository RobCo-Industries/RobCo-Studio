// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The pinned boot protocol, with its line ends made LF.
fn protocol() -> String {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../external/robco-core/docs/spec/BOOT_PROTOCOL.md"
    );
    std::fs::read_to_string(path).unwrap().replace("\r\n", "\n")
}

/// The cells of one table row, split at each `|` that no `\` escapes.
fn cells(row: &str) -> Vec<String> {
    let inner = row.trim().trim_start_matches('|').trim_end_matches('|');
    let mut out = vec![String::new()];
    let mut escaped = false;
    for c in inner.chars() {
        if c == '|' && !escaped {
            out.push(String::new());
        } else if let Some(last) = out.last_mut() {
            last.push(c);
        }
        escaped = c == '\\';
    }
    out.iter().map(|c| c.trim().to_string()).collect()
}

/// The words in backticks of `text`.
fn ticked(text: &str) -> Vec<String> {
    text.split('`')
        .skip(1)
        .step_by(2)
        .map(str::to_string)
        .collect()
}

#[test]
fn the_boot_checks_are_the_words_of_the_spec() {
    let names: Vec<&str> = Check::BOOT.iter().map(|c| c.name()).collect();
    assert_eq!(names, ["stage", "end", "marker", "clean", "input"]);
}

#[test]
fn the_events_table_is_the_one_of_the_spec() {
    let text = protocol();
    let start = text.find("### Events\n").unwrap();
    let rest = &text[start..];
    let head = rest.find("| Event | Keys | Printed by |").unwrap();
    let rows: Vec<&str> = rest[head..]
        .lines()
        .skip(2)
        .take_while(|l| l.starts_with('|'))
        .collect();
    assert!(rows.len() > 50, "{} rows", rows.len());
    let mut seen = Vec::new();
    for row in rows {
        let c = cells(row);
        let event = ticked(&c[0]).remove(0);
        let by = &c[2];
        let (first, more) = match by.find(". ") {
            Some(at) => (&by[..at], by[at + 2..].trim()),
            None => (by.trim_end_matches('.'), ""),
        };
        let ours = row_of(&event).unwrap_or_else(|| panic!("no row for {event}"));
        assert_eq!(ticked(first), ours.printed_by, "{event}");
        let also = match more {
            "" => Also::None,
            "Any image for `code=unsupported_board`." => Also::UnsupportedBoard,
            "Any other image that links RobCo-Core, under its own name." => Also::AnyImage,
            "Every image for a dump." => Also::Dump,
            other => panic!("{event}: {other}"),
        };
        assert_eq!(also, ours.also, "{event}");
        seen.push(event);
    }
    let ours: Vec<&str> = EVENTS.iter().map(|r| r.event).collect();
    assert_eq!(seen, ours);
}

const TERMINAL: &str = include_str!("../../tests/fixtures/boot/terminal-raspi2b.log");
const PIPBOY: &str = include_str!("../../tests/fixtures/boot/pipboy-raspi0.log");

/// The lines of a log, each without its line end.
fn log(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| l.trim_end_matches('\r').to_string())
        .collect()
}

/// The index of the first line that holds `needle`.
fn at(lines: &[String], needle: &str) -> usize {
    lines
        .iter()
        .position(|l| l.contains(needle))
        .unwrap_or_else(|| panic!("no line holds {needle}"))
}

/// Lines with the line that holds `needle` replaced by `with`.
fn swap(lines: &[String], needle: &str, with: &str) -> Vec<String> {
    let mut out = lines.to_vec();
    out[at(lines, needle)] = with.to_string();
    out
}

/// Lines with `line` put in before the line that holds `needle`.
fn put(lines: &[String], needle: &str, line: &str) -> Vec<String> {
    let mut out = lines.to_vec();
    out.insert(at(lines, needle), line.to_string());
    out
}

/// What a judge did with a log.
struct Fed {
    judge: Judge,
    /// The bytes it asked to send, with the index of the line.
    sent: Vec<(usize, Vec<u8>)>,
    /// The index of the line that ended the boot.
    ended_at: Option<usize>,
}

/// Feeds lines to a judge until it says the boot ended.
fn feed(chain: Chain, input: Option<&Login>, lines: &[String]) -> Fed {
    let mut judge = Judge::new(chain, input).expect("a login of the spec's form");
    let mut sent = Vec::new();
    let mut ended_at = None;
    for (i, l) in lines.iter().enumerate() {
        let step = judge.line(l.as_bytes());
        if !step.send.is_empty() {
            sent.push((i, step.send));
        }
        if step.ended {
            ended_at = Some(i);
            break;
        }
    }
    Fed {
        judge,
        sent,
        ended_at,
    }
}

/// Each verdict as `check subject state`.
fn states(j: &Judgement) -> Vec<String> {
    j.verdicts
        .iter()
        .map(|v| format!("{} {} {}", v.check, v.subject, v.state))
        .collect()
}

fn find<'a>(j: &'a Judgement, check: Check, subject: &str) -> &'a Verdict {
    j.verdicts
        .iter()
        .find(|v| v.check == check && v.subject == subject)
        .unwrap_or_else(|| panic!("no verdict {check} {subject}"))
}

fn judged(chain: Chain, lines: &[String], cut: Option<Cut>) -> Judgement {
    feed(chain, None, lines).judge.finish(cut)
}

#[test]
fn the_real_terminal_log_holds_every_check() {
    let lines = log(TERMINAL);
    let fed = feed(Chain::Terminal, None, &lines);
    assert!(fed.sent.is_empty());
    // The log goes on one line past the last line of the chain.
    assert_eq!(fed.ended_at, Some(at(&lines, "stage=uos ev=ready")));
    assert_eq!(fed.ended_at, Some(lines.len() - 2));
    let j = fed.judge.finish(None);
    assert_eq!(
        states(&j),
        [
            "stage bios held",
            "stage bootagent held",
            "stage uos held",
            "end uos held",
            "marker  held",
            "clean  held",
        ]
    );
    assert_eq!(j.case, Case::Held);
}

#[test]
fn the_real_pipboy_log_holds_every_check() {
    let lines = log(PIPBOY);
    let fed = feed(Chain::Pipboy, None, &lines);
    assert!(fed.sent.is_empty());
    assert_eq!(fed.ended_at, Some(lines.len() - 1));
    let j = fed.judge.finish(None);
    assert_eq!(
        states(&j),
        [
            "stage pipos held",
            "end deitrix held",
            "marker  held",
            "clean  held",
        ]
    );
    assert_eq!(j.case, Case::Held);
}

#[test]
fn a_stage_whose_first_marker_is_not_boot_fails() {
    let lines = log(TERMINAL);
    let mut cut = lines.clone();
    cut.remove(at(&lines, "stage=bootagent ev=boot"));
    let j = judged(Chain::Terminal, &cut, None);
    let v = find(&j, Check::Stage, "bootagent");
    assert_eq!(v.state, State::Failed);
    assert_eq!(v.detail, "the first marker is handoff, not boot");
    assert_eq!(find(&j, Check::Stage, "uos").state, State::Held);
    assert_eq!(j.case, Case::Failed);
}

#[test]
fn a_stage_that_never_printed_fails_once_the_last_line_came() {
    let lines: Vec<String> = log(TERMINAL)
        .into_iter()
        .filter(|l| !l.contains("stage=bootagent"))
        .collect();
    let j = judged(Chain::Terminal, &lines, None);
    let v = find(&j, Check::Stage, "bootagent");
    assert_eq!(v.state, State::Failed);
    assert_eq!(v.detail, "no boot");
    assert_eq!(find(&j, Check::End, "uos").state, State::Held);
}

#[test]
fn a_handoff_that_is_not_trusted_fails() {
    let lines = log(TERMINAL);
    let a = swap(
        &lines,
        "stage=bootagent ev=handoff",
        "@RC stage=bootagent ev=handoff trusted=0",
    );
    let j = judged(Chain::Terminal, &a, None);
    let v = find(&j, Check::Stage, "bootagent");
    assert_eq!(v.state, State::Failed);
    assert_eq!(v.detail, "handoff trusted=0");
    let u = swap(
        &lines,
        "stage=uos ev=handoff",
        "@RC stage=uos ev=handoff trusted=0 prev=0 flags=0",
    );
    let j = judged(Chain::Terminal, &u, None);
    assert_eq!(find(&j, Check::Stage, "uos").state, State::Failed);
    assert_eq!(find(&j, Check::Stage, "bootagent").state, State::Held);
}

#[test]
fn a_missing_handoff_fails() {
    let lines = log(TERMINAL);
    let mut cut = lines.clone();
    cut.remove(at(&lines, "stage=uos ev=handoff"));
    let j = judged(Chain::Terminal, &cut, None);
    let v = find(&j, Check::Stage, "uos");
    assert_eq!(v.state, State::Failed);
    assert_eq!(v.detail, "no handoff trusted=1");
}

#[test]
fn a_line_of_the_stage_before_after_a_boot_fails() {
    let lines = log(TERMINAL);
    let late = put(
        &lines,
        "stage=bootagent ev=handoff",
        "@RC stage=bios ev=idle",
    );
    let j = judged(Chain::Terminal, &late, None);
    let v = find(&j, Check::Stage, "bootagent");
    assert_eq!(v.state, State::Failed);
    assert_eq!(
        v.detail,
        "bios printed after the boot: @RC stage=bios ev=idle"
    );
    assert_eq!(find(&j, Check::Stage, "bios").state, State::Held);
}

#[test]
fn a_ready_with_another_screen_fails_end_at_that_line() {
    let lines = log(TERMINAL);
    for with in [
        "@RC stage=uos ev=ready screen=first card=ok rtc=0 banner=51",
        "@RC stage=uos ev=ready card=ok",
    ] {
        let first = swap(&lines, "stage=uos ev=ready", with);
        let fed = feed(Chain::Terminal, None, &first);
        assert_eq!(fed.ended_at, Some(at(&first, "stage=uos ev=ready")));
        let j = fed.judge.finish(None);
        let v = find(&j, Check::End, "uos");
        assert_eq!(v.state, State::Failed);
        assert_eq!(v.detail, with);
        assert_eq!(find(&j, Check::Stage, "uos").state, State::Held);
        assert_eq!(j.case, Case::Failed);
    }
}

#[test]
fn a_log_cut_before_its_last_line_ends_by_the_cut() {
    let lines = log(TERMINAL);
    let cut = &lines[..at(&lines, "stage=uos ev=boot")];
    for (by, case, why) in [
        (
            Cut::TimeLimit,
            Case::TimeLimit,
            "the time limit passed first",
        ),
        (Cut::Machine, Case::Machine, "QEMU failed first"),
    ] {
        let fed = feed(Chain::Terminal, None, cut);
        assert_eq!(fed.ended_at, None);
        let j = fed.judge.finish(Some(by));
        assert_eq!(
            states(&j),
            [
                "stage bios held",
                "stage bootagent held",
                "stage uos not run",
                "end uos not run",
                "marker  held",
                "clean  held",
            ]
        );
        assert_eq!(find(&j, Check::Stage, "uos").detail, why);
        assert_eq!(find(&j, Check::End, "uos").detail, why);
        assert_eq!(j.case, case);
    }
}

#[test]
fn a_cut_after_a_boot_and_before_the_handoff_fails_the_stage() {
    let lines = log(TERMINAL);
    let cut = &lines[..=at(&lines, "stage=uos ev=boot")];
    let j = judged(Chain::Terminal, cut, Some(Cut::Machine));
    assert_eq!(find(&j, Check::Stage, "uos").state, State::Failed);
    assert_eq!(j.case, Case::Failed);
}

#[test]
fn a_failed_check_wins_over_the_time_limit_and_the_machine() {
    let lines = swap(
        &log(TERMINAL),
        "stage=bootagent ev=handoff",
        "@RC stage=bootagent ev=handoff trusted=0",
    );
    let cut = &lines[..at(&lines, "stage=uos ev=boot")];
    for by in [Cut::TimeLimit, Cut::Machine] {
        let j = judged(Chain::Terminal, cut, Some(by));
        assert_eq!(j.case, Case::Failed);
    }
}

#[test]
fn a_pipboy_log_cut_before_its_last_line() {
    let lines = log(PIPBOY);
    let cut = &lines[..lines.len() - 1];
    let j = judged(Chain::Pipboy, cut, Some(Cut::TimeLimit));
    assert_eq!(
        states(&j),
        [
            "stage pipos held",
            "end deitrix not run",
            "marker  held",
            "clean  held",
        ]
    );
    assert_eq!(j.case, Case::TimeLimit);
    let j = judged(Chain::Pipboy, &[], Some(Cut::Machine));
    assert_eq!(find(&j, Check::Stage, "pipos").state, State::NotRun);
    assert_eq!(j.case, Case::Machine);
}

#[test]
fn a_check_before_the_boot_that_failed_runs_no_check_of_the_boot() {
    let j = not_started(Some(Chain::Terminal), false);
    assert_eq!(
        states(&j),
        [
            "stage bios not run",
            "stage bootagent not run",
            "stage uos not run",
            "end uos not run",
            "marker  not run",
            "clean  not run",
        ]
    );
    assert_eq!(j.case, Case::Failed);
    let j = not_started(Some(Chain::Pipboy), true);
    assert_eq!(
        states(&j),
        [
            "stage pipos not run",
            "end deitrix not run",
            "marker  not run",
            "clean  not run",
            "input pipos not run",
        ]
    );
    let j = not_started(None, true);
    assert_eq!(
        states(&j),
        [
            "stage  not run",
            "end  not run",
            "marker  not run",
            "clean  not run",
            "input  not run",
        ]
    );
    let j = not_started(None, false);
    assert_eq!(j.verdicts.len(), 4);
    assert!(
        j.verdicts
            .iter()
            .all(|v| v.detail == "a check before the boot failed")
    );
}

/// Judges `lines` with `line` put in before the line that holds `needle`,
/// and checks that the boot ended at that line.
fn with_line(chain: Chain, lines: &[String], needle: &str, line: &str) -> Judgement {
    let lines = put(lines, needle, line);
    let fed = feed(chain, None, &lines);
    assert_eq!(fed.ended_at, Some(at(&lines, needle) - 1), "{line}");
    fed.judge.finish(None)
}

#[test]
fn a_marker_from_a_stage_its_row_does_not_name_fails() {
    let lines = log(TERMINAL);
    let bad = "@RC stage=bootagent ev=post name=memory result=ok";
    let j = with_line(Chain::Terminal, &lines, "stage=bootagent ev=ready", bad);
    let v = find(&j, Check::Marker, "");
    assert_eq!(v.state, State::Failed);
    assert_eq!(v.detail, bad);
    assert_eq!(find(&j, Check::Clean, "").state, State::Held);
    assert_eq!(find(&j, Check::End, "uos").state, State::NotRun);
    assert_eq!(find(&j, Check::End, "uos").detail, "a check failed first");
    assert_eq!(j.case, Case::Failed);
}

#[test]
fn the_first_bad_marker_is_the_detail() {
    let lines = put(
        &log(PIPBOY),
        "deitrix: ready",
        "@RC stage=pipos ev=login state=user rc=0",
    );
    let lines = put(&lines, "deitrix: ready", "@RC stage=pipos ev=tool name=x");
    let fed = feed(Chain::Pipboy, None, &lines);
    let j = fed.judge.finish(None);
    assert_eq!(
        find(&j, Check::Marker, "").detail,
        "@RC stage=pipos ev=login state=user rc=0"
    );
}

#[test]
fn an_event_outside_the_table_is_ignored() {
    let lines = put(
        &log(TERMINAL),
        "stage=uos ev=ready",
        "@RC stage=nobody ev=something_new key=1",
    );
    let fed = feed(Chain::Terminal, None, &lines);
    assert_eq!(fed.judge.finish(None).case, Case::Held);
}

#[test]
fn the_extra_printers_of_three_rows() {
    let lines = log(TERMINAL);
    for (line, holds) in [
        (
            "@RC stage=uos ev=error code=unsupported_board midr=0x0",
            true,
        ),
        ("@RC stage=uos ev=error code=io path=/X", false),
        (
            "@RC stage=conform ev=exception type=undef pc=0x00000000",
            true,
        ),
        (
            "@RC stage=bios ev=screen cols=80 rows=30 cx=0 cy=0 scheme=0",
            true,
        ),
        ("@RC stage=bios ev=screen fb=0 console=0", false),
    ] {
        let lines = put(&lines, "stage=uos ev=ready", line);
        let j = feed(Chain::Terminal, None, &lines).judge.finish(None);
        let want = if holds { State::Held } else { State::Failed };
        assert_eq!(find(&j, Check::Marker, "").state, want, "{line}");
    }
}

#[test]
fn each_of_the_six_bad_events_fails_clean_at_its_line() {
    for (chain, text, needle, bad) in [
        (
            Chain::Terminal,
            TERMINAL,
            "stage=bios ev=jump",
            "@RC stage=bios ev=error code=crc path=/ROBCO/MFBOOT.SYS",
        ),
        (
            Chain::Terminal,
            TERMINAL,
            "stage=uos ev=ready",
            "@RC stage=uos ev=panic kind=x reason=y",
        ),
        (
            Chain::Terminal,
            TERMINAL,
            "stage=bios ev=jump",
            "@RC stage=bios ev=exception type=undef pc=0x00000000",
        ),
        (
            Chain::Terminal,
            TERMINAL,
            "stage=bios ev=jump",
            "@RC stage=bios ev=shell reason=key available=1",
        ),
        (
            Chain::Terminal,
            TERMINAL,
            "stage=uos ev=ready",
            "@RC stage=uos ev=halt",
        ),
        (
            Chain::Pipboy,
            PIPBOY,
            "deitrix: ready",
            "@RC stage=pipos ev=rom_kill reason=undef pc=0x00400000",
        ),
    ] {
        let j = with_line(chain, &log(text), needle, bad);
        let v = find(&j, Check::Clean, "");
        assert_eq!(v.state, State::Failed, "{bad}");
        assert_eq!(v.detail, bad);
        assert_eq!(find(&j, Check::Marker, "").state, State::Held, "{bad}");
        assert_eq!(j.case, Case::Failed);
    }
}

#[test]
fn a_fault_that_stops_the_machine_is_a_failed_boot() {
    let lines = log(TERMINAL);
    let mut cut = lines[..at(&lines, "stage=uos ev=ready")].to_vec();
    cut.push("@RC stage=uos ev=panic kind=x reason=y".to_string());
    let j = judged(Chain::Terminal, &cut, Some(Cut::Machine));
    assert_eq!(j.case, Case::Failed);
}

#[test]
fn lines_no_stage_printed_in_the_form_of_a_marker() {
    let lines = log(PIPBOY);
    // Lines of the runner, or of a tape in its name, are text by `serial`.
    for line in [
        "@RC stage=runner ev=panic msg=x",
        "tape text @RC stage=runner ev=exception type=undef",
        "@RC stage=runner ev=done result=config rc=-2 why=open",
    ] {
        let lines = put(&lines, "deitrix: ready", line);
        let j = feed(Chain::Pipboy, None, &lines).judge.finish(None);
        assert_eq!(j.case, Case::Held, "{line}");
    }
    // Any other line that holds `@RC ` is a marker, wherever it starts. A
    // tape can print it, and bad news is taken from any line.
    let tape = "deitrix: @RC stage=pipos ev=panic msg=x";
    let j = with_line(Chain::Pipboy, &lines, "deitrix: ready", tape);
    assert_eq!(find(&j, Check::Clean, "").detail, tape);
    let rom = "@RC stage=deitrix ev=boot";
    let j = with_line(Chain::Pipboy, &lines, "deitrix: ready", rom);
    assert_eq!(find(&j, Check::Marker, "").detail, rom);
    assert_eq!(find(&j, Check::Stage, "pipos").state, State::Held);
}

/// Feeds lines with the exchanges asked for.
fn feed_input(chain: Chain, lines: &[String]) -> Fed {
    feed(chain, Some(&test_login()), lines)
}

/// The login the input tests give the judge.
fn test_login() -> Login {
    Login {
        name: "TESTNAME7".to_string(),
        password: "pw: x~7".to_string(),
    }
}

#[test]
fn a_login_of_another_form_is_refused_when_the_judge_is_made() {
    let ok = test_login();
    for (name, password) in [
        ("ABCDEFGHIJKLMNOPQ", "pw"),
        ("TESTname", "pw"),
        ("", "pw"),
        ("TEST", ""),
        ("TEST", "pw\x07"),
        ("TEST", "\u{e9}"),
        ("TEST", &"p".repeat(33)),
    ] {
        let login = Login {
            name: name.to_string(),
            password: password.to_string(),
        };
        for chain in [Chain::Terminal, Chain::Pipboy] {
            assert!(
                Judge::new(chain, Some(&login)).is_err(),
                "{name:?} {password:?}"
            );
        }
    }
    for (name, password) in [("A", "p"), ("ABCDEFGHIJKLMNOP", &"~".repeat(32)[..])] {
        let login = Login {
            name: name.to_string(),
            password: password.to_string(),
        };
        assert!(Judge::new(Chain::Terminal, Some(&login)).is_ok());
    }
    assert!(Judge::new(Chain::Terminal, Some(&ok)).is_ok());
    assert!(Judge::new(Chain::Terminal, None).is_ok());
}

#[test]
fn a_random_login_has_the_spec_form_and_changes() {
    let a = random_login();
    let b = random_login();
    assert_ne!(a.name, b.name);
    for l in [&a, &b] {
        assert_eq!(l.name.len(), 16);
        assert_eq!(l.password.len(), 32);
        assert!(Judge::new(Chain::Terminal, Some(l)).is_ok(), "{l:?}");
    }
}

/// The terminal log with the BIOS exchange answered, by the spec's text.
fn terminal_with_key() -> Vec<String> {
    let lines = log(TERMINAL);
    let mut out = lines.clone();
    let end = at(&lines, "ev=key_window_end");
    out.splice(
        end..=end,
        [
            "@RC stage=bios ev=shell_request source=console",
            "@RC stage=bios ev=key_window_end key=1",
            "@RC stage=bios ev=shell reason=key available=1",
            "RETROS> CONTINUE",
            "@RC stage=bios ev=shell_cmd name=continue rc=0",
        ]
        .map(String::from),
    );
    out
}

fn sent_at<'a>(fed: &'a Fed, lines: &[String], needle: &str) -> &'a [u8] {
    let i = at(lines, needle);
    fed.sent
        .iter()
        .find(|(at, _)| *at == i)
        .map(|(_, b)| b.as_slice())
        .unwrap_or_else(|| panic!("nothing sent at {needle}"))
}

#[test]
fn the_bios_exchange_sends_a_key_and_continue() {
    let lines = terminal_with_key();
    let fed = feed_input(Chain::Terminal, &lines);
    assert_eq!(sent_at(&fed, &lines, "ev=key_window ms="), BIOS_KEY);
    assert_eq!(sent_at(&fed, &lines, "ev=shell reason=key"), BIOS_CONTINUE);
    let j = fed.judge.finish(Some(Cut::TimeLimit));
    let v = find(&j, Check::Input, "bios");
    assert_eq!((v.state, v.detail.as_str()), (State::Held, ""));
    assert_eq!(find(&j, Check::Clean, "").state, State::Held);
}

#[test]
fn the_bios_exchange_does_not_run_when_the_window_is_closed() {
    let lines = log(TERMINAL);
    let lines = swap(
        &lines,
        "ev=key_window ms=",
        "@RC stage=bios ev=key_window ms=0",
    );
    let fed = feed_input(Chain::Terminal, &lines);
    assert!(
        fed.sent
            .iter()
            .all(|(i, _)| *i > at(&lines, "stage=uos ev=ready"))
    );
    let j = fed.judge.finish(Some(Cut::TimeLimit));
    let v = find(&j, Check::Input, "bios");
    assert_eq!(
        (v.state, v.detail.as_str()),
        (State::NotRun, "key window closed")
    );
}

#[test]
fn the_bios_exchange_does_not_run_when_the_key_came_late() {
    // The real log: the window was open, and no key came in it.
    let lines = log(TERMINAL);
    let fed = feed_input(Chain::Terminal, &lines);
    assert_eq!(sent_at(&fed, &lines, "ev=key_window ms="), BIOS_KEY);
    assert!(!fed.sent.iter().any(|(_, b)| b == BIOS_CONTINUE));
    let j = fed.judge.finish(Some(Cut::TimeLimit));
    let v = find(&j, Check::Input, "bios");
    assert_eq!(
        (v.state, v.detail.as_str()),
        (State::NotRun, "key came late")
    );
    assert_eq!(find(&j, Check::Clean, "").state, State::Held);
}

#[test]
fn the_bios_exchange_fails_on_a_line_out_of_order() {
    let lines = swap(
        &terminal_with_key(),
        "ev=shell reason=key",
        "@RC stage=bios ev=shell reason=crc available=1",
    );
    let fed = feed_input(Chain::Terminal, &lines);
    assert_eq!(fed.ended_at, Some(at(&lines, "ev=shell reason=crc")));
    let j = fed.judge.finish(None);
    let v = find(&j, Check::Input, "bios");
    assert_eq!(v.state, State::Failed);
    assert_eq!(
        v.detail,
        "expected shell reason=key, read @RC stage=bios ev=shell reason=crc available=1"
    );
    assert_eq!(find(&j, Check::Clean, "").state, State::Failed);
    assert_eq!(find(&j, Check::Input, "uos").state, State::NotRun);
}

#[test]
fn with_input_only_the_shell_of_the_exchange_is_clean() {
    let lines = put(
        &terminal_with_key(),
        "stage=bios ev=jump",
        "@RC stage=bios ev=shell reason=key available=1",
    );
    let fed = feed_input(Chain::Terminal, &lines);
    let j = fed.judge.finish(None);
    let v = find(&j, Check::Clean, "");
    assert_eq!(v.state, State::Failed);
    assert_eq!(v.detail, "@RC stage=bios ev=shell reason=key available=1");
    assert_eq!(find(&j, Check::Input, "bios").state, State::Held);
    // Without input, the shell of the exchange fails `clean` too.
    let j = feed(Chain::Terminal, None, &terminal_with_key())
        .judge
        .finish(None);
    assert_eq!(find(&j, Check::Clean, "").state, State::Failed);
}

#[test]
fn the_bios_exchange_fails_when_the_last_line_came_first() {
    let lines: Vec<String> = log(TERMINAL)
        .into_iter()
        .filter(|l| !l.contains("ev=key_window"))
        .collect();
    let j = feed_input(Chain::Terminal, &lines)
        .judge
        .finish(Some(Cut::TimeLimit));
    let v = find(&j, Check::Input, "bios");
    assert_eq!(v.state, State::Failed);
    assert_eq!(v.detail, "the last line of the chain came first");
}

#[test]
fn a_cut_during_the_bios_exchange_fails_it_and_one_before_it_does_not_run_it() {
    let lines = terminal_with_key();
    let during = &lines[..at(&lines, "ev=shell reason=key")];
    let j = feed_input(Chain::Terminal, during)
        .judge
        .finish(Some(Cut::TimeLimit));
    let v = find(&j, Check::Input, "bios");
    assert_eq!(v.state, State::Failed);
    assert_eq!(v.detail, "the boot ended during the exchange");
    assert_eq!(j.case, Case::Failed);
    let before = &lines[..at(&lines, "ev=key_window ms=")];
    let j = feed_input(Chain::Terminal, before)
        .judge
        .finish(Some(Cut::TimeLimit));
    assert_eq!(states(&j)[6..], ["input bios not run", "input uos not run"]);
    assert_eq!(j.case, Case::TimeLimit);
}

/// The terminal log with both exchanges answered, up to the `login` line
/// that ends the UOS exchange, which is `result`.
fn terminal_with_login(result: &str) -> Vec<String> {
    let mut lines = terminal_with_key();
    lines.push("@RC stage=uos ev=login state=pass rc=0".to_string());
    lines.push("@RC stage=uos ev=login state=check".to_string());
    lines.push(result.to_string());
    lines
}

fn bad_login() -> String {
    let name = test_login().name;
    format!(
        "@RC stage=uos ev=login user={name} result=bad left=2 steps=1 ticks=1 us=1 maxstep_us=1"
    )
}

#[test]
fn the_uos_exchange_sends_a_name_and_a_password() {
    let lines = terminal_with_login(&bad_login());
    let fed = feed_input(Chain::Terminal, &lines);
    assert_eq!(
        sent_at(&fed, &lines, "ev=login state=user rc=0"),
        b"TESTNAME7\r"
    );
    assert_eq!(
        sent_at(&fed, &lines, "ev=login state=pass rc=0"),
        b"pw: x~7\r"
    );
    assert_eq!(fed.sent.len(), 4);
    assert_eq!(fed.ended_at, Some(lines.len() - 1));
    let j = fed.judge.finish(None);
    assert_eq!(
        states(&j),
        [
            "stage bios held",
            "stage bootagent held",
            "stage uos held",
            "end uos held",
            "marker  held",
            "clean  held",
            "input bios held",
            "input uos held",
        ]
    );
    assert_eq!(j.case, Case::Held);
}

#[test]
fn the_uos_exchange_fails_on_another_answer() {
    let name = test_login().name;
    for result in [
        format!("@RC stage=uos ev=login user={name} result=ok left=3"),
        "@RC stage=uos ev=login user=GUEST result=bad left=2".to_string(),
    ] {
        let lines = terminal_with_login(&result);
        let fed = feed_input(Chain::Terminal, &lines);
        assert_eq!(fed.ended_at, Some(lines.len() - 1));
        let j = fed.judge.finish(None);
        let v = find(&j, Check::Input, "uos");
        assert_eq!(v.state, State::Failed);
        assert_eq!(
            v.detail,
            format!("expected user={name} result=bad, read {result}")
        );
        assert_eq!(j.case, Case::Failed);
    }
}

#[test]
fn the_uos_exchange_does_not_begin_on_another_screen() {
    let lines = swap(
        &terminal_with_login(&bad_login()),
        "stage=uos ev=ready",
        "@RC stage=uos ev=ready screen=first card=ok rtc=0 banner=51",
    );
    let fed = feed_input(Chain::Terminal, &lines);
    assert_eq!(fed.ended_at, Some(at(&lines, "stage=uos ev=ready")));
    let j = fed.judge.finish(None);
    let v = find(&j, Check::Input, "uos");
    assert_eq!(
        (v.state, v.detail.as_str()),
        (State::NotRun, "a check failed first")
    );
    assert_eq!(find(&j, Check::Input, "bios").state, State::Held);
}

#[test]
fn a_cut_after_the_last_line_fails_the_uos_exchange() {
    let lines = terminal_with_key();
    let ready = &lines[..=at(&lines, "stage=uos ev=ready")];
    let j = feed_input(Chain::Terminal, ready)
        .judge
        .finish(Some(Cut::TimeLimit));
    let v = find(&j, Check::Input, "uos");
    assert_eq!(v.state, State::Failed);
    assert_eq!(v.detail, "the boot ended before the exchange began");
    assert_eq!(j.case, Case::Failed);
    let j = feed_input(Chain::Terminal, &lines)
        .judge
        .finish(Some(Cut::Machine));
    let v = find(&j, Check::Input, "uos");
    assert_eq!(v.detail, "the boot ended during the exchange");
}

#[test]
fn the_pipos_exchange_sends_two_at_the_ready_line() {
    let mut lines = log(PIPBOY);
    lines.push("@RC stage=pipos ev=audio op=tone hz=1000".to_string());
    lines.push("deitrix: tab=INV".to_string());
    let fed = feed_input(Chain::Pipboy, &lines);
    assert_eq!(
        fed.sent,
        [(at(&lines, "deitrix: ready"), PIPOS_TAB.to_vec())]
    );
    assert_eq!(fed.ended_at, Some(lines.len() - 1));
    let j = fed.judge.finish(None);
    assert_eq!(
        states(&j),
        [
            "stage pipos held",
            "end deitrix held",
            "marker  held",
            "clean  held",
            "input pipos held",
        ]
    );
    assert_eq!(j.case, Case::Held);
}

#[test]
fn the_pipos_exchange_fails_on_another_tab() {
    let mut lines = log(PIPBOY);
    lines.push("deitrix: tab=STAT".to_string());
    let fed = feed_input(Chain::Pipboy, &lines);
    assert_eq!(fed.ended_at, Some(lines.len() - 1));
    let j = fed.judge.finish(None);
    let v = find(&j, Check::Input, "pipos");
    assert_eq!(v.state, State::Failed);
    assert_eq!(
        v.detail,
        "expected deitrix: tab=INV, read deitrix: tab=STAT"
    );
}

#[test]
fn the_pipos_exchange_fails_on_a_tab_line_with_more_text() {
    // The spec gives the whole answer line. Only the start line may carry
    // more text after its tab name.
    let mut lines = log(PIPBOY);
    lines.push("deitrix: tab=INV extra".to_string());
    let fed = feed_input(Chain::Pipboy, &lines);
    let j = fed.judge.finish(None);
    let v = find(&j, Check::Input, "pipos");
    assert_eq!(v.state, State::Failed);
    assert_eq!(
        v.detail,
        "expected deitrix: tab=INV, read deitrix: tab=INV extra"
    );
}

#[test]
fn the_pipos_exchange_does_not_run_on_a_card_that_starts_on_inv() {
    let lines = swap(
        &log(PIPBOY),
        "deitrix: start tab=",
        "deitrix: start tab=INV mode=absent",
    );
    let fed = feed_input(Chain::Pipboy, &lines);
    assert!(fed.sent.is_empty());
    assert_eq!(fed.ended_at, Some(lines.len() - 1));
    let j = fed.judge.finish(None);
    let v = find(&j, Check::Input, "pipos");
    assert_eq!(
        (v.state, v.detail.as_str()),
        (State::NotRun, "starts on INV")
    );
    assert_eq!(j.case, Case::Held);
}

#[test]
fn the_pipos_exchange_needs_the_start_line() {
    let lines: Vec<String> = log(PIPBOY)
        .into_iter()
        .filter(|l| !l.starts_with("deitrix: start"))
        .collect();
    let fed = feed_input(Chain::Pipboy, &lines);
    assert!(fed.sent.is_empty());
    assert_eq!(fed.ended_at, Some(lines.len() - 1));
    let j = fed.judge.finish(None);
    let v = find(&j, Check::Input, "pipos");
    assert_eq!(v.state, State::Failed);
    assert_eq!(
        v.detail,
        "expected deitrix: start tab=, read deitrix: ready"
    );
}

#[test]
fn a_cut_before_the_tab_line_fails_the_pipos_exchange() {
    let lines = log(PIPBOY);
    let j = feed_input(Chain::Pipboy, &lines)
        .judge
        .finish(Some(Cut::TimeLimit));
    let v = find(&j, Check::Input, "pipos");
    assert_eq!(v.state, State::Failed);
    assert_eq!(v.detail, "the boot ended during the exchange");
    let before = &lines[..at(&lines, "deitrix: start")];
    let j = feed_input(Chain::Pipboy, before)
        .judge
        .finish(Some(Cut::TimeLimit));
    assert_eq!(find(&j, Check::Input, "pipos").state, State::NotRun);
    assert_eq!(j.case, Case::TimeLimit);
}

// Two real boots with `--input`: the serial lines the command printed,
// cut where the boot ended. The last piece has no line end.

const TERMINAL_INPUT: &[u8] =
    include_bytes!("../../tests/fixtures/boot/terminal-raspi2b-input.log");
const PIPBOY_INPUT: &[u8] = include_bytes!("../../tests/fixtures/boot/pipboy-raspi0-input.log");

/// Each send with the line that asked for it.
type Sends = Vec<(Vec<u8>, Vec<u8>)>;

/// Feeds the whole lines of `log` until the judge ends the boot. Returns
/// each send with the line that asked for it, and the line it ended at.
fn replay(judge: &mut Judge, log: &[u8]) -> (Sends, Option<Vec<u8>>) {
    let mut sends = Vec::new();
    for line in serial::Lines::new().push(log) {
        let step = judge.line(&line);
        if !step.send.is_empty() {
            sends.push((line.clone(), step.send));
        }
        if step.ended {
            return (sends, Some(line));
        }
    }
    (sends, None)
}

fn all_held_in(j: &Judgement) {
    let got: Vec<_> = j
        .verdicts
        .iter()
        .map(|v| (v.check.name(), v.subject.clone(), v.state))
        .collect();
    assert!(got.iter().all(|v| v.2 == State::Held), "{got:?}");
    assert_eq!(j.case, Case::Held);
}

#[test]
fn a_real_terminal_boot_with_input_holds_every_check() {
    // The name of the `login user=` line of the log. The log does not
    // show the password, only its 32 stars.
    let login = Login {
        name: "E7KCEWH2A7QUQAM3".into(),
        password: "p".repeat(32),
    };
    let mut judge = Judge::new(Chain::Terminal, Some(&login)).unwrap();
    let (sends, end) = replay(&mut judge, TERMINAL_INPUT);
    let want: Sends = vec![
        (
            b"@RC stage=bios ev=key_window ms=1000".to_vec(),
            b"k".to_vec(),
        ),
        (
            b"@RC stage=bios ev=shell reason=key available=1".to_vec(),
            b"CONTINUE\r".to_vec(),
        ),
        (
            b"@RC stage=uos ev=login state=user rc=0".to_vec(),
            b"E7KCEWH2A7QUQAM3\r".to_vec(),
        ),
        (
            b"@RC stage=uos ev=login state=pass rc=0".to_vec(),
            [login.password.as_bytes(), b"\r"].concat(),
        ),
    ];
    assert_eq!(sends, want);
    let end = end.expect("the judge never ended the boot");
    assert!(
        end.starts_with(b"@RC stage=uos ev=login user=E7KCEWH2A7QUQAM3 result=bad"),
        "{}",
        String::from_utf8_lossy(&end)
    );
    let j = judge.finish(None);
    all_held_in(&j);
    assert_eq!(j.verdicts.len(), 8);
}

#[test]
fn a_real_pipboy_boot_with_input_holds_every_check() {
    let mut judge = Judge::new(Chain::Pipboy, Some(&random_login())).unwrap();
    let (sends, end) = replay(&mut judge, PIPBOY_INPUT);
    assert_eq!(sends, [(b"deitrix: ready".to_vec(), b"2".to_vec())]);
    assert_eq!(end.as_deref(), Some(&b"deitrix: tab=INV"[..]));
    let j = judge.finish(None);
    all_held_in(&j);
    assert_eq!(j.verdicts.len(), 5);
}

// A newer kernel prints `reset` right after `boot`. The fixture is the
// real Pip-Boy boot with input, with that one line added by hand.

const PIPBOY_RESET_INPUT: &[u8] =
    include_bytes!("../../tests/fixtures/boot/pipboy-raspi0-reset-input.log");

#[test]
fn a_pipboy_boot_with_a_reset_line_holds_every_check() {
    let mut judge = Judge::new(Chain::Pipboy, Some(&random_login())).unwrap();
    let (sends, end) = replay(&mut judge, PIPBOY_RESET_INPUT);
    assert_eq!(sends, [(b"deitrix: ready".to_vec(), b"2".to_vec())]);
    assert_eq!(end.as_deref(), Some(&b"deitrix: tab=INV"[..]));
    let j = judge.finish(None);
    all_held_in(&j);
    assert_eq!(j.verdicts.len(), 5);
}

#[test]
fn a_wdog_line_of_pipos_holds_marker() {
    let lines = put(
        &log(PIPBOY),
        "stage=pipos ev=jump",
        "@RC stage=pipos ev=wdog result=off timeout_ms=15999",
    );
    let fed = feed(Chain::Pipboy, None, &lines);
    assert_eq!(fed.ended_at, Some(lines.len() - 1));
    let j = fed.judge.finish(None);
    assert_eq!(find(&j, Check::Marker, "").state, State::Held);
    assert_eq!(j.case, Case::Held);
}

#[test]
fn a_reset_hang_or_rescue_line_of_uos_fails_marker() {
    for bad in [
        "@RC stage=uos ev=reset rsts=0x00001000",
        "@RC stage=uos ev=hang what=rom ms=10000",
        "@RC stage=uos ev=rescue why=rom",
    ] {
        let j = with_line(Chain::Terminal, &log(TERMINAL), "stage=uos ev=ready", bad);
        let v = find(&j, Check::Marker, "");
        assert_eq!(v.state, State::Failed, "{bad}");
        assert_eq!(v.detail, bad);
        assert_eq!(j.case, Case::Failed);
    }
}
