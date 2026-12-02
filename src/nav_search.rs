// SPDX-FileCopyrightText: 2026 Pascal Klose
// SPDX-License-Identifier: GPL-3.0-or-later

//! Navigation search (Slint strings have no `contains`).

use slint::ComponentHandle;

use crate::{AppWindow, NavSearch};

/// True when every whitespace-separated word of `query` occurs in `haystack`, ignoring case.
pub fn matches(query: &str, haystack: &str) -> bool {
    let haystack = haystack.to_lowercase();
    query
        .split_whitespace()
        .all(|word| haystack.contains(&word.to_lowercase()))
}

pub fn register(app: &AppWindow) {
    app.global::<NavSearch>()
        .on_matches(|query, haystack| matches(query.as_str(), haystack.as_str()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_words_in_any_order_and_case() {
        assert!(matches("hash", "Hash Generator Security"));
        assert!(matches("GEN hash", "Hash Generator Security"));
        assert!(matches("  ", "anything"));
        assert!(matches("", "anything"));
        assert!(!matches("hash zip", "Hash Generator Security"));
        assert!(!matches("xyz", "Hash Generator"));
    }

    #[test]
    fn matches_non_ascii_case_insensitively() {
        assert!(matches("ÜBER", "Über uns"));
    }

    #[test]
    fn matches_tags() {
        let haystack = "Converter Data & Formats convert json yaml toml csv xml format";
        assert!(matches("json", haystack));
        assert!(matches("yaml convert", haystack));
        assert!(!matches("jwt", haystack));
    }
}
