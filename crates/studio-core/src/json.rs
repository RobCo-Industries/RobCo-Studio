// SPDX-License-Identifier: GPL-3.0-or-later

//! The one way to parse a JSON file of a package or an index.
//!
//! A JSON file of a package nests objects and arrays at most
//! [`MAX_DEPTH`] levels deep. [`parse`] counts the depth on the bytes
//! first, in one pass that skips strings and their escapes, and only then
//! hands the text to `serde_json`.

use std::fmt;

use serde_json::Value;

/// The deepest a JSON file of a package nests objects and arrays. The top
/// object is level 1.
pub const MAX_DEPTH: usize = 32;

/// Why [`parse`] gave no value.
#[derive(Debug)]
pub enum JsonError {
    /// The file nests objects and arrays deeper than [`MAX_DEPTH`].
    TooDeep,
    /// The file is not JSON.
    Syntax(serde_json::Error),
}

impl fmt::Display for JsonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooDeep => write!(
                f,
                "the file nests objects and arrays more than {MAX_DEPTH} levels deep"
            ),
            Self::Syntax(e) => write!(f, "the file is not JSON: {e}"),
        }
    }
}

/// Checks that `bytes` nest objects and arrays at most [`MAX_DEPTH`]
/// levels deep. A bracket inside a string does not count, and an escaped
/// quote does not end a string. It checks nothing else.
pub fn check_depth(bytes: &[u8]) -> Result<(), JsonError> {
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for &b in bytes {
        if in_string {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
            continue;
        }
        match b {
            b'"' => in_string = true,
            b'{' | b'[' => {
                depth += 1;
                if depth > MAX_DEPTH {
                    return Err(JsonError::TooDeep);
                }
            }
            b'}' | b']' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    Ok(())
}

/// Parses `text` by [`check_depth`], then `serde_json`.
pub fn parse(text: &str) -> Result<Value, JsonError> {
    check_depth(text.as_bytes())?;
    serde_json::from_str(text).map_err(JsonError::Syntax)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nested(n: usize) -> String {
        format!("{{\"a\":{}1{}}}", "[".repeat(n - 1), "]".repeat(n - 1))
    }

    #[test]
    fn thirty_two_levels_pass() {
        assert!(parse(&nested(32)).is_ok());
    }

    #[test]
    fn thirty_three_levels_fail() {
        assert!(matches!(parse(&nested(33)), Err(JsonError::TooDeep)));
    }

    #[test]
    fn brackets_inside_a_string_do_not_count() {
        let text = format!(
            "{{\"s\":\"{}\",\"a\":{}1{}}}",
            "[{".repeat(40),
            "[".repeat(31),
            "]".repeat(31)
        );
        assert!(parse(&text).is_ok());
    }

    #[test]
    fn an_escaped_quote_does_not_end_a_string() {
        let text = format!("{{\"s\":\"\\\"{}\"}}", "[".repeat(40));
        assert!(parse(&text).is_ok());
        let text = format!(
            "{{\"s\":\"\\\\\",\"a\":{}1{}}}",
            "[".repeat(32),
            "]".repeat(32)
        );
        assert!(matches!(parse(&text), Err(JsonError::TooDeep)));
    }

    /// `text` with a key the reader ignores, nested `n` levels deep with
    /// the top object.
    fn deep(text: &str, n: usize) -> String {
        let at = text.find('{').unwrap_or(0) + 1;
        let key = format!("\"deep\":{}1{},", "[".repeat(n - 1), "]".repeat(n - 1));
        format!("{}{key}{}", &text[..at], &text[at..])
    }

    #[test]
    fn each_reader_takes_32_levels_and_refuses_33() {
        use crate::codes::ErrorCode;
        use crate::resolve::{index, sdk_json};
        const SDK: &str = include_str!("../tests/fixtures/sdk.json");
        const INDEX: &str = include_str!("../tests/fixtures/index.json");
        const FLAGS: &str = include_str!("../tests/plan/flags.json");
        const BOOT: &str = include_str!("../tests/fixtures/boot.json");

        assert!(sdk_json::parse(deep(SDK, 32).as_bytes()).is_ok());
        let e = sdk_json::parse(deep(SDK, 33).as_bytes()).unwrap_err();
        assert_eq!(e.code(), "package: manifest");

        let local = index::IndexSource::Local;
        assert!(index::parse(deep(INDEX, 32).as_bytes(), local).is_ok());
        let e = index::parse(deep(INDEX, 33).as_bytes(), local).unwrap_err();
        assert_eq!(e.code(), "index: syntax");

        assert!(crate::plan::parse_flags(deep(FLAGS, 32).as_bytes()).is_ok());
        let e = crate::plan::parse_flags(deep(FLAGS, 33).as_bytes()).unwrap_err();
        // A tool turns this `manifest` into `package: manifest`.
        assert_eq!(e.code(), "manifest");

        assert!(crate::boot::parse(&deep(BOOT, 32)).is_ok());
        let e = crate::boot::parse(&deep(BOOT, 33)).unwrap_err();
        assert_eq!(e.error_code(), "package: manifest");
        assert!(e.to_string().contains("levels deep"), "{e}");
    }
}
