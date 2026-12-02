// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn names_are_the_words_of_the_spec() {
    let names: Vec<&str> = Check::ALL.iter().map(|c| c.name()).collect();
    assert_eq!(
        names,
        [
            "layout", "chain", "image", "item", "firmware", "manifest", "version", "commits",
            "sums"
        ]
    );
    assert_eq!(State::Held.to_string(), "held");
    assert_eq!(State::Failed.to_string(), "failed");
    assert_eq!(State::NotRun.to_string(), "not run");
    assert_eq!(Chain::Terminal.to_string(), "terminal");
    assert_eq!(Chain::Pipboy.to_string(), "pipboy");
}
