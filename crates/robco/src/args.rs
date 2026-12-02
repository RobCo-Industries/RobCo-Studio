// SPDX-License-Identifier: GPL-3.0-or-later

//! Reads the command line, by "Options" of RobCo-Core
//! `docs/spec/STUDIO_CLI.md`. A few commands with a few options need no
//! parser crate. Every wrong form gives `usage`. The spec says nothing of `--`;
//! here it ends the options, as in most tools, so a positional argument
//! may start with `-`.
//!
//! Here the tool is stricter than the spec. The spec says `--json` counts
//! wherever it stands, but it was written before `--` existed. Here `--json`
//! counts only before the first `--`; after it, `--json` is a plain argument.
//! [`options_end`] finds that boundary, and both [`parse`] and [`wants_json`]
//! use it, so they cannot differ.

use studio_core::resolve::{Abi, InstallPick, Version};

/// What the command line asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// `robco --version`, `robco -V` or `robco version`.
    Version,
    /// `robco sdk list [--index LOCATION]`.
    SdkList {
        /// The location of the index, when given.
        index: Option<String>,
    },
    /// `robco build [--index LOCATION]`.
    Build {
        /// The location of the index, when given.
        index: Option<String>,
    },
    /// `robco new TEMPLATE NAME`.
    New {
        /// The template's id.
        template: String,
        /// The project name, as given.
        name: String,
    },
    /// `robco sdk install PACKAGE[@VERSION] [--index LOCATION]`.
    SdkInstall {
        /// The package argument as given.
        argument: String,
        /// The name before `@`.
        name: String,
        /// Which versions it allows.
        pick: InstallPick,
        /// The location of the index, when given.
        index: Option<String>,
    },
    /// `robco card check CARD [--manifest FILE] [--sums FILE]`.
    CardCheck {
        /// The path of the card image, as given.
        card: String,
        /// The path of the suite manifest, when given.
        manifest: Option<String>,
        /// The path of the sums file, when given.
        sums: Option<String>,
    },
    /// `robco card boot CARD --boot FILE [--board BOARD] [--timeout
    /// SECONDS] [--input]`.
    CardBoot {
        /// The path of the card image, as given.
        card: String,
        /// The path of the `boot.json`, as given.
        boot: String,
        /// The board, when given.
        board: Option<String>,
        /// The time limit in whole seconds, 1 to 3600.
        timeout: u64,
        /// Whether to run the exchanges.
        input: bool,
    },
}

/// The default `--timeout` of `card boot`, in seconds.
pub const BOOT_TIMEOUT: u64 = 120;

/// A wrong command line: the `usage` error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Usage {
    /// The command the line named, or the empty string.
    pub command: &'static str,
    /// What is wrong, for a person.
    pub detail: String,
}

/// Where the options end: the index of the first `--`, or the length of
/// the list when there is none. Every argument from there on is positional.
pub fn options_end(args: &[String]) -> usize {
    args.iter().position(|a| a == "--").unwrap_or(args.len())
}

/// Whether the tool writes JSON lines: one argument before the first `--`
/// is exactly `--json`.
pub fn wants_json(args: &[String]) -> bool {
    args[..options_end(args)].iter().any(|a| a == "--json")
}

/// Reads the arguments after the program name.
pub fn parse(args: &[String]) -> Result<Command, Usage> {
    let end = options_end(args);
    let words: Vec<&str> = args[..end].iter().map(String::as_str).collect();
    let after: Vec<&str> = args
        .get(end + 1..)
        .unwrap_or_default()
        .iter()
        .map(String::as_str)
        .collect();
    let (command, rest) = match words.as_slice() {
        ["--version"] | ["-V"] | ["version"] => return Ok(Command::Version),
        ["--version" | "-V" | "version", "--json"] | ["--json", "--version" | "-V" | "version"] => {
            return Ok(Command::Version);
        }
        ["sdk", "list", rest @ ..] => ("sdk list", rest),
        ["sdk", "install", rest @ ..] => ("sdk install", rest),
        ["build", rest @ ..] => ("build", rest),
        ["new", rest @ ..] => ("new", rest),
        ["card", "check", rest @ ..] => ("card check", rest),
        ["card", "boot", rest @ ..] => ("card boot", rest),
        [] => {
            return Err(usage(
                "",
                "no command: robco build, new, sdk list, sdk install, card check or card boot",
            ));
        }
        _ => {
            return Err(usage(
                "",
                "unknown command: robco build, new, sdk list, sdk install, card check or card boot",
            ));
        }
    };
    // The options with a value that this command line shows.
    let shown: &[&str] = match command {
        "card check" => &["--manifest", "--sums"],
        "card boot" => &["--boot", "--board", "--timeout"],
        "new" => &[],
        _ => &["--index"],
    };
    // The options with no value that this command line shows.
    let flags: &[&str] = match command {
        "card boot" => &["--input"],
        _ => &[],
    };
    let mut set: Vec<&str> = Vec::new();

    let mut values: Vec<(&str, String)> = Vec::new();
    let mut json = false;
    let mut positional = Vec::new();
    let mut it = rest.iter();
    while let Some(&a) = it.next() {
        let named = shown
            .iter()
            .find(|o| a == **o || a.strip_prefix(**o).is_some_and(|r| r.starts_with('=')));
        if a == "--json" {
            if json {
                return Err(usage(command, "--json is given twice"));
            }
            json = true;
        } else if let Some(&flag) = flags.iter().find(|f| a == **f) {
            if set.contains(&flag) {
                return Err(usage(command, &format!("{flag} is given twice")));
            }
            set.push(flag);
        } else if let Some(&option) = named {
            if values.iter().any(|(o, _)| *o == option) {
                return Err(usage(command, &format!("{option} is given twice")));
            }
            let value = match a.strip_prefix(option).and_then(|r| r.strip_prefix('=')) {
                Some(v) => v,
                // A next argument that is an option, `--json` included, is
                // no value: `--index --json` misses its value.
                None => it
                    .next()
                    .copied()
                    .filter(|v| !v.starts_with('-'))
                    .unwrap_or(""),
            };
            if value.is_empty() {
                return Err(usage(command, &format!("{option} needs a value")));
            }
            values.push((option, value.to_owned()));
        } else if command == "new" && (a == "--index" || a.starts_with("--index=")) {
            // `robco new` shows no `--index`: it reads no index.
            return Err(usage(command, "unknown option --index"));
        } else if a.len() > 1 && a.starts_with('-') {
            return Err(usage(
                command,
                &format!("unknown option {a}; put -- before an argument that starts with -"),
            ));
        } else {
            positional.push(a);
        }
    }
    // `--` ends the options: every later argument is positional, whatever
    // it starts with. So a name such as `-P` can be given.
    positional.extend(after.iter().copied());
    let value = |option: &str| {
        values
            .iter()
            .find(|(o, _)| *o == option)
            .map(|(_, v)| v.clone())
    };
    let index = value("--index");

    match command {
        "sdk list" => match positional.as_slice() {
            [] => Ok(Command::SdkList { index }),
            [extra, ..] => Err(usage(command, &format!("extra argument {extra}"))),
        },
        "new" => match positional.as_slice() {
            [] | [_] => Err(usage(command, "missing argument: robco new TEMPLATE NAME")),
            [template, name] => Ok(Command::New {
                template: (*template).to_owned(),
                name: (*name).to_owned(),
            }),
            [_, _, extra, ..] => Err(usage(command, &format!("extra argument {extra}"))),
        },
        "card check" => match positional.as_slice() {
            [] => Err(usage(command, "missing argument CARD")),
            [card] => Ok(Command::CardCheck {
                card: (*card).to_owned(),
                manifest: value("--manifest"),
                sums: value("--sums"),
            }),
            [_, extra, ..] => Err(usage(command, &format!("extra argument {extra}"))),
        },
        "card boot" => {
            let card = match positional.as_slice() {
                [] => return Err(usage(command, "missing argument CARD")),
                [card] => (*card).to_owned(),
                [_, extra, ..] => {
                    return Err(usage(command, &format!("extra argument {extra}")));
                }
            };
            let boot =
                value("--boot").ok_or_else(|| usage(command, "missing option --boot FILE"))?;
            let timeout = match value("--timeout") {
                None => BOOT_TIMEOUT,
                Some(t) => seconds(&t).ok_or_else(|| {
                    usage(
                        command,
                        &format!("--timeout {t}: whole seconds from 1 to 3600"),
                    )
                })?,
            };
            Ok(Command::CardBoot {
                card,
                boot,
                board: value("--board"),
                timeout,
                input: set.contains(&"--input"),
            })
        }
        "build" => match positional.as_slice() {
            [] => Ok(Command::Build { index }),
            [extra, ..] => Err(usage(command, &format!("extra argument {extra}"))),
        },
        _ => match positional.as_slice() {
            [] => Err(usage(command, "missing argument PACKAGE[@VERSION]")),
            [argument] => {
                let (name, pick) = package_argument(argument).ok_or_else(|| {
                    usage(command, &format!("{argument}: after @ comes X.Y or X.Y.Z"))
                })?;
                Ok(Command::SdkInstall {
                    argument: (*argument).to_owned(),
                    name,
                    pick,
                    index,
                })
            }
            [_, extra, ..] => Err(usage(command, &format!("extra argument {extra}"))),
        },
    }
}

/// Whole seconds from 1 to 3600, written with digits only.
fn seconds(t: &str) -> Option<u64> {
    if t.is_empty() || !t.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    t.parse().ok().filter(|n| (1..=3600).contains(n))
}

fn usage(command: &'static str, detail: &str) -> Usage {
    Usage {
        command,
        detail: detail.to_owned(),
    }
}

/// Splits `PACKAGE[@VERSION]`. `None` for any form after `@` other than
/// `X.Y` and `X.Y.Z`. The name is not checked here: a name the index does
/// not list fails later with `sdk: no package`.
fn package_argument(a: &str) -> Option<(String, InstallPick)> {
    match a.split_once('@') {
        None => Some((a.to_owned(), InstallPick::Newest)),
        Some((name, v)) => {
            let pick = if let Some(abi) = Abi::parse(v) {
                InstallPick::Minor(abi.major, abi.minor)
            } else {
                InstallPick::Exact(Version::parse(v)?)
            };
            Some((name.to_owned(), pick))
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "a test; a failed unwrap is a failed test"
)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Result<Command, Usage> {
        parse(&args.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>())
    }

    fn list(index: Option<&str>) -> Command {
        Command::SdkList {
            index: index.map(str::to_owned),
        }
    }

    #[test]
    fn options_come_in_any_order_and_in_both_forms() {
        assert_eq!(p(&["sdk", "list"]).unwrap(), list(None));
        assert_eq!(
            p(&["build", "--json", "--index=i.json"]).unwrap(),
            Command::Build {
                index: Some("i.json".to_owned())
            }
        );
        assert_eq!(p(&["sdk", "list", "--json"]).unwrap(), list(None));
        assert_eq!(
            p(&["sdk", "list", "--index", "i.json"]).unwrap(),
            list(Some("i.json"))
        );
        assert_eq!(
            p(&["sdk", "list", "--index=i.json", "--json"]).unwrap(),
            list(Some("i.json"))
        );
        let want = Command::SdkInstall {
            argument: "pipos@1.4".to_owned(),
            name: "pipos".to_owned(),
            pick: InstallPick::Minor(1, 4),
            index: Some("i.json".to_owned()),
        };
        assert_eq!(
            p(&["sdk", "install", "pipos@1.4", "--index", "i.json"]).unwrap(),
            want
        );
        assert_eq!(
            p(&["sdk", "install", "--index", "i.json", "pipos@1.4", "--json"]).unwrap(),
            want
        );
    }

    #[test]
    fn new_takes_a_template_and_a_name_in_any_place() {
        let want = Command::New {
            template: "holotape-c".to_owned(),
            name: "PIPES".to_owned(),
        };
        assert_eq!(p(&["new", "holotape-c", "PIPES"]).unwrap(), want);
        assert_eq!(p(&["new", "--json", "holotape-c", "PIPES"]).unwrap(), want);
    }

    #[test]
    fn double_dash_ends_the_options() {
        let new = |name: &str| Command::New {
            template: "holotape-c".to_owned(),
            name: name.to_owned(),
        };
        assert_eq!(p(&["new", "holotape-c", "--", "-P"]).unwrap(), new("-P"));
        assert_eq!(p(&["new", "--", "holotape-c", "-P"]).unwrap(), new("-P"));
        assert_eq!(
            p(&["new", "--json", "--", "holotape-c", "--"]).unwrap(),
            new("--")
        );
        // After `--`, an option's spelling is a positional argument.
        assert_eq!(
            p(&["new", "holotape-c", "--", "--index"]).unwrap(),
            new("--index")
        );
        // `--` alone, with nothing after it, adds nothing.
        assert_eq!(p(&["sdk", "list", "--"]).unwrap(), list(None));
        assert_eq!(p(&["build", "--"]).unwrap(), Command::Build { index: None });
        assert_eq!(
            p(&["sdk", "install", "--index", "i.json", "--", "-x"]).unwrap(),
            Command::SdkInstall {
                argument: "-x".to_owned(),
                name: "-x".to_owned(),
                pick: InstallPick::Newest,
                index: Some("i.json".to_owned()),
            }
        );
    }

    #[test]
    fn a_leading_dash_without_double_dash_stays_an_option() {
        let e = p(&["new", "holotape-c", "-P"]).unwrap_err();
        assert_eq!(e.command, "new");
        assert!(e.detail.contains("unknown option -P"), "{}", e.detail);
        assert!(e.detail.contains("put -- before"), "{}", e.detail);
    }

    #[test]
    fn card_check_takes_a_card_and_two_options_in_any_place() {
        let want = |manifest: Option<&str>, sums: Option<&str>| Command::CardCheck {
            card: "c.img".to_owned(),
            manifest: manifest.map(str::to_owned),
            sums: sums.map(str::to_owned),
        };
        assert_eq!(p(&["card", "check", "c.img"]).unwrap(), want(None, None));
        assert_eq!(
            p(&["card", "check", "--sums=S", "c.img", "--manifest", "m.json"]).unwrap(),
            want(Some("m.json"), Some("S"))
        );
        assert_eq!(
            p(&["card", "check", "--json", "--manifest=-odd", "c.img"]).unwrap(),
            want(Some("-odd"), None)
        );
        assert_eq!(
            p(&["card", "check", "--", "-c.img"]).unwrap(),
            Command::CardCheck {
                card: "-c.img".to_owned(),
                manifest: None,
                sums: None,
            }
        );
    }

    #[test]
    fn card_boot_takes_a_card_and_its_options_in_any_place() {
        assert_eq!(
            p(&["card", "boot", "c.img", "--boot", "b.json"]).unwrap(),
            Command::CardBoot {
                card: "c.img".to_owned(),
                boot: "b.json".to_owned(),
                board: None,
                timeout: BOOT_TIMEOUT,
                input: false,
            }
        );
        assert_eq!(
            p(&[
                "card",
                "boot",
                "--input",
                "--timeout=3600",
                "--board",
                "raspi0",
                "--json",
                "--boot=b.json",
                "c.img"
            ])
            .unwrap(),
            Command::CardBoot {
                card: "c.img".to_owned(),
                boot: "b.json".to_owned(),
                board: Some("raspi0".to_owned()),
                timeout: 3600,
                input: true,
            }
        );
    }

    #[test]
    fn the_three_install_forms() {
        let pick = |a: &str| match p(&["sdk", "install", a]).unwrap() {
            Command::SdkInstall { pick, name, .. } => (name, pick),
            other => unreachable!("{other:?}"),
        };
        assert_eq!(pick("pipos"), ("pipos".to_owned(), InstallPick::Newest));
        assert_eq!(
            pick("pipos@1.4"),
            ("pipos".to_owned(), InstallPick::Minor(1, 4))
        );
        assert_eq!(
            pick("pipos@1.4.0"),
            (
                "pipos".to_owned(),
                InstallPick::Exact(Version::parse("1.4.0").unwrap())
            )
        );
    }

    #[test]
    fn every_wrong_form_is_usage() {
        let cases: &[(&[&str], &str)] = &[
            (&[], ""),
            (&["bogus"], ""),
            (&["build", "extra"], "build"),
            (&["build", "--index"], "build"),
            (&["build", "--bogus"], "build"),
            (&["build", "--json", "--json"], "build"),
            (&["new"], "new"),
            (&["new", "holotape-c"], "new"),
            (&["new", "holotape-c", "PIPES", "extra"], "new"),
            (&["new", "holotape-c", "PIPES", "--index", "i.json"], "new"),
            (&["new", "holotape-c", "-P"], "new"),
            (&["new", "holotape-c", "--", "-P", "--json"], "new"),
            (&["new", "holotape-c", "--", "--", "-P"], "new"),
            (&["new", "--", "holotape-c"], "new"),
            (&["--", "new", "holotape-c", "-P"], ""),
            (
                &["sdk", "install", "--", "--index", "i.json"],
                "sdk install",
            ),
            (&["sdk", "list", "--", "--json"], "sdk list"),
            (&["sdk"], ""),
            (&["sdk", "remove", "pipos"], ""),
            (&["sdk", "doctor"], ""),
            (&["--version", "extra"], ""),
            (&["--json"], ""),
            (&["sdk", "list", "extra"], "sdk list"),
            (&["sdk", "list", "--bogus"], "sdk list"),
            (&["sdk", "list", "-x"], "sdk list"),
            (&["sdk", "list", "--index"], "sdk list"),
            (&["sdk", "list", "--index="], "sdk list"),
            (&["sdk", "list", "--index", "--json"], "sdk list"),
            (&["sdk", "list", "--index", "a", "--index", "b"], "sdk list"),
            (&["sdk", "list", "--json", "--json"], "sdk list"),
            (&["sdk", "install"], "sdk install"),
            (&["sdk", "install", "a", "b"], "sdk install"),
            (&["sdk", "install", "pipos@"], "sdk install"),
            (&["sdk", "install", "pipos@1"], "sdk install"),
            (&["sdk", "install", "pipos@1.04"], "sdk install"),
            (&["sdk", "install", "pipos@1.4.0.1"], "sdk install"),
            (&["sdk", "install", "pipos@latest"], "sdk install"),
            (&["card"], ""),
            (&["card", "boot", "c.img"], "card boot"),
            (&["card", "boot", "--boot", "b.json"], "card boot"),
            (&["card", "boot", "c", "d", "--boot", "b"], "card boot"),
            (&["card", "boot", "c", "--boot"], "card boot"),
            (
                &["card", "boot", "c", "--boot", "b", "--boot", "b"],
                "card boot",
            ),
            (
                &["card", "boot", "c", "--boot", "b", "--input", "--input"],
                "card boot",
            ),
            (
                &["card", "boot", "c", "--boot", "b", "--input=1"],
                "card boot",
            ),
            (
                &["card", "boot", "c", "--boot", "b", "--timeout", "0"],
                "card boot",
            ),
            (
                &["card", "boot", "c", "--boot", "b", "--timeout", "3601"],
                "card boot",
            ),
            (
                &["card", "boot", "c", "--boot", "b", "--timeout", "+5"],
                "card boot",
            ),
            (
                &["card", "boot", "c", "--boot", "b", "--timeout=1.5"],
                "card boot",
            ),
            (
                &["card", "boot", "c", "--boot", "b", "--manifest", "m"],
                "card boot",
            ),
            (
                &["card", "boot", "c", "--boot", "b", "--index", "i"],
                "card boot",
            ),
            (&["card", "check", "c", "--input"], "card check"),
            (&["card", "check"], "card check"),
            (&["card", "check", "a", "b"], "card check"),
            (&["card", "check", "a", "--index", "i.json"], "card check"),
            (&["card", "check", "a", "--manifest"], "card check"),
            (&["card", "check", "a", "--manifest="], "card check"),
            (
                &["card", "check", "a", "--manifest", "--json"],
                "card check",
            ),
            (
                &["card", "check", "a", "--sums=x", "--sums=y"],
                "card check",
            ),
            (&["card", "check", "a", "--manifestx=y"], "card check"),
            (&["card", "check", "a", "--json", "--json"], "card check"),
            (&["build", "--manifest", "m"], "build"),
        ];
        for (args, command) in cases {
            let e = p(args).unwrap_err();
            assert_eq!(e.command, *command, "{args:?}");
            assert!(!e.detail.is_empty());
        }
    }

    #[test]
    fn json_is_found_anywhere() {
        let a = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert!(wants_json(&a(&["bogus", "--json"])));
        assert!(!wants_json(&a(&["sdk", "list", "--json=1"])));
        assert!(wants_json(&a(&["new", "--json", "x", "--", "y"])));
        assert!(!wants_json(&a(&["new", "holotape-c", "--", "--json"])));
    }

    #[test]
    fn parse_and_wants_json_share_the_boundary() {
        let cases: &[&[&str]] = &[
            &["new", "a", "b"],
            &["new", "--json", "a", "b"],
            &["new", "a", "--", "--json"],
            &["new", "--json", "--", "a", "--json"],
            &["new", "--", "a", "--json"],
            &["sdk", "list", "--", "--json"],
            &["sdk", "list", "--json", "--"],
            &["build", "--", "--json"],
        ];
        for args in cases {
            let v: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
            let end = options_end(&v);
            // The parser sees `--json` as an option exactly when wants_json
            // says yes: drop every `--json` before the boundary and the
            // command does not change; drop one after it and it does, or
            // fails, as a positional argument went away.
            let json_before = v[..end].iter().any(|a| a == "--json");
            assert_eq!(wants_json(&v), json_before, "{args:?}");
            let stripped: Vec<String> = v
                .iter()
                .enumerate()
                .filter(|(i, a)| !(*i < end && *a == "--json"))
                .map(|(_, a)| a.clone())
                .collect();
            assert_eq!(parse(&v), parse(&stripped), "{args:?}");
            if let Some(i) = v.iter().skip(end).position(|a| a == "--json") {
                let mut cut = v.clone();
                cut.remove(end + i);
                assert_ne!(parse(&v), parse(&cut), "{args:?}");
            }
        }
    }
}
