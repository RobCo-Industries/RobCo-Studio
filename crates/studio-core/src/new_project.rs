// SPDX-License-Identifier: GPL-3.0-or-later

//! A new project from a template, the core of `robco new`, by "robco new"
//! of RobCo-Core `docs/spec/STUDIO_CLI.md`, and "The templates package",
//! "templates.json" and "Tokens" of `docs/spec/SDK_PACKAGE.md`. The
//! command and the window both call it; the command prints its lines.
//!
//! The program holds no template: every byte it writes comes from the
//! installed `templates` package. It makes the nine checks of the spec in
//! order and writes nothing until all have passed. The spec states the
//! rule they serve in "What robco new leaves": a project this command
//! wrote passes every check a build makes before it needs the index or a
//! package.
//!
//! A package comes from an index, so nothing in it may make the command
//! write outside the new project folder. Three rules hold that:
//!
//! - The package is checked whole by [`templates::validate`],
//!   the check the installer makes too: each template path follows the
//!   path rules of a manifest path, and a few more that keep it one plain
//!   file name per component on every system. The files of the template
//!   are then read and held to [`templates::validate_files`],
//!   the same part the installer runs.
//! - The package is read without following a link at the last component
//!   of a path: `templates.json`, `sdk.json` and each template file must
//!   be regular files, read up to a size limit, and a link under the
//!   template folder fails the package. Each file is opened by
//!   [`untrusted`], and its type, size and bytes come from the
//!   open handle only.
//! - The project is written into a new folder that starts with a dot,
//!   beside the target, made by this run, so no link is in it. Each folder
//!   and file in it is created new. The folder is renamed to `NAME` at the
//!   end, and removed on any failure, so a failure leaves nothing.
//!
//! ## Limits
//!
//! Each check of a path and the act that follows are two steps, and
//! another process can change the path in between. What holds:
//!
//! - A package file swapped for a link after the check is not read: the
//!   open refuses a link at the last component.
//! - A folder of the package swapped for a link is still followed, by the
//!   open of a file under it and by the walk of the template folder. So a
//!   process that writes in the cache can make the command copy bytes from
//!   outside the package. Closing this needs each folder opened in turn
//!   from the package folder, each without following a link, as `openat`
//!   does on Unix. The cache belongs to the person who runs the command,
//!   and only a process that can already write there can do this; such a
//!   process can also change the package files themselves.
//! - The target is checked, then later removed if it was an empty folder
//!   and replaced by a rename. Removing a folder fails on a link and on a
//!   folder that is not empty, and a rename replaces a link itself, never
//!   what it points to. So a change in between makes the command fail or
//!   replace an empty folder or a link, and touches nothing outside.
//! - The temporary folder is made new, so it is never an older folder. A
//!   process that can write in the current folder can swap it or a folder
//!   in it for a link while files are written: a file is then created new
//!   outside the project, never over an existing file. Removing the
//!   temporary folder after a failure does not follow a link. Only a
//!   process that can already write in the person's own folder can do
//!   this, and closing it needs the same folder by folder opening.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use crate::codes::ErrorCode;
use crate::install::{self, Cached};
use crate::manifest;
use crate::resolve::{self, TEMPLATES, Version, sdk_json};
use crate::templates::{self, Entry, Kind, Template, TemplateFile, substitute};
use crate::untrusted::{self, ReadError};

/// What a new project is asked for.
pub struct Request<'a> {
    /// The template's `id`.
    pub template: &'a str,
    /// The project name, as given.
    pub name: &'a str,
    /// The current folder, where `NAME` is written.
    pub cwd: &'a Path,
}

/// What [`create`] wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// The template's `id`.
    pub template: String,
    /// The project name, which is also the folder written in the current
    /// folder.
    pub name: String,
    /// The `/` path of each file written, from the project folder, sorted.
    pub files: Vec<String>,
}

/// The templates of the newest installed `templates` package.
#[derive(Debug, Clone)]
pub struct Templates {
    /// The version of the package.
    pub version: Version,
    /// Its templates, as `templates.json` lists them.
    pub templates: Vec<Template>,
}

/// Why no project was written: a code of the spec's table and a detail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    /// The code, such as `new: exists`.
    pub code: &'static str,
    /// Text for a person.
    pub detail: String,
}

impl Error {
    fn new(code: &'static str, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: detail.into(),
        }
    }

    /// The error of another core error, whose text is `<code>: <detail>`.
    fn of<E: ErrorCode + fmt::Display>(e: &E) -> Self {
        let code = e.error_code();
        let text = e.to_string();
        let detail = text
            .strip_prefix(code)
            .and_then(|t| t.strip_prefix(": "))
            .unwrap_or(&text)
            .to_owned();
        Self::new(code, detail)
    }
}

impl ErrorCode for Error {
    fn error_code(&self) -> &'static str {
        self.code
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.detail)
    }
}

impl std::error::Error for Error {}

/// Checks 3 to 5: the templates of the newest installed package in
/// `cache`, for a tool that lists them before it asks for a name. It
/// writes nothing.
pub fn templates(cache: &Path) -> Result<Templates, Error> {
    let (_, sdk, templates) = package(cache)?;
    Ok(Templates {
        version: sdk.version,
        templates,
    })
}

/// Checks 3 to 5: the folder of the newest package, its `sdk.json` and its
/// checked templates.
fn package(cache: &Path) -> Result<(PathBuf, sdk_json::SdkJson, Vec<Template>), Error> {
    // 3. The newest templates package in the cache.
    let pkg = newest_package(cache)?;

    // 4. Its sdk.json.
    let sdk = read_regular(
        &pkg.join("sdk.json"),
        install::MAX_MANIFEST,
        PACKAGE_MANIFEST,
    )?
    .ok_or_else(|| {
        Error::new(
            PACKAGE_MANIFEST,
            format!(
                "sdk.json is missing from the installed package {}",
                pkg.display()
            ),
        )
    })?;
    let sdk = sdk_json::parse(&sdk).map_err(|e| Error::of(&e))?;

    // 5. The part of the one check that reads no file of a template.
    let list = read_regular(
        &pkg.join(install::TEMPLATES_LIST),
        install::MAX_TEMPLATES_LIST,
        TEMPLATES_MANIFEST,
    )?;
    let entries = package_entries(&pkg, sdk.files.len())?;
    let list = templates::validate(&sdk, list.as_deref(), &entries, &templates::Limits::DEFAULT)
        .map_err(|e| invalid_package(&pkg, e))?;
    Ok((pkg, sdk, list))
}

/// Makes the nine checks in order, then writes the project from the
/// newest templates package in `cache`. Nothing is written until every
/// check has passed, and a failure leaves nothing.
pub fn create(cache: &Path, req: &Request<'_>) -> Result<Written, Error> {
    // 1. The path of the current folder is text.
    if let Some(part) = crate::cache::non_unicode_part(req.cwd) {
        return Err(Error::new(
            "project: path",
            format!(
                "{}: the current folder's path must be valid Unicode text, and {part} is not",
                req.cwd.display()
            ),
        ));
    }

    // 2. The name, as given.
    manifest::check_project_name(req.name).map_err(|e| Error::new("new: name", e.detail()))?;

    // 3 to 5. The newest templates package, its sdk.json and templates.json.
    let (pkg, sdk, list) = package(cache)?;

    // 6. The template asked for.
    let Some(t) = list.iter().find(|t| t.id == req.template) else {
        let ids: Vec<&str> = list.iter().map(|t| t.id.as_str()).collect();
        return Err(Error::new(
            "new: template",
            format!(
                "{} is not a template of templates {}: the package has {}",
                req.template,
                sdk.version,
                ids.join(", ")
            ),
        ));
    };

    // 7. Every file of it, and the part of the one check that reads them.
    let mut cached = CacheFiles {
        pkg: &pkg,
        read: BTreeMap::new(),
    };
    templates::validate_files(t, &mut cached).map_err(|e| invalid_package(&pkg, e))?;
    let files = fill_names(t, &mut cached, req.name)?;

    // 8. The current folder, resolved through every link, and its entries.
    let cwd = fs::canonicalize(req.cwd).map_err(|e| read_failure(req.cwd, &e))?;
    let names = list_names(&cwd)?;

    // 9. No entry that differs from NAME only in case, and the target.
    if let Some(other) = names
        .iter()
        .find(|n| *n != req.name && resolve::same_but_case(n, req.name))
    {
        return Err(Error::new(
            "new: exists",
            format!(
                "{other} in the current folder differs from {} only in case",
                req.name
            ),
        ));
    }
    let target = cwd.join(req.name);
    let empty = target_state(&target, req.name)?;

    write_project(&cwd, req.name, &files, empty)?;

    let mut written: Vec<String> = files.iter().map(|(p, _)| p.clone()).collect();
    written.sort();
    Ok(Written {
        template: t.id.clone(),
        name: req.name.to_owned(),
        files: written,
    })
}

/// Check 8: the names of the entries of `cwd`. A name that is not text is
/// left out: it cannot equal an ASCII name in any case.
fn list_names(cwd: &Path) -> Result<Vec<String>, Error> {
    let mut names = Vec::new();
    for entry in fs::read_dir(cwd).map_err(|e| read_failure(cwd, &e))? {
        let entry = entry.map_err(|e| read_failure(cwd, &e))?;
        if let Ok(n) = entry.file_name().into_string() {
            names.push(n);
        }
    }
    Ok(names)
}

/// A package in the cache that the one check refuses. An older tool may
/// have installed it under a narrower check, and a reinstall skips a
/// finished install, so the line says how to replace it. No command
/// removes a package yet: the folder is deleted by hand. A host that
/// refuses to read is no fault of the package and keeps its own line.
fn invalid_package(pkg: &Path, e: templates::Error) -> Error {
    if e.code == "templates: format" || e.code == "io: read" {
        return Error::new(e.code, e.detail);
    }
    Error::new(
        e.code,
        format!(
            "the installed package {p} is not valid: {d}. No command removes it yet: delete the folder {p}, then run robco sdk install templates",
            p = pkg.display(),
            d = e.detail
        ),
    )
}

/// The files of a template in the cache, read once each, as the one check
/// asks for them.
struct CacheFiles<'a> {
    pkg: &'a Path,
    read: BTreeMap<String, Vec<u8>>,
}

impl templates::TemplateFiles for CacheFiles<'_> {
    fn read(&mut self, id: &str, f: &TemplateFile) -> Result<&[u8], templates::Error> {
        let key = format!("{id}/{}", f.path);
        if !self.read.contains_key(&key) {
            let path = file_path(self.pkg, id, &f.path);
            let changed = || templates::Error {
                code: TEMPLATES_MANIFEST,
                detail: format!("{key}: changed while the command read it"),
            };
            let bytes = read_regular(&path, f.size, TEMPLATES_MANIFEST)
                .map_err(|e| templates::Error {
                    code: e.code,
                    detail: e.detail,
                })?
                .ok_or_else(changed)?;
            if bytes.len() as u64 != f.size {
                return Err(changed());
            }
            self.read.insert(key.clone(), bytes);
        }
        Ok(self.read.get(&key).map_or(&[][..], Vec::as_slice))
    }
}

/// The bytes of each file of `t`, with `@NAME@` replaced in each
/// substitute file. The one check read every file and found no other
/// token, so this changes only the name.
/// `template.robco` is written as `NAME.robco`, the manifest of the new
/// project. Every other file keeps its path.
fn fill_names(
    t: &Template,
    files: &mut CacheFiles<'_>,
    name: &str,
) -> Result<Vec<(String, Vec<u8>)>, Error> {
    let mut out = Vec::with_capacity(t.files.len());
    for f in &t.files {
        let bytes = templates::TemplateFiles::read(files, &t.id, f)
            .map_err(|e| Error::new(e.code, e.detail))?;
        let bytes = if f.substitute {
            substitute(bytes, name.as_bytes()).map_err(|tok| {
                Error::new("templates: token", format!("{}/{}: {tok}", t.id, f.path))
            })?
        } else {
            bytes.to_vec()
        };
        let path = if f.path == templates::TEMPLATE_MANIFEST {
            format!("{name}{}", manifest::find::EXTENSION)
        } else {
            f.path.clone()
        };
        out.push((path, bytes));
    }
    Ok(out)
}

/// Every file and folder of the package folder, as `/` paths from its
/// root, without following a link. The record of the install is left out:
/// it is the cache's, not the package's. A name that is not UTF-8 fails.
/// Far more files than `sdk.json` lists fails at once, so a large tree is
/// not walked; a few more are left to the check, which names them.
fn package_entries(pkg: &Path, listed: usize) -> Result<Vec<Entry>, Error> {
    let mut out = Vec::new();
    let mut files = 0usize;
    let mut stack = vec![(pkg.to_path_buf(), String::new())];
    while let Some((dir, rel)) = stack.pop() {
        for entry in fs::read_dir(&dir).map_err(|e| read_failure(&dir, &e))? {
            let entry = entry.map_err(|e| read_failure(&dir, &e))?;
            let name = entry.file_name().into_string().map_err(|n| {
                Error::new(
                    TEMPLATES_MANIFEST,
                    format!("{rel}{}: not a UTF-8 name", n.to_string_lossy()),
                )
            })?;
            let path = format!("{rel}{name}");
            if path == install::RECORD {
                continue;
            }
            let kind = entry
                .file_type()
                .map_err(|e| read_failure(&entry.path(), &e))?;
            if kind.is_dir() {
                stack.push((entry.path(), format!("{path}/")));
                out.push(Entry::folder(path));
            } else if kind.is_file() {
                let md = entry
                    .metadata()
                    .map_err(|e| read_failure(&entry.path(), &e))?;
                files += 1;
                if files as u64 > (listed as u64).saturating_add(1 + install::MAX_TEMPLATE_FILES) {
                    return Err(Error::new(
                        TEMPLATES_MANIFEST,
                        format!(
                            "{}: holds far more files than sdk.json lists",
                            pkg.display()
                        ),
                    ));
                }
                out.push(Entry::file(path, md.len()));
            } else {
                out.push(Entry {
                    path,
                    kind: Kind::Other,
                    size: 0,
                });
            }
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

fn read_failure(path: &Path, e: &std::io::Error) -> Error {
    Error::new("io: read", format!("{}: {}", path.display(), e.kind()))
}

fn write_failure(path: &Path, e: &std::io::Error) -> Error {
    Error::new("io: write", format!("{}: {}", path.display(), e.kind()))
}

/// Check 3: the highest version in `<cache>/packages/templates/` whose
/// folder holds a finished install. A folder whose name is not a version,
/// or whose install did not end, is no package.
fn newest_package(cache: &Path) -> Result<PathBuf, Error> {
    let none = || {
        Error::new(
            "templates: none",
            format!(
                "{} holds no templates package: run robco sdk install templates",
                cache.display()
            ),
        )
    };
    let dir = cache.join("packages").join(TEMPLATES);
    let entries = match fs::read_dir(&dir) {
        Ok(e) => e,
        // Only a folder that is truly absent, or a file where a folder
        // belongs, holds no package. A refusal is not an absence.
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return Err(none());
        }
        Err(e) => return Err(read_failure(&dir, &e)),
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| read_failure(&dir, &e))?;
        names.push(entry.file_name());
    }
    let v = choose_newest(
        names.iter().filter_map(|n| n.to_str()),
        |v| match install::package_dir(cache, TEMPLATES, &v.to_string()) {
            None => Ok(false),
            Some(folder) => match install::cached(&folder).map_err(|e| Error::of(&e))? {
                Cached::Holds(_) => Ok(true),
                Cached::Missing | Cached::Unfinished => Ok(false),
            },
        },
    )?
    .ok_or_else(none)?;
    install::package_dir(cache, TEMPLATES, &v.to_string())
        .ok_or_else(|| Error::new("internal", "a cached version has no folder name"))
}

/// The version check 3 takes, from the folder names of
/// `<cache>/packages/templates/`. A name that is not `X.Y.Z` is no
/// installed item and is passed over, by "robco new". The versions are walked from
/// the highest, by the order of [`Version`], and `finished` tells whether
/// a version holds a finished install. The first that does is the answer,
/// and no lower one is read, so an old record that cannot be read never
/// hides a newer install. A record that cannot be read above every
/// finished install fails. The order of `names` does not matter.
fn choose_newest<'a>(
    names: impl IntoIterator<Item = &'a str>,
    mut finished: impl FnMut(Version) -> Result<bool, Error>,
) -> Result<Option<Version>, Error> {
    let mut versions: Vec<Version> = names.into_iter().filter_map(Version::parse).collect();
    versions.sort_unstable_by(|a, b| b.cmp(a));
    versions.dedup();
    for v in versions {
        if finished(v)? {
            return Ok(Some(v));
        }
    }
    Ok(None)
}

/// The code of a bad `sdk.json`, by "Reading sdk.json".
const PACKAGE_MANIFEST: &str = "package: manifest";

/// The code of a bad `templates.json` or template file, by "templates.json".
const TEMPLATES_MANIFEST: &str = "templates: manifest";

/// Reads a regular file of the package, up to `limit` bytes, by
/// `studio_core::untrusted::read`: no link followed, no wait on a pipe,
/// and the type and size taken from the open handle. `None` when nothing
/// is there. Something that is not a regular file, a link included, or a
/// file over the limit fails the package with `code`, the code of that
/// file, naming the path. A host that refuses is `io: read`, whatever the
/// file.
fn read_regular(path: &Path, limit: u64, code: &'static str) -> Result<Option<Vec<u8>>, Error> {
    let bad = |why: &str| Error::new(code, format!("{}: {why}", path.display()));
    match untrusted::read(path, limit) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(ReadError::Io(e)) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(ReadError::Io(e)) => Err(read_failure(path, &e)),
        Err(ReadError::Link) => Err(bad("a link, not followed")),
        Err(ReadError::NotFile) => Err(bad("not a regular file")),
        Err(ReadError::TooLarge) => Err(bad(&format!("larger than {limit} bytes"))),
    }
}

/// The path of a template file in the package, from its checked `/` path.
fn file_path(pkg: &Path, id: &str, rel: &str) -> PathBuf {
    let mut p = pkg.join(id);
    p.extend(rel.split('/'));
    p
}

/// The end of check 9: `NAME` does not exist, or is an empty folder. Returns whether
/// it is an empty folder. A link, a file or a folder with anything in it
/// is `new: exists`.
fn target_state(target: &Path, name: &str) -> Result<bool, Error> {
    let exists =
        |why: &str| Error::new("new: exists", format!("{name} in the current folder {why}"));
    match fs::symlink_metadata(target) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(read_failure(target, &e)),
        Ok(md) if md.file_type().is_dir() => {
            let it = fs::read_dir(target).map_err(|e| read_failure(target, &e))?;
            match is_empty(it) {
                Ok(true) => Ok(true),
                Ok(false) => Err(exists("is a folder that is not empty")),
                Err(e) => Err(read_failure(target, &e)),
            }
        }
        Ok(_) => Err(exists("exists and is not a folder")),
    }
}

/// Whether a folder listing holds no entry, by its first item. An item the
/// system fails to read is an error, never an entry.
fn is_empty<T>(mut items: impl Iterator<Item = std::io::Result<T>>) -> std::io::Result<bool> {
    match items.next() {
        None => Ok(true),
        Some(Ok(_)) => Ok(false),
        Some(Err(e)) => Err(e),
    }
}

/// Makes a new folder `.NAME.robco-new-<pid>[-n]` in `cwd`. Made new, so
/// it is never a link or an older folder.
fn make_temp(cwd: &Path, name: &str) -> Result<PathBuf, Error> {
    let pid = std::process::id();
    let mut last = None;
    for n in 0..100 {
        let tmp = if n == 0 {
            cwd.join(format!(".{name}.robco-new-{pid}"))
        } else {
            cwd.join(format!(".{name}.robco-new-{pid}-{n}"))
        };
        match fs::create_dir(&tmp) {
            Ok(()) => return Ok(tmp),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => last = Some((tmp, e)),
            Err(e) => return Err(write_failure(&tmp, &e)),
        }
    }
    match last {
        Some((tmp, e)) => Err(write_failure(&tmp, &e)),
        None => Err(Error::new("internal", "no temporary folder was tried")),
    }
}

/// Writes the files into a new folder beside the target, then renames it to
/// `NAME`. Any failure removes the new folder and is `io: write`.
fn write_project(
    cwd: &Path,
    name: &str,
    files: &[(String, Vec<u8>)],
    empty: bool,
) -> Result<(), Error> {
    let tmp = make_temp(cwd, name)?;
    let target = cwd.join(name);
    let done = fill(&tmp, files).and_then(|()| {
        if empty {
            fs::remove_dir(&target).map_err(|e| write_failure(&target, &e))?;
        }
        fs::rename(&tmp, &target).map_err(|e| {
            if empty {
                // Put back the empty folder the person had.
                let _ = fs::create_dir(&target);
            }
            write_failure(&target, &e)
        })
    });
    if done.is_err() {
        // `remove_dir_all` does not follow links.
        let _ = fs::remove_dir_all(&tmp);
    }
    done
}

/// Writes each file under `root`, with its folders. Every folder and file
/// is created new, so nothing is written through a link.
fn fill(root: &Path, files: &[(String, Vec<u8>)]) -> Result<(), Error> {
    for (rel, bytes) in files {
        let parts: Vec<&str> = rel.split('/').collect();
        let Some((file, dirs)) = parts.split_last() else {
            return Err(Error::new("internal", "an empty template path"));
        };
        let mut path = root.to_path_buf();
        for d in dirs {
            path.push(d);
            match fs::create_dir(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == ErrorKind::AlreadyExists => match fs::symlink_metadata(&path)
                {
                    Ok(md) if md.file_type().is_dir() => {}
                    Ok(_) => {
                        return Err(Error::new(
                            "io: write",
                            format!("{}: a link or not a folder, not followed", path.display()),
                        ));
                    }
                    Err(e) => return Err(write_failure(&path, &e)),
                },
                Err(e) => return Err(write_failure(&path, &e)),
            }
        }
        path.push(file);
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| write_failure(&path, &e))?;
        f.write_all(bytes)
            .and_then(|()| f.sync_all())
            .map_err(|e| write_failure(&path, &e))?;
    }
    Ok(())
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "a test; a failed unwrap is a failed test"
)]
mod tests {
    #[test]
    fn is_empty_tells_an_error_from_an_entry() {
        use std::io::{Error, ErrorKind::PermissionDenied};
        let err = || Error::from(PermissionDenied);
        assert!(is_empty(Vec::<std::io::Result<()>>::new().into_iter()).unwrap());
        assert!(!is_empty(vec![Ok(())].into_iter()).unwrap());
        let e = is_empty(vec![Err::<(), _>(err())].into_iter()).unwrap_err();
        assert_eq!(e.kind(), PermissionDenied);
        let e = is_empty(vec![Err(err()), Ok(())].into_iter()).unwrap_err();
        assert_eq!(e.kind(), PermissionDenied);
    }

    use super::*;

    /// A folder of this test's own under the system's temp folder, removed
    /// on drop.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let p = std::env::temp_dir()
                .join(format!("studio-core-new-project-{}", std::process::id()));
            let _ = fs::remove_dir_all(&p);
            fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Every order of `items`.
    fn orders<T: Clone>(items: &[T]) -> Vec<Vec<T>> {
        if items.len() <= 1 {
            return vec![items.to_vec()];
        }
        let mut out = Vec::new();
        for i in 0..items.len() {
            let mut rest = items.to_vec();
            let first = rest.remove(i);
            for mut o in orders(&rest) {
                o.insert(0, first.clone());
                out.push(o);
            }
        }
        out
    }

    #[test]
    fn choose_newest_does_not_depend_on_the_listing_order() {
        let v = |s| Version::parse(s).unwrap();
        // 1.0.0 cannot be read, 1.2.0 is unfinished, 1.10.0 is finished.
        let state = |x: Version| {
            if x == v("1.0.0") {
                Err(Error::new("io: read", "1.0.0/.robco-archive"))
            } else {
                Ok(x == v("1.10.0") || x == v("1.9.0"))
            }
        };
        let names = ["1.0.0", "1.2.0", "1.10.0", "1.9.0", "notes", "1.03.0"];
        for o in orders(&names) {
            let got = choose_newest(o.iter().copied(), state).unwrap();
            assert_eq!(got, Some(v("1.10.0")), "{o:?}");
        }
        // An unreadable record above every finished install fails, in
        // every order; below one it is never read.
        for o in orders(&["1.0.0", "0.9.0", "x"]) {
            let e = choose_newest(o.iter().copied(), |x| {
                if x == v("1.0.0") {
                    Err(Error::new("io: read", "r"))
                } else {
                    Ok(true)
                }
            })
            .unwrap_err();
            assert_eq!(e.code, "io: read", "{o:?}");
        }
        for o in orders(&["1.2.0", "notes"]) {
            assert_eq!(
                choose_newest(o.iter().copied(), |_| Ok(false)).unwrap(),
                None
            );
        }
    }

    /// Check 1 comes before check 2, on a path no folder needs to hold,
    /// so it runs on systems that refuse such a folder name.
    #[cfg(unix)]
    #[test]
    fn a_current_folder_that_is_not_text_comes_before_the_name() {
        use std::os::unix::ffi::OsStrExt;
        let cwd = Path::new(std::ffi::OsStr::from_bytes(b"/p\xffq"));
        let req = Request {
            template: "holotape-c",
            name: "pipes",
            cwd,
        };
        let f = create(Path::new("/no-cache"), &req).unwrap_err();
        assert_eq!(f.code, "project: path");
    }

    #[test]
    fn only_name_is_replaced_and_nothing_else_changes() {
        let b = b"a @NAME@\r\nb@NAME@@NAME@ x@y.z @@ @a@ @NAME";
        assert_eq!(
            substitute(b, b"PIPES").unwrap(),
            b"a PIPES\r\nbPIPESPIPES x@y.z @@ @a@ @NAME".to_vec()
        );
    }

    #[test]
    fn another_token_is_refused_and_named() {
        let e = substitute(b"x @TITLE@ y", b"P").unwrap_err();
        assert!(e.contains("@TITLE@"), "{e}");
        assert!(substitute(b"@NAME_X@", b"P").is_err());
    }

    #[test]
    fn a_failure_part_way_leaves_nothing() {
        let t = TempDir::new();
        let cwd = &t.0;
        fs::create_dir_all(cwd.join("EMPTY")).unwrap();
        // The second file needs a folder where the first is a file.
        let files = [
            ("a".to_owned(), b"1".to_vec()),
            ("a/b".to_owned(), b"2".to_vec()),
        ];
        for (name, empty) in [("PIPES", false), ("EMPTY", true)] {
            let e = write_project(cwd, name, &files, empty).unwrap_err();
            assert_eq!(e.code, "io: write");
        }
        let mut left: Vec<String> = fs::read_dir(cwd)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        // The empty folder the person had is kept.
        assert_eq!(left, vec!["EMPTY".to_owned()]);
        write_project(cwd, "EMPTY", &[("a/b".to_owned(), b"2".to_vec())], true).unwrap();
        assert_eq!(fs::read(cwd.join("EMPTY/a/b")).unwrap(), b"2");
    }
}
