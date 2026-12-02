// SPDX-License-Identifier: GPL-3.0-or-later

//! The name and the password of the refused login of UOS, by "Console
//! input a tool may rely on" in `BOOT_PROTOCOL.md`.

use std::collections::hash_map::RandomState;
use std::fmt;
use std::hash::{BuildHasher, Hasher};

/// The name and the password the UOS exchange sends, without line ends.
/// The name must be no user of the card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Login {
    /// 1 to 16 characters, each `A` to `Z` or a digit.
    pub name: String,
    /// 1 to 32 printable ASCII bytes.
    pub password: String,
}

/// A login of another form than the spec's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BadLogin(pub String);

impl fmt::Display for BadLogin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for BadLogin {}

impl Login {
    /// Checks the form the spec gives.
    pub(super) fn check(&self) -> Result<(), BadLogin> {
        let name = self.name.as_bytes();
        if name.is_empty() || name.len() > 16 {
            return Err(BadLogin(format!(
                "the name has {} characters, not 1 to 16",
                name.len()
            )));
        }
        if !name
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        {
            return Err(BadLogin(format!(
                "the name {:?} holds a character other than A to Z and 0 to 9",
                self.name
            )));
        }
        let pass = self.password.as_bytes();
        if pass.is_empty() || pass.len() > 32 {
            return Err(BadLogin(format!(
                "the password has {} bytes, not 1 to 32",
                pass.len()
            )));
        }
        if !pass.iter().all(|b| (0x20..0x7f).contains(b)) {
            return Err(BadLogin(
                "the password holds a byte that is no printable ASCII".to_string(),
            ));
        }
        Ok(())
    }
}

/// A login nobody can guess, for the refused login of UOS: a name of 16
/// characters from `A` to `Z` and `0` to `9`, and a password of 32
/// printable ASCII characters.
///
/// It is not a secret of value: it only has to miss every account of a
/// card. The check would fail a healthy card only if the card held that
/// very name, and the name changes with every run. The bytes come from
/// the random seeds of [`RandomState`], hashed with a counter, so the
/// module needs no new dependency.
pub fn random_login() -> Login {
    const NAME: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let state = RandomState::new();
    let mut counter = 0u64;
    let mut next = |n: usize| {
        counter += 1;
        let mut h = state.build_hasher();
        h.write_u64(counter);
        (h.finish() % n as u64) as usize
    };
    let name = (0..16).map(|_| NAME[next(NAME.len())] as char).collect();
    let password = (0..32).map(|_| (0x21 + next(94) as u8) as char).collect();
    Login { name, password }
}
