// SPDX-FileCopyrightText: 2026 Pascal Klose
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::{AppWindow, Base64State};
use base64::{
    Engine, alphabet,
    engine::{self, general_purpose},
};
use slint::{ComponentHandle, ToSharedString};
use std::cell::Cell;
use std::rc::Rc;
const CUSTOM_ENGINE_SAFE_URL: engine::GeneralPurpose =
    engine::GeneralPurpose::new(&alphabet::URL_SAFE, general_purpose::NO_PAD);

/// Encode `bytes` to Base64 text, or decode Base64 text to the bytes it stands for.
fn convert(bytes: &[u8], encode: bool, url_safe: bool) -> Result<Vec<u8>, String> {
    if url_safe {
        convert_with(&CUSTOM_ENGINE_SAFE_URL, bytes, encode)
    } else {
        convert_with(&general_purpose::STANDARD, bytes, encode)
    }
}

/// Decoding ignores whitespace, so wrapped Base64 (76 columns, PEM-like files) decodes as it is.
fn convert_with(engine: &impl Engine, bytes: &[u8], encode: bool) -> Result<Vec<u8>, String> {
    if encode {
        return Ok(engine.encode(bytes).into_bytes());
    }
    let text: Vec<u8> = bytes
        .iter()
        .copied()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    engine.decode(text).map_err(|_| tr!("Invalid base64"))
}

/// The bytes to work on: the opened file's, or the text in the input field.
fn source(file: &str, input: &str) -> Result<Vec<u8>, String> {
    if file.is_empty() {
        Ok(input.as_bytes().to_vec())
    } else {
        std::fs::read(file).map_err(|e| tr!("Reading the file failed: {}", e))
    }
}

pub fn register(app: &AppWindow) {
    // Bumped by every run, so a slow conversion does not overwrite the result of a later one.
    let generation = Rc::new(Cell::new(0u64));

    let ui_handle = app.as_weak();
    app.global::<Base64State>().on_convert(move || {
        let Some(ui) = ui_handle.upgrade() else {
            return;
        };
        let state = ui.global::<Base64State>();
        let (file, input) = (state.get_file_path(), state.get_input());
        let (encode, url_safe) = (state.get_encode_mode(), state.get_url_safe());
        generation.set(generation.get() + 1);
        let run = generation.get();
        let generation = generation.clone();
        let ui_handle = ui_handle.clone();
        crate::background::run(
            move || source(&file, &input).and_then(|bytes| convert(&bytes, encode, url_safe)),
            move |result| {
                if generation.get() != run {
                    return;
                }
                let Some(ui) = ui_handle.upgrade() else {
                    return;
                };
                let state = ui.global::<Base64State>();
                // ponytail: a large file's Base64 goes into the text field whole; past some tens
                // of MiB the field gets slow, "Save as file" is the way for those.
                let (text, binary) = match result {
                    Ok(bytes) => match String::from_utf8(bytes) {
                        Ok(text) => (text, false),
                        Err(e) => (
                            tr!(
                                "Binary data, {} bytes: use \"Save as file\"",
                                e.as_bytes().len()
                            ),
                            true,
                        ),
                    },
                    Err(e) => (e, false),
                };
                state.set_binary_output(binary);
                state.set_output(text.into());
            },
        );
    });

    let ui_handle = app.as_weak();
    app.global::<Base64State>().on_save_output(move || {
        let ui_handle = ui_handle.clone();
        crate::background::save_file(
            rfd::AsyncFileDialog::new().set_title(tr!("Save the output as")),
            move |path| {
                let Some(ui) = ui_handle.upgrade() else {
                    return;
                };
                let state = ui.global::<Base64State>();
                let (file, input) = (state.get_file_path(), state.get_input());
                let (encode, url_safe) = (state.get_encode_mode(), state.get_url_safe());
                let target = path.clone();
                let ui_handle = ui_handle.clone();
                crate::background::run(
                    move || {
                        let bytes = source(&file, &input)
                            .and_then(|bytes| convert(&bytes, encode, url_safe))?;
                        std::fs::write(&target, bytes).map_err(|e| tr!("Save failed: {}", e))
                    },
                    move |result| {
                        if let Some(ui) = ui_handle.upgrade() {
                            let info = match result {
                                Ok(()) => tr!("Saved to {}", path.display()),
                                Err(e) => e,
                            };
                            ui.global::<Base64State>().set_status(info.into());
                        }
                    },
                );
            },
        );
    });

    let ui_handle = app.as_weak();
    app.global::<Base64State>().on_paste_input(move || {
        let ui = ui_handle.unwrap();
        let state = ui.global::<Base64State>();
        let mut clipboard = arboard::Clipboard::new().unwrap();
        state.set_file_path("".into());
        state.set_input(clipboard.get_text().unwrap_or_default().to_shared_string());
        state.invoke_convert();
    });

    let ui_handle = app.as_weak();
    app.global::<Base64State>().on_copy_output(move || {
        let ui = ui_handle.unwrap();
        let state = ui.global::<Base64State>();
        let mut clipboard = arboard::Clipboard::new().unwrap();
        if let Err(e) = clipboard.set_text(state.get_output().as_str()) {
            eprintln!("Clipboard error: {e}");
        }
    });

    let ui_handle = app.as_weak();
    app.global::<Base64State>().on_open_from_file(move || {
        let ui_handle = ui_handle.clone();
        crate::background::pick_file(
            rfd::AsyncFileDialog::new().set_title(tr!("Select a file to encode or decode")),
            move |path| {
                let Some(ui) = ui_handle.upgrade() else {
                    return;
                };
                let state = ui.global::<Base64State>();
                state.set_input("".into());
                state.set_file_info(super::hash_generator::file_info(&path).into());
                state.set_file_path(path.to_string_lossy().to_shared_string());
                state.invoke_convert();
            },
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_round_trips_and_wrapped_base64_decodes() {
        let bytes: Vec<u8> = (0..=255).collect();
        let encoded = convert(&bytes, true, false).unwrap();
        let mut wrapped = encoded.chunks(76).collect::<Vec<_>>().join(&b"\r\n"[..]);
        wrapped.push(b'\n');
        assert_eq!(convert(&wrapped, false, false).unwrap(), bytes);

        let url_safe = convert(&bytes, true, true).unwrap();
        assert!(!url_safe.contains(&b'+') && !url_safe.contains(&b'='));
        assert_eq!(convert(&url_safe, false, true).unwrap(), bytes);

        assert!(convert(b"not base64!", false, false).is_err());
    }
}
