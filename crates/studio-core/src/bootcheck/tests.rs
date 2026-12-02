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
