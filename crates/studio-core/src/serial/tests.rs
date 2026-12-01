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
    b"@RC stage=runner ev=done result=done rc=3 key=3f2a9c0b5d417e86",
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
