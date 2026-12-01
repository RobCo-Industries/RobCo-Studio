// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A valid manifest, for each test to change in one place.
const BASE: &str = r#"{
  "suite": "suite-2026.12",
  "repositories": {
    "RobCo-Core": {"version": "0.1.0", "commit": "1111111111111111111111111111111111111111"},
    "RETROS-BIOS": {"version": "0.1.0", "commit": "2222222222222222222222222222222222222222"},
    "MFBootAgent": {"version": "0.1.0", "commit": "3333333333333333333333333333333333333333"},
    "UOS": {"version": "0.1.0", "commit": "4444444444444444444444444444444444444444"},
    "Pip-OS": {"version": "0.1.0", "commit": "5555555555555555555555555555555555555555"},
    "Deitrix": {"version": "0.1.0", "commit": "6666666666666666666666666666666666666666"}
  }
}
"#;

const UOS: &str =
    r#""UOS": {"version": "0.1.0", "commit": "4444444444444444444444444444444444444444"}"#;

fn with(from: &str, to: &str) -> String {
    assert!(BASE.contains(from), "{from}");
    BASE.replacen(from, to, 1)
}

fn refusal(bytes: &[u8]) -> Refusal {
    match parse(bytes) {
        Ok(_) => panic!("parsed"),
        Err(r) => r,
    }
}

fn not_json(bytes: &[u8]) {
    match refusal(bytes) {
        Refusal::NotJson(_) => {}
        r => panic!("not NotJson: {r}"),
    }
}

fn twice(text: &str, keys: &[&str]) {
    match refusal(text.as_bytes()) {
        Refusal::KeyTwice(k) => assert_eq!(k, keys),
        r => panic!("not KeyTwice: {r}"),
    }
}

#[test]
fn syntax_empty() {
    not_json(b"");
}

#[test]
fn syntax_not_json() {
    not_json(b"suite-2026.12\n");
}

#[test]
fn syntax_trailing() {
    not_json(format!("{BASE}x").as_bytes());
}

#[test]
fn syntax_bom() {
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(BASE.as_bytes());
    not_json(&bytes);
}

#[test]
fn syntax_not_utf8() {
    let mut bytes = BASE.as_bytes().to_vec();
    let at = BASE.find("suite-2026").unwrap();
    bytes[at] = 0xFF;
    not_json(&bytes);
}

#[test]
fn syntax_nan() {
    not_json(with(r#""suite-2026.12""#, "NaN").as_bytes());
}

#[test]
fn syntax_deep() {
    let text = format!("{}{}", "[".repeat(200), "]".repeat(200));
    not_json(text.as_bytes());
}

#[test]
fn twice_top_key() {
    twice(
        &with("\n  }\n}", "\n  },\n  \"suite\": \"suite-2026.12\"\n}"),
        &["suite"],
    );
}

#[test]
fn twice_repository() {
    let second = format!(
        "{UOS},\n    \"UOS\": {{\"version\": \"0.1.0\", \"commit\": \"{}\"}}",
        "7".repeat(40)
    );
    twice(&with(UOS, &second), &["UOS"]);
}

#[test]
fn twice_entry_key() {
    let c = "\"commit\": \"4444444444444444444444444444444444444444\"";
    twice(&with(c, &format!("{c}, {c}")), &["commit"]);
}

#[test]
fn twice_escaped() {
    twice(
        &with("{\n", "{\n  \"\\u0073uite\": \"suite-2026.12\",\n"),
        &["suite"],
    );
}

#[test]
fn twice_three_times() {
    let s = "\"suite\": \"suite-2026.12\",\n";
    twice(&with(s, &s.repeat(3)), &["suite"]);
}

#[test]
fn twice_two_keys() {
    let s = "\"suite\": \"suite-2026.12\",\n";
    let c = "\"commit\": \"4444444444444444444444444444444444444444\"";
    let text = with(s, &s.repeat(2)).replacen(c, &format!("{c}, {c}"), 1);
    twice(&text, &["suite", "commit"]);
}

#[test]
fn twice_comes_before_the_shape() {
    let s = "\"suite\": \"suite-2026.12\",\n";
    twice(&with(s, &format!("{s}{s}\"notes\": \"\",\n")), &["suite"]);
}
