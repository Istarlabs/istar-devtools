// SPDX-FileCopyrightText: 2026 Pascal Klose
// SPDX-License-Identifier: GPL-3.0-or-later

use similar::{ChangeTag, TextDiff};
use slint::{ComponentHandle, ModelRc, ToSharedString, VecModel};

use crate::{AppWindow, DiffLine, DiffLineKind, TextDifferState, background};

pub fn register(app: &AppWindow) {
    let handle = app.as_weak();
    app.global::<TextDifferState>().on_diff(move || {
        let ui = handle.unwrap();
        let state = ui.global::<TextDifferState>();

        let left = state.get_left_text();
        let right = state.get_right_text();
        state.set_busy(true);

        let handle = handle.clone();
        background::run(
            move || diff(left.as_str(), right.as_str()),
            move |(lines, unified)| {
                let Some(ui) = handle.upgrade() else {
                    return;
                };
                let state = ui.global::<TextDifferState>();
                state.set_unified_output(unified.to_shared_string());
                state.set_diff_lines(ModelRc::new(VecModel::from(lines)));
                state.set_error("".to_shared_string());
                state.set_busy(false);
            },
        );
    });

    let handle = app.as_weak();
    app.global::<TextDifferState>().on_copy_unified(move || {
        let ui = handle.unwrap();
        let state = ui.global::<TextDifferState>();
        let mut clipboard = arboard::Clipboard::new().unwrap();
        if let Err(e) = clipboard.set_text(state.get_unified_output().as_str()) {
            eprintln!("Clipboard error: {e}");
        }
    });

    let handle = app.as_weak();
    app.global::<TextDifferState>().on_clear(move || {
        let ui = handle.unwrap();
        let state = ui.global::<TextDifferState>();
        state.set_left_text("".to_shared_string());
        state.set_right_text("".to_shared_string());
        state.set_diff_lines(ModelRc::new(VecModel::from(vec![])));
        state.set_unified_output("".to_shared_string());
        state.set_error("".to_shared_string());
    });
}

/// The changed hunks with three lines of context, each line with its number on either side, and
/// the same diff as unified text for the clipboard.
fn diff(left: &str, right: &str) -> (Vec<DiffLine>, String) {
    let diff = TextDiff::from_lines(left, right);
    let width = left
        .lines()
        .count()
        .max(right.lines().count())
        .max(1)
        .to_string()
        .len();
    let number = |index: Option<usize>| match index {
        Some(index) => format!("{:>width$}", index + 1),
        None => " ".repeat(width),
    };

    let mut lines: Vec<DiffLine> = Vec::new();

    for group in diff.grouped_ops(3) {
        for op in &group {
            for change in diff.iter_changes(op) {
                let (kind, prefix) = match change.tag() {
                    ChangeTag::Equal => (DiffLineKind::Equal, " "),
                    ChangeTag::Insert => (DiffLineKind::Added, "+"),
                    ChangeTag::Delete => (DiffLineKind::Removed, "-"),
                };
                let content = format!("{prefix} {}", change.value().trim_end_matches('\n'));
                lines.push(DiffLine {
                    kind,
                    old_line: number(change.old_index()).to_shared_string(),
                    new_line: number(change.new_index()).to_shared_string(),
                    content: content.to_shared_string(),
                });
            }
        }
        lines.push(DiffLine {
            kind: DiffLineKind::Header,
            old_line: number(None).to_shared_string(),
            new_line: number(None).to_shared_string(),
            content: "".to_shared_string(),
        });
    }

    if lines.last().is_some_and(|l| l.content.is_empty()) {
        lines.pop();
    }

    let unified = diff
        .unified_diff()
        .header(&tr!("Original"), "Modified")
        .to_string();

    (lines, unified)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_carry_their_numbers_on_each_side() {
        let (lines, unified) = diff("a\nb\nc\n", "a\nB\nc\n");
        let rows: Vec<(String, String, String)> = lines
            .iter()
            .map(|l| {
                (
                    l.old_line.to_string(),
                    l.new_line.to_string(),
                    l.content.to_string(),
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                ("1".into(), "1".into(), "  a".into()),
                ("2".into(), " ".into(), "- b".into()),
                (" ".into(), "2".into(), "+ B".into()),
                ("3".into(), "3".into(), "  c".into()),
            ]
        );
        assert!(unified.contains("-b\n+B"));
    }
}
