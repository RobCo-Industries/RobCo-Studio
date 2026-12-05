// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use crate::store::tests::TempDir;
use crate::store::writes;
use std::path::PathBuf;

/// A made-up absolute path on this system.
fn p(name: &str) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(format!("C:\\made\\up\\{name}"))
    } else {
        PathBuf::from(format!("/made/up/{name}"))
    }
}

/// The same path as text, as the file holds it.
fn s(name: &str) -> String {
    p(name).to_str().unwrap().to_owned()
}

/// The text form of a path for a TOML basic string.
fn q(name: &str) -> String {
    s(name).replace('\\', "\\\\")
}

fn paths(r: &Recent) -> Vec<String> {
    r.entries().iter().map(|e| e.path.clone()).collect()
}

#[test]
fn opens_list_newest_first() {
    let mut r = Recent::default();
    r.opened(&p("a"), 10).unwrap();
    r.opened(&p("b"), 20).unwrap();
    r.opened(&p("c"), 30).unwrap();
    assert_eq!(paths(&r), [s("c"), s("b"), s("a")]);
    assert_eq!(r.entries()[0].opened, 30);
}

#[test]
fn a_listed_path_moves_to_the_top() {
    let mut r = Recent::default();
    r.opened(&p("a"), 10).unwrap();
    r.opened(&p("b"), 20).unwrap();
    r.opened(&p("a"), 30).unwrap();
    assert_eq!(paths(&r), [s("a"), s("b")]);
    assert_eq!(r.entries()[0].opened, 30);
}

#[test]
fn the_eleventh_falls_off() {
    let mut r = Recent::default();
    for i in 0..11u64 {
        r.opened(&p(&format!("p{i}")), i).unwrap();
    }
    assert_eq!(r.entries().len(), MAX_ENTRIES);
    assert_eq!(r.entries()[0].path, s("p10"));
    assert_eq!(r.entries()[9].path, s("p1"));
}

#[test]
fn remove_takes_a_path_out() {
    let mut r = Recent::default();
    r.opened(&p("a"), 1).unwrap();
    r.opened(&p("b"), 2).unwrap();
    assert!(r.remove(&p("a")));
    assert!(!r.remove(&p("a")));
    assert_eq!(paths(&r), [s("b")]);
}

#[test]
fn refused_paths_change_nothing() {
    let mut r = Recent::default();
    r.opened(&p("a"), 1).unwrap();
    assert_eq!(
        r.opened(Path::new("relative/x"), 2),
        Err(Refused::NotAbsolute)
    );
    let long = p(&"x".repeat(PATH_MAX));
    assert_eq!(r.opened(&long, 2), Err(Refused::TooLong));
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let bad = Path::new(std::ffi::OsStr::from_bytes(b"/made/up/\xff"));
        assert_eq!(r.opened(bad, 2), Err(Refused::NotUnicode));
    }
    assert_eq!(r.opened(&p("a\u{1}b"), 2), Err(Refused::Control));
    assert_eq!(r.opened(&p("a\nb"), 2), Err(Refused::Control));
    assert_eq!(r.opened(&p("a\u{7f}"), 2), Err(Refused::Control));
    assert_eq!(paths(&r), [s("a")]);
    assert_eq!(r.entries()[0].opened, 1);
}

#[test]
fn a_write_reads_back_the_same() {
    let d = TempDir::new("recent-round");
    let mut r = Recent::default();
    r.opened(&p("a"), 1_764_900_000).unwrap();
    r.opened(&p("b \"q\""), 1_764_900_100).unwrap();
    assert!(r.write(&d.0).unwrap());
    let (back, note) = Recent::read(&d.0);
    assert_eq!(note, None);
    assert_eq!(back, r);
    let text = std::fs::read_to_string(d.0.join(RECENT)).unwrap();
    assert!(text.starts_with("version = 1\n"), "{text}");
    assert!(text.contains("[[project]]"), "{text}");
    let _ = writes::take();
}

#[test]
fn a_missing_file_is_an_empty_list() {
    let d = TempDir::new("recent-missing");
    let (r, note) = Recent::read(&d.0);
    assert!(r.entries().is_empty());
    assert_eq!(note, None);
}

#[test]
fn bad_entries_are_dropped_and_the_rest_kept() {
    let text = format!(
        "version = 1\nextra = 3\n\
         [[project]]\npath = \"{a}\"\nopened = 5\nmore = true\n\
         [[project]]\npath = 7\nopened = 5\n\
         [[project]]\npath = \"relative\"\nopened = 5\n\
         [[project]]\npath = \"{long}\"\nopened = 5\n\
         [[project]]\npath = \"{b}\"\nopened = 1.5\n\
         [[project]]\npath = \"{b}\"\nopened = -1\n\
         [[project]]\npath = \"{b}\"\nopened = \"5\"\n\
         [[project]]\nopened = 5\n\
         [[project]]\npath = \"{a}\\u0001b\"\nopened = 5\n\
         [[project]]\npath = \"{a}\"\nopened = 9\n\
         [[project]]\npath = \"{c}\"\nopened = 4\n",
        a = q("a"),
        b = q("b"),
        c = q("c"),
        long = q(&"x".repeat(PATH_MAX)),
    );
    let r = Recent::parse(text.as_bytes()).unwrap();
    assert_eq!(paths(&r), [s("a"), s("c")]);
    assert_eq!(r.entries()[0].opened, 5);
    // Unknown keys are not written back.
    let out = r.text().unwrap();
    assert!(!out.contains("extra") && !out.contains("more"), "{out}");
}

#[test]
fn more_than_ten_keeps_the_first_ten() {
    let mut text = String::from("version = 1\n");
    for i in 0..12 {
        text.push_str(&format!(
            "[[project]]\npath = \"{}\"\nopened = {i}\n",
            q(&format!("p{i}"))
        ));
    }
    let r = Recent::parse(text.as_bytes()).unwrap();
    assert_eq!(r.entries().len(), MAX_ENTRIES);
    assert_eq!(r.entries()[9].path, s("p9"));
}

#[test]
fn a_file_that_does_not_parse_is_empty_with_a_note() {
    let d = TempDir::new("recent-broken");
    let secret = q("secret");
    std::fs::write(
        d.0.join(RECENT),
        format!("[[project]]\npath = \"{secret}\nopened = ="),
    )
    .unwrap();
    let (mut r, note) = Recent::read(&d.0);
    assert!(r.entries().is_empty());
    let note = note.unwrap();
    assert!(
        note.text.starts_with("%STUDIO-W-RECENTREAD"),
        "{}",
        note.text
    );
    assert!(!note.text.contains("secret"), "{}", note.text);
    // A cache: the next change writes it again.
    r.opened(&p("a"), 1).unwrap();
    assert!(r.write(&d.0).unwrap());
    assert_eq!(paths(&Recent::read(&d.0).0), [s("a")]);
    let _ = writes::take();
}

#[test]
fn a_version_of_the_wrong_kind_does_not_parse() {
    assert!(Recent::parse(b"version = \"1\"\n").is_err());
    assert!(Recent::parse(b"version = 0\n").is_err());
}

#[test]
fn a_file_that_is_too_large_is_empty_with_a_note() {
    let d = TempDir::new("recent-large");
    let mut text = String::from("version = 1\n");
    while text.len() as u64 <= RECENT_MAX {
        text.push_str("# padding padding padding padding padding\n");
    }
    std::fs::write(d.0.join(RECENT), text).unwrap();
    let (r, note) = Recent::read(&d.0);
    assert!(r.entries().is_empty());
    let note = note.unwrap();
    assert!(note.text.contains("over 128 KiB"), "{}", note.text);
}

#[test]
fn a_newer_version_is_not_written() {
    let d = TempDir::new("recent-newer");
    let text = format!(
        "version = 2\n[[project]]\npath = \"{}\"\nopened = 1\n",
        q("a")
    );
    std::fs::write(d.0.join(RECENT), &text).unwrap();
    let (mut r, note) = Recent::read(&d.0);
    assert!(r.entries().is_empty());
    let note = note.unwrap();
    assert!(
        note.text.starts_with("%STUDIO-W-RECENTNEW"),
        "{}",
        note.text
    );
    assert!(!note.text.contains("made"), "{}", note.text);
    r.opened(&p("b"), 2).unwrap();
    assert!(!r.write(&d.0).unwrap());
    assert_eq!(std::fs::read_to_string(d.0.join(RECENT)).unwrap(), text);
    assert!(writes::take().is_empty());
}

#[test]
fn a_failed_write_keeps_the_old_file() {
    let d = TempDir::new("recent-fail");
    let mut r = Recent::default();
    r.opened(&p("a"), 1).unwrap();
    r.write(&d.0).unwrap();
    let before = std::fs::read(d.0.join(RECENT)).unwrap();
    r.opened(&p("b"), 2).unwrap();
    writes::fail(true);
    let res = r.write(&d.0);
    writes::fail(false);
    assert!(res.is_err());
    assert_eq!(std::fs::read(d.0.join(RECENT)).unwrap(), before);
    let _ = writes::take();
}

/// A path of `PATH_MAX` bytes, absolute on this system: three single
/// quotes, then `fill` to the end. The quotes keep the writer off TOML
/// literal strings, so each `fill` escapes to two bytes.
fn full(i: usize, fill: char) -> PathBuf {
    let mut text = s(&format!("{i}'''"));
    while text.len() < PATH_MAX {
        text.push(fill);
    }
    PathBuf::from(text)
}

#[test]
fn the_largest_list_fits_and_reads_back() {
    for fill in ['"', '\\'] {
        let d = TempDir::new("recent-largest");
        let mut r = Recent::default();
        for i in 0..MAX_ENTRIES {
            let path = full(i, fill);
            assert_eq!(path.to_str().unwrap().len(), PATH_MAX);
            r.opened(&path, i as u64).unwrap();
        }
        let text = r.text().unwrap();
        assert!((text.len() as u64) < RECENT_MAX, "{}", text.len());
        assert!(r.write(&d.0).unwrap());
        let (back, note) = Recent::read(&d.0);
        assert_eq!(note, None);
        assert_eq!(back, r);
        let _ = writes::take();
    }
}
