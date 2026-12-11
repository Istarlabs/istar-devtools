// SPDX-FileCopyrightText: 2026 Pascal Klose
// SPDX-License-Identifier: GPL-3.0-or-later

//! Slow work (file reads, decoding, diffs, system queries) off the UI thread.
//!
//! `work` runs on a thread of `blocking`'s pool; `done` runs afterwards on the UI thread, inside the
//! Slint event loop, so it may capture `Rc`s and touch the window. The window keeps repainting in
//! between.

/// Run `work` in the background, then hand its result to `done` on the UI thread.
pub fn run<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(T) + 'static,
) {
    let _ = slint::spawn_local(async move { done(blocking::unblock(work).await) });
}

/// Ask for a file to open without freezing the window behind the dialog, then hand the chosen
/// path to `done` on the UI thread. Nothing happens when the dialog is cancelled.
pub fn pick_file(dialog: rfd::AsyncFileDialog, done: impl FnOnce(std::path::PathBuf) + 'static) {
    let _ = slint::spawn_local(async move {
        if let Some(file) = dialog.pick_file().await {
            done(file.path().to_path_buf());
        }
    });
}

/// The same for a file to save to.
pub fn save_file(dialog: rfd::AsyncFileDialog, done: impl FnOnce(std::path::PathBuf) + 'static) {
    let _ = slint::spawn_local(async move {
        if let Some(file) = dialog.save_file().await {
            done(file.path().to_path_buf());
        }
    });
}

/// Ask for a file and read it in the background; `done` gets the path and the bytes.
pub fn open_and_read(
    dialog: rfd::AsyncFileDialog,
    done: impl FnOnce(std::path::PathBuf, std::io::Result<Vec<u8>>) + 'static,
) {
    pick_file(dialog, move |path| {
        let read_path = path.clone();
        run(
            move || std::fs::read(read_path),
            move |bytes| done(path, bytes),
        );
    });
}
