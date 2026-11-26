// SPDX-License-Identifier: GPL-3.0-or-later

//! The environment of every program the tool starts.
//!
//! GCC reads many variables itself, such as `CPATH`, `LIBRARY_PATH` or
//! `GCC_EXEC_PREFIX`. A person's own value could change the tape or pull a
//! host header into it. So the tool clears the environment and builds a new
//! one from nothing: `PATH` names only the program's own `bin` folder,
//! `LC_ALL` and `LANG` are `C`, and the names of [`COPIED`] come from the
//! person's environment when they hold an absolute path. Nothing else
//! passes. `SOURCE_DATE_EPOCH` does not pass: the build sets no date.

use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::process::Command;

/// The names copied from the person's environment, each only when its
/// value is an absolute path.
#[cfg(unix)]
pub const COPIED: &[&str] = &[
    // The temporary folder of GCC. Unset, GCC uses `/tmp`.
    "TMPDIR",
];

/// The names copied from the person's environment, each only when its
/// value is an absolute path.
#[cfg(windows)]
pub const COPIED: &[&str] = &[
    // The temporary folder of GCC.
    "TEMP",
    // The other name Windows programs read for the temporary folder.
    "TMP",
    // Windows programs fail to start without the system folder.
    "SystemRoot",
    // The older name of the system folder, which some programs still read.
    "windir",
];

/// Windows names are not case sensitive, Unix names are.
fn same_name(a: &OsStr, b: &str) -> bool {
    if cfg!(windows) {
        a.to_str().is_some_and(|a| a.eq_ignore_ascii_case(b))
    } else {
        a == b
    }
}

/// Builds the environment of a program whose `bin` folder is `bin`, from
/// the `parent` environment. The result holds `PATH`, `LC_ALL`, `LANG`
/// and the names of [`COPIED`] the parent holds with an absolute path.
pub fn child_env<I>(parent: I, bin: &Path) -> Vec<(OsString, OsString)>
where
    I: IntoIterator<Item = (OsString, OsString)>,
{
    let parent: Vec<_> = parent.into_iter().collect();
    let mut env = vec![
        (OsString::from("PATH"), bin.as_os_str().to_owned()),
        (OsString::from("LC_ALL"), OsString::from("C")),
        (OsString::from("LANG"), OsString::from("C")),
    ];
    for name in COPIED {
        let found = parent
            .iter()
            .find(|(k, v)| same_name(k, name) && Path::new(v).is_absolute());
        if let Some((_, v)) = found {
            env.push((OsString::from(name), v.clone()));
        }
    }
    env
}

/// A command for the program at `program`, with the environment of
/// [`child_env`] built from the running process's own. Every program the
/// tool starts is made here.
pub fn command(program: &Path) -> Command {
    let bin = program.parent().unwrap_or(Path::new(""));
    let mut c = Command::new(program);
    c.env_clear().envs(child_env(std::env::vars_os(), bin));
    c
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a test")]

    use super::*;

    fn names(env: &[(OsString, OsString)]) -> Vec<String> {
        env.iter()
            .map(|(k, _)| k.to_str().unwrap().to_owned())
            .collect()
    }

    const GCC_NAMES: &[&str] = &[
        "GCC_EXEC_PREFIX",
        "COMPILER_PATH",
        "LIBRARY_PATH",
        "CPATH",
        "C_INCLUDE_PATH",
        "CPLUS_INCLUDE_PATH",
        "OBJC_INCLUDE_PATH",
        "DEPENDENCIES_OUTPUT",
        "SUNPRO_DEPENDENCIES",
        "SOURCE_DATE_EPOCH",
        "LC_MESSAGES",
        "LC_CTYPE",
    ];

    fn abs() -> &'static str {
        if cfg!(windows) { "C:\\x" } else { "/x" }
    }

    #[test]
    fn holds_exactly_the_allowed_names() {
        let mut parent: Vec<(OsString, OsString)> = GCC_NAMES
            .iter()
            .map(|n| ((*n).into(), abs().into()))
            .collect();
        parent.push(("PATH".into(), "/usr/bin".into()));
        parent.push(("LANG".into(), "fr_FR.UTF-8".into()));
        parent.push(("HOME".into(), abs().into()));
        for n in COPIED {
            parent.push(((*n).into(), abs().into()));
        }
        let env = child_env(parent, Path::new("/t/bin"));
        let mut want = vec!["PATH", "LC_ALL", "LANG"];
        want.extend(COPIED);
        assert_eq!(names(&env), want);
        for (k, v) in &env {
            match k.to_str().unwrap() {
                "PATH" => assert_eq!(v, "/t/bin"),
                "LC_ALL" | "LANG" => assert_eq!(v, "C"),
                _ => assert_eq!(v, abs()),
            }
        }
        for n in GCC_NAMES {
            assert!(!names(&env).iter().any(|k| k == n), "{n} passed");
        }
    }

    #[test]
    fn a_relative_or_missing_copied_name_is_left_unset() {
        let parent = COPIED.iter().map(|n| ((*n).into(), "tmp".into()));
        let env = child_env(parent, Path::new("/t/bin"));
        assert_eq!(names(&env), ["PATH", "LC_ALL", "LANG"]);
        let env = child_env(Vec::new(), Path::new("/t/bin"));
        assert_eq!(names(&env), ["PATH", "LC_ALL", "LANG"]);
    }
}
