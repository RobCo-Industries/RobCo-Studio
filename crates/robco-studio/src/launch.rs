// SPDX-License-Identifier: GPL-3.0-or-later

//! What the window shows: the launcher or a project. A path is admitted as
//! a project only when its manifest reads, else it is refused with one
//! reason. Nothing here draws, writes a file or stores a setting.

use std::path::{Path, PathBuf};

use studio_core::manifest::find::{EXTENSION, FindError, OLD_NAME};

use crate::project::{Manifest, OpenError, Project};

/// The file name of a template's manifest, spelled so.
pub const TEMPLATE_NAME: &str = "template.robco";

/// Why a path is no project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// The path names nothing, or the system does not let Studio look.
    /// Holds the system's reason when it is not a plain "not found".
    NotFound(Option<String>),
    /// A file whose name does not end in `.robco`, or no folder and no file.
    NotFolderOrManifest,
    /// A folder with no `.robco` file. `old` says it holds `robco.toml`.
    NoManifest {
        /// The folder holds a file named `robco.toml`.
        old: bool,
    },
    /// The folder's one manifest is `template.robco`.
    Template,
    /// The core refused the project, with the core's reason.
    Refused(String),
    /// The system does not let Studio read the manifest, with its reason.
    Unreadable(String),
}

impl Reason {
    /// The sentence a person reads. It never holds the path.
    pub fn sentence(&self) -> String {
        match self {
            Reason::NotFound(None) => "There is no such folder.".to_owned(),
            Reason::NotFound(Some(r)) => r.clone(),
            Reason::NotFolderOrManifest => "This is not a folder or a .robco file.".to_owned(),
            Reason::NoManifest { old: false } => "This folder has no .robco file.".to_owned(),
            // The project banner in `app.rs` says the same second sentence.
            Reason::NoManifest { old: true } => format!(
                "This folder has no .robco file. It holds {OLD_NAME}, the old name of the \
                 manifest: rename it to the project's name followed by {EXTENSION}."
            ),
            Reason::Template => "This folder is a template. Make a project from it.".to_owned(),
            Reason::Refused(e) => format!("Studio cannot read this project: {e}"),
            Reason::Unreadable(e) => format!("Studio cannot read this project's manifest: {e}"),
        }
    }
}

/// A path that is no project, as given, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// The path as given.
    pub path: PathBuf,
    /// Why.
    pub reason: Reason,
}

/// Open `path` as a project, admitted only when its manifest reads.
pub fn admit(path: &Path) -> Result<Project, Refusal> {
    let refuse = |reason| Refusal {
        path: path.to_owned(),
        reason,
    };
    let p = match Project::try_open(path) {
        Ok(p) => p,
        Err(e) => {
            return Err(refuse(match e {
                OpenError::NotFound(r) => Reason::NotFound(r),
                OpenError::NotFolderOrManifest => Reason::NotFolderOrManifest,
                OpenError::NotItsManifest => {
                    Reason::Refused("this file is not the manifest of its folder".to_owned())
                }
                // The folder's own reason names its path: keep the kind only.
                OpenError::NotOne(FindError::Read { reason, .. }) => Reason::Unreadable(reason),
                OpenError::NotOne(e) => Reason::Refused(e.to_string()),
            }));
        }
    };
    // A template's name is a token the reader refuses. Only a manifest the
    // reader could read counts as a template.
    let read = matches!(p.manifest, Manifest::Read { .. } | Manifest::Refused(_));
    if read
        && p.manifest_path
            .as_deref()
            .and_then(Path::file_name)
            .is_some_and(|n| n == TEMPLATE_NAME)
    {
        return Err(refuse(Reason::Template));
    }
    match p.manifest {
        Manifest::Read { .. } => Ok(p),
        Manifest::Missing { old } => Err(refuse(Reason::NoManifest { old })),
        Manifest::Refused(e) => Err(refuse(Reason::Refused(e))),
        Manifest::Unreadable(e) => Err(refuse(Reason::Unreadable(e))),
    }
}

/// What the window shows.
#[derive(Debug)]
pub enum View<P> {
    /// The launcher, with the last refusal if any.
    Launcher {
        /// The last refusal.
        refused: Option<Refusal>,
    },
    /// An admitted project.
    Project(P),
}

impl<P> View<P> {
    /// The first view: `None` when the window starts with no path, else
    /// what admitting the path gave.
    pub fn start(admitted: Option<Result<P, Refusal>>) -> View<P> {
        match admitted {
            None => View::Launcher { refused: None },
            Some(Ok(p)) => View::Project(p),
            Some(Err(r)) => View::Launcher { refused: Some(r) },
        }
    }

    /// Open what admitting a path gave. In a project, a refusal keeps the
    /// project and is handed back for the status line.
    pub fn open(self, admitted: Result<P, Refusal>) -> (View<P>, Option<Refusal>) {
        match (self, admitted) {
            (_, Ok(p)) => (View::Project(p), None),
            (View::Launcher { .. }, Err(r)) => (View::Launcher { refused: Some(r) }, None),
            (View::Project(p), Err(r)) => (View::Project(p), Some(r)),
        }
    }

    /// Close the project, or stay in the launcher.
    pub fn close(self) -> View<P> {
        match self {
            View::Project(_) => View::Launcher { refused: None },
            launcher => launcher,
        }
    }
}

/// The text of a path for the screen. A long Windows drive path, the
/// prefix `\\?\` then a drive letter, a colon and a backslash, loses its
/// prefix. Every other text stays as it is. It is the same code on every
/// system, and what is stored keeps the path as it is.
pub fn shown_text(text: &str) -> String {
    let Some(rest) = text.strip_prefix(r"\\?\") else {
        return text.to_owned();
    };
    let b = rest.as_bytes();
    if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\' {
        rest.to_owned()
    } else {
        text.to_owned()
    }
}

/// The text of `path` for the screen, by [`shown_text`].
pub fn shown_path(path: &Path) -> String {
    shown_text(&path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::TempDir;

    #[test]
    fn a_long_drive_path_loses_its_prefix() {
        assert_eq!(shown_text(r"\\?\C:\Users\a\proj"), r"C:\Users\a\proj");
        assert_eq!(shown_text(r"\\?\d:\x"), r"d:\x");
        assert_eq!(shown_text(r"\\?\Z:\"), r"Z:\");
    }

    #[test]
    fn every_other_path_stays_as_it_is() {
        for p in [
            r"\\?\UNC\server\share\proj",
            r"\\?\Volume{0123}\proj",
            r"\\?\C:",
            r"\\?\C:proj",
            r"\\?\1:\proj",
            r"\\?\",
            r"\\.\C:\proj",
            r"C:\Users\a\proj",
            r"\\server\share\proj",
            "/home/a/proj",
            r"/\\?\C:\proj",
            "",
        ] {
            assert_eq!(shown_text(p), p);
        }
        assert_eq!(shown_path(Path::new("/a/b")), "/a/b");
    }

    const PIPES: &str = "format = 1\n\n[project]\nname = \"PIPES\"\nversion = \"1.0.0\"\nkind = \"holotape\"\nsubtype = \"game\"\n\n[target]\nplatform = \"pipos\"\nabi = \"1.3\"\n";

    fn reason(path: &Path) -> Reason {
        let r = admit(path).unwrap_err();
        assert_eq!(r.path, path);
        r.reason
    }

    #[test]
    fn a_project_is_admitted() {
        let d = TempDir::new("admit-ok");
        std::fs::write(d.0.join("PIPES.robco"), PIPES).unwrap();
        let p = admit(&d.0).unwrap();
        assert!(matches!(p.manifest, Manifest::Read { .. }));
        let p = admit(&d.0.join("PIPES.robco")).unwrap();
        assert!(matches!(p.manifest, Manifest::Read { .. }));
    }

    #[test]
    fn nothing_there_is_not_found() {
        let d = TempDir::new("admit-gone");
        assert_eq!(reason(&d.0.join("gone")), Reason::NotFound(None));
        assert_eq!(reason(&d.0.join("gone.robco")), Reason::NotFound(None));
        assert_eq!(
            Reason::NotFound(None).sentence(),
            "There is no such folder."
        );
        assert_eq!(
            Reason::NotFound(Some("permission denied".into())).sentence(),
            "permission denied"
        );
    }

    #[test]
    fn another_file_is_not_a_folder_or_manifest() {
        let d = TempDir::new("admit-file");
        std::fs::write(d.0.join("PIPES.robco"), PIPES).unwrap();
        std::fs::write(d.0.join("notes.txt"), "x").unwrap();
        assert_eq!(reason(&d.0.join("notes.txt")), Reason::NotFolderOrManifest);
        assert_eq!(
            Reason::NotFolderOrManifest.sentence(),
            "This is not a folder or a .robco file."
        );
    }

    #[test]
    fn a_folder_without_manifest() {
        let d = TempDir::new("admit-none");
        assert_eq!(reason(&d.0), Reason::NoManifest { old: false });
        std::fs::write(d.0.join("robco.toml"), PIPES).unwrap();
        assert_eq!(reason(&d.0), Reason::NoManifest { old: true });
        assert_eq!(
            Reason::NoManifest { old: false }.sentence(),
            "This folder has no .robco file."
        );
        let s = Reason::NoManifest { old: true }.sentence();
        assert!(
            s.starts_with("This folder has no .robco file. It holds robco.toml"),
            "{s}"
        );
    }

    #[test]
    fn a_template_is_refused_by_its_file_name() {
        let d = TempDir::new("admit-template");
        let t = PIPES.replace("\"PIPES\"", "\"{{name}}\"");
        std::fs::write(d.0.join("template.robco"), &t).unwrap();
        assert_eq!(reason(&d.0), Reason::Template);
        assert_eq!(reason(&d.0.join("template.robco")), Reason::Template);
        assert_eq!(
            Reason::Template.sentence(),
            "This folder is a template. Make a project from it."
        );
        // Another spelling is no template: the reader judges it.
        let d = TempDir::new("admit-template-case");
        std::fs::write(d.0.join("Template.robco"), &t).unwrap();
        assert!(matches!(reason(&d.0), Reason::Refused(_)));
    }

    #[test]
    fn a_readable_template_with_a_valid_manifest_is_a_template() {
        let d = TempDir::new("admit-template-valid");
        std::fs::write(d.0.join("template.robco"), PIPES).unwrap();
        assert_eq!(reason(&d.0), Reason::Template);
    }

    #[test]
    fn a_template_folder_entry_is_unreadable() {
        let d = TempDir::new("admit-template-dir");
        std::fs::create_dir(d.0.join("template.robco")).unwrap();
        assert!(matches!(reason(&d.0), Reason::Unreadable(_)));
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_template_is_unreadable() {
        use std::os::unix::fs::PermissionsExt;
        let d = TempDir::new("admit-template-unreadable");
        let m = d.0.join("template.robco");
        std::fs::write(&m, PIPES).unwrap();
        std::fs::set_permissions(&m, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read(&m).is_ok() {
            eprintln!("skipped: this user can read a mode 000 file, likely root");
            return;
        }
        assert!(matches!(reason(&d.0), Reason::Unreadable(_)));
    }

    #[test]
    fn the_core_refuses() {
        let d = TempDir::new("admit-two");
        std::fs::write(d.0.join("PIPES.robco"), PIPES).unwrap();
        std::fs::write(d.0.join("OTHER.robco"), PIPES).unwrap();
        assert!(matches!(reason(&d.0), Reason::Refused(e) if e.starts_with("project: many")));
        assert!(matches!(
            reason(&d.0.join("OTHER.robco")),
            Reason::Refused(e) if e.starts_with("project: many")
        ));
        let d = TempDir::new("admit-wrong");
        std::fs::write(d.0.join("pipes.robco"), PIPES).unwrap();
        assert!(matches!(reason(&d.0), Reason::Refused(e) if e.starts_with("manifest: file")));
        assert_eq!(
            Reason::Refused("x".into()).sentence(),
            "Studio cannot read this project: x"
        );
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_manifest() {
        use std::os::unix::fs::PermissionsExt;
        let d = TempDir::new("admit-unreadable");
        let m = d.0.join("PIPES.robco");
        std::fs::write(&m, PIPES).unwrap();
        std::fs::set_permissions(&m, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read(&m).is_ok() {
            eprintln!("skipped: this user can read a mode 000 file, likely root");
            return;
        }
        assert!(matches!(reason(&d.0), Reason::Unreadable(_)));
        assert_eq!(
            Reason::Unreadable("x".into()).sentence(),
            "Studio cannot read this project's manifest: x"
        );
    }

    #[test]
    fn no_sentence_holds_the_path() {
        let d = TempDir::new("admit-private");
        for p in [d.0.join("gone"), d.0.clone()] {
            let s = admit(&p).unwrap_err().reason.sentence();
            assert!(!s.contains(&*d.0.to_string_lossy()), "{s}");
        }
    }

    fn refusal(n: &str) -> Refusal {
        Refusal {
            path: PathBuf::from(n),
            reason: Reason::Template,
        }
    }

    #[test]
    fn start_with_no_path_is_the_launcher() {
        assert!(matches!(
            View::<u8>::start(None),
            View::Launcher { refused: None }
        ));
    }

    #[test]
    fn start_with_an_admitted_path_is_the_project() {
        assert!(matches!(View::start(Some(Ok(1u8))), View::Project(1)));
    }

    #[test]
    fn start_with_a_refused_path_keeps_the_refusal() {
        assert!(matches!(
            View::<u8>::start(Some(Err(refusal("a")))),
            View::Launcher { refused: Some(r) } if r == refusal("a")
        ));
    }

    #[test]
    fn launcher_open_admitted_is_the_project() {
        let v = View::<u8>::start(Some(Err(refusal("a"))));
        let (v, back) = v.open(Ok(2));
        assert!(matches!(v, View::Project(2)));
        assert_eq!(back, None);
    }

    #[test]
    fn launcher_open_refused_keeps_the_last_refusal() {
        let v = View::<u8>::start(Some(Err(refusal("a"))));
        let (v, back) = v.open(Err(refusal("b")));
        assert!(matches!(v, View::Launcher { refused: Some(r) } if r == refusal("b")));
        assert_eq!(back, None);
    }

    #[test]
    fn project_open_admitted_replaces_it() {
        let (v, back) = View::Project(1u8).open(Ok(2));
        assert!(matches!(v, View::Project(2)));
        assert_eq!(back, None);
    }

    #[test]
    fn project_open_refused_keeps_it_and_hands_back_the_refusal() {
        let (v, back) = View::Project(1u8).open(Err(refusal("b")));
        assert!(matches!(v, View::Project(1)));
        assert_eq!(back, Some(refusal("b")));
    }

    #[test]
    fn close_is_the_launcher() {
        assert!(matches!(
            View::Project(1u8).close(),
            View::Launcher { refused: None }
        ));
    }
}
