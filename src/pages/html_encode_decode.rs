// SPDX-FileCopyrightText: 2026 Pascal Klose
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::{AppWindow, HtmlEncodeDecodeState};
use slint::{ComponentHandle, ToSharedString};

pub fn register(app: &AppWindow) {
    let ui_handle = app.as_weak();
    app.global::<HtmlEncodeDecodeState>().on_convert(move || {
        let ui = ui_handle.unwrap();
        let state = ui.global::<HtmlEncodeDecodeState>();

        if state.get_encode_mode() {
            let input = state.get_input();
            let encoded = html_escape::encode_text(input.as_str());
            state.set_output(encoded.to_shared_string());
        } else {
            let mut output = String::new();
            let decoded = html_escape::decode_html_entities_to_string(
                state.get_input().as_str(),
                &mut output,
            );

            state.set_output(decoded.to_shared_string());
        }
    });

    let ui_handle = app.as_weak();
    app.global::<HtmlEncodeDecodeState>()
        .on_paste_input(move || {
            let ui = ui_handle.unwrap();
            let state = ui.global::<HtmlEncodeDecodeState>();
            let mut clipboard = arboard::Clipboard::new().unwrap();
            state.set_input(clipboard.get_text().unwrap_or_default().to_shared_string());
            state.invoke_convert();
        });

    let ui_handle = app.as_weak();
    app.global::<HtmlEncodeDecodeState>()
        .on_copy_output(move || {
            let ui = ui_handle.unwrap();
            let state = ui.global::<HtmlEncodeDecodeState>();
            let mut clipboard = arboard::Clipboard::new().unwrap();

            if let Err(e) = clipboard.set_text(state.get_output().as_str()) {
                eprintln!("Clipboard error: {}", e);
            }
        });

    let ui_handle = app.as_weak();
    app.global::<HtmlEncodeDecodeState>()
        .on_open_from_file(move || {
            let ui_handle = ui_handle.clone();
            crate::background::open_and_read(
                rfd::AsyncFileDialog::new().set_title(tr!("Select a file to import from")),
                move |_, read| {
                    let Some(ui) = ui_handle.upgrade() else {
                        return;
                    };
                    let state = ui.global::<HtmlEncodeDecodeState>();
                    let content = read
                        .map_err(|e| e.to_string())
                        .and_then(|bytes| String::from_utf8(bytes).map_err(|e| e.to_string()))
                        .unwrap_or_else(|e| e);
                    state.set_input(content.into());
                    state.invoke_convert();
                },
            );
        });
}
