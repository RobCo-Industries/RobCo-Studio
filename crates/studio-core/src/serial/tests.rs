// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Pushes `bytes` whole into a new splitter and returns its lines and tail.
fn split(bytes: &[u8]) -> (Vec<Vec<u8>>, Option<Vec<u8>>) {
    let mut lines = Lines::new();
    let out = lines.push(bytes);
    (out, lines.finish())
}

#[test]
fn lines_split_at_line_feeds() {
    let (out, tail) = split(b"a\nb\n");
    assert_eq!(out, vec![b"a".to_vec(), b"b".to_vec()]);
    assert_eq!(tail, None);
}

#[test]
fn lines_drop_one_carriage_return() {
    assert_eq!(split(b"a\r\n").0, vec![b"a".to_vec()]);
    assert_eq!(split(b"a\r\r\n").0, vec![b"a\r".to_vec()]);
    assert_eq!(split(b"\r\n").0, vec![Vec::<u8>::new()]);
    assert_eq!(split(b"a\rb\n").0, vec![b"a\rb".to_vec()]);
}

#[test]
fn lines_wait_for_the_line_feed() {
    let mut lines = Lines::new();
    assert!(lines.push(b"ab").is_empty());
    assert_eq!(lines.push(b"c\n"), vec![b"abc".to_vec()]);
    assert_eq!(lines.finish(), None);
}

#[test]
fn lines_split_the_same_however_the_bytes_arrive() {
    let input: &[u8] = b"first\r\nsecond\n\nthird\r\r\nfour\rth\r\nend";
    let whole = split(input);
    assert_eq!(
        whole.0,
        vec![
            b"first".to_vec(),
            b"second".to_vec(),
            b"".to_vec(),
            b"third\r".to_vec(),
            b"four\rth".to_vec(),
        ]
    );
    assert_eq!(whole.1, Some(b"end".to_vec()));

    let mut lines = Lines::new();
    let mut out = Vec::new();
    for b in input {
        out.extend(lines.push(std::slice::from_ref(b)));
    }
    assert_eq!((out, lines.finish()), whole);

    for size in [5, 7] {
        let mut lines = Lines::new();
        let mut out = Vec::new();
        for chunk in input.chunks(size) {
            out.extend(lines.push(chunk));
        }
        assert_eq!((out, lines.finish()), whole);
    }

    // A carriage return and its line feed in two pushes.
    let mut lines = Lines::new();
    assert!(lines.push(b"first\r").is_empty());
    assert_eq!(lines.push(b"\n"), vec![b"first".to_vec()]);
}

#[test]
fn lines_keep_an_unfinished_tail() {
    let (out, tail) = split(b"a\nbc");
    assert_eq!(out, vec![b"a".to_vec()]);
    assert_eq!(tail, Some(b"bc".to_vec()));
}

#[test]
fn lines_cut_at_4096_bytes() {
    let mut input = vec![b'x'; LINE_MAX];
    input.push(b'\n');
    let (out, tail) = split(&input);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].len(), LINE_MAX);
    assert_eq!(tail, None);

    let mut input = vec![b'x'; LINE_MAX + 1];
    input.push(b'\n');
    let (out, tail) = split(&input);
    assert_eq!(out.iter().map(Vec::len).collect::<Vec<_>>(), [LINE_MAX, 1]);
    assert_eq!(tail, None);

    let (out, tail) = split(&[b'x'; 10000]);
    assert_eq!(
        out.iter().map(Vec::len).collect::<Vec<_>>(),
        [LINE_MAX, LINE_MAX]
    );
    assert_eq!(tail.map(|t| t.len()), Some(1808));
}

#[test]
fn lines_never_hold_more_than_a_line() {
    let (_, tail) = split(&vec![b'x'; 1 << 20]);
    assert!(tail.is_some_and(|t| t.len() <= LINE_MAX));
}

#[test]
fn text_keeps_valid_utf8() {
    let s = "abc \u{e9} \u{20ac}";
    assert_eq!(text(s.as_bytes()), s);
}

#[test]
fn text_marks_each_bad_byte() {
    assert_eq!(text(&[0xF0, 0x9F, 0x41]), "\u{FFFD}\u{FFFD}A");
    assert_eq!(text(&[0x80]), "\u{FFFD}");
    assert_eq!(text(&[0x41, 0xC3]), "A\u{FFFD}");
    assert_eq!(text(&[0x41, 0xFF, 0x42]), "A\u{FFFD}B");
}

#[test]
fn text_a_broken_sequence_of_three_bytes_gives_three() {
    assert_eq!(text(&[0xF0, 0x9F, 0x98, 0x41]), "\u{FFFD}\u{FFFD}\u{FFFD}A");
    assert_eq!(text(&[0xE2, 0x82]), "\u{FFFD}\u{FFFD}");
}

/// The marker of `line`, or a failed test.
fn marker(line: &[u8]) -> Marker<'_> {
    match kind(line) {
        Kind::Marker(m) => m,
        other => panic!("not a marker: {other:?}"),
    }
}

#[test]
fn kind_run_line() {
    assert_eq!(
        kind(b"@RC stage=runner ev=run tape=PIPES.HTP key=3f2a9c0b5d417e86"),
        Kind::Runner(RunnerLine::Run {
            tape: b"PIPES.HTP",
            key: b"3f2a9c0b5d417e86",
        })
    );
}

#[test]
fn kind_done_line_for_each_result() {
    for result in TapeResult::ALL {
        let line = format!(
            "@RC stage=runner ev=done result={} rc=3 key=3f2a9c0b5d417e86",
            result.word()
        );
        assert_eq!(
            kind(line.as_bytes()),
            Kind::Runner(RunnerLine::Done {
                result,
                rc: 3,
                key: b"3f2a9c0b5d417e86",
            }),
            "{line}"
        );
    }
    for (text, n) in [
        ("3", 3),
        ("-2", -2),
        ("-43", -43),
        ("0", 0),
        ("-2147483648", -2_147_483_648),
        ("9999999999", 9_999_999_999),
    ] {
        let line = format!("@RC stage=runner ev=done result=mode rc={text} key=3f2a9c0b5d417e86");
        assert_eq!(
            kind(line.as_bytes()),
            Kind::Runner(RunnerLine::Done {
                result: TapeResult::Mode,
                rc: n,
                key: b"3f2a9c0b5d417e86",
            }),
            "{line}"
        );
    }
}

#[test]
fn kind_done_line_with_an_unknown_result() {
    for word in ["later", "a", "abcdefghijklmnop", "done"] {
        let line = format!("@RC stage=runner ev=done result={word} rc=-7 key=3f2a9c0b5d417e86");
        match kind(line.as_bytes()) {
            Kind::Runner(RunnerLine::Unknown { result, rc, key }) => {
                assert_eq!(result.word(), word);
                assert_eq!(rc, -7);
                assert_eq!(key, b"3f2a9c0b5d417e86");
            }
            other => panic!("{line}: {other:?}"),
        }
    }
}

#[test]
fn kind_config_line_for_each_why() {
    for why in Why::ALL {
        let line = format!(
            "@RC stage=runner ev=done result=config rc=-2 why={}",
            why.word()
        );
        assert_eq!(
            kind(line.as_bytes()),
            Kind::Runner(RunnerLine::Config { rc: -2, why }),
            "{line}"
        );
    }
}

/// Lines close to a runner line that are none.
const NOT_RUNNER: &[&[u8]] = &[
    b" @RC stage=runner ev=run tape=PIPES.HTP key=3f2a9c0b5d417e86",
    b"@RC stage=runner ev=run tape=PIPES.HTP key=3f2a9c0b5d417e86 ",
    b"@RC stage=runner ev=run  tape=PIPES.HTP key=3f2a9c0b5d417e86",
    b"@RC stage=runner ev=run key=3f2a9c0b5d417e86 tape=PIPES.HTP",
    b"@RC stage=runner ev=run tape=PIPES.HTP key=3f2a9c0b5d417e86 x=1",
    b"@RC stage=runner ev=run tape=PIPES.HTP key=3f2a9c0b5d417e8",
    b"@RC stage=runner ev=run tape=PIPES.HTP key=3f2a9c0b5d417e860",
    b"@RC stage=runner ev=run tape=PIPES.HTP key=3F2a9c0b5d417e86",
    b"@RC stage=runner ev=run tape=PIPESPIPE.HTP key=3f2a9c0b5d417e86",
    b"@RC stage=runner ev=run tape= key=3f2a9c0b5d417e86",
    b"@RC stage=runner ev=run tape=PIPES\x7fHTP key=3f2a9c0b5d417e86",
    b"@RC stage=runner ev=done result=exit rc= key=3f2a9c0b5d417e86",
    b"@RC stage=runner ev=done result=exit rc=+3 key=3f2a9c0b5d417e86",
    b"@RC stage=runner ev=done result=exit rc=--3 key=3f2a9c0b5d417e86",
    b"@RC stage=runner ev=done result=exit rc=12345678901 key=3f2a9c0b5d417e86",
    b"@RC stage=runner ev=done result=Done rc=3 key=3f2a9c0b5d417e86",
    b"@RC stage=runner ev=done result=done2 rc=3 key=3f2a9c0b5d417e86",
    b"@RC stage=runner ev=done result=abcdefghijklmnopq rc=3 key=3f2a9c0b5d417e86",
    b"@RC stage=runner ev=done result= rc=3 key=3f2a9c0b5d417e86",
    b"@RC stage=runner ev=done result=no_way rc=3 key=3f2a9c0b5d417e86",
    b"@RC stage=runner ev=done result=later rc=3 why=open",
    b"@RC stage=runner ev=done result=config rc=-2 why=disk",
    b"@RC stage=runner ev=done result=config rc=-2 key=3f2a9c0b5d417e86",
];

#[test]
fn kind_runner_shape_is_exact() {
    for line in NOT_RUNNER {
        assert!(!matches!(kind(line), Kind::Runner(_)), "{}", text(line));
    }
}

#[test]
fn kind_a_bad_runner_line_is_text() {
    for line in NOT_RUNNER {
        assert_eq!(kind(line), Kind::Text, "{}", text(line));
    }
    assert_eq!(kind(b"@RC stage=runner ev=panic"), Kind::Text);
}

#[test]
fn kind_runner_words_before_a_kernel_marker() {
    let m = marker(b"stage=runner @RC stage=pipos ev=panic msg=x");
    assert_eq!(m.stage(), Some(b"pipos".as_slice()));
    assert_eq!(m.ev(), Some(b"panic".as_slice()));
}

#[test]
fn kind_marker_anywhere_in_the_line() {
    let m = marker(b"tape: half a line@RC stage=pipos ev=holo_exit status=3");
    assert_eq!(m.stage(), Some(b"pipos".as_slice()));
    assert_eq!(m.ev(), Some(b"holo_exit".as_slice()));
    assert_eq!(m.get("status"), Some(b"3".as_slice()));
}

#[test]
fn kind_marker_takes_the_first_pair_of_a_name() {
    assert_eq!(
        marker(b"@RC stage=pipos ev=ready ev=panic").ev(),
        Some(b"ready".as_slice())
    );
}

#[test]
fn kind_marker_value_may_hold_an_equals_sign() {
    assert_eq!(
        marker(b"@RC stage=x ev=y k=a=b").get("k"),
        Some(b"a=b".as_slice())
    );
}

#[test]
fn kind_marker_from_the_first_at_rc() {
    let m = marker(b"@RC stage=pipos ev=ready a=1 @RC stage=uos ev=panic b=2");
    assert_eq!(m.stage(), Some(b"pipos".as_slice()));
    assert_eq!(m.ev(), Some(b"ready".as_slice()));
    assert_eq!(m.get("a"), Some(b"1".as_slice()));
    assert_eq!(m.get("b"), Some(b"2".as_slice()));
}

#[test]
fn kind_text() {
    for line in [
        b"".as_slice(),
        b"tape: ready",
        b"@RC",
        b"x @RC",
        b"@rc stage=pipos ev=ready",
    ] {
        assert_eq!(kind(line), Kind::Text, "{}", text(line));
    }
}

#[test]
fn kind_works_on_bytes() {
    let m = marker(b"\xff@RC stage=pipos ev=ready");
    assert_eq!(m.ev(), Some(b"ready".as_slice()));
}

const RUN_EXIT_3: &[u8] = include_bytes!("../../tests/fixtures/serial/run_exit_3.txt");
const RUN_FAKE_DONE: &[u8] = include_bytes!("../../tests/fixtures/serial/run_fake_done.txt");
const RUN_MISSING: &[u8] = include_bytes!("../../tests/fixtures/serial/run_missing.txt");
const RUN_NO_CONFIG: &[u8] = include_bytes!("../../tests/fixtures/serial/run_no_config.txt");

const KEY: &str = "3f2a9c0b5d417e86";
const OTHER_KEY: &str = "0123456789abcdef";

/// Feeds `log` through [`Lines`] into a [`Run`]. Returns what each line gave.
fn feed(expect: Option<&[u8]>, log: &[u8]) -> Vec<(Vec<u8>, Option<End>)> {
    let mut lines = Lines::new();
    let all = lines.push(log);
    assert_eq!(lines.finish(), None);
    let mut run = Run::new(expect);
    all.into_iter()
        .map(|l| {
            let end = run.line(&l);
            (l, end)
        })
        .collect()
}

/// The index of the line that ended the run and its end. Fails when no
/// line or more than one gave an end.
fn the_end(expect: Option<&[u8]>, log: &[u8]) -> (usize, End) {
    let ends: Vec<(usize, End)> = feed(expect, log)
        .into_iter()
        .enumerate()
        .filter_map(|(i, (_, e))| e.map(|e| (i, e)))
        .collect();
    assert_eq!(ends.len(), 1, "{ends:?}");
    ends[0]
}

/// The lines of `lines`, each ended by a line feed.
fn log(lines: &[&str]) -> Vec<u8> {
    lines
        .iter()
        .flat_map(|l| format!("{l}\n").into_bytes())
        .collect()
}

fn run_line(key: &str) -> String {
    format!("@RC stage=runner ev=run tape=PIPES.HTP key={key}")
}

fn done_line(result: &str, rc: i64, key: &str) -> String {
    format!("@RC stage=runner ev=done result={result} rc={rc} key={key}")
}

/// Whether no line of `log` ends a run.
fn no_end(expect: Option<&[u8]>, log: &[u8]) -> bool {
    feed(expect, log).iter().all(|(_, e)| e.is_none())
}

#[test]
fn run_ends_at_the_done_line() {
    let all = feed(None, RUN_EXIT_3);
    assert_eq!(all.len(), 8);
    for (i, (_, end)) in all.iter().enumerate() {
        if i == 5 {
            assert_eq!(
                *end,
                Some(End {
                    outcome: Outcome::Ended,
                    exit: 0,
                    code: None,
                    tape_result: Some(Ended::Tape(TapeResult::Exit)),
                    tape_rc: 3,
                })
            );
        } else {
            assert_eq!(*end, None, "line {i}");
        }
    }
}

#[test]
fn run_ignores_a_done_line_with_another_key() {
    let (i, end) = the_end(None, RUN_FAKE_DONE);
    assert_eq!(i, 5);
    assert_eq!(end.outcome, Outcome::Ended);
    assert_eq!(end.exit, 0);
    assert_eq!(end.tape_rc, 3);
}

#[test]
fn run_missing_tape() {
    let (i, end) = the_end(None, RUN_MISSING);
    assert_eq!(i, 1);
    assert_eq!(
        end,
        End {
            outcome: Outcome::Ended,
            exit: 1,
            code: Some("run: tape"),
            tape_result: Some(Ended::Tape(TapeResult::Missing)),
            tape_rc: -2,
        }
    );
}

#[test]
fn run_config_before_any_run_line() {
    let (i, end) = the_end(None, RUN_NO_CONFIG);
    assert_eq!(i, 0);
    assert_eq!(
        end,
        End {
            outcome: Outcome::Guest,
            exit: 8,
            code: Some("guest: runner"),
            tape_result: Some(Ended::Config),
            tape_rc: -2,
        }
    );
}

#[test]
fn run_config_after_a_run_line_is_text() {
    assert!(no_end(
        None,
        &log(&[
            &run_line(KEY),
            "@RC stage=runner ev=done result=config rc=-2 why=open",
        ])
    ));
}

#[test]
fn run_done_before_any_run_line_is_text() {
    assert!(no_end(None, &log(&[&done_line("exit", 0, KEY)])));
}

#[test]
fn run_second_run_line_is_text() {
    let lines = [
        run_line(KEY),
        run_line(OTHER_KEY),
        done_line("exit", 0, OTHER_KEY),
        done_line("exit", 0, KEY),
    ];
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let (i, end) = the_end(None, &log(&lines));
    assert_eq!(i, 3);
    assert_eq!(end.outcome, Outcome::Ended);
}

#[test]
fn run_expect_matches_first() {
    let (i, end) = the_end(Some(b"tape: ready"), RUN_EXIT_3);
    assert_eq!(i, 3);
    assert_eq!(
        end,
        End {
            outcome: Outcome::Matched,
            exit: 0,
            code: None,
            tape_result: None,
            tape_rc: 0,
        }
    );
}

#[test]
fn run_expect_on_a_marker_line() {
    let (_, end) = the_end(
        Some(b"ev=panic"),
        &log(&["@RC stage=pipos ev=panic msg=boom"]),
    );
    assert_eq!(end.outcome, Outcome::Matched);
    assert_eq!(end.exit, 0);
}

#[test]
fn run_expect_on_the_done_line() {
    let (i, end) = the_end(Some(b"result=exit"), RUN_EXIT_3);
    assert_eq!(i, 5);
    assert_eq!(end.outcome, Outcome::Matched);
    assert_eq!(end.tape_result, Some(Ended::Tape(TapeResult::Exit)));
    assert_eq!(end.tape_rc, 3);
}

#[test]
fn run_expect_is_bytes_and_case() {
    assert!(no_end(Some(b"READY"), b"tape: ready\n"));
    let (_, end) = the_end(Some(b"a\xffb"), b"xa\xffbx\n");
    assert_eq!(end.outcome, Outcome::Matched);
}

#[test]
fn run_unmatched() {
    let (i, end) = the_end(Some(b"never"), RUN_EXIT_3);
    assert_eq!(i, 5);
    assert_eq!(
        end,
        End {
            outcome: Outcome::Ended,
            exit: 1,
            code: Some("run: unmatched"),
            tape_result: Some(Ended::Tape(TapeResult::Exit)),
            tape_rc: 3,
        }
    );
}

#[test]
fn run_exception_and_panic() {
    for line in [
        "@RC stage=pipos ev=exception type=undef",
        "@RC stage=uos ev=panic msg=x",
        "tape: half a line@RC stage=pipos ev=panic msg=x",
    ] {
        let (_, end) = the_end(None, &log(&[&run_line(KEY), line]));
        assert_eq!(
            end,
            End {
                outcome: Outcome::Guest,
                exit: 8,
                code: Some("guest: fault"),
                tape_result: None,
                tape_rc: 0,
            },
            "{line}"
        );
    }
}

#[test]
fn run_kernel_ready_before_done() {
    let (_, end) = the_end(None, &log(&["@RC stage=pipos ev=ready rom=0"]));
    assert_eq!(end.outcome, Outcome::Guest);
    assert_eq!(end.exit, 8);
    assert_eq!(end.code, Some("guest: runner"));
}

#[test]
fn run_ready_of_another_stage_is_nothing() {
    assert!(no_end(None, &log(&["@RC stage=bootagent ev=ready"])));
}

#[test]
fn run_other_markers_end_nothing() {
    assert!(no_end(
        None,
        &log(&[
            &run_line(KEY),
            "@RC stage=pipos ev=holo_exit status=3",
            "@RC stage=pipos ev=rom_exit status=0",
            "@RC stage=pipos ev=holo_kill reason=undef pc=0x00400010",
        ])
    ));
}

#[test]
fn run_a_fake_runner_line_is_no_kernel_marker() {
    // Were they kernel markers, `ev=ready` would end the run by rule 8.
    let fake_run = "@RC stage=runner ev=run tape=PIPES.HTP key=0123456789abcdef";
    let fake_done = done_line("exit", 0, OTHER_KEY);
    assert!(no_end(None, &log(&[&run_line(KEY), fake_run, &fake_done])));
    assert!(no_end(
        Some(b"ev=ready"),
        &log(&[&run_line(KEY), fake_run, &fake_done])
    ));
}

#[test]
fn run_each_result_without_expect() {
    for result in TapeResult::ALL {
        let (_, end) = the_end(
            None,
            &log(&[&run_line(KEY), &done_line(result.word(), 3, KEY)]),
        );
        assert_eq!(end.outcome, Outcome::Ended);
        assert_eq!(end.tape_result, Some(Ended::Tape(result)));
        if result == TapeResult::Exit {
            assert_eq!((end.exit, end.code), (0, None));
        } else {
            assert_eq!((end.exit, end.code), (1, Some("run: tape")), "{result:?}");
        }
    }
}

#[test]
fn run_unknown_result_ends_like_a_failed_tape() {
    let (i, end) = the_end(
        None,
        &log(&[&run_line(KEY), &done_line("later", -50, KEY), "after"]),
    );
    assert_eq!(i, 1);
    assert_eq!(end.outcome, Outcome::Ended);
    assert_eq!((end.exit, end.code), (1, Some("run: tape")));
    assert_eq!(end.tape_rc, -50);
    match end.tape_result {
        Some(Ended::Unknown(word)) => assert_eq!(word.word(), "later"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn run_unknown_result_with_expect_is_unmatched() {
    let (i, end) = the_end(
        Some(b"never"),
        &log(&[&run_line(KEY), &done_line("later", 0, KEY)]),
    );
    assert_eq!(i, 1);
    assert_eq!(end.outcome, Outcome::Ended);
    assert_eq!((end.exit, end.code), (1, Some("run: unmatched")));
    assert_eq!(end.tape_rc, 0);
    assert!(matches!(end.tape_result, Some(Ended::Unknown(w)) if w.word() == "later"));
}

#[test]
fn run_unknown_result_with_another_key_is_text() {
    assert!(no_end(
        None,
        &log(&[&run_line(KEY), &done_line("later", 0, OTHER_KEY)])
    ));
    assert!(no_end(None, &log(&[&done_line("later", 0, KEY)])));
}

#[test]
fn run_a_broken_result_word_is_text() {
    for word in ["Later", "later2", "abcdefghijklmnopq", "la_ter"] {
        assert!(
            no_end(None, &log(&[&run_line(KEY), &done_line(word, 0, KEY)])),
            "{word}"
        );
    }
}

#[test]
fn run_a_runner_stage_marker_is_never_a_kernel_marker() {
    for line in [
        "@RC stage=runner ev=panic",
        "tape: half a line@RC stage=runner ev=panic msg=x",
        "x @RC stage=runner ev=exception",
        "@RC stage=runner stage=pipos ev=ready",
    ] {
        assert!(no_end(None, &log(&[&run_line(KEY), line])), "{line}");
        assert_eq!(kind(line.as_bytes()), Kind::Text, "{line}");
    }
}

#[test]
fn run_says_nothing_after_its_end() {
    let mut run = Run::new(None);
    assert!(run.line(b"@RC stage=pipos ev=panic msg=x").is_some());
    assert_eq!(run.line(b"@RC stage=pipos ev=panic msg=x"), None);
    assert_eq!(run.line(b"@RC stage=pipos ev=ready rom=1"), None);
    assert_eq!(run.line(run_line(KEY).as_bytes()), None);
}

#[test]
fn run_codes_are_in_the_table() {
    let mut ends = vec![
        the_end(None, RUN_MISSING).1,
        the_end(None, RUN_NO_CONFIG).1,
        the_end(Some(b"never"), RUN_EXIT_3).1,
        the_end(None, &log(&["@RC stage=pipos ev=panic msg=x"])).1,
        the_end(None, &log(&["@RC stage=pipos ev=ready rom=0"])).1,
    ];
    ends.push(the_end(None, RUN_EXIT_3).1);
    let codes: Vec<&str> = ends.iter().filter_map(|e| e.code).collect();
    assert_eq!(codes.len(), 5);
    for end in ends {
        match end.code {
            Some(code) => assert_eq!(crate::codes::exit_code(code), Some(end.exit), "{code}"),
            None => assert_eq!(end.exit, 0),
        }
    }
}
