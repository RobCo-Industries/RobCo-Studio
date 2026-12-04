// SPDX-License-Identifier: GPL-3.0-or-later

//! Finds the manifest of a project folder, by "The manifest's file name" of
//! RobCo-Core `docs/spec/STUDIO_PROJECT.md`, read at commit `0d77e86`.
//!
//! The manifest is `NAME.robco`, directly in the project root. [`find`]
//! lists the entries whose name ends in `.robco`, in any case, and gives
//! the one there is, or `project: none` or `project: many`. The caller
//! reads that file and checks it as a manifest. Then [`check_file_name`]
//! checks its name against `project.name`, which gives `manifest: file`.
//! The command line and the window both use these two functions.

use std::ffi::OsStr;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use super::{Manifest, ManifestError};

/// The extension of a manifest, as a project writes it.
pub const EXTENSION: &str = ".robco";

/// The name the manifest had before. A folder that holds it gets a hint.
pub const OLD_NAME: &str = "robco.toml";

/// Why a folder has no one manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FindError {
    /// No entry ends in `.robco`. `old` says the folder holds a file
    /// `robco.toml`.
    None {
        /// The folder holds a file named `robco.toml`.
        old: bool,
    },
    /// Two or more entries end in `.robco`, in byte order.
    Many(Vec<String>),
    /// The host refused to list the folder.
    Read {
        /// The folder.
        path: String,
        /// The kind of the host's error.
        reason: String,
    },
}

impl FindError {
    /// The detail that follows the code.
    pub fn detail(&self) -> String {
        match self {
            FindError::None { old: false } => "the folder holds no .robco file".to_owned(),
            FindError::None { old: true } => format!(
                "the folder holds no .robco file but holds {OLD_NAME}, the old name of the \
                 manifest: rename it to the project's name followed by {EXTENSION}"
            ),
            FindError::Many(names) => format!("the folder holds {}", names.join(", ")),
            FindError::Read { path, reason } => format!("{path}: {reason}"),
        }
    }
}

impl fmt::Display for FindError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use crate::codes::ErrorCode;
        write!(f, "{}: {}", self.error_code(), self.detail())
    }
}

impl std::error::Error for FindError {}

impl crate::codes::ErrorCode for FindError {
    fn error_code(&self) -> &'static str {
        match self {
            FindError::None { .. } => "project: none",
            FindError::Many(_) => "project: many",
            FindError::Read { .. } => "io: read",
        }
    }
}

/// Whether a name ends in `.robco`, compared without regard to the case
/// of ASCII letters. A name that is no Unicode text counts too.
pub fn has_extension(name: &OsStr) -> bool {
    let b = name.as_encoded_bytes();
    b.len() >= EXTENSION.len()
        && b[b.len() - EXTENSION.len()..].eq_ignore_ascii_case(EXTENSION.as_bytes())
}

/// Finds the manifest in `root`, and in no parent folder. Every entry whose
/// name ends in `.robco` is a candidate, whatever it is: a folder and a
/// link count too, so reading the one candidate is the caller's step.
pub fn find(root: &Path) -> Result<PathBuf, FindError> {
    let refused = |e: std::io::Error| FindError::Read {
        path: root.display().to_string(),
        reason: e.kind().to_string(),
    };
    let mut found: Vec<std::ffi::OsString> = Vec::new();
    for entry in fs::read_dir(root).map_err(refused)? {
        let name = entry.map_err(refused)?.file_name();
        if has_extension(&name) {
            found.push(name);
        }
    }
    found.sort_by(|a, b| a.as_encoded_bytes().cmp(b.as_encoded_bytes()));
    match found.len() {
        0 => Err(FindError::None {
            old: root.join(OLD_NAME).is_file(),
        }),
        1 => Ok(root.join(&found[0])),
        _ => Err(FindError::Many(
            found
                .iter()
                .map(|n| n.to_string_lossy().into_owned())
                .collect(),
        )),
    }
}

/// The file name a manifest must have: `project.name`, then `.robco`.
pub fn file_name_of(m: &Manifest) -> String {
    format!("{}{EXTENSION}", m.project.name)
}

/// Checks the file name of the manifest at `path` after its own checks:
/// it must be exactly `project.name` followed by `.robco`, in lower case.
pub fn check_file_name(path: &Path, m: &Manifest) -> Result<(), ManifestError> {
    let want = file_name_of(m);
    let have = path.file_name().unwrap_or_default();
    if have == OsStr::new(&want) {
        return Ok(());
    }
    Err(ManifestError::File(format!(
        "{}: the manifest of {} must be named {want}",
        have.to_string_lossy(),
        m.project.name
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codes::ErrorCode;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            static N: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "studio-find-{}-{}-{name}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn file(&self, name: &str) -> &Self {
            fs::write(self.0.join(name), b"").unwrap();
            self
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const PIPES: &str = "format = 1

[project]
name = \"PIPES\"
version = \"1.0.0\"
kind = \"holotape\"
subtype = \"game\"

[target]
platform = \"pipos\"
abi = \"1.3\"
";

    fn pipes() -> Manifest {
        super::super::parse(PIPES.as_bytes()).unwrap()
    }

    #[test]
    fn no_candidate_is_project_none() {
        let d = TempDir::new("none");
        d.file("PIPES.toml").file("robco");
        let e = find(&d.0).unwrap_err();
        assert_eq!(e, FindError::None { old: false });
        assert_eq!(e.error_code(), "project: none");
        assert_eq!(e.exit_code(), 3);
        assert_eq!(
            e.to_string(),
            "project: none: the folder holds no .robco file"
        );
    }

    #[test]
    fn the_old_name_gets_a_hint() {
        let d = TempDir::new("old");
        d.file("robco.toml");
        let e = find(&d.0).unwrap_err();
        assert_eq!(e, FindError::None { old: true });
        assert!(e.detail().contains("robco.toml"), "{e}");
        assert!(e.detail().contains("rename it"), "{e}");
    }

    #[test]
    fn a_folder_named_robco_toml_gets_no_hint() {
        let d = TempDir::new("old-dir");
        fs::create_dir(d.0.join("robco.toml")).unwrap();
        assert_eq!(find(&d.0), Err(FindError::None { old: false }));
    }

    #[test]
    fn two_candidates_are_project_many_in_byte_order() {
        let d = TempDir::new("many");
        d.file("b.robco").file("PIPES.robco").file("a.ROBCO");
        let e = find(&d.0).unwrap_err();
        assert_eq!(
            e,
            FindError::Many(vec![
                "PIPES.robco".into(),
                "a.ROBCO".into(),
                "b.robco".into()
            ])
        );
        assert_eq!(e.error_code(), "project: many");
        assert_eq!(e.exit_code(), 3);
        assert_eq!(
            e.to_string(),
            "project: many: the folder holds PIPES.robco, a.ROBCO, b.robco"
        );
    }

    #[test]
    fn one_candidate_is_found() {
        let d = TempDir::new("one");
        d.file("PIPES.robco").file("robco.toml").file("robco.lock");
        assert_eq!(find(&d.0), Ok(d.0.join("PIPES.robco")));
    }

    #[test]
    fn an_upper_case_extension_is_a_candidate() {
        let d = TempDir::new("upper");
        d.file("PIPES.ROBCO");
        assert_eq!(find(&d.0), Ok(d.0.join("PIPES.ROBCO")));
    }

    #[test]
    fn a_folder_named_x_robco_is_a_candidate() {
        let d = TempDir::new("dir");
        fs::create_dir(d.0.join("x.robco")).unwrap();
        assert_eq!(find(&d.0), Ok(d.0.join("x.robco")));
        d.file("PIPES.robco");
        assert!(matches!(find(&d.0), Err(FindError::Many(_))));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_a_candidate() {
        let d = TempDir::new("link");
        d.file("real.txt");
        std::os::unix::fs::symlink("real.txt", d.0.join("PIPES.robco")).unwrap();
        assert_eq!(find(&d.0), Ok(d.0.join("PIPES.robco")));
    }

    #[test]
    fn a_folder_that_is_not_there_is_io_read() {
        let d = TempDir::new("gone");
        let e = find(&d.0.join("gone")).unwrap_err();
        assert_eq!(e.error_code(), "io: read");
        assert_eq!(e.exit_code(), 9);
    }

    #[test]
    fn the_name_matches() {
        assert_eq!(
            check_file_name(Path::new("x/PIPES.robco"), &pipes()),
            Ok(())
        );
    }

    #[test]
    fn an_upper_case_extension_is_manifest_file() {
        let e = check_file_name(Path::new("PIPES.ROBCO"), &pipes()).unwrap_err();
        assert_eq!(e.code(), "file");
        assert_eq!(e.error_code(), "manifest: file");
        assert_eq!(e.exit_code(), 3);
        assert_eq!(
            e.to_string(),
            "manifest: file: PIPES.ROBCO: the manifest of PIPES must be named PIPES.robco"
        );
    }

    #[test]
    fn a_lower_case_stem_is_manifest_file() {
        let e = check_file_name(Path::new("pipes.robco"), &pipes()).unwrap_err();
        assert_eq!(e.code(), "file");
    }

    #[test]
    fn another_stem_is_manifest_file() {
        let e = check_file_name(Path::new("template.robco"), &pipes()).unwrap_err();
        assert_eq!(
            e.detail(),
            "template.robco: the manifest of PIPES must be named PIPES.robco"
        );
    }

    #[test]
    fn the_extension_is_case_blind() {
        assert!(has_extension(OsStr::new("a.robco")));
        assert!(has_extension(OsStr::new("a.RoBcO")));
        assert!(has_extension(OsStr::new(".robco")));
        assert!(!has_extension(OsStr::new("robco")));
        assert!(!has_extension(OsStr::new("a.robco.bak")));
    }
}
