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
fn syntax_deep() {
    let text = format!("{}{}", "[".repeat(200), "]".repeat(200));
    not_json(text.as_bytes());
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

/// `BASE` with the commit of `UOS` replaced.
fn uos_commit(commit: &str) -> String {
    with("4444444444444444444444444444444444444444", commit)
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

/// The folder of the library's suite manifest vectors.
fn vector_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../external/robco-core/tests/vectors/suite")
}

/// One section of `vectors.ini`.
struct Vector {
    id: String,
    input: String,
    /// `true` for `expect = ok`, `false` for `expect = refused`.
    ok: bool,
    /// How many rules the file breaks, when the vector says.
    problems: Option<usize>,
}

/// Reads `vectors.ini` as the library's own test reads it: a `[vector ID]`
/// section per vector, the keys `input`, `expect` and `problems`, each once,
/// and lines that start with `#` or `;` skipped.
fn read_vectors() -> Vec<Vector> {
    let text = std::fs::read_to_string(vector_dir().join("vectors.ini")).unwrap();
    let mut sections: Vec<(String, Vec<(String, String)>)> = Vec::new();
    for line in text.split('\n') {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(head) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            let id = head
                .strip_prefix("vector ")
                .unwrap_or_else(|| panic!("{head}"));
            sections.push((id.trim().to_owned(), Vec::new()));
            continue;
        }
        let (key, value) = line.split_once('=').unwrap_or((line, ""));
        let (key, value) = (key.trim(), value.trim());
        let (_, keys) = sections.last_mut().unwrap_or_else(|| panic!("{line}"));
        assert!(["input", "expect", "problems"].contains(&key), "key {key}");
        assert!(keys.iter().all(|(k, _)| k != key), "key {key} twice");
        keys.push((key.to_owned(), value.to_owned()));
    }
    sections
        .into_iter()
        .map(|(id, keys)| {
            let get = |k: &str| {
                keys.iter()
                    .find(|(key, _)| key == k)
                    .map(|(_, v)| v.clone())
            };
            let ok = match get("expect").as_deref() {
                Some("ok") => true,
                Some("refused") => false,
                e => panic!("{id}: expect {e:?}"),
            };
            let problems = get("problems").map(|p| p.parse::<usize>().unwrap());
            assert!(problems.is_none_or(|n| !ok && n > 0), "{id}");
            let input = get("input").unwrap_or_else(|| panic!("{id}: no input"));
            Vector {
                id,
                input,
                ok,
                problems,
            }
        })
        .collect()
}

fn parse_vector(name: &str) -> Result<Manifest, Refusal> {
    parse(&std::fs::read(vector_dir().join(name)).unwrap())
}

/// What a vector says, checked against what `parse` gives: accepted, or
/// refused, with the count of broken rules when the vector gives one.
/// A refusal with no count is a file that is not JSON or gives a key
/// twice, so it is no `Refusal::Shape`.
fn vector_holds(v: &Vector) -> Result<(), String> {
    match (parse_vector(&v.input), v.ok, v.problems) {
        (Ok(_), true, _) => Ok(()),
        (Err(r), true, _) => Err(format!("refused, want ok: {r}")),
        (Ok(_), false, _) => Err("accepted, want refused".to_owned()),
        (Err(Refusal::Shape(p)), false, Some(n)) if p.len() == n => Ok(()),
        (Err(r), false, Some(n)) => Err(format!("want {n} broken rules: {r}")),
        (Err(Refusal::Shape(p)), false, None) => Err(format!("a shape refusal: {p:?}")),
        (Err(_), false, None) => Ok(()),
    }
}

#[test]
fn every_suite_vector() {
    let vectors = read_vectors();
    let text = std::fs::read_to_string(vector_dir().join("vectors.ini")).unwrap();
    let sections = text
        .lines()
        .filter(|l| l.trim_start().starts_with('['))
        .count();
    assert_eq!(
        vectors.len(),
        sections,
        "a section was read twice or not at all"
    );
    let mut ran = 0;
    let mut failed = Vec::new();
    for v in &vectors {
        if let Err(why) = vector_holds(v) {
            failed.push(format!("{}: {why}", v.id));
        }
        ran += 1;
    }
    assert!(
        failed.is_empty(),
        "{} vectors failed:\n{}",
        failed.len(),
        failed.join("\n")
    );
    assert_eq!(ran, sections, "ran fewer vectors than vectors.ini holds");
    assert!(vectors.iter().filter(|v| v.ok).count() >= 1);
    assert!(vectors.iter().filter(|v| !v.ok).count() >= 30);
}

#[test]
fn every_vector_file_is_a_vector() {
    let inputs: Vec<String> = read_vectors().into_iter().map(|v| v.input).collect();
    for entry in std::fs::read_dir(vector_dir()).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if name.ends_with(".json") {
            assert_eq!(inputs.iter().filter(|i| **i == name).count(), 1, "{name}");
        }
    }
    assert!(inputs.iter().all(|i| vector_dir().join(i).is_file()));
}

fn vector_ok(name: &str) -> Manifest {
    match parse_vector(&format!("{name}.json")) {
        Ok(m) => m,
        Err(r) => panic!("{name}: refused: {r}"),
    }
}

fn vector_refusal(name: &str) -> Refusal {
    match parse_vector(&format!("{name}.json")) {
        Ok(_) => panic!("{name}: accepted"),
        Err(r) => r,
    }
}

/// The vectors give a count of broken rules. These name each rule too.
#[test]
fn vectors_name_their_problems() {
    let cases: [(&str, Vec<Problem>); 10] = [
        ("shape_not_object", vec![Problem::NotObject]),
        ("shape_repositories_missing", vec![Problem::Repositories]),
        (
            "shape_repositories_missing_bad_suite",
            vec![Problem::Suite, Problem::Repositories],
        ),
        (
            "shape_repository_missing",
            vec![Problem::MissingRepository("UOS")],
        ),
        (
            "shape_entry_not_object",
            vec![Problem::EntryNotObject("UOS")],
        ),
        ("shape_version_missing", vec![Problem::Version("UOS")]),
        ("shape_commit_missing", vec![Problem::Commit("UOS")]),
        (
            "shape_two_in_one_entry",
            vec![Problem::Version("UOS"), Problem::Commit("UOS")],
        ),
        (
            "shape_every_entry_bad",
            REPOSITORIES.iter().map(|r| Problem::Commit(r)).collect(),
        ),
        ("limit_major", vec![Problem::Version("UOS")]),
    ];
    for (name, want) in cases {
        match vector_refusal(name) {
            Refusal::Shape(p) => assert_eq!(p, want, "{name}"),
            r => panic!("{name}: not Shape: {r}"),
        }
    }
}

/// A refusal with no count is no JSON or a key given twice, by its name.
#[test]
fn vectors_refuse_syntax_and_keys_twice() {
    for name in [
        "syntax_empty",
        "syntax_not_json",
        "syntax_trailing",
        "syntax_bom",
        "syntax_not_utf8",
        "syntax_nan",
    ] {
        assert!(
            matches!(vector_refusal(name), Refusal::NotJson(_)),
            "{name}"
        );
    }
    for (name, key) in [
        ("twice_top_key", "suite"),
        ("twice_repository", "UOS"),
        ("twice_entry_key", "commit"),
        ("twice_escaped", "suite"),
    ] {
        match vector_refusal(name) {
            Refusal::KeyTwice(k) => assert_eq!(k, [key], "{name}"),
            r => panic!("{name}: not KeyTwice: {r}"),
        }
    }
}

#[test]
fn vectors_give_their_values() {
    let m = vector_ok("ok_first");
    assert_eq!(m, ok(BASE));
    assert_eq!(m.suite, "suite-2026.12");
    for (i, e) in m.entries.iter().enumerate() {
        let v = e.version;
        assert_eq!((v.major, v.minor, v.patch), (0, 1, 0));
        let digit = char::from(b'1' + i as u8);
        assert_eq!(e.commit, digit.to_string().repeat(40));
    }
    assert_eq!(m.entry("UOS"), Some(&m.entries[3]));
    assert_eq!(m.entry("uos"), None);
    for name in ["ok_key_order", "ok_compact", "ok_escaped_key"] {
        assert_eq!(vector_ok(name), m, "{name}");
    }
    assert_eq!(vector_ok("ok_second_in_month").suite, "suite-2026.12.1");
    assert_eq!(vector_ok("ok_tenth_in_month").suite, "suite-2026.12.10");
    let top = vector_ok("ok_version_at_limit");
    assert_eq!(top.entries[0].version.image_version(), 0xFFFF_FFFF);
}
