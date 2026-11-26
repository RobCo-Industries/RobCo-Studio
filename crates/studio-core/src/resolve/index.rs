// SPDX-License-Identifier: GPL-3.0-or-later

//! Reads the SDK index.
//!
//! Implements RobCo-Core `docs/spec/SDK_PACKAGE.md`, "The index" and
//! "Reading the index", as read at RobCo-Core commit `e004c73`. Fetching a
//! URL is the caller's. This module reads bytes, and [`read_file`] reads a
//! local index.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::{Map, Value};

use super::{
    Abi, Error, PIPOS, Requirement, TEMPLATES, TOOLS, ToolPin, Version, is_host_name,
    is_package_name, is_sha256, is_tool_version, required_formats, same_but_case,
};

/// The index `format` this module reads. A larger one fails.
pub const FORMAT: u64 = 1;

/// A parsed index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Index {
    /// Every package version, in file order.
    pub packages: Vec<IndexPackage>,
    /// Every `gcc` and `qemu` version, in file order. Entries of other
    /// tools are skipped.
    pub tools: Vec<IndexTool>,
}

/// A `packages` entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexPackage {
    /// The package name.
    pub name: String,
    /// The version.
    pub version: Version,
    /// The ABI. Required for `pipos`, absent for `templates`.
    pub abi: Option<Abi>,
    /// Other packages this one needs, in file order.
    pub requires: Vec<Requirement>,
    /// The tools the package names: `gcc` then `qemu` for `pipos`, empty
    /// for any other package.
    pub tools: Vec<ToolPin>,
    /// Format name to format version.
    pub formats: BTreeMap<String, u64>,
    /// Where the archive is.
    pub url: String,
    /// The archive size in bytes.
    pub size: u64,
    /// The archive's SHA-256.
    pub sha256: String,
}

/// A `tools` entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexTool {
    /// `gcc` or `qemu`.
    pub name: String,
    /// The upstream version, as written.
    pub version: String,
    /// Host name to archive.
    pub archives: BTreeMap<String, Archive>,
}

/// A tool archive object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Archive {
    /// Where the archive is.
    pub url: String,
    /// Its size in bytes.
    pub size: u64,
    /// Its SHA-256.
    pub sha256: String,
    /// The folder inside the archive that holds `bin/`. Empty when `bin/` is
    /// at the top.
    pub root: String,
}

fn entry(at: &str, what: &str) -> Error {
    Error::IndexEntry(format!("{at} {what}"))
}

fn field<'a>(obj: &'a Map<String, Value>, at: &str, key: &str) -> Result<&'a Value, Error> {
    obj.get(key)
        .ok_or_else(|| entry(&format!("{at}.{key}"), "is missing"))
}

fn string<'a>(obj: &'a Map<String, Value>, at: &str, key: &str) -> Result<&'a str, Error> {
    field(obj, at, key)?
        .as_str()
        .ok_or_else(|| entry(&format!("{at}.{key}"), "is not a string"))
}

fn formed<'a>(
    obj: &'a Map<String, Value>,
    at: &str,
    key: &str,
    ok: fn(&str) -> bool,
) -> Result<&'a str, Error> {
    let s = string(obj, at, key)?;
    if ok(s) {
        Ok(s)
    } else {
        Err(entry(
            &format!("{at}.{key}"),
            &format!("= {s:?} breaks its form"),
        ))
    }
}

/// Reads a `url` and checks its form for an index from `source`.
fn url<'a>(obj: &'a Map<String, Value>, at: &str, source: IndexSource) -> Result<&'a str, Error> {
    let s = string(obj, at, "url")?;
    if is_url(s, source) {
        Ok(s)
    } else if source == IndexSource::Https && is_archive_path(s) {
        Err(entry(
            &format!("{at}.url"),
            &format!("= {s:?} is a relative path, and only a local index may hold one"),
        ))
    } else {
        Err(entry(
            &format!("{at}.url"),
            &format!("= {s:?} breaks its form"),
        ))
    }
}

fn top<'a>(obj: &'a Map<String, Value>, key: &str) -> Result<&'a Value, Error> {
    obj.get(key).ok_or_else(|| entry(key, "is missing"))
}

fn uint(obj: &Map<String, Value>, at: &str, key: &str) -> Result<u64, Error> {
    field(obj, at, key)?
        .as_u64()
        .ok_or_else(|| entry(&format!("{at}.{key}"), "is not a non-negative integer"))
}

fn object<'a>(v: &'a Value, at: &str) -> Result<&'a Map<String, Value>, Error> {
    v.as_object().ok_or_else(|| entry(at, "is not an object"))
}

fn array<'a>(v: &'a Value, at: &str) -> Result<&'a Vec<Value>, Error> {
    v.as_array().ok_or_else(|| entry(at, "is not an array"))
}

/// The kind of place an index came from. The caller knows it from the
/// `--index` location, by "Where the index is".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexSource {
    /// A local file.
    Local,
    /// A download from an `https://` URL.
    Https,
}

/// The form of a `url`, by "URLs and paths in an index": `https://` and
/// one or more characters from U+0021 to U+007E, or in a local index a
/// plain path. So an `https` URL holds no space, no control character and
/// nothing outside ASCII.
pub fn is_url(s: &str, source: IndexSource) -> bool {
    match s.strip_prefix("https://") {
        Some(rest) => !rest.is_empty() && rest.bytes().all(|b| matches!(b, 0x21..=0x7e)),
        None => source == IndexSource::Local && is_archive_path(s),
    }
}

/// A plain path by "Plain names" of `SDK_PACKAGE.md`: one or more
/// [`is_plain_name`] components joined by `/`. So it is relative, has no
/// empty, `.` or `..` component, and holds no drive letter and nothing
/// outside ASCII. Every component of a package entry name, a `files`
/// path, a licence prefix and a relative `url` of an index passes it.
pub fn is_archive_path(s: &str) -> bool {
    !s.is_empty() && s.split('/').all(is_plain_name)
}

/// A plain name by "Plain names" of `SDK_PACKAGE.md`: a
/// [`is_portable_name`] whose every character is `A` to `Z`, `a` to `z`,
/// `0` to `9`, `.`, `_`, `-` or `+`. Every name that the suite or a project
/// writes is one.
pub fn is_plain_name(s: &str) -> bool {
    s.bytes().all(is_plain_byte) && is_portable_name(s)
}

/// One of the 66 characters of a plain name.
pub fn is_plain_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'+')
}

/// A portable name by "Portable names" of `SDK_PACKAGE.md`: no file system
/// of Linux, macOS and Windows reads it as more than a name. It refuses
/// `< > : " / \ | ? *`, every control character, a name that ends in a dot
/// or a space, `.` and `..` among them, and a stem that
/// [`is_device_stem`] refuses. Only the entries of a tool archive are held
/// to this rule alone. Every other name is a [`is_plain_name`].
pub fn is_portable_name(s: &str) -> bool {
    if s.is_empty()
        || s.ends_with(['.', ' '])
        || s.chars().any(|c| {
            c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
        })
    {
        return false;
    }
    let stem = s.split('.').next().unwrap_or(s).trim_end_matches(' ');
    !is_device_stem(stem)
}

/// Whether `stem` is a device name of Windows, by the table of "Portable
/// names": `CON`, `PRN`, `AUX`, `NUL`, `COM0` to `COM9` and `LPT0` to
/// `LPT9`, and `COM` and `LPT` followed by `¹`, `²` or `³`. It compares
/// without case, by [`super::same_but_case`]. This is the one device list
/// of the tool.
pub fn is_device_stem(stem: &str) -> bool {
    const PLAIN: [&str; 4] = ["con", "prn", "aux", "nul"];
    const SUPERSCRIPTS: [char; 3] = ['\u{b9}', '\u{b2}', '\u{b3}'];
    if PLAIN.iter().any(|d| super::same_but_case(stem, d)) {
        return true;
    }
    let Some((head, tail)) = stem.split_at_checked(3) else {
        return false;
    };
    if !(super::same_but_case(head, "com") || super::same_but_case(head, "lpt")) {
        return false;
    }
    let mut cs = tail.chars();
    matches!(
        (cs.next(), cs.next()),
        (Some(c), None) if c.is_ascii_digit() || SUPERSCRIPTS.contains(&c)
    )
}

/// The form of a tool archive `root`: empty, or a plain path by
/// [`is_archive_path`], by the archive object of "The index". The install
/// checks it again before use.
pub fn is_root(s: &str) -> bool {
    s.is_empty() || is_archive_path(s)
}

/// Reads a `requires` array, shared with `sdk.json`. `err` builds the error
/// for a place and a reason. An absent array is empty. No entry names
/// `package` itself, and no `name` comes twice.
pub(super) fn requires(
    v: Option<&Value>,
    package: &str,
    at: &str,
    err: &dyn Fn(String) -> Error,
) -> Result<Vec<Requirement>, Error> {
    let Some(v) = v else {
        return Ok(Vec::new());
    };
    let here = format!("{at}requires");
    let items = v
        .as_array()
        .ok_or_else(|| err(format!("{here} is not an array")))?;
    let mut out = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let here = format!("{here}[{i}]");
        let obj = item
            .as_object()
            .ok_or_else(|| err(format!("{here} is not an object")))?;
        let name = obj
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| is_package_name(s))
            .ok_or_else(|| err(format!("{here}.name is missing or not a package name")))?;
        let abi = obj
            .get("abi")
            .and_then(Value::as_str)
            .and_then(Abi::parse)
            .ok_or_else(|| err(format!("{here}.abi is missing or not MAJOR.MINOR")))?;
        if name == package {
            return Err(err(format!(
                "{here}.name = {name:?}: a package cannot require itself"
            )));
        }
        if out.iter().any(|r: &Requirement| r.name == name) {
            return Err(err(format!("{here}.name = {name:?} comes twice")));
        }
        out.push(Requirement {
            name: name.to_owned(),
            abi,
        });
    }
    Ok(out)
}

/// Reads the `abi` of a package, shared with `sdk.json`: required for
/// `pipos`, where it equals the first two parts of the version as text,
/// absent for `templates`, optional for any other package.
pub(super) fn abi(
    v: Option<&Value>,
    name: &str,
    version: Version,
    at: &str,
    err: &dyn Fn(String) -> Error,
) -> Result<Option<Abi>, Error> {
    let here = format!("{at}abi");
    let Some(v) = v else {
        if name == PIPOS {
            return Err(err(format!("{here} is missing, and {PIPOS} requires it")));
        }
        return Ok(None);
    };
    if name == TEMPLATES {
        return Err(err(format!(
            "{here} is present, and {TEMPLATES} must not carry it"
        )));
    }
    let abi = v
        .as_str()
        .and_then(Abi::parse)
        .ok_or_else(|| err(format!("{here} is not MAJOR.MINOR")))?;
    if name == PIPOS && (abi.major, abi.minor) != (version.major, version.minor) {
        return Err(err(format!(
            "{here} = \"{abi}\" does not equal the first two parts of {version}"
        )));
    }
    Ok(Some(abi))
}

/// Reads the `tools` of a package, shared with `sdk.json`: exactly `gcc`
/// then `qemu` for `pipos`, and absent for any other package.
pub(super) fn tool_pins(
    v: Option<&Value>,
    package: &str,
    at: &str,
    err: &dyn Fn(String) -> Error,
) -> Result<Vec<ToolPin>, Error> {
    let here = format!("{at}tools");
    let Some(v) = v else {
        if package == PIPOS {
            return Err(err(format!("{here} is missing")));
        }
        return Ok(Vec::new());
    };
    if package != PIPOS {
        return Err(err(format!(
            "{here} is present, and only {PIPOS} names tools"
        )));
    }
    let items = v
        .as_array()
        .ok_or_else(|| err(format!("{here} is not an array")))?;
    if items.len() != TOOLS.len() {
        return Err(err(format!("{here} must hold exactly gcc then qemu")));
    }
    let mut out = Vec::new();
    for (i, (item, want)) in items.iter().zip(TOOLS).enumerate() {
        let at = format!("{here}[{i}]");
        let obj = item
            .as_object()
            .ok_or_else(|| err(format!("{at} is not an object")))?;
        let name = obj
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| err(format!("{at}.name is missing or not a string")))?;
        if name != want {
            return Err(err(format!(
                "{at}.name = {name:?}, and {here} must hold exactly gcc then qemu"
            )));
        }
        let version = obj
            .get("version")
            .and_then(Value::as_str)
            .filter(|s| is_tool_version(s))
            .ok_or_else(|| err(format!("{at}.version is missing or breaks its form")))?;
        out.push(ToolPin {
            name: name.to_owned(),
            version: version.to_owned(),
        });
    }
    Ok(out)
}

/// Reads `formats`, shared with `sdk.json`: an object of integers that
/// holds every name [`required_formats`] gives for the package `name`.
pub(super) fn formats(
    v: Option<&Value>,
    name: &str,
    at: &str,
    err: &dyn Fn(String) -> Error,
) -> Result<BTreeMap<String, u64>, Error> {
    let here = format!("{at}formats");
    let obj = v
        .ok_or_else(|| err(format!("{here} is missing")))?
        .as_object()
        .ok_or_else(|| err(format!("{here} is not an object")))?;
    let mut out = BTreeMap::new();
    for (k, v) in obj {
        // "One integer per format": a format version is a positive integer,
        // as `format` is. `0`, `-1` and `1.0` are malformed, not unknown, so
        // they fail here and are never passed over by rule 4.
        let n = v
            .as_u64()
            .filter(|n| *n >= 1)
            .ok_or_else(|| err(format!("{here}.{k} = {v} is not a positive integer")))?;
        out.insert(k.clone(), n);
    }
    if let Some(m) = required_formats(name)
        .iter()
        .find(|f| !out.contains_key(**f))
    {
        return Err(err(format!("{here}.{m} is missing, and {name} carries it")));
    }
    Ok(out)
}

fn package(v: &Value, at: &str, source: IndexSource) -> Result<IndexPackage, Error> {
    let obj = object(v, at)?;
    let dot = format!("{at}.");
    let name = formed(obj, at, "name", is_package_name)?.to_owned();
    let version = Version::parse(string(obj, at, "version")?).ok_or_else(|| {
        entry(
            &format!("{at}.version"),
            "is not X.Y.Z with no leading zero",
        )
    })?;
    let abi = abi(obj.get("abi"), &name, version, &dot, &Error::IndexEntry)?;
    let requires = requires(obj.get("requires"), &name, &dot, &Error::IndexEntry)?;
    let tools = tool_pins(obj.get("tools"), &name, &dot, &Error::IndexEntry)?;
    let formats = formats(obj.get("formats"), &name, &dot, &Error::IndexEntry)?;
    let url = url(obj, at, source)?.to_owned();
    let size = uint(obj, at, "size")?;
    let sha256 = formed(obj, at, "sha256", is_sha256)?.to_owned();
    Ok(IndexPackage {
        name,
        version,
        abi,
        requires,
        tools,
        formats,
        url,
        size,
        sha256,
    })
}

/// Reads a `tools` entry. `None` when its `name` is a string other than
/// `gcc` and `qemu`: such an entry is skipped whole, and nothing else of it
/// is checked.
fn tool(v: &Value, at: &str, source: IndexSource) -> Result<Option<IndexTool>, Error> {
    let obj = object(v, at)?;
    let name = string(obj, at, "name")?;
    if !TOOLS.contains(&name) {
        return Ok(None);
    }
    let version = formed(obj, at, "version", is_tool_version)?.to_owned();
    let archives_at = format!("{at}.archives");
    let mut archives = BTreeMap::new();
    for (host, a) in object(field(obj, at, "archives")?, &archives_at)? {
        let here = format!("{archives_at}.{host}");
        if !is_host_name(host) {
            return Err(entry(&here, "is not a host name"));
        }
        let a = object(a, &here)?;
        archives.insert(
            host.clone(),
            Archive {
                url: url(a, &here, source)?.to_owned(),
                size: uint(a, &here, "size")?,
                sha256: formed(a, &here, "sha256", is_sha256)?.to_owned(),
                root: formed(a, &here, "root", is_root)?.to_owned(),
            },
        );
    }
    Ok(Some(IndexTool {
        name: name.to_owned(),
        version,
        archives,
    }))
}

/// Reads a local index file. A file that is missing or cannot be read
/// gives `index: read`.
pub fn read_file(path: &Path) -> Result<Index, Error> {
    // The person names this file with `--index`. The spec sets it no size
    // limit and no rule on links, so it is not read by `untrusted`.
    let bytes = std::fs::read(path)
        .map_err(|e| Error::IndexRead(format!("{}: {}", path.display(), e.kind())))?;
    parse(&bytes, IndexSource::Local)
}

/// Reads the bytes of an index, in the order of checks of "Reading the
/// index". Fields it does not know are ignored. `source` is where the bytes
/// came from: only a local index may hold a relative `url`.
pub fn parse(bytes: &[u8], source: IndexSource) -> Result<Index, Error> {
    let text = std::str::from_utf8(bytes)
        .map_err(|e| Error::IndexSyntax(format!("not UTF-8 at byte {}", e.valid_up_to())))?;
    let root: Value =
        serde_json::from_str(text).map_err(|e| Error::IndexSyntax(format!("not JSON: {e}")))?;
    let obj = root
        .as_object()
        .ok_or_else(|| Error::IndexSyntax("the top value is not an object".to_owned()))?;
    match obj.get("format") {
        None => return Err(Error::IndexFormat("format is missing".to_owned())),
        Some(v) => match v.as_u64() {
            Some(n) if n > FORMAT => {
                return Err(Error::IndexFormat(format!(
                    "the index has format {n} and this tool reads {FORMAT}: install a newer tool"
                )));
            }
            Some(n) if n >= 1 => {}
            _ => {
                return Err(Error::IndexFormat(
                    "format is not a positive integer".to_owned(),
                ));
            }
        },
    }

    let mut packages = Vec::new();
    for (i, v) in array(top(obj, "packages")?, "packages")?.iter().enumerate() {
        packages.push(package(v, &format!("packages[{i}]"), source)?);
    }
    let mut tools = Vec::new();
    for (i, v) in array(top(obj, "tools")?, "tools")?.iter().enumerate() {
        if let Some(t) = tool(v, &format!("tools[{i}]"), source)? {
            tools.push(t);
        }
    }

    let mut seen = BTreeSet::new();
    for p in &packages {
        if !seen.insert((p.name.as_str(), p.version)) {
            return Err(Error::IndexDuplicate {
                name: p.name.clone(),
                version: p.version.to_string(),
            });
        }
    }
    // Two versions of one tool that differ only in case would name one
    // cache folder where the file system folds case.
    for (i, t) in tools.iter().enumerate() {
        if tools[..i]
            .iter()
            .any(|u| u.name == t.name && same_but_case(&u.version, &t.version))
        {
            return Err(Error::IndexDuplicate {
                name: t.name.clone(),
                version: t.version.clone(),
            });
        }
    }
    Ok(Index { packages, tools })
}
