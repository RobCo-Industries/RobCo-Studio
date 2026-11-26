// SPDX-License-Identifier: GPL-3.0-or-later

//! Runs `robco sdk install` and `robco sdk list` as a program, against a
//! local index and a cache in a temporary folder. Each test makes its own
//! small archives. No test touches the network.
//!
//! The two examples of "Examples" in RobCo-Core `docs/spec/STUDIO_CLI.md`
//! are copied below and must equal the program's output, line for line,
//! with `linux-x64` read as the running host.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test file; a failed unwrap is a failed test"
)]

use std::fs;
use std::io::{Cursor, Write};
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

use std::time::Duration;

use robco::Net;
use serde_json::{Value, json};
use studio_core::codes;
use studio_core::install::{self, LocalFiles, Pin, sha256_hex};
use studio_core::resolve::index::{self, IndexSource};
use studio_net::Https;
use studio_net::testing::{self, Pki, Server};
use zip::write::SimpleFileOptions;

/// `robco sdk install pipos@1.4 --index index.json --json`, on Linux, with
/// `gcc` already in the cache.
const EXAMPLE_INSTALL: &str = r#"{"v":1,"kind":"step","step":"resolve","item":"","state":"start"}
{"v":1,"kind":"step","step":"resolve","item":"","state":"done"}
{"v":1,"kind":"step","step":"download","item":"pipos@1.4.0","state":"start"}
{"v":1,"kind":"step","step":"download","item":"pipos@1.4.0","state":"done"}
{"v":1,"kind":"step","step":"verify","item":"pipos@1.4.0","state":"start"}
{"v":1,"kind":"step","step":"verify","item":"pipos@1.4.0","state":"done"}
{"v":1,"kind":"step","step":"install","item":"pipos@1.4.0","state":"start"}
{"v":1,"kind":"step","step":"install","item":"pipos@1.4.0","state":"done"}
{"v":1,"kind":"step","step":"install","item":"gcc@15.2.1-1.1/linux-x64","state":"skip"}
{"v":1,"kind":"step","step":"download","item":"qemu@10.1.2/linux-x64","state":"start"}
{"v":1,"kind":"step","step":"download","item":"qemu@10.1.2/linux-x64","state":"done"}
{"v":1,"kind":"step","step":"verify","item":"qemu@10.1.2/linux-x64","state":"start"}
{"v":1,"kind":"step","step":"verify","item":"qemu@10.1.2/linux-x64","state":"done"}
{"v":1,"kind":"step","step":"install","item":"qemu@10.1.2/linux-x64","state":"start"}
{"v":1,"kind":"step","step":"install","item":"qemu@10.1.2/linux-x64","state":"done"}
{"v":1,"kind":"result","command":"sdk install","ok":true,"exit":0,"packages":[{"name":"pipos","version":"1.4.0","state":"installed"}],"tools":[{"name":"gcc","version":"15.2.1-1.1","host":"linux-x64","state":"present"},{"name":"qemu","version":"10.1.2","host":"linux-x64","state":"installed"}]}
"#;

/// `robco sdk list --json`, after that.
const EXAMPLE_LIST: &str = r#"{"v":1,"kind":"item","type":"package","name":"pipos","version":"1.4.0","host":"","installed":true,"offered":false}
{"v":1,"kind":"item","type":"tool","name":"gcc","version":"15.2.1-1.1","host":"linux-x64","installed":true,"offered":false}
{"v":1,"kind":"item","type":"tool","name":"qemu","version":"10.1.2","host":"linux-x64","installed":true,"offered":false}
{"v":1,"kind":"result","command":"sdk list","ok":true,"exit":0,"count":3}
"#;

fn host() -> &'static str {
    studio_core::resolve::running_host().expect("a host the index names")
}

/// An example with `linux-x64` read as the running host.
fn on_host(example: &str) -> String {
    example.replace("linux-x64", host())
}

fn opts() -> SimpleFileOptions {
    SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)
}

/// The spec's example of `flags.json`.
const FLAGS: &[u8] = include_bytes!("../../studio-core/tests/fixtures/flags.json");
/// `boot.json` as RobCo-Core's harness writes it for the four boards.
const BOOT: &[u8] = include_bytes!("../../studio-core/tests/fixtures/boot.json");

/// The `licences` of "Licences of pipos".
fn pipos_licences() -> Value {
    json!([
        {"paths": [""], "spdx": "MIT"},
        {"paths": ["boot/PIPOS.IMG", "boot/pipos.elf"], "spdx": "MIT AND LicenseRef-FatFs AND LicenseRef-Fixedsys-Excelsior"}
    ])
}

/// The files of "Layout of pipos", `sdk.json` aside.
const FILES: &[(&str, &[u8])] = &[
    ("LICENSES/LicenseRef-FatFs.txt", b"FatFs licence text\n"),
    (
        "LICENSES/LicenseRef-Fixedsys-Excelsior.txt",
        b"Font terms\n",
    ),
    ("LICENSES/MIT.txt", b"MIT licence text\n"),
    ("boot.json", BOOT),
    ("boot/PIPOS.CFG", b"cfg\n"),
    ("boot/PIPOS.IMG", b"img\n"),
    ("boot/RUNNER.ROM", b"rom\n"),
    ("boot/config.txt", b"config\n"),
    ("boot/fwstub.bin", b"stub\n"),
    ("boot/pipos.elf", b"elf\n"),
    ("docs/API.md", b"api\n"),
    ("flags.json", FLAGS),
    ("include/pipos/abi.h", b"h\n"),
    ("include/pipos/crc32.h", b"h\n"),
    ("include/pipos/crt0.h", b"h\n"),
    ("include/pipos/heap.h", b"h\n"),
    ("include/pipos/ini.h", b"h\n"),
    ("include/pipos/pip.h", b"h\n"),
    ("include/pipos/printf.h", b"h\n"),
    ("include/pipos/selftest.h", b"h\n"),
    ("include/pipos/string.h", b"h\n"),
    ("include/pipos/syscall.h", b"h\n"),
    ("lib/crt0.S", b"s\n"),
    ("lib/holotape.ld", b"ld\n"),
    ("lib/libpip.a", b"a\n"),
    ("lib/rom.ld", b"ld\n"),
];

/// The `sdk.json` of `pipos` 1.4.0. `qemu` is the version it names.
fn sdk_json(qemu: &str) -> Value {
    let files: Vec<Value> = FILES
        .iter()
        .map(|(p, b)| json!({"path": p, "size": b.len(), "sha256": sha256_hex(b)}))
        .collect();
    json!({
        "format": 1,
        "name": "pipos",
        "version": "1.4.0",
        "abi": "1.4",
        "built_from": [
            {"repo": "Pip-OS", "commit": "1111111111111111111111111111111111111111"},
            {"repo": "RobCo-Core", "commit": "2222222222222222222222222222222222222222"}
        ],
        "formats": {"rimg": 1, "flags": 1, "boot": 1, "runner": 1},
        "requires": [],
        "tools": [
            {"name": "gcc", "version": "15.2.1-1.1"},
            {"name": "qemu", "version": qemu}
        ],
        "firmware": {
            "repo": "raspberrypi/firmware",
            "tag": "1.20260915",
            "commit": "6f0881cba8bea8ec24956a5718714730e9936ec5",
            "base_url": "https://raw.githubusercontent.com/raspberrypi/firmware/6f0881cba8bea8ec24956a5718714730e9936ec5/boot",
            "files": [
                {"name": "bootcode.bin", "sha256": "4245ec23b58158dc3e55f3e065eb4ecc0c0705d76c8db506e9f824941feee32e"},
                {"name": "start.elf", "sha256": "32f990801e7765bae6fe5cb940ba5eeff02dd0dac8dc5474db5b3fd345281790"},
                {"name": "fixup.dat", "sha256": "7853f2b51e4489f8b3ce6f9c52fd0afdda38c7383961524e0883d34afcb4827b"}
            ]
        },
        "licences": pipos_licences(),
        "files": files
    })
}

/// A package zip: `sdk.json`, the files, then each entry of `extra`.
fn package_zip(sdk: &Value, extra: &[(&str, &[u8])]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    z.start_file("sdk.json", opts()).unwrap();
    z.write_all(sdk.to_string().as_bytes()).unwrap();
    for (name, bytes) in FILES.iter().chain(extra) {
        z.start_file(*name, opts()).unwrap();
        z.write_all(bytes).unwrap();
    }
    z.finish().unwrap().into_inner()
}

/// A tool zip with the folder `<root>/bin/` and nothing real in it, or
/// with no `bin/` when `bin` is false.
fn tool_zip(root: &str, bin: bool) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let dir = if bin { "bin/" } else { "lib/" };
    let path = if root.is_empty() {
        dir.to_owned()
    } else {
        format!("{root}/{dir}")
    };
    z.add_directory(path, opts()).unwrap();
    z.finish().unwrap().into_inner()
}

/// A test folder: `index.json` and its archives, and `cache/`. Removed on
/// drop.
struct Fixture {
    dir: PathBuf,
    index: Value,
}

impl Fixture {
    /// The archives of the examples, and an index that lists them for the
    /// running host.
    fn new(name: &str) -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "robco-sdk-{}-{}-{name}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("archives")).unwrap();
        let mut f = Self {
            dir,
            index: Value::Null,
        };
        let pkg = package_zip(&sdk_json("10.1.2"), &[]);
        let gcc = tool_zip("", true);
        let qemu = tool_zip("qemu-10.1.2", true);
        f.put("archives/pipos-1.4.0.zip", &pkg);
        f.put("archives/gcc.zip", &gcc);
        f.put("archives/qemu.zip", &qemu);
        let archive = |url: &str, b: &[u8], root: &str| json!({"url": url, "size": b.len(), "sha256": sha256_hex(b), "root": root});
        let mut gcc_archives = serde_json::Map::new();
        gcc_archives.insert(host().to_owned(), archive("archives/gcc.zip", &gcc, ""));
        let mut qemu_archives = serde_json::Map::new();
        qemu_archives.insert(
            host().to_owned(),
            archive("archives/qemu.zip", &qemu, "qemu-10.1.2"),
        );
        f.index = json!({
            "format": 1,
            "packages": [{
                "name": "pipos",
                "version": "1.4.0",
                "abi": "1.4",
                "requires": [],
                "tools": [
                    {"name": "gcc", "version": "15.2.1-1.1"},
                    {"name": "qemu", "version": "10.1.2"}
                ],
                "formats": {"rimg": 1, "flags": 1, "boot": 1, "runner": 1},
                "url": "archives/pipos-1.4.0.zip",
                "size": pkg.len(),
                "sha256": sha256_hex(&pkg)
            }],
            "tools": [
                {"name": "gcc", "version": "15.2.1-1.1", "archives": gcc_archives},
                {"name": "qemu", "version": "10.1.2", "archives": qemu_archives}
            ]
        });
        f.write_index();
        f
    }

    fn put(&self, rel: &str, bytes: &[u8]) {
        fs::write(self.dir.join(rel), bytes).unwrap();
    }

    fn write_index(&self) {
        self.put("index.json", self.index.to_string().as_bytes());
    }

    /// Replaces an archive and the size and hash its index entry gives.
    fn replace_package(&mut self, bytes: &[u8]) {
        self.put("archives/pipos-1.4.0.zip", bytes);
        let p = &mut self.index["packages"][0];
        p["size"] = json!(bytes.len());
        p["sha256"] = json!(sha256_hex(bytes));
        self.write_index();
    }

    fn qemu_archive(&mut self) -> &mut Value {
        &mut self.index["tools"][1]["archives"][host()]
    }

    fn cache(&self) -> PathBuf {
        self.dir.join("cache")
    }

    /// Runs `robco` in the fixture folder with the cache of the fixture.
    fn robco(&self, args: &[&str]) -> Output {
        self.robco_with(args, Some(self.cache().as_os_str()))
    }

    /// Runs `robco` with only the variables it needs: `ROBCO_CACHE` when
    /// given, and on Windows the system root.
    fn robco_with(&self, args: &[&str], cache: Option<&std::ffi::OsStr>) -> Output {
        let mut c = Command::new(env!("CARGO_BIN_EXE_robco"));
        c.args(args).current_dir(&self.dir).env_clear();
        if let Some(cache) = cache {
            c.env("ROBCO_CACHE", cache);
        }
        if let Some(root) = std::env::var_os("SYSTEMROOT") {
            c.env("SYSTEMROOT", root);
        }
        c.output().expect("robco runs")
    }

    /// Puts the `gcc` archive into the cache, as an earlier install did.
    fn gcc_in_cache(&self) {
        let idx = index::parse(self.index.to_string().as_bytes(), IndexSource::Local).unwrap();
        let gcc = &idx.tools[0];
        install::tool(
            &self.cache(),
            "gcc",
            &gcc.version,
            host(),
            &gcc.archives[host()],
            &LocalFiles {
                base: self.dir.clone(),
            },
            Pin::Index,
        )
        .unwrap();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn text(b: &[u8]) -> String {
    String::from_utf8(b.to_vec()).unwrap()
}

fn install_json(f: &Fixture) -> Output {
    f.robco(&[
        "sdk",
        "install",
        "pipos@1.4",
        "--index",
        "index.json",
        "--json",
    ])
}

#[test]
fn sdk_install_example_output() {
    let f = Fixture::new("install-example");
    f.gcc_in_cache();
    let out = install_json(&f);
    assert_eq!(text(&out.stdout), on_host(EXAMPLE_INSTALL));
    assert!(out.stderr.is_empty());
    assert_eq!(out.status.code(), Some(0));

    // The package and both tools are in the cache, `bin/` right under each
    // tool folder.
    let cache = f.cache();
    assert!(cache.join("packages/pipos/1.4.0/flags.json").is_file());
    assert!(
        cache
            .join(format!("tools/gcc/15.2.1-1.1/{}/bin", host()))
            .is_dir()
    );
    assert!(
        cache
            .join(format!("tools/qemu/10.1.2/{}/bin", host()))
            .is_dir()
    );
}

#[test]
fn sdk_list_example_output() {
    let f = Fixture::new("list-example");
    f.gcc_in_cache();
    assert_eq!(install_json(&f).status.code(), Some(0));
    let out = f.robco(&["sdk", "list", "--json"]);
    assert_eq!(text(&out.stdout), on_host(EXAMPLE_LIST));
    assert!(out.stderr.is_empty());
    assert_eq!(out.status.code(), Some(0));
}

#[test]
fn sdk_install_twice_skips_everything() {
    let f = Fixture::new("twice");
    assert_eq!(install_json(&f).status.code(), Some(0));
    let out = install_json(&f);
    assert_eq!(out.status.code(), Some(0));
    let h = host();
    let want = format!(
        r#"{{"v":1,"kind":"step","step":"resolve","item":"","state":"start"}}
{{"v":1,"kind":"step","step":"resolve","item":"","state":"done"}}
{{"v":1,"kind":"step","step":"install","item":"pipos@1.4.0","state":"skip"}}
{{"v":1,"kind":"step","step":"install","item":"gcc@15.2.1-1.1/{h}","state":"skip"}}
{{"v":1,"kind":"step","step":"install","item":"qemu@10.1.2/{h}","state":"skip"}}
{{"v":1,"kind":"result","command":"sdk install","ok":true,"exit":0,"packages":[{{"name":"pipos","version":"1.4.0","state":"present"}}],"tools":[{{"name":"gcc","version":"15.2.1-1.1","host":"{h}","state":"present"}},{{"name":"qemu","version":"10.1.2","host":"{h}","state":"present"}}]}}
"#
    );
    assert_eq!(text(&out.stdout), want);

    // Without --json: one plain line per item, nothing on standard error.
    let out = f.robco(&["sdk", "install", "pipos@1.4", "--index=index.json"]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        text(&out.stdout).replace("\r\n", "\n"),
        format!(
            "package pipos 1.4.0 present\ntool gcc 15.2.1-1.1 {h} present\ntool qemu 10.1.2 {h} present\n"
        )
    );
    assert!(out.stderr.is_empty());
}

#[test]
fn sdk_list_with_index_marks_what_is_offered() {
    let f = Fixture::new("list-index");
    let h = host();
    let out = f.robco(&["sdk", "list", "--index", "index.json", "--json"]);
    assert_eq!(out.status.code(), Some(0));
    let want = format!(
        r#"{{"v":1,"kind":"item","type":"package","name":"pipos","version":"1.4.0","host":"","installed":false,"offered":true}}
{{"v":1,"kind":"item","type":"tool","name":"gcc","version":"15.2.1-1.1","host":"{h}","installed":false,"offered":true}}
{{"v":1,"kind":"item","type":"tool","name":"qemu","version":"10.1.2","host":"{h}","installed":false,"offered":true}}
{{"v":1,"kind":"result","command":"sdk list","ok":true,"exit":0,"count":3}}
"#
    );
    assert_eq!(text(&out.stdout), want);

    // An empty cache without --index lists nothing.
    let out = f.robco(&["sdk", "list"]);
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stdout.is_empty() && out.stderr.is_empty());

    let out = f.robco(&["sdk", "list", "--index", "index.json"]);
    assert_eq!(
        text(&out.stdout).replace("\r\n", "\n"),
        format!(
            "package pipos 1.4.0 offered\ntool gcc 15.2.1-1.1 {h} offered\ntool qemu 10.1.2 {h} offered\n"
        )
    );
}

/// Runs a refused command line twice, without and with `--json`, and checks
/// the exit code of `code`, the one error line and the streams.
fn refused(f: &Fixture, args: &[&str], code: &str, cache: Option<&std::ffi::OsStr>) {
    let exit = i32::from(codes::exit_code(code).unwrap());
    let cache = cache.or(Some(f.cache().as_os_str())).map(|c| c.to_owned());

    let out = f.robco_with(args, cache.as_deref());
    assert_eq!(
        out.status.code(),
        Some(exit),
        "{args:?}: {}",
        text(&out.stderr)
    );
    assert!(out.stdout.is_empty(), "{args:?}: {}", text(&out.stdout));
    let err = text(&out.stderr);
    let lines: Vec<&str> = err.lines().collect();
    assert_eq!(lines.len(), 1, "{args:?}: {err}");
    assert!(
        lines[0].starts_with(&format!("{code}: ")),
        "{args:?}: {err}"
    );

    let mut json_args = args.to_vec();
    json_args.push("--json");
    let out = f.robco_with(&json_args, cache.as_deref());
    assert_eq!(out.status.code(), Some(exit), "{json_args:?}");
    assert!(out.stderr.is_empty(), "{json_args:?}");
    let stdout = text(&out.stdout);
    let lines: Vec<Value> = stdout
        .split_terminator('\n')
        .map(|l| serde_json::from_str(l).expect("one object per line"))
        .collect();
    let errors: Vec<&Value> = lines.iter().filter(|l| l["kind"] == "error").collect();
    assert_eq!(errors.len(), 1, "{stdout}");
    let n = lines.len();
    assert_eq!(lines[n - 2]["kind"], "error", "{stdout}");
    assert_eq!(lines[n - 2]["code"], code, "{stdout}");
    assert_eq!(lines[n - 2]["exit"], exit, "{stdout}");
    assert_eq!(lines[n - 1]["kind"], "result", "{stdout}");
    assert_eq!(lines[n - 1]["ok"], false, "{stdout}");
    assert_eq!(lines[n - 1]["exit"], exit, "{stdout}");
    assert!(
        !lines.iter().any(|l| l["kind"] == "item"),
        "a failed list writes no item line: {stdout}"
    );
}

const INSTALL: &[&str] = &["sdk", "install", "pipos@1.4", "--index", "index.json"];

#[test]
fn sdk_refuses_wrong_command_lines() {
    let f = Fixture::new("usage");
    for args in [
        &["sdk"][..],
        &["sdk", "remove", "pipos"],
        &["sdk", "doctor"],
        &["sdk", "install"],
        &["sdk", "install", "pipos@1"],
        &["sdk", "install", "pipos", "extra", "--index", "index.json"],
        &["sdk", "list", "--index"],
        &["sdk", "list", "--index", "a", "--index=b"],
        &["sdk", "list", "--bogus"],
    ] {
        refused(&f, args, "usage", None);
    }
}

#[test]
fn sdk_refuses_a_relative_cache() {
    let f = Fixture::new("cache");
    refused(&f, INSTALL, "cache: path", Some("rel/cache".as_ref()));
    refused(
        &f,
        &["sdk", "list"],
        "cache: path",
        Some("rel/cache".as_ref()),
    );
}

#[test]
fn sdk_refuses_bad_index_locations() {
    let f = Fixture::new("location");
    refused(&f, &["sdk", "install", "pipos"], "index: location", None);
    refused(
        &f,
        &["sdk", "install", "pipos", "--index", "http://x/i.json"],
        "index: location",
        None,
    );
    refused(
        &f,
        &["sdk", "list", "--index", "ftp://x/i.json"],
        "index: location",
        None,
    );
    refused(
        &f,
        &["sdk", "install", "pipos", "--index", "none.json"],
        "index: read",
        None,
    );
    refused(
        &f,
        &["sdk", "list", "--index", "none.json"],
        "index: read",
        None,
    );
    // Nothing answers on port 1 of this machine: the index cannot be
    // fetched.
    refused(
        &f,
        &[
            "sdk",
            "install",
            "pipos",
            "--index",
            "https://127.0.0.1:1/i.json",
        ],
        "index: read",
        None,
    );
}

#[test]
fn sdk_refuses_a_bad_index() {
    type Change = fn(&mut Value);
    let cases: &[(&str, Change)] = &[
        ("index: format", |i| i["format"] = json!(2)),
        ("index: entry", |i| {
            i["packages"][0]["sha256"] = json!("A".repeat(64));
        }),
        ("index: duplicate", |i| {
            let p = i["packages"][0].clone();
            i["packages"].as_array_mut().unwrap().push(p);
        }),
        ("sdk: no tool", |i| {
            i["tools"][1]["version"] = json!("10.1.3")
        }),
        ("index: host", |i| {
            let a = i["tools"][1]["archives"].as_object_mut().unwrap();
            let v = a.remove(host()).unwrap();
            a.insert("other-host".to_owned(), v);
        }),
        ("package: format", |i| {
            i["packages"][0]["formats"]["rimg"] = json!(99);
        }),
    ];
    for (code, change) in cases {
        let mut f = Fixture::new("index");
        change(&mut f.index);
        f.write_index();
        let args: &[&str] = if *code == "package: format" {
            &["sdk", "install", "pipos@1.4.0", "--index", "index.json"]
        } else {
            INSTALL
        };
        refused(&f, args, code, None);
    }

    let f = Fixture::new("syntax");
    f.put("index.json", b"not json");
    refused(&f, INSTALL, "index: syntax", None);
    refused(
        &f,
        &["sdk", "list", "--index", "index.json"],
        "index: syntax",
        None,
    );
}

#[test]
fn sdk_refuses_what_the_index_does_not_list() {
    let f = Fixture::new("no-package");
    for argument in ["gcc", "pipos@2.0", "pipos@1.4.1", "nothing"] {
        refused(
            &f,
            &["sdk", "install", argument, "--index", "index.json"],
            "sdk: no package",
            None,
        );
    }
}

#[test]
fn sdk_refuses_bad_archives() {
    // A package archive that does not match its hash.
    let mut f = Fixture::new("package-hash");
    f.index["packages"][0]["sha256"] = json!("0".repeat(64));
    f.write_index();
    refused(&f, INSTALL, "package: hash", None);

    // A package archive with a record entry.
    let mut f = Fixture::new("package-archive");
    f.replace_package(&package_zip(
        &sdk_json("10.1.2"),
        &[(".robco-archive", b"x")],
    ));
    refused(&f, INSTALL, "package: archive", None);

    // An sdk.json whose tools differ from its index entry.
    let mut f = Fixture::new("package-manifest");
    f.replace_package(&package_zip(&sdk_json("10.1.3"), &[]));
    refused(&f, INSTALL, "package: manifest", None);

    // A tool archive of another size.
    let mut f = Fixture::new("tool-hash");
    f.qemu_archive()["size"] = json!(1);
    f.write_index();
    refused(&f, INSTALL, "tool: hash", None);

    // A tool archive without bin/.
    let mut f = Fixture::new("tool-archive");
    let bad = tool_zip("qemu-10.1.2", false);
    f.put("archives/qemu.zip", &bad);
    let a = f.qemu_archive();
    a["size"] = json!(bad.len());
    a["sha256"] = json!(sha256_hex(&bad));
    f.write_index();
    refused(&f, INSTALL, "tool: archive", None);
}

#[test]
fn sdk_refuses_a_cache_it_cannot_use() {
    // The cache is a file. Unix reports a read under a file, Windows a
    // path that is not there, then a refused create: `io: read` or
    // `io: write`, both exit 9.
    let f = Fixture::new("io");
    let file = f.dir.join("cache-file");
    fs::write(&file, b"").unwrap();
    let out = f.robco_with(INSTALL, Some(file.as_os_str()));
    let err = text(&out.stderr);
    let code = if err.starts_with("io: read: ") {
        "io: read"
    } else {
        "io: write"
    };
    refused(&f, INSTALL, code, Some(file.as_os_str()));
}

#[test]
fn sdk_install_fails_in_the_install_step() {
    // The archive passes its hash and breaks a rule of "The archive".
    let mut f = Fixture::new("install-step");
    f.replace_package(&package_zip(
        &sdk_json("10.1.2"),
        &[(".robco-archive", b"x")],
    ));
    let out = install_json(&f);
    assert_eq!(out.status.code(), Some(4));
    let stdout = text(&out.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    let want = [
        r#"{"v":1,"kind":"step","step":"resolve","item":"","state":"start"}"#,
        r#"{"v":1,"kind":"step","step":"resolve","item":"","state":"done"}"#,
        r#"{"v":1,"kind":"step","step":"download","item":"pipos@1.4.0","state":"start"}"#,
        r#"{"v":1,"kind":"step","step":"download","item":"pipos@1.4.0","state":"done"}"#,
        r#"{"v":1,"kind":"step","step":"verify","item":"pipos@1.4.0","state":"start"}"#,
        r#"{"v":1,"kind":"step","step":"verify","item":"pipos@1.4.0","state":"done"}"#,
        r#"{"v":1,"kind":"step","step":"install","item":"pipos@1.4.0","state":"start"}"#,
    ];
    assert_eq!(lines[..lines.len() - 2], want, "{stdout}");
    let error: Value = serde_json::from_str(lines[lines.len() - 2]).unwrap();
    assert_eq!(error["code"], "package: archive", "{stdout}");
}

#[test]
fn sdk_refuses_a_pipos_package_without_flags_json() {
    let mut f = Fixture::new("no-flags");
    let mut sdk = sdk_json("10.1.2");
    sdk["files"]
        .as_array_mut()
        .unwrap()
        .retain(|e| e["path"] != "flags.json");
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    z.start_file("sdk.json", opts()).unwrap();
    z.write_all(sdk.to_string().as_bytes()).unwrap();
    for (name, bytes) in FILES.iter().filter(|(p, _)| *p != "flags.json") {
        z.start_file(*name, opts()).unwrap();
        z.write_all(bytes).unwrap();
    }
    f.replace_package(&z.finish().unwrap().into_inner());
    refused(&f, INSTALL, "package: manifest", None);
}

/// A cache where no temporary folder can be made fails inside `download`,
/// the first step of the item: its `start` line has no `done`.
#[cfg(unix)]
#[test]
fn sdk_install_fails_in_the_download_step_on_a_read_only_cache() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new("read-only");
    fs::create_dir_all(f.cache()).unwrap();
    fs::set_permissions(f.cache(), fs::Permissions::from_mode(0o555)).unwrap();
    let out = install_json(&f);
    fs::set_permissions(f.cache(), fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(out.status.code(), Some(9));
    let stdout = text(&out.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    let want = [
        r#"{"v":1,"kind":"step","step":"resolve","item":"","state":"start"}"#,
        r#"{"v":1,"kind":"step","step":"resolve","item":"","state":"done"}"#,
        r#"{"v":1,"kind":"step","step":"download","item":"pipos@1.4.0","state":"start"}"#,
    ];
    assert_eq!(lines[..lines.len() - 2], want, "{stdout}");
    let error: Value = serde_json::from_str(lines[lines.len() - 2]).unwrap();
    assert_eq!(error["code"], "io: write", "{stdout}");
    assert_eq!(error["exit"], 9, "{stdout}");
    let result: Value = serde_json::from_str(lines[lines.len() - 1]).unwrap();
    assert_eq!(result["ok"], false, "{stdout}");
}

/// Runs `robco` in this process with a transport that trusts only the
/// test's certificate, and the cache of the fixture.
fn robco_https(f: &Fixture, pki: &Pki, args: &[&str]) -> (u8, String) {
    let https = Https::trusting_only(
        &pki.ca_der,
        "robco/0.0.0",
        Duration::from_secs(10),
        Duration::from_secs(10),
    )
    .unwrap();
    let cache = f.cache();
    let var = move |k: &str| (k == "ROBCO_CACHE").then(|| cache.clone().into_os_string());
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = robco::run(&args, &mut out, &mut err, &Net::with(https), &var);
    (code, text(&out))
}

/// The fixture's index with each `url` an `https://` URL on `port`.
fn https_index(f: &Fixture, port: u16) -> Value {
    let mut i = f.index.clone();
    i["packages"][0]["url"] = json!(format!("https://127.0.0.1:{port}/pipos.zip"));
    i["tools"][0]["archives"][host()]["url"] = json!(format!("https://127.0.0.1:{port}/gcc.zip"));
    i["tools"][1]["archives"][host()]["url"] = json!(format!("https://127.0.0.1:{port}/qemu.zip"));
    i
}

fn archive(f: &Fixture, name: &str) -> Vec<u8> {
    fs::read(f.dir.join("archives").join(name)).unwrap()
}

#[test]
fn sdk_install_over_https() {
    let f = Fixture::new("https-install");
    let pki = Pki::new();
    let far = Server::start(&pki, vec![testing::ok(archive(&f, "qemu.zip"))]);
    // The ports are known only once both servers listen, so the index is
    // served by a handler that reads them.
    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
    let index_handler: testing::Handler = Box::new(move |_, w| {
        let body = rx.recv().unwrap();
        write!(
            w,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
            body.len()
        )?;
        w.write_all(&body)
    });
    let near = Server::start(
        &pki,
        vec![
            index_handler,
            testing::ok(archive(&f, "pipos-1.4.0.zip")),
            testing::ok(archive(&f, "gcc.zip")),
            testing::redirect(302, far.url("/release/qemu.zip")),
        ],
    );
    let index = https_index(&f, near.port);
    tx.send(index.to_string().into_bytes()).unwrap();
    let url = near.url("/index.json");
    let (code, out) = robco_https(&f, &pki, &["sdk", "install", "pipos@1.4", "--index", &url]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("package pipos 1.4.0 installed"), "{out}");
    assert!(out.contains("tool qemu 10.1.2"), "{out}");
    assert!(f.cache().join("packages/pipos/1.4.0/flags.json").is_file());
    let seen = near.finish();
    assert!(seen[0].request.starts_with("GET /index.json "));
    assert!(
        far.finish()[0]
            .request
            .starts_with("GET /release/qemu.zip ")
    );

    // `sdk list` reads the same index over https.
    let s = Server::start(&pki, vec![testing::ok(index.to_string().into_bytes())]);
    let (code, out) = robco_https(
        &f,
        &pki,
        &["sdk", "list", "--index", &s.url("/i.json"), "--json"],
    );
    assert_eq!(code, 0, "{out}");
    assert!(out.contains(r#""count":3"#), "{out}");
    s.finish();
}

#[test]
fn an_https_index_with_a_relative_url_is_refused() {
    let f = Fixture::new("https-relative");
    let pki = Pki::new();
    let s = Server::start(&pki, vec![testing::ok(f.index.to_string().into_bytes())]);
    let (code, out) = robco_https(
        &f,
        &pki,
        &[
            "sdk",
            "install",
            "pipos",
            "--index",
            &s.url("/i.json"),
            "--json",
        ],
    );
    assert_eq!(code, 4);
    assert!(out.contains(r#""code":"index: entry""#), "{out}");
    s.finish();
}

#[test]
fn an_https_index_that_fails_is_index_read() {
    let f = Fixture::new("https-404");
    let pki = Pki::new();
    let h: testing::Handler =
        Box::new(|_, w| w.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n"));
    let s = Server::start(&pki, vec![h]);
    let (code, out) = robco_https(
        &f,
        &pki,
        &[
            "sdk",
            "list",
            "--index",
            &s.url("/i.json?k=secret"),
            "--json",
        ],
    );
    assert_eq!(code, 4);
    assert!(out.contains(r#""code":"index: read""#), "{out}");
    assert!(!out.contains("secret"), "{out}");
    s.finish();
}

#[test]
fn an_archive_longer_than_the_index_says_is_stopped() {
    let f = Fixture::new("https-long");
    let pki = Pki::new();
    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
    let index_handler: testing::Handler = Box::new(move |_, w| {
        let body = rx.recv().unwrap();
        write!(
            w,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
            body.len()
        )?;
        w.write_all(&body)
    });
    // The archive never ends: only the installer's bound stops it.
    let endless: testing::Handler = Box::new(|_, w| {
        w.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1073741824\r\n\r\n")?;
        let block = vec![0u8; 64 * 1024];
        for _ in 0..16 * 1024 {
            w.write_all(&block)?;
        }
        Ok(())
    });
    let s = Server::start(&pki, vec![index_handler, endless]);
    tx.send(https_index(&f, s.port).to_string().into_bytes())
        .unwrap();
    let (code, out) = robco_https(
        &f,
        &pki,
        &[
            "sdk",
            "install",
            "pipos",
            "--index",
            &s.url("/i.json"),
            "--json",
        ],
    );
    assert_eq!(code, 4);
    assert!(out.contains(r#""code":"package: hash""#), "{out}");
    assert!(out.contains("is longer than"), "{out}");
    let seen = s.finish();
    assert!(seen[1].result.is_err(), "the server sent the whole archive");
    assert!(!f.cache().join("packages/pipos").exists());
}

// One table of `pipos` packages, in the style of `verdict_cases` in
// `tests/new.rs`: what `robco sdk install` accepts is what `robco build`
// can use.

/// Sets the value at a JSON pointer, or removes it when `to` is `None`.
fn set_at(v: &mut Value, ptr: &str, to: Option<Value>) {
    let (parent, key) = ptr.rsplit_once('/').unwrap();
    match (v.pointer_mut(parent).unwrap(), to) {
        (Value::Object(o), Some(to)) => {
            o.insert(key.to_owned(), to);
        }
        (Value::Object(o), None) => {
            o.remove(key);
        }
        (Value::Array(a), Some(to)) => a[key.parse::<usize>().unwrap()] = to,
        (Value::Array(a), None) => {
            a.remove(key.parse::<usize>().unwrap());
        }
        (p, _) => panic!("{ptr}: {p} holds no key"),
    }
}

/// A `pipos` package for the table: its files, each with whether
/// `sdk.json` lists it, and edits of `sdk.json` and of its index entry.
#[derive(Clone)]
struct Pipos {
    files: Vec<(String, Vec<u8>, bool)>,
    sdk: Vec<(&'static str, Option<Value>)>,
    index: Vec<(&'static str, Option<Value>)>,
    /// The shape Pip-OS's package job writes: stored entries with a Unix
    /// mode, and an indented `sdk.json`.
    pip_os: bool,
}

impl Pipos {
    /// The spec's example of `sdk.json`, at version 1.4.0, with the files
    /// of "Layout of pipos" and their real sizes and hashes.
    fn spec() -> Self {
        Self {
            files: FILES
                .iter()
                .map(|(p, b)| ((*p).to_owned(), b.to_vec(), true))
                .collect(),
            sdk: Vec::new(),
            index: Vec::new(),
            pip_os: false,
        }
    }
    fn pip_os_shape() -> Self {
        Self {
            pip_os: true,
            ..Self::spec()
        }
    }
    /// Puts a listed file, in place of one of that path.
    fn file(mut self, path: &str, bytes: &[u8]) -> Self {
        self.files.retain(|(p, _, _)| p != path);
        self.files.push((path.to_owned(), bytes.to_vec(), true));
        self
    }
    /// Puts a file that `sdk.json` does not list.
    fn unlisted(mut self, path: &str, bytes: &[u8]) -> Self {
        self.files.push((path.to_owned(), bytes.to_vec(), false));
        self
    }
    /// Keeps a file in the archive and leaves it out of `files`.
    fn unlist(mut self, path: &str) -> Self {
        for f in &mut self.files {
            if f.0 == path {
                f.2 = false;
            }
        }
        self
    }
    fn without(mut self, path: &str) -> Self {
        self.files.retain(|(p, _, _)| p != path);
        self
    }
    fn sdk(mut self, ptr: &'static str, to: Value) -> Self {
        self.sdk.push((ptr, Some(to)));
        self
    }
    fn sdk_drop(mut self, ptr: &'static str) -> Self {
        self.sdk.push((ptr, None));
        self
    }
    /// The same edit in `sdk.json` and in the index entry.
    fn both(mut self, ptr: &'static str, to: Value) -> Self {
        self.index.push((ptr, Some(to.clone())));
        self.sdk(ptr, to)
    }
    /// The JSON file at `path` with one value set, so edits add up.
    fn json(self, path: &str, ptr: &str, to: Option<Value>) -> Self {
        let now = self.files.iter().find(|f| f.0 == path).unwrap();
        let mut v: Value = serde_json::from_slice(&now.1).unwrap();
        set_at(&mut v, ptr, to);
        self.file(path, v.to_string().as_bytes())
    }
    /// `flags.json` with one value set.
    fn flags(self, ptr: &str, to: Option<Value>) -> Self {
        self.json("flags.json", ptr, to)
    }
    /// `boot.json` with one value set.
    fn boot(self, ptr: &str, to: Option<Value>) -> Self {
        self.json("boot.json", ptr, to)
    }
    /// A listed path whose file the archive lacks.
    fn listed_absent(mut self, path: &str) -> Self {
        self.files.push((path.to_owned(), b"gone\n".to_vec(), true));
        self.sdk.push(("absent", Some(json!(path))));
        self
    }
    fn zip(&self) -> Vec<u8> {
        let mut sdk = sdk_json("10.1.2");
        let mut listed: Vec<&(String, Vec<u8>, bool)> = self.files.iter().filter(|f| f.2).collect();
        listed.sort_by(|a, b| a.0.cmp(&b.0));
        sdk["files"] = Value::Array(
            listed
                .iter()
                .map(|(p, b, _)| json!({"path": p, "size": b.len(), "sha256": sha256_hex(b)}))
                .collect(),
        );
        let mut absent = Vec::new();
        for (ptr, to) in &self.sdk {
            if *ptr == "absent" {
                absent.push(to.clone().unwrap());
            } else {
                set_at(&mut sdk, ptr, to.clone());
            }
        }
        let o = if self.pip_os {
            SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored)
                .unix_permissions(0o644)
        } else {
            opts()
        };
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        z.start_file("sdk.json", o).unwrap();
        if self.pip_os {
            let mut text = serde_json::to_string_pretty(&sdk).unwrap();
            text.push('\n');
            z.write_all(text.as_bytes()).unwrap();
        } else {
            z.write_all(sdk.to_string().as_bytes()).unwrap();
        }
        for (p, b, _) in &self.files {
            if absent.iter().any(|a| a == p.as_str()) {
                continue;
            }
            z.start_file(p.as_str(), o).unwrap();
            z.write_all(b).unwrap();
        }
        z.finish().unwrap().into_inner()
    }
}

/// `n` arrays, one inside the other, around a number.
fn nest(n: usize) -> Value {
    (0..n).fold(json!(1), |v, _| json!([v]))
}

/// The table: a name, a package, and `None` when the install takes it or
/// the code it fails with. Each broken row breaks one rule.
#[rustfmt::skip]
fn pipos_cases() -> Vec<(&'static str, Pipos, Option<&'static str>)> {
    let m = Some("package: manifest");
    let pad = |v: &[u8]| {
        let mut b = v.to_vec();
        b.resize(usize::try_from(install::MAX_MANIFEST).unwrap() + 1, b' ');
        b
    };
    vec![
        ("spec example", Pipos::spec(), None),
        ("the shape Pip-OS writes, with the new licence list", Pipos::pip_os_shape(), None),
        ("one more header", Pipos::spec().file("include/pipos/later.h", b"h\n"), None),
        ("a file beyond the layout", Pipos::spec().file("docs/NOTES.md", b"n\n"), None),
        ("a licence entry that covers nothing", Pipos::spec().sdk("/licences/1/paths/0", json!("boot/NONE.IMG")), None),
        ("a licence list other than the one of pipos", Pipos::spec().sdk("/licences", json!([{"paths": [""], "spdx": "MIT"}])), None),
        ("built_from names other repositories", Pipos::spec().sdk("/built_from/1/repo", json!("Other")), None),
        // The closed table of "The package checker": what the checker
        // refuses and a tool installs.
        ("built_from in the other order", Pipos::spec().sdk("/built_from", json!([
            {"repo": "RobCo-Core", "commit": "2222222222222222222222222222222222222222"},
            {"repo": "Pip-OS", "commit": "1111111111111111111111111111111111111111"}
        ])), None),
        ("built_from names two other repositories", Pipos::spec().sdk("/built_from/0/repo", json!("Other")).sdk("/built_from/1/repo", json!("Else")), None),
        ("a header named pipos.h", Pipos::spec().file("include/pipos/pipos.h", b"h\n"), None),
        ("a firmware file name", Pipos::spec().file("docs/start.elf", b"f\n"), None),
        ("a text of the build machine", Pipos::spec().file("docs/NOTES.md", b"/home/builder/pipos\n"), None),
        ("a GPL identifier", Pipos::spec().file("LICENSES/GPL-2.0-only.txt", b"t\n").sdk("/licences/1/spdx", json!("GPL-2.0-only")), None),
        ("a key twice in flags.json", Pipos::spec().file("flags.json", &{ let mut b = b"{\"format\": 9,".to_vec(); b.extend(&FLAGS[1..]); b }), None),
        ("flags.json without rom keys", Pipos::spec().flags("/linker_scripts/rom", None).flags("/crt0_defines/rom", None), None),
        ("flags.json with one more key in each object", Pipos::spec().flags("/linker_scripts/later", Some(json!("lib/rom.ld"))).flags("/crt0_defines/later", Some(json!(["LATER=1"]))), None),
        ("a bad value under one more key", Pipos::spec().flags("/linker_scripts/later", Some(json!("../x.ld"))), m),
        ("a bad define under one more key", Pipos::spec().flags("/crt0_defines/later", Some(json!(["LATER=a;b"]))), m),
        ("flags.json at its limit", Pipos::spec().file("flags.json", &{ let mut b = pad(FLAGS); b.pop(); b }), None),
        ("the old licence layout", Pipos::spec().without("LICENSES/LicenseRef-FatFs.txt").without("LICENSES/LicenseRef-Fixedsys-Excelsior.txt").sdk("/licences", json!([{"paths": [""], "spdx": "MIT"}])), m),
        ("a layout file not listed", Pipos::spec().unlist("boot.json"), m),
        ("an entry not listed", Pipos::spec().unlisted("docs/NOTES.md", b"n\n"), Some("package: archive")),
        ("a listed file absent", Pipos::spec().listed_absent("docs/NOTES.md"), Some("package: hash")),
        ("built_from empty", Pipos::spec().sdk("/built_from", json!([])), m),
        ("built_from with one repository twice", Pipos::spec().sdk("/built_from/1/repo", json!("Pip-OS")), m),
        ("a known format pipos does not carry", Pipos::spec().both("/formats/templates", json!(1)), m),
        ("firmware.base_url ends with /", Pipos::spec().sdk("/firmware/base_url", json!("https://example.invalid/boot/")), m),
        ("firmware.base_url with a space", Pipos::spec().sdk("/firmware/base_url", json!("https://example.invalid/a b")), m),
        ("firmware.tag not a plain name", Pipos::spec().sdk("/firmware/tag", json!("1.2026 0915")), m),
        ("no licences", Pipos::spec().sdk("/licences", json!([])), m),
        ("licences missing", Pipos::spec().sdk_drop("/licences"), m),
        ("a licence prefix that ends with /", Pipos::spec().sdk("/licences/1/paths/0", json!("boot/")), m),
        ("a licence prefix twice", Pipos::spec().sdk("/licences/1/paths/0", json!("")), m),
        ("a file no prefix covers", Pipos::spec().sdk("/licences/0/paths/0", json!("lib")), m),
        ("an expression with OR", Pipos::spec().sdk("/licences/1/spdx", json!("MIT OR LicenseRef-FatFs")), m),
        ("an identifier twice", Pipos::spec().sdk("/licences/1/spdx", json!("MIT AND MIT")), m),
        ("an identifier with no text", Pipos::spec().sdk("/licences/1/spdx", json!("MIT AND LicenseRef-Other")), m),
        ("flags.json not JSON", Pipos::spec().file("flags.json", b"{"), m),
        ("flags.json 32 levels deep", Pipos::spec().flags("/deep", Some(nest(31))), None),
        ("flags.json 33 levels deep", Pipos::spec().flags("/deep", Some(nest(32))), m),
        ("boot.json 32 levels deep", Pipos::spec().boot("/deep", Some(nest(31))), None),
        ("boot.json 33 levels deep", Pipos::spec().boot("/deep", Some(nest(32))), m),
        ("sdk.json 32 levels deep", Pipos::spec().sdk("/deep", nest(31)), None),
        ("sdk.json 33 levels deep", Pipos::spec().sdk("/deep", nest(32)), m),
        ("flags.json over its limit", Pipos::spec().file("flags.json", &pad(FLAGS)), m),
        ("flags.json of a newer format", Pipos::spec().flags("/format", Some(json!(2))), Some("package: format")),
        ("flags.json without crt0", Pipos::spec().flags("/crt0", None), m),
        ("a flag outside the closed list", Pipos::spec().flags("/cflags/0", Some(json!("-fplugin=x.so"))), m),
        ("a linker word outside the list", Pipos::spec().flags("/ldflags/6", Some(json!("-Wl,--output,x"))), m),
        ("a library flag in cflags", Pipos::spec().flags("/cflags/0", Some(json!("-lgcc"))), m),
        ("a package path that leaves the package", Pipos::spec().flags("/include_dirs/0", Some(json!("../x"))), m),
        ("a package path that starts with -", Pipos::spec().flags("/libs/0", Some(json!("-lib/libpip.a"))), m),
        ("a package path that is not plain", Pipos::spec().flags("/crt0", Some(json!("lib/crt 0.S"))), m),
        ("a define value outside its form", Pipos::spec().flags("/crt0_defines/rom/0", Some(json!("PIP_IMG_MAGIC=a;b"))), m),
        ("no linker script for a holotape", Pipos::spec().flags("/linker_scripts/holotape", None), m),
        ("no defines for a utility", Pipos::spec().flags("/crt0_defines/holotape-utility", None), m),
        ("boot.json not JSON", Pipos::spec().file("boot.json", b"["), m),
        ("boot.json over its limit", Pipos::spec().file("boot.json", &pad(BOOT)), m),
        ("boot.json of a newer format", Pipos::spec().boot("/format", Some(json!(2))), Some("package: format")),
        ("boot.json of format 0", Pipos::spec().boot("/format", Some(json!(0))), Some("package: format")),
        ("boot.json without boards", Pipos::spec().boot("/boards", None), m),
        ("a default mode the board lacks", Pipos::spec().boot("/boards/raspi0/default_mode", Some(json!("hyp2"))), m),
        ("an unknown placeholder", Pipos::spec().boot("/common/0", Some(json!("{card}"))), m),
        ("a placeholder in a machine name", Pipos::spec().boot("/boards/raspi0/machine", Some(json!("{image}"))), m),
        // Each field of boot.json, held to TESTING.md at the install.
        ("boot.json of format 1.0", Pipos::spec().boot("/format", Some(json!(1.0))), Some("package: format")),
        ("boot.json without common", Pipos::spec().boot("/common", None), m),
        ("a number in common", Pipos::spec().boot("/common/0", Some(json!(1))), m),
        ("boot.json without sd", Pipos::spec().boot("/sd", None), m),
        ("a placeholder with a space in sd", Pipos::spec().boot("/sd/1", Some(json!("file={ sd}"))), m),
        ("a board without qemu", Pipos::spec().boot("/boards/raspi0/qemu", None), m),
        ("a program other than QEMU", Pipos::spec().boot("/boards/raspi0/qemu", Some(json!("sh"))), m),
        ("a QEMU program with a path", Pipos::spec().boot("/boards/raspi0/qemu", Some(json!("/tmp/qemu-system-arm"))), m),
        ("a placeholder in a program", Pipos::spec().boot("/boards/raspi0/qemu", Some(json!("{stub}"))), m),
        ("a board without machine", Pipos::spec().boot("/boards/raspi0/machine", None), m),
        ("a board without default_mode", Pipos::spec().boot("/boards/raspi0/default_mode", None), m),
        ("a board without svc", Pipos::spec().boot("/boards/raspi2b/modes/svc", None), m),
        ("a default mode the reader drops", Pipos::spec()
            .boot("/boards/raspi0/modes/evil", Some(json!(["-S"])))
            .boot("/boards/raspi0/default_mode", Some(json!("evil"))), m),
        ("a mode that is not a list", Pipos::spec().boot("/boards/raspi0/modes/svc", Some(json!({}))), m),
        ("a string in a mode that is a number", Pipos::spec().boot("/boards/raspi3b/modes/hyp/0", Some(json!(0))), m),
        // The closed forms of boot.json, as the checker holds them.
        ("{sd} in another argument list", Pipos::spec().boot("/common/0", Some(json!("file={sd}"))), m),
        ("another board key", Pipos::spec().boot("/boards/virt", Some(json!({}))), m),
        ("machine of another board", Pipos::spec().boot("/boards/raspi0/machine", Some(json!("raspi2b"))), m),
        ("machine with a comma", Pipos::spec().boot("/boards/raspi0/machine", Some(json!("raspi0,usb=on"))), m),
        ("aarch64 on raspi0", Pipos::spec().boot("/boards/raspi0/qemu", Some(json!("qemu-system-aarch64"))), None),
        ("a default mode outside the two", Pipos::spec().boot("/boards/raspi0/default_mode", Some(json!("usr"))), m),
        ("hyp on a board without it", Pipos::spec().boot("/boards/raspi0/modes/hyp", Some(json!([]))), m),
        ("a host file in common", Pipos::spec().boot("/common", Some(json!(["-drive", "if=sd,format=raw,file=/etc/passwd"]))), m),
        ("an argument outside the forms", Pipos::spec().boot("/common/1", Some(json!("gtk"))), m),
        ("an option without its value", Pipos::spec().boot("/common", Some(json!(["-monitor"]))), m),
        ("an extra word after a flag", Pipos::spec().boot("/common", Some(json!(["-no-user-config", "x"]))), m),
        ("a host file in sd", Pipos::spec().boot("/sd/1", Some(json!("if=sd,format=raw,file=/etc/passwd"))), m),
        ("an extra word in sd", Pipos::spec().boot("/sd/1", Some(json!("if=sd,format=raw,file={sd},readonly=off"))), m),
        ("sd's form in a mode", Pipos::spec().boot("/boards/raspi0/modes/svc", Some(json!(["-drive", "if=sd,format=raw,file={sd}"]))), m),
        ("a mode's form in common", Pipos::spec().boot("/common", Some(json!(["-device", "loader,addr=0x80000,cpu-num=0"]))), m),
        ("a host file in a loader", Pipos::spec().boot("/boards/raspi0/modes/svc/1", Some(json!("loader,file=/etc/passwd,addr=0x0,force-raw=on"))), m),
        ("the image placeholder in the stub's form", Pipos::spec().boot("/boards/raspi0/modes/svc/1", Some(json!("loader,file={image},addr=0x0,force-raw=on"))), m),
        ("another device", Pipos::spec().boot("/boards/raspi0/modes/svc/1", Some(json!("virtio-net"))), m),
        ("an odd address", Pipos::spec().boot("/boards/raspi0/modes/svc/5", Some(json!("loader,addr=0x7f02,data=0x57464352,data-len=4"))), m),
        ("core 4", Pipos::spec().boot("/boards/raspi3b/modes/svc/33", Some(json!("loader,addr=0x80000,cpu-num=4"))), m),
        ("an extra word after a core", Pipos::spec().boot("/boards/raspi3b/modes/svc/33", Some(json!("loader,addr=0x80000,cpu-num=3,x=1"))), m),
        ("another option in a mode", Pipos::spec().boot("/boards/raspi0/modes/svc/0", Some(json!("-kernel"))), m),
        ("an empty mode, as the checker", Pipos::spec().boot("/boards/raspi0/modes/svc", Some(json!([]))), None),
        ("an unknown mode, refused as the spec says", Pipos::spec().boot("/boards/raspi0/modes/evil", Some(json!([1]))), m),
        ("an unknown key of a board entry the reader ignores", Pipos::spec().boot("/boards/raspi0/note", Some(json!(1))), None),
    ]
}

/// Each package of the table installs, or fails with the code the spec
/// gives and leaves nothing in the cache.
#[test]
fn sdk_install_gives_each_pipos_package_its_verdict() {
    let mut wrong = Vec::new();
    let mut tags = Vec::new();
    for (tag, p, want) in pipos_cases() {
        assert!(!tags.contains(&tag), "{tag} twice");
        tags.push(tag);
        let mut f = Fixture::new("pipos-verdict");
        for (ptr, to) in &p.index {
            let full = format!("/packages/0{ptr}");
            set_at(&mut f.index, &full, to.clone());
        }
        f.replace_package(&p.zip());
        let out = install_json(&f);
        let stdout = text(&out.stdout);
        let installed = f.cache().join("packages/pipos/1.4.0").exists();
        let got = stdout
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .find(|l| l["kind"] == "error")
            .map(|l| l["code"].as_str().unwrap().to_owned());
        let ok = match want {
            None => out.status.code() == Some(0) && installed,
            Some(code) => got.as_deref() == Some(code) && !installed,
        };
        if !ok {
            wrong.push(format!("{tag}: want {want:?}, got {got:?}: {stdout}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The kinds row of the checker's closed table: the checker refuses a
/// package that is neither `pipos` nor `templates`, and a tool installs
/// it. The archive's name is not `<name>-<version>.zip` either.
#[test]
fn sdk_install_takes_a_package_of_another_kind() {
    let mut f = Fixture::new("other-kind");
    let mit = b"MIT licence text\n";
    let sdk = json!({
        "format": 1,
        "name": "extras",
        "version": "0.2.0",
        "built_from": [{"repo": "Extras", "commit": "4444444444444444444444444444444444444444"}],
        "formats": {"rimg": 1},
        "requires": [],
        "licences": [{"paths": [""], "spdx": "MIT"}],
        "files": [{"path": "LICENSES/MIT.txt", "size": mit.len(), "sha256": sha256_hex(mit)}]
    });
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    z.start_file("sdk.json", opts()).unwrap();
    z.write_all(sdk.to_string().as_bytes()).unwrap();
    z.start_file("LICENSES/MIT.txt", opts()).unwrap();
    z.write_all(mit).unwrap();
    let zip = z.finish().unwrap().into_inner();
    f.put("archives/extras.zip", &zip);
    let entry = json!({
        "name": "extras",
        "version": "0.2.0",
        "requires": [],
        "formats": {"rimg": 1},
        "url": "archives/extras.zip",
        "size": zip.len(),
        "sha256": sha256_hex(&zip)
    });
    f.index["packages"].as_array_mut().unwrap().push(entry);
    f.write_index();
    let out = f.robco(&[
        "sdk",
        "install",
        "extras",
        "--index",
        "index.json",
        "--json",
    ]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stdout));
    assert!(f.cache().join("packages/extras/0.2.0").exists());
}
