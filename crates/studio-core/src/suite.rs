// SPDX-License-Identifier: GPL-3.0-or-later

//! Reads the manifest of a suite release from bytes.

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
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::NotJson(why) => write!(f, "suite manifest: not JSON: {why}"),
            Refusal::KeyTwice(keys) => {
                write!(f, "suite manifest: a key given twice: {}", keys.join(", "))
            }
        }
    }
}

/// One JSON value, as far as the rules need it. An object keeps every pair
/// in file order, a key given twice included.
enum Node {
    #[expect(dead_code, reason = "the shape rules read it")]
    Str(String),
    Obj(Vec<(String, Node)>),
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
        while seq.next_element::<Node>()?.is_some() {}
        Ok(Node::Other)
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
fn keys_twice(node: &Node, out: &mut Vec<String>) {
    if let Node::Obj(pairs) = node {
        for (i, (key, value)) in pairs.iter().enumerate() {
            if pairs[..i].iter().any(|(k, _)| k == key) && !out.contains(key) {
                out.push(key.clone());
            }
            keys_twice(value, out);
        }
    }
}

/// Reads a suite manifest.
pub fn parse(bytes: &[u8]) -> Result<(), Refusal> {
    let tree: Node = serde_json::from_slice(bytes).map_err(|e| Refusal::NotJson(e.to_string()))?;
    let mut twice = Vec::new();
    keys_twice(&tree, &mut twice);
    if !twice.is_empty() {
        return Err(Refusal::KeyTwice(twice));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
