// SPDX-License-Identifier: GPL-3.0-or-later

//! The open project: a folder, its manifest if it has one, and the tree of
//! its files as the Files pane shows it. Folders are read when opened.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use studio_core::manifest::find::{self, FindError};

/// What the folder's manifest, its `NAME.robco` file, said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Manifest {
    /// The folder has no `.robco` file. `old` says it holds a file
    /// `robco.toml`, the manifest's old name.
    Missing {
        /// The folder holds a file named `robco.toml`.
        old: bool,
    },
    /// It has one and it reads: the project name and its target.
    Read {
        /// `project.name`.
        name: String,
        /// `project.title`, empty when absent.
        title: String,
        /// The target.
        target: Target,
        /// What it builds, as the Tape pane shows it: "Holotape, game".
        kind: String,
    },
    /// The core refused it, with the core's reason: two `.robco` files,
    /// a manifest that breaks a rule, or a wrong file name.
    Refused(String),
    /// It is there but could not be read, with the system's reason.
    Unreadable(String),
}

/// The machine a project builds for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// The Pip-OS ABI, as "1.3".
    pub abi: String,
}

impl Target {
    /// Its name, as the toolbar's Target dropdown shows it.
    pub fn name(&self) -> String {
        format!("Pip-OS, ABI {}", self.abi)
    }

    /// What a tape needs, as the Tape pane states it.
    pub fn needs(&self) -> String {
        format!("Pip-OS ABI {}", self.abi)
    }
}

/// One row of the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The file or folder.
    pub path: PathBuf,
    /// Its name.
    pub name: String,
    /// Folders count from 0 at the project's top.
    pub depth: usize,
    /// A folder.
    pub is_dir: bool,
    /// A folder shown open.
    pub open: bool,
}

/// An open folder.
#[derive(Debug)]
pub struct Project {
    /// The folder.
    pub root: PathBuf,
    /// Its manifest.
    pub manifest: Manifest,
    /// The one `.robco` entry the lookup found, whatever it reads as.
    pub manifest_path: Option<PathBuf>,
    open: BTreeSet<PathBuf>,
    /// The rows as last read.
    pub rows: Vec<Row>,
    /// The row last chosen.
    pub selected: Option<PathBuf>,
    /// The last error from reading a folder.
    pub error: Option<String>,
    /// Whether the tree's root row, the project itself, is open.
    pub root_open: bool,
}

/// Whether a file named `name` is shown as a manifest: its name ends in
/// `.robco`, in any case.
pub fn is_manifest_name(name: &str) -> bool {
    find::has_extension(std::ffi::OsStr::new(name))
}

/// `p` as an absolute path without `.` or `..`: resolved through links
/// when it can be, else joined to the working folder.
fn absolute(p: &Path) -> PathBuf {
    std::fs::canonicalize(p)
        .or_else(|_| std::path::absolute(p))
        .unwrap_or_else(|_| p.to_owned())
}

/// Why a path opens no project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenError {
    /// The path names nothing, or the system does not let Studio look.
    /// Holds the system's reason when it is not a plain "not found".
    NotFound(Option<String>),
    /// A file whose name does not end in `.robco`, or no folder and no file.
    NotFolderOrManifest,
    /// A `.robco` file that is not the manifest of its folder.
    NotItsManifest,
    /// The folder of a `.robco` file has no one manifest.
    NotOne(FindError),
}

impl OpenError {
    /// The message `Project::open` gives, with `path` in it.
    fn message(&self, path: &Path) -> String {
        match self {
            OpenError::NotFound(_) | OpenError::NotFolderOrManifest => format!(
                "{} is not a folder or a .robco file. No project is open.",
                path.display()
            ),
            OpenError::NotItsManifest => format!(
                "{} is not the manifest of its folder. No project is open.",
                path.display()
            ),
            OpenError::NotOne(e) => format!(
                "{} is not the one manifest of its folder: {e}. No project is open.",
                path.display()
            ),
        }
    }
}

/// Read the manifest of the folder `root`, found by the core's lookup.
/// Also gives the path of the one `.robco` entry, when there is one.
fn read_manifest(root: &Path) -> (Manifest, Option<PathBuf>) {
    let path = match find::find(root) {
        Ok(p) => p,
        Err(FindError::None { old }) => return (Manifest::Missing { old }, None),
        Err(FindError::Read { reason, .. }) => return (Manifest::Unreadable(reason), None),
        Err(e) => return (Manifest::Refused(e.to_string()), None),
    };
    let m = read_found(&path);
    (m, Some(path))
}

/// Read the manifest at `path`, the one the lookup found.
fn read_found(path: &Path) -> Manifest {
    let path = path.to_owned();
    match crate::document::read_regular(&path, crate::document::MAX_FILE) {
        Err(_)
            if std::fs::metadata(&path)
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) =>
        {
            Manifest::Missing { old: false }
        }
        Err(crate::document::LoadError::Read(e)) => Manifest::Unreadable(e),
        Err(crate::document::LoadError::TooLarge) => Manifest::Unreadable(format!(
            "it is larger than {} MiB, the most Studio reads.",
            crate::document::MAX_FILE / (1024 * 1024)
        )),
        Err(_) => Manifest::Unreadable(
            "it is not a regular file. Studio opens regular files only.".to_owned(),
        ),
        Ok(bytes) => match studio_core::manifest::parse(&bytes)
            .and_then(|m| find::check_file_name(&path, &m).map(|()| m))
        {
            Ok(m) => Manifest::Read {
                name: m.project.name.clone(),
                title: m.project.title.clone(),
                target: Target {
                    abi: format!("{}.{}", m.target.abi.major, m.target.abi.minor),
                },
                kind: format!(
                    "Holotape, {}",
                    match m.project.subtype {
                        studio_core::manifest::Subtype::Game => "game",
                        studio_core::manifest::Subtype::Utility => "utility",
                    }
                ),
            },
            Err(e) => Manifest::Refused(e.to_string()),
        },
    }
}

impl Project {
    /// Open a project and read its top level. `path` is the folder, or
    /// its manifest: a file whose name ends in `.robco`, which must be the
    /// one manifest of the folder that holds it. The root is kept as an
    /// absolute path, so `.` or `my-project` has a name and a parent.
    pub fn open(path: &Path) -> Result<Project, String> {
        Project::try_open(path).map_err(|e| e.message(path))
    }

    /// `open`, with a typed reason when no project opens.
    pub fn try_open(path: &Path) -> Result<Project, OpenError> {
        let meta = match std::fs::metadata(path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(OpenError::NotFound(None));
            }
            Err(e) => return Err(OpenError::NotFound(Some(e.kind().to_string()))),
        };
        let root = if meta.is_dir() {
            absolute(path)
        } else if meta.is_file()
            && let Some(name) = path.file_name()
            && find::has_extension(name)
        {
            let parent = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            let root = absolute(parent);
            match find::find(&root) {
                Ok(found) if found.file_name() == Some(name) => root,
                Ok(_) => return Err(OpenError::NotItsManifest),
                Err(e) => return Err(OpenError::NotOne(e)),
            }
        } else {
            return Err(OpenError::NotFolderOrManifest);
        };
        let root = &root;
        let (manifest, manifest_path) = read_manifest(root);
        let mut p = Project {
            root: root.to_owned(),
            manifest,
            manifest_path,
            open: BTreeSet::new(),
            rows: Vec::new(),
            selected: None,
            error: None,
            root_open: true,
        };
        p.refresh();
        Ok(p)
    }

    /// The project's name: the manifest's, or the folder's.
    pub fn name(&self) -> String {
        match &self.manifest {
            Manifest::Read { name, .. } => name.clone(),
            _ => self.root.file_name().map_or_else(
                || crate::launch::shown_path(&self.root),
                |n| n.to_string_lossy().into_owned(),
            ),
        }
    }

    /// `path` as shown to a person: relative to the project, with `/`.
    pub fn shown(&self, path: &Path) -> String {
        let rel = path.strip_prefix(&self.root).unwrap_or(path);
        rel.components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/")
    }

    /// Open or close a folder row.
    pub fn toggle(&mut self, path: &Path) {
        if path == self.root {
            self.root_open = !self.root_open;
            return;
        }
        if !self.open.remove(path) {
            self.open.insert(path.to_owned());
        }
        self.refresh();
    }

    /// Open (`true`) or close a folder row.
    pub fn set_open(&mut self, path: &Path, open: bool) {
        if path == self.root {
            self.root_open = open;
        } else if open != self.open.contains(path) {
            self.toggle(path);
        }
    }

    /// Read the open folders again.
    pub fn refresh(&mut self) {
        let mut rows = Vec::new();
        self.error = None;
        let root = self.root.clone();
        self.read_into(&root, 0, &mut rows);
        self.rows = rows;
    }

    fn read_into(&mut self, dir: &Path, depth: usize, rows: &mut Vec<Row>) {
        let entries = match std::fs::read_dir(dir) {
            Ok(e) => e,
            Err(e) => {
                self.error = Some(format!("Studio could not read {}: {e}.", self.shown(dir)));
                return;
            }
        };
        let mut list: Vec<(bool, String, PathBuf)> = Vec::new();
        for entry in entries {
            match entry {
                Ok(e) => {
                    let path = e.path();
                    list.push((
                        !path.is_dir(),
                        e.file_name().to_string_lossy().into_owned(),
                        path,
                    ));
                }
                // An entry that cannot be read is reported, not dropped
                // as if it were not there.
                Err(e) => {
                    self.error = Some(format!("Studio could not read {}: {e}.", self.shown(dir)));
                }
            }
        }
        // Folders first, then by name, ignoring case.
        list.sort_by_key(|a| (a.0, a.1.to_lowercase()));
        for (is_file, name, path) in list {
            let open = !is_file && self.open.contains(&path);
            rows.push(Row {
                path: path.clone(),
                name,
                depth,
                is_dir: !is_file,
                open,
            });
            if open {
                self.read_into(&path, depth + 1, rows);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_first_and_open_on_demand() {
        let t = TempDir::new("project");
        let d = &t.0;
        std::fs::create_dir_all(d.join("src")).unwrap();
        std::fs::write(d.join("a.txt"), "a").unwrap();
        std::fs::write(d.join("src/main.c"), "int x;\n").unwrap();
        let mut p = Project::open(d).unwrap();
        let names: Vec<_> = p.rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["src", "a.txt"]);
        assert_eq!(p.manifest, Manifest::Missing { old: false });
        // The root is absolute and through links: rows hang from it.
        assert_eq!(p.root, std::fs::canonicalize(d).unwrap());
        let root = p.root.clone();
        p.toggle(&root.join("src"));
        let names: Vec<_> = p.rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["src", "main.c", "a.txt"]);
        assert_eq!(p.shown(&root.join("src/main.c")), "src/main.c");
    }

    use crate::store::tests::TempDir;

    const PIPES: &str = "format = 1\n\n[project]\nname = \"PIPES\"\nversion = \"1.0.0\"\nkind = \"holotape\"\nsubtype = \"game\"\n\n[target]\nplatform = \"pipos\"\nabi = \"1.3\"\n";

    #[test]
    fn the_manifest_is_found_by_its_extension() {
        let d = TempDir::new("found");
        std::fs::write(d.0.join("PIPES.robco"), PIPES).unwrap();
        let p = Project::open(&d.0).unwrap();
        assert!(
            matches!(&p.manifest, Manifest::Read { name, .. } if name == "PIPES"),
            "{:?}",
            p.manifest
        );
    }

    #[test]
    fn the_manifest_icon_goes_to_robco_files() {
        assert!(is_manifest_name("PIPES.robco"));
        assert!(is_manifest_name("x.ROBCO"));
        assert!(!is_manifest_name("robco.toml"));
        assert!(!is_manifest_name("main.c"));
    }

    #[test]
    fn the_old_name_is_no_manifest() {
        let d = TempDir::new("old-name");
        std::fs::write(d.0.join("robco.toml"), PIPES).unwrap();
        assert_eq!(
            Project::open(&d.0).unwrap().manifest,
            Manifest::Missing { old: true }
        );
    }

    #[test]
    fn a_folder_named_robco_toml_is_not_the_old_name() {
        let d = TempDir::new("old-name-dir");
        std::fs::create_dir(d.0.join("robco.toml")).unwrap();
        assert_eq!(
            Project::open(&d.0).unwrap().manifest,
            Manifest::Missing { old: false }
        );
    }

    #[test]
    fn two_manifests_are_refused() {
        let d = TempDir::new("two");
        std::fs::write(d.0.join("PIPES.robco"), PIPES).unwrap();
        std::fs::write(d.0.join("OTHER.ROBCO"), PIPES).unwrap();
        let p = Project::open(&d.0).unwrap();
        assert_eq!(
            p.manifest,
            Manifest::Refused("project: many: the folder holds OTHER.ROBCO, PIPES.robco".into())
        );
    }

    #[test]
    fn a_wrong_file_name_is_refused() {
        let d = TempDir::new("wrong-name");
        std::fs::write(d.0.join("pipes.robco"), PIPES).unwrap();
        let p = Project::open(&d.0).unwrap();
        assert!(
            matches!(&p.manifest, Manifest::Refused(e) if e.starts_with("manifest: file: pipes.robco")),
            "{:?}",
            p.manifest
        );
    }

    #[test]
    fn a_manifest_file_opens_its_folder() {
        let d = TempDir::new("by-file");
        std::fs::write(d.0.join("PIPES.robco"), PIPES).unwrap();
        let p = Project::open(&d.0.join("PIPES.robco")).unwrap();
        assert_eq!(p.root, std::fs::canonicalize(&d.0).unwrap());
        assert!(matches!(p.manifest, Manifest::Read { .. }));
    }

    #[test]
    fn another_file_is_refused() {
        let d = TempDir::new("other-file");
        std::fs::write(d.0.join("PIPES.robco"), PIPES).unwrap();
        std::fs::write(d.0.join("notes.txt"), "x").unwrap();
        let e = Project::open(&d.0.join("notes.txt")).unwrap_err();
        assert!(e.contains("is not a folder or a .robco file"), "{e}");
        // A .robco file that is not its folder's one manifest.
        std::fs::write(d.0.join("OTHER.robco"), PIPES).unwrap();
        let e = Project::open(&d.0.join("OTHER.robco")).unwrap_err();
        assert!(e.contains("project: many"), "{e}");
        assert!(Project::open(&d.0.join("gone.robco")).is_err());
    }

    /// A manifest that is there but cannot be read is not reported as
    /// missing. Root reads a mode 000 file anyway, so the test checks that
    /// the file really cannot be read, which detects root without `unsafe`
    /// or a new crate, and skips if it can.
    #[cfg(unix)]
    #[test]
    fn unreadable_manifest_is_not_missing() {
        use std::os::unix::fs::PermissionsExt;
        let d = TempDir::new("unreadable");
        let m = d.0.join("PIPES.robco");
        std::fs::write(&m, "[project]\n").unwrap();
        std::fs::set_permissions(&m, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read(&m).is_ok() {
            eprintln!("skipped: this user can read a mode 000 file, likely root");
            return;
        }
        let p = Project::open(&d.0).unwrap();
        assert!(
            matches!(p.manifest, Manifest::Unreadable(_)),
            "{:?}",
            p.manifest
        );
    }

    /// A manifest that is a named pipe does not hang the open.
    #[cfg(unix)]
    #[test]
    fn manifest_pipe_does_not_hang() {
        use crate::document::tests::{mkfifo, within_time};
        let d = TempDir::new("manifest-fifo");
        if !mkfifo(&d.0.join("PIPES.robco")) {
            return;
        }
        let root = d.0.clone();
        let p = within_time(move || Project::open(&root).map(|p| p.manifest))
            .expect("opening a project whose manifest is a pipe hung")
            .unwrap();
        assert!(
            matches!(&p, Manifest::Unreadable(e) if e.contains("regular files only")),
            "{p:?}"
        );
    }
}
