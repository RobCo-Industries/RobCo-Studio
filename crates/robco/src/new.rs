// SPDX-License-Identifier: GPL-3.0-or-later

//! `robco new`, by "robco new" of RobCo-Core `docs/spec/STUDIO_CLI.md`.
//!
//! The checks and the write live in `studio_core::new_project`. This
//! module prints what it wrote, as a text line and a `result` line.

use std::path::Path;

use studio_core::new_project;

pub use studio_core::new_project::Request;

use crate::Failure;
use crate::lines::{Out, Val};

/// Runs the command. The caller writes the error and the failed `result`
/// line from the returned failure.
pub fn run(out: &mut Out<'_>, cache: &Path, req: &Request<'_>) -> Result<(), Failure> {
    let w = new_project::create(cache, req).map_err(|e| Failure::of(&e))?;
    out.text(&format!(
        "wrote {} from {}, {} files",
        w.name,
        w.template,
        w.files.len()
    ));
    out.ok(
        "new",
        vec![
            ("template", Val::s(w.template)),
            ("name", Val::s(w.name.clone())),
            ("path", Val::s(w.name)),
            ("files", Val::Arr(w.files.into_iter().map(Val::s).collect())),
        ],
    );
    Ok(())
}
