// SPDX-License-Identifier: GPL-3.0-or-later

//! Reads the manifest of a suite release from bytes.

use std::collections::HashSet;
use std::fmt;

/// The six repositories of a suite, in the order of the format.
pub const REPOSITORIES: [&str; 6] = [
    "RobCo-Core",
    "RETROS-BIOS",
    "MFBootAgent",
    "UOS",
    "Pip-OS",
    "Deitrix",
];

/// Why a manifest is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The bytes are not one JSON value. The text is the reader's reason.
    NotJson(String),
    /// An object gives these keys twice. Each is named once, in file order.
    KeyTwice(Vec<String>),
    /// Every rule of the shape that the file breaks, in the Python reader's
    /// order: unknown top keys, `suite`, `repositories`, unknown repositories,
    /// then each of the six in the order of [`REPOSITORIES`]. The problems of
    /// one repository come together: missing, no object, unknown keys,
    /// `version`, `commit`.
    Shape(Vec<Problem>),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::NotJson(why) => write!(f, "suite manifest: not JSON: {why}"),
            Refusal::KeyTwice(keys) => {
                write!(f, "suite manifest: a key given twice: {}", keys.join(", "))
            }
            Refusal::Shape(problems) => {
                write!(f, "suite manifest: {} broken rules", problems.len())?;
                for p in problems {
                    write!(f, "\n{p}")?;
                }
                Ok(())
            }
        }
    }
}

/// A suite manifest that passed every rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// The suite's name, such as `suite-2026.12`.
    pub suite: String,
    /// One entry per repository, in the order of [`REPOSITORIES`].
    pub entries: [Entry; 6],
}

/// What a manifest says of one repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The version every image of the repository seals.
    pub version: crate::manifest::Version,
    /// The commit, 40 lower case hex digits.
    pub commit: String,
}

impl Manifest {
    /// The entry of a repository, by its name in [`REPOSITORIES`].
    pub fn entry(&self, repository: &str) -> Option<&Entry> {
        REPOSITORIES
            .iter()
            .position(|r| *r == repository)
            .map(|i| &self.entries[i])
    }
}

/// One broken rule of the shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// The top value is not an object.
    NotObject,
    /// The top object has a key other than `suite` and `repositories`.
    UnknownKey(String),
    /// `suite` is missing, no string, or not `suite-YYYY.MM` or `suite-YYYY.MM.N`.
    Suite,
    /// `repositories` is missing or no object.
    Repositories,
    /// `repositories` names a repository outside the six.
    UnknownRepository(String),
    /// One of the six is missing.
    MissingRepository(&'static str),
    /// The entry of a repository is no object.
    EntryNotObject(&'static str),
    /// The entry of a repository has a key other than `version` and `commit`.
    EntryUnknownKey(&'static str, String),
    /// The version of a repository is missing, no string, or not `MAJOR.MINOR.PATCH`.
    Version(&'static str),
    /// The commit of a repository is missing, no string, or not 40 lower case hex digits.
    Commit(&'static str),
}

/// A name from the file, cut to 64 bytes at a character boundary.
struct Cut<'a>(&'a str);

impl fmt::Display for Cut<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut end = self.0.len().min(64);
        while !self.0.is_char_boundary(end) {
            end -= 1;
        }
        write!(f, "{:?}", &self.0[..end])?;
        if end < self.0.len() {
            f.write_str(" (cut)")?;
        }
        Ok(())
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::NotObject => f.write_str("the manifest is not an object"),
            Problem::UnknownKey(k) => write!(f, "unknown key {}", Cut(k)),
            Problem::Suite => {
                f.write_str("suite is missing or not suite-YYYY.MM or suite-YYYY.MM.N")
            }
            Problem::Repositories => f.write_str("repositories is missing or not an object"),
            Problem::UnknownRepository(r) => write!(f, "unknown repository {}", Cut(r)),
            Problem::MissingRepository(r) => write!(f, "{r} is missing"),
            Problem::EntryNotObject(r) => write!(f, "{r} is not an object"),
            Problem::EntryUnknownKey(r, k) => write!(f, "{r}: unknown key {}", Cut(k)),
            Problem::Version(r) => write!(
                f,
                "{r}: version is missing or not MAJOR.MINOR.PATCH within 65535.255.255"
            ),
            Problem::Commit(r) => {
                write!(f, "{r}: commit is missing or not 40 lower case hex digits")
            }
        }
    }
}

/// One JSON value, as far as the rules need it. An object keeps every pair
/// in file order, a key given twice included. An array keeps its elements,
/// so the check for a key given twice sees the objects inside it.
enum Node {
    Str(String),
    Obj(Vec<(String, Node)>),
    List(Vec<Node>),
    Other,
}

struct NodeVisitor;

impl<'de> serde::de::Visitor<'de> for NodeVisitor {
    type Value = Node;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON value")
    }

    fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Node, E> {
        Ok(Node::Str(v.to_owned()))
    }

    fn visit_string<E: serde::de::Error>(self, v: String) -> Result<Node, E> {
        Ok(Node::Str(v))
    }

    fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<Node, E> {
        Ok(Node::Other)
    }

    fn visit_i64<E: serde::de::Error>(self, _: i64) -> Result<Node, E> {
        Ok(Node::Other)
    }

    fn visit_u64<E: serde::de::Error>(self, _: u64) -> Result<Node, E> {
        Ok(Node::Other)
    }

    fn visit_f64<E: serde::de::Error>(self, _: f64) -> Result<Node, E> {
        Ok(Node::Other)
    }

    fn visit_unit<E: serde::de::Error>(self) -> Result<Node, E> {
        Ok(Node::Other)
    }

    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Node, A::Error> {
        // Each element is read as a node, not skipped: serde_json skips a
        // value without its depth limit of 128.
        let mut items = Vec::new();
        while let Some(item) = seq.next_element::<Node>()? {
            items.push(item);
        }
        Ok(Node::List(items))
    }

    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Node, A::Error> {
        let mut pairs = Vec::new();
        while let Some(pair) = map.next_entry::<String, Node>()? {
            pairs.push(pair);
        }
        Ok(Node::Obj(pairs))
    }
}

impl<'de> serde::Deserialize<'de> for Node {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Node, D::Error> {
        d.deserialize_any(NodeVisitor)
    }
}

/// Adds each key that an object gives twice to `out`, once, in file order.
/// It looks into every object, inside arrays too.
/// `named` holds the keys of `out`, so each check costs the same however
/// many keys there are.
fn keys_twice<'a>(node: &'a Node, out: &mut Vec<String>, named: &mut HashSet<&'a str>) {
    match node {
        Node::Obj(pairs) => {
            let mut seen = HashSet::with_capacity(pairs.len());
            for (key, value) in pairs {
                if !seen.insert(key.as_str()) && named.insert(key.as_str()) {
                    out.push(key.clone());
                }
                keys_twice(value, out, named);
            }
        }
        Node::List(items) => items.iter().for_each(|item| keys_twice(item, out, named)),
        Node::Str(_) | Node::Other => {}
    }
}

/// Reads a suite manifest.
pub fn parse(bytes: &[u8]) -> Result<Manifest, Refusal> {
    let tree: Node = serde_json::from_slice(bytes).map_err(|e| Refusal::NotJson(e.to_string()))?;
    let mut twice = Vec::new();
    keys_twice(&tree, &mut twice, &mut HashSet::new());
    if !twice.is_empty() {
        return Err(Refusal::KeyTwice(twice));
    }
    read_shape(&tree).map_err(Refusal::Shape)
}

/// The value of a key in an object. No key repeats by now.
fn get<'a>(pairs: &'a [(String, Node)], key: &str) -> Option<&'a Node> {
    pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// An ASCII digit, tested on the byte, so no other script's digit passes.
fn is_digit(b: u8) -> bool {
    b.is_ascii_digit()
}

/// `suite-YYYY.MM` or `suite-YYYY.MM.N`, with ASCII digits only.
fn suite_ok(s: &str) -> bool {
    let Some(rest) = s.as_bytes().strip_prefix(b"suite-") else {
        return false;
    };
    if rest.len() < 7 || !rest[..4].iter().all(|&b| is_digit(b)) || rest[4] != b'.' {
        return false;
    }
    let month = &rest[5..7];
    if !month.iter().all(|&b| is_digit(b))
        || !(b"01".as_slice()..=b"12".as_slice()).contains(&month)
    {
        return false;
    }
    match &rest[7..] {
        [] => true,
        [b'.', n @ ..] => !n.is_empty() && n[0] != b'0' && n.iter().all(|&b| is_digit(b)),
        _ => false,
    }
}

/// One part of a version: ASCII digits, no leading zero unless `0` alone,
/// and at most `limit`. A part of more than five digits is above every
/// limit and is refused before any conversion, so nothing overflows.
fn version_part(p: &[u8], limit: u32) -> Option<u32> {
    if p.is_empty()
        || p.len() > 5
        || !p.iter().all(|&b| is_digit(b))
        || (p.len() > 1 && p[0] == b'0')
    {
        return None;
    }
    let n = p.iter().fold(0u32, |n, &b| n * 10 + u32::from(b - b'0'));
    (n <= limit).then_some(n)
}

/// `MAJOR.MINOR.PATCH`, within what an image header seals: 65535.255.255.
fn version(s: &str) -> Option<crate::manifest::Version> {
    let parts: Vec<&[u8]> = s.as_bytes().split(|&b| b == b'.').collect();
    let [major, minor, patch] = parts.as_slice() else {
        return None;
    };
    Some(crate::manifest::Version {
        major: u16::try_from(version_part(major, 65535)?).ok()?,
        minor: u8::try_from(version_part(minor, 255)?).ok()?,
        patch: u8::try_from(version_part(patch, 255)?).ok()?,
    })
}

/// 40 characters from `0` to `9` and `a` to `f`.
fn commit_ok(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| is_digit(b) || (b'a'..=b'f').contains(&b))
}

fn read_shape(tree: &Node) -> Result<Manifest, Vec<Problem>> {
    let Node::Obj(top) = tree else {
        return Err(vec![Problem::NotObject]);
    };
    let mut problems: Vec<Problem> = top
        .iter()
        .filter(|(k, _)| k != "suite" && k != "repositories")
        .map(|(k, _)| Problem::UnknownKey(k.clone()))
        .collect();
    let suite = match get(top, "suite") {
        Some(Node::Str(s)) if suite_ok(s) => Some(s.clone()),
        _ => {
            problems.push(Problem::Suite);
            None
        }
    };
    let Some(Node::Obj(repos)) = get(top, "repositories") else {
        problems.push(Problem::Repositories);
        return Err(problems);
    };
    problems.extend(
        repos
            .iter()
            .filter(|(k, _)| !REPOSITORIES.contains(&k.as_str()))
            .map(|(k, _)| Problem::UnknownRepository(k.clone())),
    );
    let mut entries = Vec::new();
    for name in REPOSITORIES {
        let entry = match get(repos, name) {
            None => {
                problems.push(Problem::MissingRepository(name));
                continue;
            }
            Some(Node::Obj(entry)) => entry,
            Some(_) => {
                problems.push(Problem::EntryNotObject(name));
                continue;
            }
        };
        problems.extend(
            entry
                .iter()
                .filter(|(k, _)| k != "version" && k != "commit")
                .map(|(k, _)| Problem::EntryUnknownKey(name, k.clone())),
        );
        let v = match get(entry, "version") {
            Some(Node::Str(s)) => version(s),
            _ => None,
        };
        if v.is_none() {
            problems.push(Problem::Version(name));
        }
        let c = match get(entry, "commit") {
            Some(Node::Str(s)) if commit_ok(s) => Some(s.clone()),
            _ => {
                problems.push(Problem::Commit(name));
                None
            }
        };
        if let (Some(version), Some(commit)) = (v, c) {
            entries.push(Entry { version, commit });
        }
    }
    match (suite, <[Entry; 6]>::try_from(entries)) {
        (Some(suite), Ok(entries)) if problems.is_empty() => Ok(Manifest { suite, entries }),
        _ => Err(problems),
    }
}

#[cfg(test)]
mod tests;
