// SPDX-License-Identifier: GPL-3.0-or-later

//! Runs `robco card check` as a program on cards the tests build with the
//! linked library. No test starts a machine or touches the network.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test file; a failed unwrap is a failed test"
)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::Value;
use studio_core::install::sha256_hex;
use studio_sys::{Entry, PackOpts, SealOpts, build_card, rimg_crc, rimg_pack};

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
            "robco-card-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        Self(d)
    }

    /// Writes `bytes` at `name` and gives the path as text.
    fn put(&self, name: &str, bytes: &[u8]) -> String {
        let p = self.0.join(name);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&p, bytes).unwrap();
        p.to_str().unwrap().to_owned()
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_owned()
    }
}

fn robco_in(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_robco"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("robco runs")
}

fn robco(args: &[&str]) -> Output {
    robco_in(&std::env::temp_dir(), args)
}

fn text(b: &[u8]) -> String {
    String::from_utf8(b.to_vec()).unwrap().replace("\r\n", "\n")
}

/// `x.y.z` as an image version.
const fn v(x: u32, y: u32, z: u32) -> u32 {
    (x << 16) | (y << 8) | z
}

/// A sealed `BOOT` image of `subtype`, loaded at `load`, of `version`.
fn boot(subtype: i64, load: i64, version: u32) -> Vec<u8> {
    rimg_pack(
        &[0u8; 64],
        &PackOpts {
            seal: SealOpts {
                image_version: Some(version),
                ..SealOpts::default()
            },
            magic: "BOOT",
            subtype,
            load_addr: load,
            ..PackOpts::default()
        },
    )
    .unwrap()
}

/// A sealed ROM of `version`.
fn rom(version: u32) -> Vec<u8> {
    rimg_pack(
        &[0u8; 64],
        &PackOpts {
            seal: SealOpts {
                image_version: Some(version),
                title: Some("ROM"),
                ..SealOpts::default()
            },
            magic: "ROM1",
            subtype: 0,
            load_addr: 0x40_0000,
            ..PackOpts::default()
        },
    )
    .unwrap()
}

/// A sealed holotape program of kind 0.
fn program(title: &str) -> Vec<u8> {
    rimg_pack(
        &[0u8; 32],
        &PackOpts {
            seal: SealOpts {
                title: Some(title),
                ..SealOpts::default()
            },
            magic: "ROBCO78",
            subtype: 0,
            load_addr: 0x80_0000,
            ..PackOpts::default()
        },
    )
    .unwrap()
}

/// A text item, kind 4, laid out by the spec's header table and sealed
/// with the CRC of the linked library.
fn text_item(title: &str) -> Vec<u8> {
    data_item(4, title)
}

/// A data item of `kind`, laid out as [`text_item`].
fn data_item(kind: u32, title: &str) -> Vec<u8> {
    let payload = b"HELLO";
    let size = 0x140 + payload.len();
    let mut b = vec![0u8; size];
    b[0..4].copy_from_slice(&0xEAFF_FFFEu32.to_le_bytes());
    b[0x20..0x28].copy_from_slice(b"ROBCO78\0");
    b[0x28..0x2A].copy_from_slice(&1u16.to_le_bytes());
    b[0x2A..0x2C].copy_from_slice(&64u16.to_le_bytes());
    b[0x2C..0x30].copy_from_slice(&1u32.to_le_bytes());
    b[0x34..0x38].copy_from_slice(&(size as u32).to_le_bytes());
    b[0x38..0x3C].copy_from_slice(&(size as u32).to_le_bytes());
    b[0x40..0x44].copy_from_slice(&0x0001_0000u32.to_le_bytes());
    b[0x48..0x4C].copy_from_slice(&kind.to_le_bytes());
    b[0x60..0x60 + title.len()].copy_from_slice(title.as_bytes());
    b[0x120..0x124].copy_from_slice(&0x140u32.to_le_bytes());
    b[0x124..0x128].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    b[0x140..].copy_from_slice(payload);
    let crc = rimg_crc(&b).unwrap();
    b[0x3C..0x40].copy_from_slice(&crc.to_le_bytes());
    b
}

const COMMITS: [&str; 6] = [
    "1111111111111111111111111111111111111111",
    "2222222222222222222222222222222222222222",
    "3333333333333333333333333333333333333333",
    "4444444444444444444444444444444444444444",
    "5555555555555555555555555555555555555555",
    "6666666666666666666666666666666666666666",
];

/// A manifest that gives every repository `0.1.0`.
fn manifest() -> String {
    let repos: Vec<String> = studio_core::suite::REPOSITORIES
        .iter()
        .zip(COMMITS)
        .map(|(r, c)| format!("\"{r}\": {{\"version\": \"0.1.0\", \"commit\": \"{c}\"}}"))
        .collect();
    format!(
        "{{\"suite\": \"suite-2026.12\", \"repositories\": {{{}}}}}",
        repos.join(", ")
    )
}

/// The version table of a night that built the commits of [`manifest`].
fn versions_txt() -> String {
    let mut s = String::from(
        "# Night\n\n| Repository | Ref | Commit | Library | Pip-OS | Behind main | Image tag | Note |\n|---|---|---|---|---|---|---|---|\n",
    );
    for (r, c) in studio_core::suite::REPOSITORIES.iter().zip(COMMITS) {
        s.push_str(&format!("| {r} | `main` | {} | | | 0 | | |\n", &c[..12]));
    }
    s
}

/// A card of `files`, paths without the first `/`. The folders of each
/// path are made first.
fn card(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut dirs: Vec<String> = Vec::new();
    for (path, _) in files {
        let parts: Vec<&str> = path.split('/').collect();
        for n in 1..parts.len() {
            let d = parts[..n].join("/");
            if !dirs.contains(&d) {
                dirs.push(d);
            }
        }
    }
    let mut entries: Vec<Entry<'_>> = dirs
        .iter()
        .map(|d| Entry {
            path: d,
            data: None,
        })
        .collect();
    entries.extend(files.iter().map(|(p, d)| Entry {
        path: p,
        data: Some(d),
    }));
    build_card(64, &entries).unwrap()
}

/// A good terminal card whose UOS image seals `uos`.
fn terminal_card(uos: u32) -> Vec<u8> {
    card(&[
        ("RETROS.IMG", boot(5, 0x8000, v(0, 1, 0))),
        ("ROBCO/MFBOOT.SYS", boot(4, 0x20_0000, v(0, 1, 0))),
        ("ROBCO/UOS.SYS", boot(0, 0x40_0000, uos)),
        ("ROBCO/VERSIONS.TXT", versions_txt().into_bytes()),
        ("UOS/HOLO/STORY.HTP", text_item("Story")),
    ])
}

/// A good Pip-Boy card.
fn pipboy_card() -> Vec<u8> {
    card(&[
        ("PIPOS.IMG", boot(6, 0x8000, v(0, 1, 0))),
        ("PIPBOY/ROM1.ROM", rom(v(0, 1, 0))),
        ("PIPBOY/VERSIONS.TXT", versions_txt().into_bytes()),
        ("PIPBOY/HOLO/GAME.HTP", program("Game")),
    ])
}

/// One JSON line: its text and its value.
struct Line {
    raw: String,
    val: Value,
}

impl std::ops::Index<&str> for Line {
    type Output = Value;
    fn index(&self, key: &str) -> &Value {
        &self.val[key]
    }
}

/// The keys of the top object of a JSON line, in the order of its text.
/// `serde_json` sorts the keys of a map, so the order is read here.
fn raw_keys(raw: &str) -> Vec<String> {
    let mut keys = Vec::new();
    let (mut depth, mut in_str, mut escaped) = (0, false, false);
    let mut current = String::new();
    let mut last_str = None;
    for ch in raw.chars() {
        if in_str {
            if escaped {
                escaped = false;
                current.push(ch);
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_str = false;
                last_str = Some(std::mem::take(&mut current));
            } else {
                current.push(ch);
            }
            continue;
        }
        match ch {
            '"' => in_str = true,
            '{' | '[' => depth += 1,
            '}' | ']' => depth -= 1,
            ':' if depth == 1 => keys.extend(last_str.take()),
            _ => {}
        }
        if ch != '"' && ch != ':' {
            last_str = None;
        }
    }
    keys
}

/// The JSON lines of a run, each checked for the rules of every line:
/// one object, `v` first and 1, `kind` second.
fn lines(out: &Output) -> Vec<Line> {
    let s = text(&out.stdout);
    assert!(s.is_empty() || s.ends_with('\n'), "{s}");
    s.lines()
        .map(|l| {
            let val: Value = serde_json::from_str(l).unwrap();
            assert!(val.is_object(), "{l}");
            let k = raw_keys(l);
            assert_eq!(k[..2], ["v", "kind"], "{l}");
            assert_eq!(val["v"], 1, "{l}");
            Line {
                raw: l.to_owned(),
                val,
            }
        })
        .collect()
}

/// The keys of a line after `v` and `kind`, in order.
fn keys(line: &Line) -> Vec<String> {
    raw_keys(&line.raw).split_off(2)
}

/// Checks the shape of a `card check` run with `--json`: every line but
/// the last is a `verdict`, or the `error` line right before the
/// `result` line; the counts of the `result` line count the verdicts.
/// Returns the verdicts as `(check, subject, state)`.
fn shape(out: &Output) -> Vec<(String, String, String)> {
    assert!(out.stderr.is_empty(), "{}", text(&out.stderr));
    let all = lines(out);
    let exit = out.status.code().unwrap();
    let (result, rest) = all.split_last().unwrap();
    assert_eq!(result["kind"], "result");
    assert_eq!(
        keys(result),
        [
            "command", "ok", "exit", "chain", "held", "failed", "not_run"
        ]
    );
    assert_eq!(result["command"], "card check");
    assert_eq!(result["exit"], exit);
    assert_eq!(result["ok"], exit == 0);
    let verdicts = if exit == 0 {
        rest
    } else {
        let (error, verdicts) = rest.split_last().unwrap();
        assert_eq!(error["kind"], "error");
        assert_eq!(keys(error), ["code", "detail", "exit"]);
        assert_eq!(error["exit"], exit);
        verdicts
    };
    let mut got = Vec::new();
    let (mut held, mut failed, mut not_run) = (0, 0, 0);
    for l in verdicts {
        assert_eq!(l["kind"], "verdict", "{}", l.raw);
        assert_eq!(keys(l), ["check", "subject", "state", "detail"]);
        match l["state"].as_str().unwrap() {
            "held" => held += 1,
            "failed" => failed += 1,
            "not run" => not_run += 1,
            other => panic!("state {other}"),
        }
        got.push((
            l["check"].as_str().unwrap().to_owned(),
            l["subject"].as_str().unwrap().to_owned(),
            l["state"].as_str().unwrap().to_owned(),
        ));
    }
    assert_eq!(result["held"], held);
    assert_eq!(result["failed"], failed);
    assert_eq!(result["not_run"], not_run);
    got
}

fn row(check: &str, subject: &str, state: &str) -> (String, String, String) {
    (check.to_owned(), subject.to_owned(), state.to_owned())
}

/// The last line of a `--json` run.
fn result_line(out: &Output) -> Line {
    lines(out).pop().unwrap()
}

#[test]
fn a_good_terminal_card_holds_in_json() {
    let d = Scratch::new("term-json");
    let c = d.put("robco-terminal.img", &terminal_card(v(0, 1, 0)));
    let out = robco(&["card", "check", &c, "--json"]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        shape(&out),
        [
            row("layout", "", "held"),
            row("chain", "", "held"),
            row("image", "/RETROS.IMG", "held"),
            row("image", "/ROBCO/MFBOOT.SYS", "held"),
            row("image", "/ROBCO/UOS.SYS", "held"),
            row("image", "/UOS/HOLO/STORY.HTP", "held"),
            row("item", "/UOS/HOLO/STORY.HTP", "held"),
            row("firmware", "", "held"),
        ]
    );
    assert_eq!(result_line(&out)["chain"], "terminal");
}

#[test]
fn a_terminal_card_with_a_tape_folder_holds_in_json() {
    let d = Scratch::new("term-tape");
    let img = card(&[
        ("RETROS.IMG", boot(5, 0x8000, v(0, 1, 0))),
        ("ROBCO/MFBOOT.SYS", boot(4, 0x20_0000, v(0, 1, 0))),
        ("ROBCO/UOS.SYS", boot(0, 0x40_0000, v(0, 1, 0))),
        ("ROBCO/VERSIONS.TXT", versions_txt().into_bytes()),
        ("UOS/HOLO/STORY.HTP", text_item("Story")),
        ("UOS/HOLO/LOGS/DAY1.HTP", text_item("Day one")),
        ("UOS/HOLO/LOGS/DAY2.HTP", text_item("Day two")),
        ("UOS/HOLO/LOGS/TAPE.HTP", data_item(5, "Overseer logs")),
    ]);
    let c = d.put("robco-terminal.img", &img);
    let out = robco(&["card", "check", &c, "--json"]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        shape(&out),
        [
            row("layout", "", "held"),
            row("chain", "", "held"),
            row("image", "/RETROS.IMG", "held"),
            row("image", "/ROBCO/MFBOOT.SYS", "held"),
            row("image", "/ROBCO/UOS.SYS", "held"),
            row("image", "/UOS/HOLO/STORY.HTP", "held"),
            row("image", "/UOS/HOLO/LOGS/DAY1.HTP", "held"),
            row("image", "/UOS/HOLO/LOGS/DAY2.HTP", "held"),
            row("image", "/UOS/HOLO/LOGS/TAPE.HTP", "held"),
            row("item", "/UOS/HOLO/STORY.HTP", "held"),
            row("item", "/UOS/HOLO/LOGS/DAY1.HTP", "held"),
            row("item", "/UOS/HOLO/LOGS/DAY2.HTP", "held"),
            row("item", "/UOS/HOLO/LOGS/TAPE.HTP", "held"),
            row("firmware", "", "held"),
        ]
    );
    let label = lines(&out)
        .into_iter()
        .find(|l| l["check"] == "item" && l["subject"] == "/UOS/HOLO/LOGS/TAPE.HTP")
        .unwrap();
    assert_eq!(
        label["detail"],
        "kind label, title \"Overseer logs\", no icon"
    );
}

#[test]
fn a_good_pipboy_card_holds_in_json() {
    let d = Scratch::new("pip-json");
    let c = d.put("robco-pipboy.img", &pipboy_card());
    let out = robco(&["card", "check", "--json", &c]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        shape(&out),
        [
            row("layout", "", "held"),
            row("chain", "", "held"),
            row("image", "/PIPOS.IMG", "held"),
            row("image", "/PIPBOY/ROM1.ROM", "held"),
            row("image", "/PIPBOY/HOLO/GAME.HTP", "held"),
            row("item", "/PIPBOY/HOLO/GAME.HTP", "held"),
            row("firmware", "", "held"),
        ]
    );
    assert_eq!(result_line(&out)["chain"], "pipboy");
}

#[test]
fn a_good_card_in_text_names_each_check_and_the_counts() {
    let d = Scratch::new("text-ok");
    for (name, bytes, verdicts) in [
        ("t.img", terminal_card(v(0, 1, 0)), 8),
        ("p.img", pipboy_card(), 7),
    ] {
        let c = d.put(name, &bytes);
        let out = robco(&["card", "check", &c]);
        assert_eq!(out.status.code(), Some(0), "{name}");
        assert!(out.stderr.is_empty(), "{}", text(&out.stderr));
        let s = text(&out.stdout);
        assert!(!s.contains('{'), "{s}");
        let ls: Vec<&str> = s.lines().collect();
        assert_eq!(ls.len(), verdicts + 1, "{s}");
        assert!(ls[0].starts_with("layout"), "{s}");
        assert!(ls[2].contains("/") && ls[2].contains("held"), "{s}");
        assert_eq!(
            ls[verdicts],
            format!("{verdicts} held, 0 failed, 0 not run"),
            "{s}"
        );
    }
}

#[test]
fn one_failed_check_ends_with_card_failed() {
    let d = Scratch::new("fail");
    let c = d.put("bad.img", &terminal_card(v(0, 1, 1)));
    let m = d.put("suite.json", manifest().as_bytes());
    let out = robco(&["card", "check", &c, "--manifest", &m]);
    assert_eq!(out.status.code(), Some(1));
    let s = text(&out.stdout);
    assert!(
        s.lines()
            .any(|l| l.starts_with("version /ROBCO/UOS.SYS") && l.contains("failed")),
        "{s}"
    );
    assert_eq!(
        s.lines().last().unwrap(),
        "12 held, 1 failed, 0 not run",
        "{s}"
    );
    let e = text(&out.stderr);
    assert_eq!(e.lines().count(), 1, "{e}");
    assert_eq!(e, "card: failed: 1 check failed, 0 not run\n");
}

#[test]
fn a_failed_check_blocks_the_ones_after_it() {
    let d = Scratch::new("blocked");
    // A UOS image with a broken CRC fails `image`; its `version` line is
    // then `not run`.
    let mut uos = boot(0, 0x40_0000, v(0, 1, 0));
    uos[0x3C] ^= 0xFF;
    let bytes = card(&[
        ("RETROS.IMG", boot(5, 0x8000, v(0, 1, 0))),
        ("ROBCO/MFBOOT.SYS", boot(4, 0x20_0000, v(0, 1, 0))),
        ("ROBCO/UOS.SYS", uos),
        ("ROBCO/VERSIONS.TXT", versions_txt().into_bytes()),
    ]);
    let c = d.put("crc.img", &bytes);
    let m = d.put("suite.json", manifest().as_bytes());
    let out = robco(&["card", "check", &c, "--manifest", &m, "--json"]);
    assert_eq!(out.status.code(), Some(1));
    let got = shape(&out);
    assert!(
        got.contains(&row("image", "/ROBCO/UOS.SYS", "failed")),
        "{got:?}"
    );
    assert!(
        got.contains(&row("version", "/ROBCO/UOS.SYS", "not run")),
        "{got:?}"
    );
    let all = lines(&out);
    let error = &all[all.len() - 2];
    assert_eq!(error["code"], "card: failed");
    assert_eq!(error["detail"], "1 check failed, 1 not run");
}

#[test]
fn options_turn_their_checks_on() {
    let d = Scratch::new("opts");
    let bytes = terminal_card(v(0, 1, 0));
    let c = d.put("robco-terminal.img", &bytes);
    let m = d.put("suite.json", manifest().as_bytes());
    let sums = format!("{}  robco-terminal.img\n", sha256_hex(&bytes));
    let s = d.put("SHA256SUMS", sums.as_bytes());
    let checks = |args: &[&str]| -> Vec<String> {
        let mut all = vec!["card", "check", &c, "--json"];
        all.extend_from_slice(args);
        let out = robco(&all);
        assert_eq!(out.status.code(), Some(0), "{args:?}");
        shape(&out).into_iter().map(|(c, _, _)| c).collect()
    };
    let has = |got: &[String], name: &str| got.iter().any(|c| c == name);
    let none = checks(&[]);
    for name in ["manifest", "version", "commits", "sums"] {
        assert!(!has(&none, name), "{name}");
    }
    let with_m = checks(&["--manifest", &m]);
    for name in ["manifest", "version", "commits"] {
        assert!(has(&with_m, name), "{name}");
    }
    assert!(!has(&with_m, "sums"));
    let with_s = checks(&[&format!("--sums={s}")]);
    assert!(has(&with_s, "sums"));
    assert!(!has(&with_s, "manifest"));
}

#[test]
fn a_card_with_no_chain() {
    let d = Scratch::new("nochain");
    let bytes = card(&[("README.TXT", b"no stage".to_vec())]);
    let c = d.put("none.img", &bytes);
    let m = d.put("suite.json", manifest().as_bytes());
    let out = robco(&["card", "check", &c, "--manifest", &m, "--json"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        shape(&out),
        [
            row("layout", "", "held"),
            row("chain", "", "failed"),
            row("image", "", "not run"),
            row("item", "", "not run"),
            row("firmware", "", "held"),
            row("manifest", &m, "held"),
            row("version", "", "not run"),
            row("commits", "", "not run"),
        ]
    );
    assert_eq!(result_line(&out)["chain"], "");
}

#[test]
fn bytes_that_are_no_card_fail_layout_and_not_io() {
    let d = Scratch::new("nocard");
    let c = d.put("junk.img", b"no card at all");
    let out = robco(&["card", "check", &c]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).starts_with("card: failed: "));
}

#[test]
fn a_file_that_cannot_be_read_is_io_read() {
    let d = Scratch::new("io");
    let good = d.put("good.img", &terminal_card(v(0, 1, 0)));
    let gone = d.path("gone.img");
    let gone_m = d.path("gone.json");
    for args in [
        vec!["card", "check", gone.as_str()],
        vec![
            "card",
            "check",
            good.as_str(),
            "--manifest",
            gone_m.as_str(),
        ],
        vec!["card", "check", good.as_str(), "--sums", gone_m.as_str()],
    ] {
        let out = robco(&args);
        assert_eq!(out.status.code(), Some(9), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
        let e = text(&out.stderr);
        assert!(e.starts_with("io: read: "), "{e}");
        let missing = if args.len() == 3 { &gone } else { &gone_m };
        assert!(e.contains(missing.as_str()), "{e}");
        assert_eq!(e.lines().count(), 1, "{e}");

        let mut json = args.clone();
        json.push("--json");
        let out = robco(&json);
        assert_eq!(out.status.code(), Some(9));
        assert!(shape(&out).is_empty());
        let all = lines(&out);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0]["code"], "io: read");
        assert_eq!(all[1]["chain"], "");
    }
}

#[test]
fn every_wrong_command_line_is_usage() {
    let d = Scratch::new("usage");
    let c = d.put("c.img", &terminal_card(v(0, 1, 0)));
    let cases: Vec<Vec<&str>> = vec![
        vec!["card", "check"],
        vec!["card", "check", &c, &c],
        vec!["card", "check", &c, "--bogus"],
        vec!["card", "check", &c, "--index", "i.json"],
        vec!["card", "check", &c, "--manifest", "a", "--manifest", "b"],
        vec!["card", "check", &c, "--sums=a", "--sums", "b"],
        vec!["card", "check", &c, "--manifest"],
        vec!["card", "check", &c, "--manifest="],
        vec!["card", "check", &c, "--manifest", "--json"],
        vec!["card", "check", &c, "--json", "--json"],
    ];
    for args in &cases {
        let out = robco(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        if args.contains(&"--json") {
            assert!(shape(&out).is_empty(), "{args:?}");
            assert_eq!(lines(&out)[0]["code"], "usage", "{args:?}");
            continue;
        }
        assert!(out.stdout.is_empty(), "{args:?}");
        let e = text(&out.stderr);
        assert!(e.starts_with("usage: "), "{args:?}: {e}");
        assert_eq!(e.lines().count(), 1, "{e}");
    }
    // With --json the result line keeps every key of the command.
    let out = robco(&["card", "check", "--json"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(shape(&out).is_empty());
    let r = result_line(&out);
    assert_eq!(r["chain"], "");
    assert_eq!(r["held"], 0);
    // An option of `card boot` is unknown to `card check`.
    let out = robco(&["card", "check", &c, "--boot", "b.json", "--json"]);
    assert_eq!(out.status.code(), Some(2));
    let r = result_line(&out);
    assert_eq!(r["command"], "card check");
}

#[test]
fn a_card_after_double_dash_may_start_with_a_dash() {
    let d = Scratch::new("dash");
    d.put("-c.img", &terminal_card(v(0, 1, 0)));
    let out = robco_in(&d.0, &["card", "check", "--", "-c.img"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
}

/// The spec's example of the command, on a card the test builds: a
/// terminal card whose UOS image seals 0.1.1 where the manifest says
/// 0.1.0. The run is made in a folder that holds `cards/` and
/// `releases/`, so the paths are those of the example.
#[test]
fn the_example_of_the_spec() {
    let d = Scratch::new("example");
    let bytes = terminal_card(v(0, 1, 1));
    d.put("cards/robco-terminal.img", &bytes);
    d.put("releases/suite-2026.12.json", manifest().as_bytes());
    let sums = format!("{}  robco-terminal.img\n", sha256_hex(&bytes));
    d.put("cards/SHA256SUMS", sums.as_bytes());
    let out = robco_in(
        &d.0,
        &[
            "card",
            "check",
            "cards/robco-terminal.img",
            "--manifest",
            "releases/suite-2026.12.json",
            "--sums",
            "cards/SHA256SUMS",
            "--json",
        ],
    );
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        shape(&out),
        [
            row("layout", "", "held"),
            row("chain", "", "held"),
            row("image", "/RETROS.IMG", "held"),
            row("image", "/ROBCO/MFBOOT.SYS", "held"),
            row("image", "/ROBCO/UOS.SYS", "held"),
            row("image", "/UOS/HOLO/STORY.HTP", "held"),
            row("item", "/UOS/HOLO/STORY.HTP", "held"),
            row("firmware", "", "held"),
            row("manifest", "releases/suite-2026.12.json", "held"),
            row("version", "/RETROS.IMG", "held"),
            row("version", "/ROBCO/MFBOOT.SYS", "held"),
            row("version", "/ROBCO/UOS.SYS", "failed"),
            row("commits", "/ROBCO/VERSIONS.TXT", "held"),
            row("sums", "robco-terminal.img", "held"),
        ]
    );
    let all = lines(&out);
    let n = all.len();
    assert_eq!(
        all[n - 2].raw,
        r#"{"v":1,"kind":"error","code":"card: failed","detail":"1 check failed, 0 not run","exit":1}"#
    );
    assert_eq!(
        all[n - 1].raw,
        r#"{"v":1,"kind":"result","command":"card check","ok":false,"exit":1,"chain":"terminal","held":13,"failed":1,"not_run":0}"#
    );
    assert_eq!(all[1]["detail"], "terminal");
}

#[cfg(unix)]
#[test]
fn a_manifest_path_with_a_line_feed_stays_on_one_line() {
    let d = Scratch::new("lf-path");
    let c = d.put("t.img", &terminal_card(v(0, 1, 0)));
    let m = d.put("suite\n.json", manifest().as_bytes());
    let out = robco(&["card", "check", &c, "--manifest", &m]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let s = text(&out.stdout);
    let ls: Vec<&str> = s.lines().collect();
    // Eight checks, five from the manifest, and the counts.
    assert_eq!(ls.len(), 8 + 5 + 1, "{s}");
    let line = ls.iter().find(|l| l.starts_with("manifest")).unwrap();
    assert!(line.contains("suite\\n.json"), "{s}");
    let json = robco(&["card", "check", &c, "--manifest", &m, "--json"]);
    let got = lines(&json);
    let manifest = got.iter().find(|l| l["check"] == "manifest").unwrap();
    assert_eq!(manifest["subject"], m.as_str());
}

#[test]
fn a_title_with_a_control_character_stays_on_one_line() {
    let d = Scratch::new("ctl-title");
    let bytes = card(&[
        ("RETROS.IMG", boot(5, 0x8000, v(0, 1, 0))),
        ("ROBCO/MFBOOT.SYS", boot(4, 0x20_0000, v(0, 1, 0))),
        ("ROBCO/UOS.SYS", boot(0, 0x40_0000, v(0, 1, 0))),
        ("ROBCO/VERSIONS.TXT", versions_txt().into_bytes()),
        ("UOS/HOLO/STORY.HTP", text_item("A\nB\x1bC")),
    ]);
    let c = d.put("t.img", &bytes);
    let out = robco(&["card", "check", &c]);
    let s = text(&out.stdout);
    let ls: Vec<&str> = s.lines().collect();
    assert_eq!(ls.len(), 8 + 1, "{s}");
    assert!(s.contains("A\\nB\\u{1b}C"), "{s}");
    assert!(!s.contains('\x1b'), "{s}");
}
