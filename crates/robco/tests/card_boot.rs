// SPDX-License-Identifier: GPL-3.0-or-later

//! Runs `robco card boot` as a program, up to the start of QEMU. Each test
//! ends before a machine would start: no test starts QEMU, opens a port or
//! touches the network.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test file; a failed unwrap is a failed test"
)]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::Value;
use studio_sys::{Entry, PackOpts, SealOpts, build_card, rimg_pack};

const BOOT_JSON: &str = include_str!("../../studio-core/tests/fixtures/boot.json");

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
            "robco-card-boot-test-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        Self(d)
    }

    fn put(&self, name: &str, bytes: &[u8]) -> String {
        let p = self.0.join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, bytes).unwrap();
        p.to_str().unwrap().to_owned()
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_owned()
    }

    /// Adds a `qemu` tool of `version` for the running host to the cache.
    fn tool(&self, version: &str) {
        let host = studio_core::resolve::running_host().unwrap();
        let exe = if cfg!(windows) { ".exe" } else { "" };
        let dir = format!("cache/tools/qemu/{version}/{host}");
        self.put(&format!("{dir}/bin/qemu-system-arm{exe}"), b"");
        self.put(
            &format!("{dir}/.robco-archive"),
            format!("{}\n", "b".repeat(64)).as_bytes(),
        );
    }
}

fn robco(d: &Scratch, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_robco"))
        .args(args)
        .current_dir(&d.0)
        .env("ROBCO_CACHE", d.0.join("cache"))
        .output()
        .expect("robco runs")
}

fn text(b: &[u8]) -> String {
    String::from_utf8(b.to_vec()).unwrap().replace("\r\n", "\n")
}

/// A Pip-Boy card with its first-stage image alone.
fn pipboy_card() -> Vec<u8> {
    let image = rimg_pack(
        &[0u8; 64],
        &PackOpts {
            seal: SealOpts {
                image_version: Some(0x100),
                ..SealOpts::default()
            },
            magic: "BOOT",
            subtype: 6,
            load_addr: 0x8000,
            ..PackOpts::default()
        },
    )
    .unwrap();
    build_card(
        64,
        &[Entry {
            path: "PIPOS.IMG",
            data: Some(&image),
        }],
    )
    .unwrap()
}

/// A scratch with `sdk/boot.json`, its stub, `card.img` and a cache with
/// one `qemu` tool. Returns the card and the boot file.
fn layout(tag: &str) -> (Scratch, String, String) {
    let d = Scratch::new(tag);
    let boot = d.put("sdk/boot.json", BOOT_JSON.as_bytes());
    d.put("sdk/boot/fwstub.bin", b"stub");
    let card = d.put("card.img", &pipboy_card());
    d.tool("10.1.0-1");
    (d, card, boot)
}

/// The keys of the top object of a JSON line, in the order of its text.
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

/// Checks every rule of the lines of a `--json` run that failed with
/// `code` and `exit`: nothing on standard error, `v` and `kind` first,
/// the keys of each kind in the spec's order, one `error` line right
/// before the `result` line, and counts that count the verdicts. Returns
/// each line but the last two as `kind` and its words.
fn shape(out: &Output, code: &str, exit: i32) -> Vec<String> {
    assert!(out.stderr.is_empty(), "{}", text(&out.stderr));
    assert_eq!(out.status.code(), Some(exit), "{}", text(&out.stdout));
    let s = text(&out.stdout);
    assert!(s.ends_with('\n'));
    let lines: Vec<(Vec<String>, Value)> = s
        .lines()
        .map(|l| {
            let keys = raw_keys(l);
            assert_eq!(keys[..2], ["v", "kind"], "{l}");
            let v: Value = serde_json::from_str(l).unwrap();
            assert_eq!(v["v"], 1);
            (keys[2..].to_vec(), v)
        })
        .collect();
    let (result, rest) = lines.split_last().unwrap();
    let (error, rest) = rest.split_last().unwrap();
    assert_eq!(result.1["kind"], "result");
    assert_eq!(
        result.0,
        [
            "command", "ok", "exit", "chain", "board", "held", "failed", "not_run", "ms"
        ]
    );
    assert_eq!(result.1["exit"], exit);
    assert_eq!(result.1["ok"], false);
    assert_eq!(error.1["kind"], "error");
    assert_eq!(error.0, ["code", "detail", "exit"]);
    assert_eq!(error.1["code"], code);
    assert_eq!(error.1["exit"], exit);
    let mut counts = [0u64; 3];
    let mut got = Vec::new();
    for (keys, v) in rest {
        let kind = v["kind"].as_str().unwrap();
        match kind {
            "verdict" => {
                assert_eq!(keys, &["check", "subject", "state", "detail"]);
                let state = v["state"].as_str().unwrap();
                counts[["held", "failed", "not run"]
                    .iter()
                    .position(|s| *s == state)
                    .unwrap()] += 1;
                got.push(
                    format!("verdict {} {} {state}", v["check"], v["subject"]).replace('"', ""),
                );
            }
            "step" => {
                assert_eq!(keys, &["step", "item", "state"]);
                got.push(
                    format!("step {} {} {}", v["step"], v["item"], v["state"]).replace('"', ""),
                );
            }
            other => panic!("a {other} line before QEMU"),
        }
    }
    assert_eq!(result.1["held"], counts[0]);
    assert_eq!(result.1["failed"], counts[1]);
    assert_eq!(result.1["not_run"], counts[2]);
    assert_eq!(result.1["ms"], 0);
    assert_eq!(result.1["command"], "card boot");
    got
}

fn result(out: &Output) -> Value {
    serde_json::from_str(text(&out.stdout).lines().last().unwrap()).unwrap()
}

const CARD_HELD: [&str; 3] = [
    "verdict layout  held",
    "verdict chain  held",
    "verdict image /PIPOS.IMG held",
];

#[test]
fn every_wrong_command_line_is_usage() {
    let d = Scratch::new("usage");
    let cases: &[&[&str]] = &[
        &["card", "boot", "--json"],
        &["card", "boot", "c.img", "--json"],
        &["card", "boot", "c.img", "--boot", "--json"],
        &[
            "card",
            "boot",
            "c.img",
            "--boot",
            "b",
            "--timeout",
            "0",
            "--json",
        ],
        &[
            "card",
            "boot",
            "c.img",
            "--boot",
            "b",
            "--timeout=3601",
            "--json",
        ],
        &[
            "card", "boot", "c.img", "--boot", "b", "--input", "--input", "--json",
        ],
        &["card", "boot", "c.img", "d.img", "--boot", "b", "--json"],
        &[
            "card", "boot", "c.img", "--boot", "b", "--sums", "s", "--json",
        ],
    ];
    for args in cases {
        let out = robco(&d, args);
        assert!(shape(&out, "usage", 2).is_empty(), "{args:?}");
        let r = result(&out);
        assert_eq!(r["chain"], "");
        assert_eq!(r["board"], "");
    }
}

#[test]
fn usage_without_json_is_one_line_on_standard_error() {
    let d = Scratch::new("usage-text");
    let out = robco(&d, &["card", "boot", "c.img"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    let e = text(&out.stderr);
    assert_eq!(e.lines().count(), 1);
    assert!(e.starts_with("usage: "), "{e}");
}

#[test]
fn a_relative_cache_is_cache_path() {
    let (_d, card, boot) = layout("cache");
    let out = Command::new(env!("CARGO_BIN_EXE_robco"))
        .args(["card", "boot", &card, "--boot", &boot, "--json"])
        .env("ROBCO_CACHE", "relative/cache")
        .output()
        .unwrap();
    assert!(shape(&out, "cache: path", 4).is_empty());
}

#[test]
fn a_boot_file_that_does_not_exist_is_io_read() {
    let (d, card, _) = layout("noboot");
    let missing = d.path("sdk/none.json");
    let out = robco(&d, &["card", "boot", &card, "--boot", &missing, "--json"]);
    assert!(shape(&out, "io: read", 9).is_empty());
}

#[test]
fn a_boot_file_that_is_no_json_is_package_manifest() {
    let (d, card, _) = layout("badboot");
    let boot = d.put("sdk/boot.json", b"[1, 2");
    let out = robco(&d, &["card", "boot", &card, "--boot", &boot, "--json"]);
    assert!(shape(&out, "package: manifest", 4).is_empty());
}

#[test]
fn a_board_the_file_does_not_list_is_run_board_before_the_card() {
    let (d, _, boot) = layout("board");
    let card = d.path("not-there.img");
    let out = robco(
        &d,
        &[
            "card",
            "boot",
            &card,
            "--boot",
            &boot,
            "--board=raspi9",
            "--json",
        ],
    );
    assert!(shape(&out, "run: board", 3).is_empty());
}

#[test]
fn a_card_that_cannot_be_read_is_io_read() {
    let (d, _, boot) = layout("nocard");
    let card = d.path("not-there.img");
    let out = robco(&d, &["card", "boot", &card, "--boot", &boot, "--json"]);
    assert!(shape(&out, "io: read", 9).is_empty());
}

#[test]
fn a_card_that_is_no_card_fails_and_starts_nothing() {
    let (d, _, boot) = layout("junk");
    let card = d.put("junk.img", b"no card");
    let out = robco(
        &d,
        &["card", "boot", &card, "--boot", &boot, "--input", "--json"],
    );
    assert_eq!(
        shape(&out, "boot: failed", 1),
        [
            "verdict layout  failed",
            "verdict chain  not run",
            "verdict image  not run",
            "verdict stage  not run",
            "verdict end  not run",
            "verdict marker  not run",
            "verdict clean  not run",
            "verdict input  not run",
        ]
    );
    let r = result(&out);
    assert_eq!(r["chain"], "");
    assert_eq!(r["board"], "");
}

#[test]
fn a_cache_with_no_qemu_tool_is_no_tool_after_the_card() {
    let (d, card, boot) = layout("notool");
    fs::remove_dir_all(d.0.join("cache/tools")).unwrap();
    let out = robco(&d, &["card", "boot", &card, "--boot", &boot, "--json"]);
    assert_eq!(shape(&out, "sdk: no tool", 4), CARD_HELD);
    let r = result(&out);
    assert_eq!(r["chain"], "pipboy");
    assert_eq!(r["board"], "raspi0");
}

#[test]
fn a_cache_with_two_qemu_tools_is_no_tool() {
    let (d, card, boot) = layout("twotools");
    d.tool("10.2.0-1");
    let out = robco(&d, &["card", "boot", &card, "--boot", &boot, "--json"]);
    assert_eq!(shape(&out, "sdk: no tool", 4), CARD_HELD);
}

#[test]
fn a_board_left_out_of_the_file_is_run_board_after_the_card() {
    let (d, card, _) = layout("noboard");
    let mut json: Value = serde_json::from_str(BOOT_JSON).unwrap();
    json["boards"].as_object_mut().unwrap().remove("raspi0");
    let boot = d.put("sdk/boot.json", json.to_string().as_bytes());
    let out = robco(&d, &["card", "boot", &card, "--boot", &boot, "--json"]);
    assert_eq!(shape(&out, "run: board", 3), CARD_HELD);
    assert_eq!(result(&out)["board"], "");
}

#[test]
fn a_missing_stub_is_package_manifest() {
    let (d, card, boot) = layout("nostub");
    fs::remove_file(d.0.join("sdk/boot/fwstub.bin")).unwrap();
    let out = robco(
        &d,
        &[
            "card", "boot", &card, "--boot", &boot, "--board", "raspi1ap", "--json",
        ],
    );
    assert_eq!(shape(&out, "package: manifest", 4), CARD_HELD);
    assert_eq!(result(&out)["board"], "raspi1ap");
}

#[test]
fn a_missing_program_is_tool_program() {
    let (d, card, boot) = layout("noprogram");
    let host = studio_core::resolve::running_host().unwrap();
    let exe = if cfg!(windows) { ".exe" } else { "" };
    fs::remove_file(d.0.join(format!(
        "cache/tools/qemu/10.1.0-1/{host}/bin/qemu-system-arm{exe}"
    )))
    .unwrap();
    let out = robco(&d, &["card", "boot", &card, "--boot", &boot, "--json"]);
    assert_eq!(shape(&out, "tool: program", 4), CARD_HELD);
}

#[test]
fn without_json_the_verdicts_are_text_and_the_error_one_line() {
    let (d, card, boot) = layout("text");
    fs::remove_file(d.0.join("sdk/boot/fwstub.bin")).unwrap();
    let out = robco(&d, &["card", "boot", &card, "--boot", &boot]);
    assert_eq!(out.status.code(), Some(4));
    assert_eq!(
        text(&out.stdout),
        "layout: held\nchain: held, pipboy\nimage /PIPOS.IMG: held\n3 held, 0 failed, 0 not run\n"
    );
    let e = text(&out.stderr);
    assert_eq!(e.lines().count(), 1);
    assert!(e.starts_with("package: manifest: "), "{e}");
}
