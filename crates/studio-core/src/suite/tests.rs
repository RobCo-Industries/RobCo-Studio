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

#[test]
fn twice_inside_an_array() {
    let s = "\"suite\": \"suite-2026.12\",\n";
    twice(
        &with(s, &format!("{s}\"notes\": [{{\"x\": 1, \"x\": 2}}],\n")),
        &["x"],
    );
}

fn ok(text: &str) -> Manifest {
    match parse(text.as_bytes()) {
        Ok(m) => m,
        Err(r) => panic!("refused: {r}"),
    }
}

fn shape(text: &str) -> Vec<Problem> {
    match refusal(text.as_bytes()) {
        Refusal::Shape(p) => p,
        r => panic!("not Shape: {r}"),
    }
}

fn count(text: &str, n: usize) {
    let p = shape(text);
    assert_eq!(p.len(), n, "{p:?}");
}

/// `BASE` with the entry of `UOS` replaced.
fn uos(entry: &str) -> String {
    with(UOS, &format!("\"UOS\": {entry}"))
}

/// `BASE` with the version of `UOS` replaced by a JSON value.
fn uos_version(value: &str) -> String {
    uos(&format!(
        "{{\"version\": {value}, \"commit\": \"4444444444444444444444444444444444444444\"}}"
    ))
}

fn suite(value: &str) -> String {
    with("\"suite-2026.12\"", value)
}

#[test]
fn ok_first() {
    let m = ok(BASE);
    assert_eq!(m.suite, "suite-2026.12");
    for (i, e) in m.entries.iter().enumerate() {
        let v = e.version;
        assert_eq!((v.major, v.minor, v.patch), (0, 1, 0));
        let digit = char::from(b'1' + i as u8);
        assert_eq!(e.commit, digit.to_string().repeat(40));
    }
    assert_eq!(m.entry("UOS"), Some(&m.entries[3]));
    assert_eq!(m.entry("uos"), None);
}

#[test]
fn ok_second_in_month() {
    assert_eq!(ok(&suite("\"suite-2026.12.1\"")).suite, "suite-2026.12.1");
}

#[test]
fn ok_tenth_in_month() {
    ok(&suite("\"suite-2026.12.10\""));
}

#[test]
fn ok_key_order() {
    let entry = |n: char| {
        format!(
            "{{\"version\": \"0.1.0\", \"commit\": \"{}\"}}",
            n.to_string().repeat(40)
        )
    };
    let mut repos = Vec::new();
    for (i, name) in REPOSITORIES.iter().enumerate().rev() {
        repos.push(format!("\"{name}\": {}", entry(char::from(b'1' + i as u8))));
    }
    let text = format!(
        "{{\"repositories\": {{{}}}, \"suite\": \"suite-2026.12\"}}",
        repos.join(", ")
    );
    assert_eq!(ok(&text), ok(BASE));
}

#[test]
fn ok_compact() {
    let text: String = BASE.split_whitespace().collect();
    assert!(!text.ends_with('\n'));
    assert_eq!(ok(&text), ok(BASE));
}

#[test]
fn ok_escaped_key() {
    assert_eq!(ok(&with("\"suite\"", "\"\\u0073uite\"")), ok(BASE));
}

#[test]
fn shape_not_object() {
    assert_eq!(shape("[]"), vec![Problem::NotObject]);
}

#[test]
fn shape_unknown_key() {
    count(&with("{\n", "{\n  \"notes\": \"\",\n"), 1);
}

#[test]
fn shape_suite_missing() {
    count(&with("\"suite\": \"suite-2026.12\",\n", ""), 1);
}

#[test]
fn shape_suite_number() {
    count(&suite("2026"), 1);
}

#[test]
fn shape_suite_month_00() {
    count(&suite("\"suite-2026.00\""), 1);
}

#[test]
fn shape_suite_month_13() {
    count(&suite("\"suite-2026.13\""), 1);
}

#[test]
fn shape_suite_short_year() {
    count(&suite("\"suite-026.12\""), 1);
}

#[test]
fn shape_suite_n_zero() {
    count(&suite("\"suite-2026.12.0\""), 1);
}

#[test]
fn shape_suite_n_leading_zero() {
    count(&suite("\"suite-2026.12.01\""), 1);
}

#[test]
fn shape_suite_upper() {
    count(&suite("\"Suite-2026.12\""), 1);
}

#[test]
fn shape_suite_trailing_space() {
    count(&suite("\"suite-2026.12 \""), 1);
}

/// `BASE` with no `repositories`.
fn no_repositories() -> String {
    let start = BASE.find(",\n  \"repositories\"").unwrap();
    format!("{}\n}}\n", &BASE[..start])
}

#[test]
fn shape_repositories_missing() {
    assert_eq!(shape(&no_repositories()), vec![Problem::Repositories]);
}

#[test]
fn shape_repositories_list() {
    count("{\"suite\": \"suite-2026.12\", \"repositories\": []}", 1);
}

#[test]
fn shape_repositories_missing_bad_suite() {
    let text = no_repositories().replace("suite-2026.12", "suite-2026.13");
    assert_eq!(shape(&text), vec![Problem::Suite, Problem::Repositories]);
}

#[test]
fn shape_unknown_repository() {
    let seventh = format!(
        "{UOS},\n    \"RobCo-Studio\": {{\"version\": \"0.1.0\", \"commit\": \"{}\"}}",
        "7".repeat(40)
    );
    count(&with(UOS, &seventh), 1);
}

#[test]
fn shape_repository_missing() {
    assert_eq!(
        shape(&with(&format!("    {UOS},\n"), "")),
        vec![Problem::MissingRepository("UOS")]
    );
}

#[test]
fn shape_repository_lower_case() {
    count(&with("\"UOS\"", "\"uos\""), 2);
}

#[test]
fn shape_entry_not_object() {
    assert_eq!(
        shape(&uos("\"0.1.0\"")),
        vec![Problem::EntryNotObject("UOS")]
    );
}

#[test]
fn shape_entry_unknown_key() {
    count(
        &uos(
            "{\"version\": \"0.1.0\", \"commit\": \"4444444444444444444444444444444444444444\", \"tag\": \"\"}",
        ),
        1,
    );
}

#[test]
fn shape_version_missing() {
    assert_eq!(
        shape(&uos(
            "{\"commit\": \"4444444444444444444444444444444444444444\"}"
        )),
        vec![Problem::Version("UOS")]
    );
}

#[test]
fn shape_version_two_parts() {
    count(&uos_version("\"0.1\""), 1);
}

#[test]
fn shape_version_four_parts() {
    count(&uos_version("\"0.1.0.0\""), 1);
}

#[test]
fn shape_version_leading_zero() {
    count(&uos_version("\"0.01.0\""), 1);
}

#[test]
fn shape_version_v() {
    count(&uos_version("\"v0.1.0\""), 1);
}

#[test]
fn shape_version_number() {
    count(&uos_version("1"), 1);
}

/// `BASE` with the commit of `UOS` replaced.
fn uos_commit(commit: &str) -> String {
    with("4444444444444444444444444444444444444444", commit)
}

#[test]
fn shape_commit_missing() {
    assert_eq!(
        shape(&uos("{\"version\": \"0.1.0\"}")),
        vec![Problem::Commit("UOS")]
    );
}

#[test]
fn shape_commit_short() {
    count(&uos_commit(&"4".repeat(39)), 1);
}

#[test]
fn shape_commit_long() {
    count(&uos_commit(&"4".repeat(41)), 1);
}

#[test]
fn shape_commit_upper() {
    count(&uos_commit(&"A".repeat(40)), 1);
}

#[test]
fn shape_commit_not_hex() {
    count(&uos_commit(&format!("{}g", "4".repeat(39))), 1);
}

#[test]
fn shape_two_in_one_entry() {
    let text = uos(&format!(
        "{{\"version\": \"0.1\", \"commit\": \"{}\"}}",
        "4".repeat(39)
    ));
    assert_eq!(
        shape(&text),
        vec![Problem::Version("UOS"), Problem::Commit("UOS")]
    );
}

#[test]
fn shape_every_entry_bad() {
    let mut text = BASE.to_owned();
    for d in '1'..='6' {
        text = text.replace(&d.to_string().repeat(40), &d.to_string().repeat(39));
    }
    let want: Vec<Problem> = REPOSITORIES.iter().map(|r| Problem::Commit(r)).collect();
    assert_eq!(shape(&text), want);
}

#[test]
fn digits_suite_year() {
    count(&suite("\"suite-\u{0662}\u{0660}\u{0662}\u{0666}.12\""), 1);
}

#[test]
fn digits_suite_n() {
    count(&suite("\"suite-2026.12.1\u{FF11}\""), 1);
}

#[test]
fn digits_version() {
    count(&uos_version("\"0.1\u{0661}.0\""), 1);
}

#[test]
fn shape_problems_come_in_rule_order() {
    let text = with("{\n", "{\n  \"notes\": \"\",\n")
        .replace("suite-2026.12", "suite-2026.13")
        .replace(&format!("    {UOS},\n"), "")
        .replace(
            "\"Deitrix\": {\"version\": \"0.1.0\", \"commit\": \"6666666666666666666666666666666666666666\"}",
            "\"Deitrix\": {\"version\": \"0.1.0\", \"commit\": \"666\"},\n    \"RobCo-Studio\": {}",
        );
    assert_eq!(
        shape(&text),
        vec![
            Problem::UnknownKey("notes".to_owned()),
            Problem::Suite,
            Problem::UnknownRepository("RobCo-Studio".to_owned()),
            Problem::MissingRepository("UOS"),
            Problem::Commit("Deitrix"),
        ]
    );
}

#[test]
fn shape_lists_one_repository_after_the_other() {
    let text = with(
        "\"RobCo-Core\": {\"version\": \"0.1.0\"",
        "\"RobCo-Core\": {\"version\": \"0.1\"",
    )
    .replace(
        ",\n    \"Deitrix\": {\"version\": \"0.1.0\", \"commit\": \"6666666666666666666666666666666666666666\"}",
        "",
    );
    assert_eq!(
        shape(&text),
        vec![
            Problem::Version("RobCo-Core"),
            Problem::MissingRepository("Deitrix"),
        ]
    );
}

#[test]
fn shape_names_the_repository() {
    let p = shape(&uos_commit(&"4".repeat(39)));
    assert!(p[0].to_string().contains("UOS"), "{}", p[0]);
}

#[test]
fn ok_version_at_limit() {
    let text = with(
        "\"RobCo-Core\": {\"version\": \"0.1.0\"",
        "\"RobCo-Core\": {\"version\": \"65535.255.255\"",
    );
    let m = ok(&text);
    assert_eq!(m.entries[0].version.image_version(), 0xFFFF_FFFF);
}

#[test]
fn limit_major() {
    assert_eq!(
        shape(&uos_version("\"65536.0.0\"")),
        vec![Problem::Version("UOS")]
    );
}

#[test]
fn limit_minor() {
    count(&uos_version("\"0.256.0\""), 1);
}

#[test]
fn limit_patch() {
    count(&uos_version("\"0.0.256\""), 1);
}

#[test]
fn limit_long() {
    count(&uos_version(&format!("\"0.1.{}\"", "9".repeat(30))), 1);
}

#[test]
fn version_seals_as_the_image_does() {
    for e in ok(BASE).entries {
        assert_eq!(e.version.image_version(), 0x0000_0100);
    }
}

#[test]
fn many_distinct_keys_are_one_problem() {
    // No time limit here: a busy host would fail it. The keys of an object sit in a
    // set, so this input costs a moment. With a scan of every earlier key it took seconds.
    let keys: Vec<String> = (0..50_000).map(|i| format!("\"k{i}\": 0")).collect();
    let text = with(
        "{\n",
        &format!("{{\n  \"notes\": {{{}}},\n", keys.join(", ")),
    );
    assert_eq!(shape(&text), vec![Problem::UnknownKey("notes".to_owned())]);
}
