// SPDX-FileCopyrightText: 2026 Pascal Klose
// SPDX-License-Identifier: GPL-3.0-or-later

//! Open a file or URL with the system default application.

use std::ffi::OsStr;
use std::process::Command;

/// Hand `target` (a path or a URL) to the desktop; failures are ignored, there is nothing to recover.
pub fn open_external(target: impl AsRef<OsStr>) {
    #[cfg(windows)]
    let mut command = Command::new("explorer");
    #[cfg(not(windows))]
    let mut command = Command::new("xdg-open");

    let _ = command.arg(target).spawn();
}
