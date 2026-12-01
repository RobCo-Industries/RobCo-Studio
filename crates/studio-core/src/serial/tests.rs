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
