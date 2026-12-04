// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of [`validate`]. Each package is a list of paths and bytes, so a
//! case is one line.

#![allow(
    clippy::unwrap_used,
    reason = "a test; a failed unwrap is a failed test"
)]

use super::*;
use crate::install::sha256_hex;
use crate::resolve::sdk_json;

/// The `templates.json` of the spec's example.
const SPEC_JSON: &str = r#"{
  "format": 1,
  "templates": [
    {
      "id": "holotape-c",
      "title": "Holotape in C",
      "description": "A holotape in C that draws one screen and ends when you push the list knob.",
      "kind": "holotape",
      "files": [
        {"path": "icon.pbm", "substitute": false},
        {"path": "src/main.c", "substitute": false},
        {"path": "template.robco", "substitute": true},
        {"path": "tests/golden/start/ready.png", "substitute": false},
        {"path": "tests/start.toml", "substitute": false}
      ]
    }
  ]
}"#;

/// A package: its files but `sdk.json`, its extra folders, and whether
/// `sdk.json` lists every file.
#[derive(Clone)]
struct Pkg {
    files: Vec<(String, Vec<u8>)>,
    folders: Vec<String>,
    /// Paths `sdk.json` leaves out, or lists without a file.
    unlisted: Vec<String>,
    ghost: Vec<String>,
    /// Text replacements in `sdk.json`.
    sdk_edits: Vec<(String, String)>,
}

impl Pkg {
    /// The spec's example with `json` as `templates.json`.
    fn spec_with(json: &str) -> Self {
        let mut files: Vec<(String, Vec<u8>)> = [
            "icon.pbm",
            "src/main.c",
            "template.robco",
            "tests/golden/start/ready.png",
            "tests/start.toml",
        ]
        .iter()
        .map(|p| (format!("holotape-c/{p}"), b"x @NAME@\n".to_vec()))
        .collect();
        files.push(("LICENSES/MIT.txt".into(), b"MIT\n".to_vec()));
        files.push((TEMPLATES_LIST.into(), json.as_bytes().to_vec()));
        Self {
            files,
            folders: Vec::new(),
            unlisted: Vec::new(),
            ghost: Vec::new(),
            sdk_edits: Vec::new(),
        }
    }
    fn spec() -> Self {
        Self::spec_with(SPEC_JSON)
    }
    fn json(json: &str) -> Self {
        Self::spec_with(json)
    }
    /// The spec's example with `from` replaced by `to` in `templates.json`.
    fn edit(from: &str, to: &str) -> Self {
        assert!(SPEC_JSON.contains(from), "{from}");
        Self::spec_with(&SPEC_JSON.replace(from, to))
    }
    fn with(mut self, path: &str, bytes: &[u8]) -> Self {
        self.files.push((path.into(), bytes.to_vec()));
        self
    }
    fn without(mut self, path: &str) -> Self {
        self.files.retain(|(p, _)| p != path);
        self
    }
    fn folder(mut self, path: &str) -> Self {
        self.folders.push(path.into());
        self
    }
    fn not_in_sdk(mut self, path: &str) -> Self {
        self.unlisted.push(path.into());
        self
    }
    fn ghost_in_sdk(mut self, path: &str) -> Self {
        self.ghost.push(path.into());
        self
    }
    /// Replaces `from` with `to` in the text of `sdk.json`.
    fn sdk_edit(mut self, from: &str, to: &str) -> Self {
        self.sdk_edits.push((from.into(), to.into()));
        self
    }

    fn sdk(&self) -> SdkJson {
        self.try_sdk().unwrap()
    }

    fn try_sdk(&self) -> Result<SdkJson, Error> {
        let mut listed: Vec<String> = self
            .files
            .iter()
            .filter(|(p, _)| !self.unlisted.contains(p))
            .map(|(p, b)| {
                format!(
                    r#"{{"path": "{p}", "size": {}, "sha256": "{}"}}"#,
                    b.len(),
                    sha256_hex(b)
                )
            })
            .collect();
        for g in &self.ghost {
            listed.push(format!(
                r#"{{"path": "{g}", "size": 1, "sha256": "{}"}}"#,
                sha256_hex(b"g")
            ));
        }
        listed.sort();
        let mut text = format!(
            r#"{{"format": 1, "name": "templates", "version": "0.1.0",
  "built_from": [{{"repo": "RobCo-Reel", "commit": "3333333333333333333333333333333333333333"}}],
  "formats": {{"templates": 1, "project": 1, "scenario": 1}},
  "licences": [{{"paths": [""], "spdx": "MIT"}}],
  "files": [{}]}}"#,
            listed.join(", ")
        );
        for (from, to) in &self.sdk_edits {
            assert!(text.contains(from.as_str()), "{from}");
            text = text.replacen(from.as_str(), to, 1);
        }
        sdk_json::parse(text.as_bytes()).map_err(|e| Error {
            code: e.code(),
            detail: e.to_string(),
        })
    }

    fn entries(&self) -> Vec<Entry> {
        let mut v = vec![Entry::file(SDK_JSON, 100)];
        v.extend(
            self.files
                .iter()
                .map(|(p, b)| Entry::file(p.clone(), b.len() as u64)),
        );
        v.extend(self.folders.iter().map(|f| Entry::folder(f.clone())));
        v
    }

    fn check(&self, limits: &Limits) -> Result<Vec<Template>, Error> {
        let list = self
            .files
            .iter()
            .find(|(p, _)| p == TEMPLATES_LIST)
            .map(|(_, b)| b.as_slice());
        validate(&self.try_sdk()?, list, &self.entries(), limits)
    }
}

#[test]
fn the_spec_example_is_valid_and_typed() {
    let t = Pkg::spec().check(&Limits::DEFAULT).unwrap();
    assert_eq!(t.len(), 1);
    assert_eq!(t[0].id, "holotape-c");
    assert_eq!(t[0].title, "Holotape in C");
    let paths: Vec<(&str, bool, u64)> = t[0]
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.substitute, f.size))
        .collect();
    assert_eq!(paths[2], ("template.robco", true, 9));
    assert_eq!(paths.len(), 5);
    // An archive may hold its folders as entries, and a cache does.
    let p = Pkg::spec()
        .folder("holotape-c")
        .folder("holotape-c/src")
        .folder("holotape-c/tests")
        .folder("holotape-c/tests/golden")
        .folder("holotape-c/tests/golden/start")
        .folder("LICENSES");
    assert!(p.check(&Limits::DEFAULT).is_ok());
}

#[test]
fn the_smallest_real_shape_is_valid() {
    let json = SPEC_JSON
        .replace("        {\"path\": \"icon.pbm\", \"substitute\": false},\n", "")
        .replace("        {\"path\": \"src/main.c\", \"substitute\": false},\n", "")
        .replace(",\n        {\"path\": \"tests/golden/start/ready.png\", \"substitute\": false},\n        {\"path\": \"tests/start.toml\", \"substitute\": false}", "");
    let p = Pkg::json(&json)
        .without("holotape-c/icon.pbm")
        .without("holotape-c/src/main.c")
        .without("holotape-c/tests/golden/start/ready.png")
        .without("holotape-c/tests/start.toml");
    let t = p.check(&Limits::DEFAULT).unwrap();
    assert_eq!(t[0].files.len(), 1, "{json}");
}

/// Each way to break a rule, its code and a text the detail names. One
/// row per case.
#[rustfmt::skip]
fn bad_cases() -> Vec<(&'static str, Pkg, &'static str, &'static str)> {
    let m = "templates: manifest";
    let two = SPEC_JSON.replacen(
        "  \"templates\": [\n    {",
        "  \"templates\": [\n    {\"id\": \"holotape-b\", \"title\": \"B\", \"description\": \"B.\", \"kind\": \"holotape\", \"files\": [{\"path\": \"template.robco\", \"substitute\": true}]},\n    {",
        1,
    );
    vec![
        ("id without folder", Pkg::json(&two), m, "holotape-b/"),
        ("listed file absent", Pkg::spec().without("holotape-c/icon.pbm"), m, "holotape-c/icon.pbm"),
        ("unlisted template file", Pkg::spec().with("holotape-c/x.c", b"x"), m, "holotape-c/x.c"),
        ("unlisted template folder", Pkg::spec().with("holotape-b/template.robco", b"x"), m, "holotape-b"),
        ("empty folder in a template", Pkg::spec().folder("holotape-c/empty"), m, "holotape-c/empty"),
        ("extra root file", Pkg::spec().with("README.txt", b"x"), m, "README.txt"),
        ("extra root folder", Pkg::spec().folder("docs"), m, "docs"),
        ("extra licence", Pkg::spec().with("LICENSES/OTHER.txt", b"x"), m, "LICENSES/OTHER.txt"),
        ("no licence", Pkg::spec().without("LICENSES/MIT.txt"), "package: manifest", "LICENSES/MIT.txt"),
        ("no templates.json", Pkg::spec().without(TEMPLATES_LIST), m, TEMPLATES_LIST),
        ("folders differ by case", Pkg::spec().with("holotape-c/Src/x.c", b"x").not_in_sdk("holotape-c/Src/x.c"), m, "only in case"),
        ("files differ by case", Pkg::edit("\"icon.pbm\"", "\"SRC/main.c\"").without("holotape-c/icon.pbm").with("holotape-c/SRC/main.c", b"x").not_in_sdk("holotape-c/SRC/main.c"), m, "only in case"),
        ("reserved path", Pkg::edit("\"icon.pbm\"", "\"build/x\"").without("holotape-c/icon.pbm").with("holotape-c/build/x", b"x"), m, "build"),
        ("reserved lock", Pkg::edit("\"icon.pbm\"", "\"Robco.Lock\"").without("holotape-c/icon.pbm").with("holotape-c/Robco.Lock", b"x"), m, "robco.lock"),
        ("token in a path", Pkg::edit("\"icon.pbm\"", "\"@NAME@.pbm\""), m, "'@' is not one of"),
        ("device name", Pkg::edit("\"icon.pbm\"", "\"con.pbm\""), m, "device"),
        ("device COM0", Pkg::edit("\"icon.pbm\"", "\"COM0.pbm\""), m, "device"),
        ("device LPT0", Pkg::edit("\"icon.pbm\"", "\"lpt0.pbm\""), m, "device"),
        ("no plain name", Pkg::edit("\"icon.pbm\"", "\"my icon.pbm\""), m, "' ' is not one of"),
        ("outside ASCII", Pkg::edit("\"icon.pbm\"", "\"ic\u{f3}n.pbm\""), m, "is not one of"),
        ("reserved in case", Pkg::edit("\"icon.pbm\"", "\"BUILD/x\"").without("holotape-c/icon.pbm").with("holotape-c/BUILD/x", b"x"), m, "build"),
        ("dot dot", Pkg::edit("\"icon.pbm\"", "\"../icon.pbm\""), m, "icon.pbm"),
        ("no template.robco", Pkg::edit("\"template.robco\"", "\"template.robc\"").without("holotape-c/template.robco").with("holotape-c/template.robc", b"x"), m, "template.robco"),
        ("robco.toml and no template.robco", Pkg::edit("{\"path\": \"src/main.c\", \"substitute\": false},\n        {\"path\": \"template.robco\", \"substitute\": true}", "{\"path\": \"robco.toml\", \"substitute\": true},\n        {\"path\": \"src/main.c\", \"substitute\": false}").without("holotape-c/template.robco").with("holotape-c/robco.toml", b"x"), m, "lists robco.toml, the old name"),
        ("a second .robco", Pkg::edit("\"icon.pbm\"", "\"a.robco\"").without("holotape-c/icon.pbm").with("holotape-c/a.robco", b"x"), m, "a.robco"),
        ("a .Robco under src", Pkg::edit("\"src/main.c\"", "\"src/x.Robco\"").without("holotape-c/src/main.c").with("holotape-c/src/x.Robco", b"x"), m, "src/x.Robco"),
        ("template.robco under src", Pkg::edit("\"src/main.c\"", "\"src/template.robco\"").without("holotape-c/src/main.c").with("holotape-c/src/template.robco", b"x"), m, "src/template.robco"),
        ("files not sorted", Pkg::edit("\"icon.pbm\"", "\"z.pbm\""), m, "sorted"),
        ("unknown field", Pkg::edit("\"kind\": \"holotape\",", "\"kind\": \"holotape\", \"x\": 1,"), m, "x is not a field"),
        ("missing title", Pkg::edit("\"title\": \"Holotape in C\",", ""), m, "title"),
        ("bad id", Pkg::edit("\"id\": \"holotape-c\"", "\"id\": \"Holotape-c\""), m, "id"),
        ("other kind", Pkg::edit("\"kind\": \"holotape\"", "\"kind\": \"app\""), m, "kind"),
        ("empty list", Pkg::json("{\"format\": 1, \"templates\": []}"), m, "empty"),
        ("not JSON", Pkg::json("{"), m, "JSON"),
        ("32 levels deep: read, then the key refused", Pkg::edit("\"format\": 1", &format!("\"format\": 1, \"deep\": {}1{}", "[".repeat(31), "]".repeat(31))), m, "deep is not a field"),
        ("33 levels deep", Pkg::edit("\"format\": 1", &format!("\"format\": 1, \"deep\": {}1{}", "[".repeat(32), "]".repeat(32))), m, "levels deep"),
        ("format 2", Pkg::edit("\"format\": 1", "\"format\": 2"), "templates: format", "newer tool"),
        ("format 0", Pkg::edit("\"format\": 1", "\"format\": 0"), "templates: format", "positive"),
        ("ids not sorted", Pkg::json(&two.replace("holotape-b", "holotape-z")), m, "sorted"),
        ("not in sdk.json", Pkg::spec().not_in_sdk("holotape-c/icon.pbm"), "package: manifest", "holotape-c/icon.pbm"),
        ("ghost in sdk.json", Pkg::spec().ghost_in_sdk("LICENSES/X.txt"), "package: manifest", "LICENSES/X.txt"),
        // The property table of "The templates package", one row each.
        ("version not X.Y.Z", Pkg::spec().sdk_edit("\"0.1.0\"", "\"0.1\""), "package: manifest", "version"),
        ("abi present", Pkg::spec().sdk_edit("\"built_from\"", "\"abi\": \"0.1\", \"built_from\""), "package: manifest", "abi"),
        ("tools present", Pkg::spec().sdk_edit("\"built_from\"", "\"tools\": [], \"built_from\""), "package: manifest", "tools"),
        ("firmware present", Pkg::spec().sdk_edit("\"built_from\"", "\"firmware\": {}, \"built_from\""), "package: manifest", "firmware"),
        ("requires nonempty", Pkg::spec().sdk_edit("\"licences\"", "\"requires\": [{\"name\": \"pipos\", \"abi\": \"1.3\"}], \"licences\""), "package: manifest", "requires names pipos"),
        ("built_from other repo", Pkg::spec().sdk_edit("RobCo-Reel", "Pip-OS"), "package: manifest", "built_from"),
        ("built_from two repos", Pkg::spec().sdk_edit("\"built_from\": [", "\"built_from\": [{\"repo\": \"Pip-OS\", \"commit\": \"1111111111111111111111111111111111111111\"}, "), "package: manifest", "built_from"),
        ("built_from empty", Pkg::spec().sdk_edit("{\"repo\": \"RobCo-Reel\", \"commit\": \"3333333333333333333333333333333333333333\"}", ""), "package: manifest", "built_from"),
        ("formats lacks one", Pkg::spec().sdk_edit(", \"scenario\": 1", ""), "package: manifest", "formats.scenario"),
        ("formats of pipos", Pkg::spec().sdk_edit("\"scenario\": 1", "\"scenario\": 1, \"rimg\": 1"), "package: manifest", "formats.rimg"),
        ("formats unknown value", Pkg::spec().sdk_edit("\"project\": 1", "\"project\": 2"), "package: format", "project"),
        ("licence not MIT", Pkg::spec().sdk_edit("\"spdx\": \"MIT\"", "\"spdx\": \"GPL-3.0-only\""), "package: manifest", "GPL-3.0-only"),
        ("a second licence", Pkg::spec().sdk_edit("\"spdx\": \"MIT\"}", "\"spdx\": \"MIT\"}, {\"paths\": [\"holotape-c/src\"], \"spdx\": \"Apache-2.0\"}"), "package: manifest", "Apache-2.0"),
        ("a prefix that ends with a slash", Pkg::spec().sdk_edit("\"paths\": [\"\"]", "\"paths\": [\"holotape-c/\", \"LICENSES\", \"templates.json\"]"), "package: manifest", "holotape-c/"),
        ("a prefix twice", Pkg::spec().sdk_edit("\"paths\": [\"\"]", "\"paths\": [\"\", \"LICENSES\", \"LICENSES\"]"), "package: manifest", "comes twice"),
        ("a path no licence covers", Pkg::spec().sdk_edit("\"paths\": [\"\"]", "\"paths\": [\"holotape-c\", \"LICENSES\"]"), "package: manifest", "templates.json"),
        ("a prefix is no folder", Pkg::spec().sdk_edit("\"paths\": [\"\"]", "\"paths\": [\"holotape\", \"LICENSES\", \"templates.json\"]"), "package: manifest", "holotape-c/icon.pbm"),
        ("no licences", Pkg::spec().sdk_edit("{\"paths\": [\"\"], \"spdx\": \"MIT\"}", ""), "package: manifest", "licences is empty"),
    ]
}

#[test]
fn every_broken_rule_is_refused_with_its_code_and_names_the_path() {
    for (tag, p, code, named) in bad_cases() {
        let e = p.check(&Limits::DEFAULT).unwrap_err();
        assert_eq!(e.code, code, "{tag}: {e}");
        assert!(e.detail.contains(named), "{tag}: {e}");
    }
}

/// The `sdk.json` RobCo-Reel's `tools/templates_package.py` writes: one
/// `RobCo-Reel` entry, the three formats, empty `requires`, one MIT entry
/// for path `""`. Licences that cover each file by its folders pass too.
#[test]
fn the_package_reel_builds_and_licences_by_folder_are_valid() {
    let reel = Pkg::spec().sdk_edit("\"licences\"", "\"requires\": [], \"licences\"");
    assert!(reel.check(&Limits::DEFAULT).is_ok());
    let by_folder = Pkg::spec().sdk_edit(
        "{\"paths\": [\"\"], \"spdx\": \"MIT\"}",
        "{\"paths\": [\"holotape-c\", \"LICENSES\"], \"spdx\": \"MIT\"}, {\"paths\": [\"templates.json\"], \"spdx\": \"MIT\"}",
    );
    assert!(by_folder.check(&Limits::DEFAULT).is_ok());
}

#[test]
fn a_link_or_other_entry_is_refused() {
    let mut entries = Pkg::spec().entries();
    entries.push(Entry {
        path: "holotape-c/link".into(),
        kind: Kind::Other,
        size: 0,
    });
    let p = Pkg::spec();
    let e = validate(
        &p.sdk(),
        Some(SPEC_JSON.as_bytes()),
        &entries,
        &Limits::DEFAULT,
    )
    .unwrap_err();
    assert!(e.detail.contains("holotape-c/link"), "{e}");
}

#[test]
fn the_sdk_json_must_name_templates_and_keep_its_limit() {
    let p = Pkg::spec();
    let mut sdk = p.sdk();
    sdk.name = "pipos".into();
    let e = validate(
        &sdk,
        Some(SPEC_JSON.as_bytes()),
        &p.entries(),
        &Limits::DEFAULT,
    )
    .unwrap_err();
    assert_eq!(e.code, "package: manifest");
    let l = Limits {
        manifest: 99,
        ..Limits::DEFAULT
    };
    let e = p.check(&l).unwrap_err();
    assert_eq!(e.code, "package: manifest");
    assert!(e.detail.contains("99"), "{e}");
    assert!(p.check(&Limits { manifest: 100, ..l }).is_ok());
}

#[test]
fn each_limit_holds_at_its_value_and_refuses_one_below() {
    let p = Pkg::spec();
    let list = SPEC_JSON.len() as u64;
    let file = 9;
    let set = |which: usize, v: u64| {
        let mut l = Limits::DEFAULT;
        match which {
            0 => l.list = v,
            1 => l.file = v,
            2 => l.files = v,
            _ => l.bytes = v,
        }
        l
    };
    for (which, at) in [(0, list), (1, file), (2, 5), (3, 5 * file)] {
        assert!(p.check(&set(which, at)).is_ok(), "limit {which}");
        let e = p.check(&set(which, at - 1)).unwrap_err();
        assert_eq!(e.code, "templates: manifest", "limit {which}");
        assert!(e.detail.contains(&(at - 1).to_string()), "{e}");
    }
}

#[test]
fn template_paths_stay_one_plain_name_per_component() {
    for ok in [
        "template.robco",
        "src/main.c",
        "tests/golden/start/ready.png",
        "a-b/c.d",
    ] {
        assert!(check_path("k", ok).is_ok(), "{ok}");
    }
    for bad in [
        "",
        "/etc/x",
        "../x",
        "a/../x",
        "a/./x",
        "a//x",
        "a\\x",
        "C:x",
        "c:/x",
        "a:b",
        "src/ab:c",
        "-rf",
        "src/-x.c",
        "con",
        "src/NUL.c",
        "Com1.txt",
        "lpt9",
        "a./b",
        "a /b",
        "a\u{1}b",
        "a*b",
        "a?b",
        "src/@NAME@.c",
    ] {
        assert_eq!(
            check_path("k", bad).unwrap_err().code,
            "templates: manifest",
            "{bad}"
        );
    }
}

#[test]
fn reserved_paths_are_refused_in_any_case() {
    for bad in [
        "robco.lock",
        "ROBCO.LOCK",
        "Robco.Lock/x",
        "build/x",
        "BUILD/gen/a.c",
        "build",
        "a.robco",
        "Template.robco",
        "TEMPLATE.ROBCO",
        "src/x.Robco",
        "src/template.robco",
        "x.robco/y.robco",
    ] {
        let e = check_not_reserved("k", bad).unwrap_err();
        assert!(e.detail.contains(bad), "{}", e.detail);
    }
    for ok in [
        "template.robco",
        "robco.toml",
        "x.robco/a.c",
        "builds/x",
        "src/build/x",
        "robco.lock.txt",
        "a.robco.txt",
    ] {
        assert!(check_not_reserved("k", ok).is_ok(), "{ok}");
    }
}

#[test]
fn template_ids_follow_their_rule() {
    for ok in ["holotape-c", "a", "a1-"] {
        assert!(is_template_id(ok), "{ok}");
    }
    for bad in ["", "1a", "-a", "Holotape", "a_b", &"a".repeat(33)] {
        assert!(!is_template_id(bad), "{bad}");
    }
}

#[test]
fn tokens_are_read_from_the_left() {
    let b = b"a @NAME@ x@y.z @@ @a@ @NAME @A_B@";
    let got: Vec<&[u8]> = tokens(b).into_iter().map(|r| &b[r]).collect();
    assert_eq!(got, vec![&b"@NAME@"[..], b"@A_B@"]);
}

/// The `template.robco` of `holotape-c`, as RobCo-Reel's template holds it.
const REEL_TOML: &str = "format = 1\n\n[project]\nname = \"@NAME@\"\ntitle = \"@NAME@\"\nversion = \"0.1.0\"\nkind = \"holotape\"\nsubtype = \"utility\"\nicon = \"icon.pbm\"\n\n[target]\nplatform = \"pipos\"\nabi = \"1.0\"\n\n[build]\nbackend = \"robco\"\nsources = [\"src/*.c\"]\n";

/// The scenario of `holotape-c`, as RobCo-Reel's template holds it.
const REEL_START: &str = "format = 1\n\n[[step]]\nexpect = \"tape: ready\"\n\n[[step]]\nscreen = \"ready\"\n\n[[step]]\ntap = \"dial_push\"\n\n[[step]]\nexit = 0\n";

/// A 32x32 `P1` icon in the shape of RobCo-Reel's: comment lines, then
/// one row of pixels per line.
fn reel_icon() -> Vec<u8> {
    let mut s = String::from("P1\n# SPDX-License-Identifier: MIT\n# A test icon, 32x32.\n32 32\n");
    for y in 0..32 {
        let row: Vec<&str> = (0..32).map(|x| if x == y { "1" } else { "0" }).collect();
        s.push_str(&row.join(" "));
        s.push_str(" \n");
    }
    s.into_bytes()
}

/// Template files in memory, answered as the cache or the archive would.
struct Mem(Vec<(String, bool, Vec<u8>)>);

impl Mem {
    /// The five files of `holotape-c`, in the shape of RobCo-Reel's.
    fn reel() -> Self {
        Self(vec![
            ("icon.pbm".into(), false, reel_icon()),
            ("template.robco".into(), true, REEL_TOML.into()),
            (
                "src/main.c".into(),
                false,
                b"int pip_main(void) { return 0; }\n".to_vec(),
            ),
            (
                "tests/golden/start/ready.png".into(),
                false,
                b"\x89PNG\r\n\x1a\n".to_vec(),
            ),
            ("tests/start.toml".into(), false, REEL_START.into()),
        ])
    }
    fn toml(self, from: &str, to: &str) -> Self {
        assert!(REEL_TOML.contains(from), "{from}");
        self.put(
            "template.robco",
            true,
            REEL_TOML.replacen(from, to, 1).as_bytes(),
        )
    }
    fn put(mut self, path: &str, substitute: bool, bytes: &[u8]) -> Self {
        self.0.retain(|(p, _, _)| p != path);
        self.0.push((path.into(), substitute, bytes.to_vec()));
        self.0.sort();
        self
    }
    fn without(mut self, path: &str) -> Self {
        self.0.retain(|(p, _, _)| p != path);
        self
    }
    fn template(&self) -> Template {
        Template {
            id: "holotape-c".into(),
            title: "T".into(),
            description: "D.".into(),
            kind: "holotape".into(),
            files: self
                .0
                .iter()
                .map(|(p, s, b)| TemplateFile {
                    path: p.clone(),
                    substitute: *s,
                    size: b.len() as u64,
                })
                .collect(),
        }
    }
    fn check(&self) -> Result<(), Error> {
        let t = self.template();
        validate_files(&t, &mut MemFiles(self))
    }
}

struct MemFiles<'a>(&'a Mem);

impl TemplateFiles for MemFiles<'_> {
    fn read(&mut self, _id: &str, file: &TemplateFile) -> Result<&[u8], Error> {
        let (_, _, b) = self.0.0.iter().find(|(p, _, _)| *p == file.path).unwrap();
        Ok(b)
    }
}

#[test]
fn the_files_of_reel_holotape_c_pass() {
    Mem::reel().check().unwrap();
    // No scenario, no icon: a template may hold neither.
    let small = Mem::reel()
        .without("icon.pbm")
        .without("tests/start.toml")
        .without("tests/golden/start/ready.png")
        .toml("icon = \"icon.pbm\"\n", "");
    small.check().unwrap();
}

/// Each rule of "What the files of a template must hold" that this tool
/// reads, broken once: the code and a text the detail names.
#[rustfmt::skip]
#[test]
fn each_file_rule_is_refused_with_its_code() {
    let m = "templates: manifest";
    let long = |n: usize| format!("title = \"@NAME@{}\"", "x".repeat(n));
    let cases: Vec<(&str, Mem, &str, &str)> = vec![
        ("another token", Mem::reel().toml("version", "# @TITLE@\nversion"), "templates: token", "@TITLE@"),
        ("a token in a copied file is kept", Mem::reel().put("src/main.c", false, b"/* @TITLE@ */ int x;\n"), "", ""),
        ("a token in another substitute file", Mem::reel().put("src/main.c", true, b"/* @TITLE@ */\n"), "templates: token", "src/main.c"),
        ("template.robco not substituted", Mem::reel().put("template.robco", false, REEL_TOML.as_bytes()), m, "substitute"),
        ("not a manifest", Mem::reel().toml("format = 1", "format = 2"), m, "format"),
        ("a fixed name", Mem::reel().toml("name = \"@NAME@\"", "name = \"PIPES\""), m, "@NAME@"),
        ("a name and more", Mem::reel().toml("name = \"@NAME@\"", "name = \"@NAME@X\""), m, "@NAME@"),
        ("a name by an escape", Mem::reel().toml("name = \"@NAME@\"", "name = \"\\u0040NAME@\""), m, "template.robco"),
        ("a title of 64 with the name at 8", Mem::reel().toml("title = \"@NAME@\"", &long(56)), "", ""),
        ("a title of 65 with the name at 8", Mem::reel().toml("title = \"@NAME@\"", &long(57)), m, "title"),
        ("a token in the version", Mem::reel().toml("version = \"0.1.0\"", "version = \"@NAME@\""), m, "version"),
        ("an icon not listed", Mem::reel().toml("icon = \"icon.pbm\"", "icon = \"other.pbm\""), m, "other.pbm"),
        ("an icon in another case", Mem::reel().toml("icon = \"icon.pbm\"", "icon = \"Icon.pbm\""), m, "Icon.pbm"),
        ("an icon that is no icon", Mem::reel().put("icon.pbm", false, b"P1\n2 2\n0 1 1 0\n"), m, "icon"),
        ("sources that match nothing", Mem::reel().toml("src/*.c", "lib/*.c"), m, "lib/*.c"),
        ("sources that match no .c", Mem::reel().toml("src/*.c", "src/*").put("src/main.h", false, b"\n"), m, "main.h"),
        ("default sources and no src", Mem::reel().toml("sources = [\"src/*.c\"]\n", "").without("src/main.c").put("main.c", false, b"\n"), m, "src/*.c"),
    ];
    let mut wrong = Vec::new();
    for (tag, mem, code, names) in cases {
        match (mem.check(), code) {
            (Ok(()), "") => {}
            (Err(e), c) if e.code == c && e.detail.contains(names) => {}
            (got, _) => wrong.push(format!("{tag}: {got:?}")),
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The tokens of every file come first, in the order of `files`, then
/// `template.robco`.
#[test]
fn the_tokens_come_before_the_manifest() {
    let mem = Mem::reel()
        .toml("format = 1", "format = 2")
        .put("tests/start.toml", true, b"@X@");
    let e = mem.check().unwrap_err();
    assert_eq!(e.code, "templates: token", "{e}");
}

/// A package of many templates, each with one file: each entry finds its
/// template in a set, and each template its entries.
#[test]
fn a_package_of_many_templates_checks_fast() {
    let n = crate::quick::MANY;
    let list: Vec<String> = (0..n)
        .map(|i| {
            format!(
                r#"{{"id": "t{i:05}", "title": "T", "description": "D", "kind": "holotape",
  "files": [{{"path": "template.robco", "substitute": true}}]}}"#
            )
        })
        .collect();
    let json = format!(r#"{{"format": 1, "templates": [{}]}}"#, list.join(", "));
    let mut p = Pkg::spec_with(&json);
    p.files.retain(|(f, _)| !f.starts_with("holotape-c/"));
    p.files
        .extend((0..n).map(|i| (format!("t{i:05}/template.robco"), b"x\n".to_vec())));
    let limits = Limits {
        list: u64::MAX,
        ..Limits::DEFAULT
    };
    let sdk = p.sdk();
    let entries = p.entries();
    let t = crate::quick::within_bound("templates", || {
        validate(&sdk, Some(json.as_bytes()), &entries, &limits)
    })
    .unwrap();
    assert_eq!(t.len(), n);
}

/// The fenced blocks of `lang` in `part`, in order.
fn fenced<'a>(part: &'a str, lang: &str) -> Vec<&'a str> {
    let open = format!("```{lang}\n");
    part.split(open.as_str())
        .skip(1)
        .map(|b| b.split("```").next().unwrap())
        .collect()
}

/// "The holotape-c template" of SDK_PACKAGE.md gives `templates.json`,
/// `template.robco` and `tests/start.toml` byte for byte, for ABI 1.0 and a
/// push of the list knob. The fixtures here hold the same bytes.
#[test]
fn fixtures_hold_the_template_bytes_of_the_spec() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../external/robco-core/docs/spec/SDK_PACKAGE.md"
    );
    // A checkout on Windows can give the spec CRLF line ends. The bytes the
    // spec means have LF, so compare on those.
    let text = std::fs::read_to_string(path).unwrap().replace("\r\n", "\n");
    let part = text
        .split("### The holotape-c template")
        .nth(1)
        .unwrap()
        .split("\n### ")
        .next()
        .unwrap();
    assert_eq!(fenced(part, "toml"), [REEL_TOML, REEL_START]);
    let spec: serde_json::Value = serde_json::from_str(fenced(part, "json")[0]).unwrap();
    let ours: serde_json::Value = serde_json::from_str(SPEC_JSON).unwrap();
    assert_eq!(spec, ours);
    assert!(REEL_START.contains("\ntap = \"dial_push\"\n"));
    assert!(REEL_TOML.contains("\nabi = \"1.0\"\n"));
}
