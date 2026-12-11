// SPDX-FileCopyrightText: 2026 Pascal Klose
// SPDX-License-Identifier: GPL-3.0-or-later

//! Translations for the text the Rust side builds (status lines, errors, labels of computed rows).
//!
//! The `.slint` side translates through `@tr()`, which Slint compiles into the binary per call
//! site: there is nothing to look a string up in at run time. So the Rust side reads the same
//! `.po` files itself, embedded with `include_str!`, and parsed the first time a language is used.
//!
//! Mark a message with `tr!("text")` or `tr!("{} of {}", a, b)`: `Scripts/i18n.py update` extracts
//! the literal (xgettext `--keyword=tr!`) into the same `.pot` as the `@tr()` strings. Placeholders
//! are plain `{}`, filled in order, so a translation may not reorder them.
//!
//! Text that was already set keeps its language until it is computed again; switching the language
//! does not re-run the Rust side.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

const CATALOGS: [(&str, &str); 3] = [
    (
        "de",
        include_str!("../ui/lang/de/LC_MESSAGES/istar-devtools.po"),
    ),
    (
        "es",
        include_str!("../ui/lang/es/LC_MESSAGES/istar-devtools.po"),
    ),
    (
        "ja",
        include_str!("../ui/lang/ja/LC_MESSAGES/istar-devtools.po"),
    ),
];

/// `tr!("msgid")` or `tr!("msgid with {} and {}", a, b)`, as a `String` in the current language.
macro_rules! tr {
    ($msgid:literal) => {
        $crate::i18n::gettext($msgid)
    };
    ($msgid:literal, $($argument:expr),+ $(,)?) => {
        $crate::i18n::fill(&$crate::i18n::gettext($msgid), &[$(&$argument),+])
    };
}

/// Marks a literal for extraction where it has to stay a `&'static str` (a const table); translate
/// it with `gettext` where it is shown.
macro_rules! tr_noop {
    ($msgid:literal) => {
        $msgid
    };
}

/// Index into `CATALOGS`, or `usize::MAX` for English (the msgids themselves).
static LANGUAGE: AtomicUsize = AtomicUsize::new(usize::MAX);
static PARSED: [OnceLock<HashMap<String, String>>; 3] =
    [OnceLock::new(), OnceLock::new(), OnceLock::new()];

/// Follow the language Slint was switched to (`en`, `de`, `es`, `ja`).
pub fn set_language(code: &str) {
    let index = CATALOGS
        .iter()
        .position(|(language, _)| *language == code)
        .unwrap_or(usize::MAX);
    LANGUAGE.store(index, Ordering::Relaxed);
}

/// `msgid` in the current language; the English text itself when there is no translation.
pub fn gettext(msgid: &str) -> String {
    let index = LANGUAGE.load(Ordering::Relaxed);
    let Some((_, source)) = CATALOGS.get(index) else {
        return msgid.to_string();
    };
    PARSED[index]
        .get_or_init(|| parse(source))
        .get(msgid)
        .cloned()
        .unwrap_or_else(|| msgid.to_string())
}

/// Replace the `{}` placeholders of a translated template, in order.
pub fn fill(template: &str, arguments: &[&dyn Display]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    let mut arguments = arguments.iter();
    while let Some(position) = rest.find("{}") {
        out.push_str(&rest[..position]);
        match arguments.next() {
            Some(argument) => out.push_str(&argument.to_string()),
            None => out.push_str("{}"),
        }
        rest = &rest[position + 2..];
    }
    out.push_str(rest);
    out
}

/// msgid → msgstr of a `.po` file: translated entries only, no fuzzy, obsolete or plural ones.
fn parse(source: &str) -> HashMap<String, String> {
    #[derive(PartialEq)]
    enum Field {
        None,
        Id,
        Str,
    }

    let mut map = HashMap::new();
    let (mut id, mut text, mut field, mut fuzzy) =
        (String::new(), String::new(), Field::None, false);
    let mut finish = |id: &mut String, text: &mut String, fuzzy: &mut bool| {
        if !id.is_empty() && !text.is_empty() && !*fuzzy {
            map.insert(std::mem::take(id), std::mem::take(text));
        }
        id.clear();
        text.clear();
        *fuzzy = false;
    };

    for line in source.lines().map(str::trim) {
        if line.is_empty() {
            finish(&mut id, &mut text, &mut fuzzy);
            field = Field::None;
        } else if line.starts_with("#,") && line.contains("fuzzy") {
            fuzzy = true;
        } else if line.starts_with('#') {
            // a comment, a reference, or an obsolete `#~` entry
        } else if let Some(rest) = line.strip_prefix("msgid ") {
            // An entry not ended by a blank line; one that was is finished already, and the flags
            // read since then (`#, fuzzy`) belong to this one.
            if field != Field::None {
                finish(&mut id, &mut text, &mut fuzzy);
            }
            id = unquote(rest);
            field = Field::Id;
        } else if let Some(rest) = line.strip_prefix("msgstr ") {
            text = unquote(rest);
            field = Field::Str;
        } else if line.starts_with('"') {
            match field {
                Field::Id => id.push_str(&unquote(line)),
                Field::Str => text.push_str(&unquote(line)),
                Field::None => {}
            }
        } else {
            // msgctxt, msgid_plural, msgstr[n]: nothing the Rust side uses
            field = Field::None;
        }
    }
    finish(&mut id, &mut text, &mut fuzzy);
    map
}

/// The content of a `"…"` po string, with its C escapes resolved.
fn unquote(quoted: &str) -> String {
    let inner = quoted
        .trim()
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or("");
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_entries_and_skips_fuzzy_and_empty_ones() {
        let map = parse(
            r#"msgid ""
msgstr ""
"Language: de\n"

#: src/a.rs:1
msgid "No match"
msgstr "Kein Treffer"

msgid ""
"Two "
"lines"
msgstr "Zwei \"Zeilen\"\n"

#, fuzzy
msgid "Guessed"
msgstr "Geraten"

msgid "Untranslated"
msgstr ""
"#,
        );
        assert_eq!(map.get("No match").unwrap(), "Kein Treffer");
        assert_eq!(map.get("Two lines").unwrap(), "Zwei \"Zeilen\"\n");
        assert!(!map.contains_key("Guessed"));
        assert!(!map.contains_key("Untranslated"));
        assert!(!map.contains_key(""));
    }

    #[test]
    fn fills_placeholders_in_order() {
        assert_eq!(fill("{} of {}", &[&1, &"two"]), "1 of two");
        assert_eq!(fill("{} and {}", &[&1]), "1 and {}");
        assert_eq!(fill("none", &[&1]), "none");
    }

    #[test]
    fn every_bundled_catalog_parses() {
        for (language, source) in CATALOGS {
            assert!(parse(source).len() > 100, "{language}");
        }
        let german = parse(CATALOGS[0].1);
        assert_eq!(
            fill(&german["{} ago"], &[&german["{} days"].replace("{}", "3")]),
            "vor 3 Tagen"
        );
    }
}
