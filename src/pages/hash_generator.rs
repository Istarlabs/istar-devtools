// SPDX-FileCopyrightText: 2026 Pascal Klose
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::{AppWindow, HashGeneratorState};
use adler::Adler32;
use crc::{CRC_32_ISO_HDLC, Crc};
use sha1::{Digest, Sha1};
use sha2::{Sha256, Sha512};
use sha3::{Sha3_256, Sha3_512};
use slint::{ComponentHandle, ToSharedString};
use std::cell::Cell;
use std::io::{self, Read};
use std::rc::Rc;

/// Feed `reader` to `consume` in chunks, so a file of any size is hashed in constant memory.
fn feed(mut reader: impl Read, mut consume: impl FnMut(&[u8])) -> io::Result<()> {
    let mut buffer = vec![0; 64 * 1024];
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(n) => consume(&buffer[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

fn digest<D: Digest>(reader: impl Read) -> io::Result<String> {
    let mut hasher = D::new();
    feed(reader, |chunk| hasher.update(chunk))?;
    Ok(hex::encode(hasher.finalize()))
}

/// The hash of everything `reader` yields, by the index of the algorithm combo box.
fn hash(algorithm: i32, reader: impl Read) -> io::Result<String> {
    match algorithm {
        0 => {
            let mut context = md5::Context::new();
            feed(reader, |chunk| context.consume(chunk))?;
            Ok(format!("{:x}", context.finalize()))
        }
        1 => digest::<Sha1>(reader),
        2 => digest::<Sha256>(reader),
        3 => digest::<Sha512>(reader),
        4 => digest::<Sha3_256>(reader),
        5 => digest::<Sha3_512>(reader),
        6 => {
            let mut adler = Adler32::new();
            feed(reader, |chunk| adler.write_slice(chunk))?;
            Ok(format!("{:08x}", adler.checksum()))
        }
        7 => {
            let crc = Crc::<u32>::new(&CRC_32_ISO_HDLC);
            let mut digest = crc.digest();
            feed(reader, |chunk| digest.update(chunk))?;
            Ok(format!("{:08x}", digest.finalize()))
        }
        _ => Ok(String::new()),
    }
}

/// "name (1234 bytes)": the line that says which file a page works on.
pub fn file_info(path: &std::path::Path) -> String {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    match std::fs::metadata(path) {
        Ok(metadata) => tr!("{} ({} bytes)", name, metadata.len()),
        Err(_) => name,
    }
}

pub fn register(app: &AppWindow) {
    // Bumped by every file run, so a slow hash does not overwrite the result of a later one.
    let generation = Rc::new(Cell::new(0u64));

    let ui_handle = app.as_weak();
    app.global::<HashGeneratorState>()
        .on_convert(move |algorithm| {
            let Some(ui) = ui_handle.upgrade() else {
                return;
            };
            let state = ui.global::<HashGeneratorState>();
            generation.set(generation.get() + 1);
            let file = state.get_file_path();
            if file.is_empty() {
                let result =
                    hash(algorithm, state.get_input().as_bytes()).unwrap_or_else(|e| e.to_string());
                state.set_output(result.into());
                return;
            }

            let run = generation.get();
            let generation = generation.clone();
            let ui_handle = ui_handle.clone();
            state.set_output(tr!("Hashing…").into());
            crate::background::run(
                move || {
                    std::fs::File::open(file.as_str())
                        .and_then(|file| hash(algorithm, io::BufReader::new(file)))
                },
                move |result| {
                    if generation.get() != run {
                        return;
                    }
                    if let Some(ui) = ui_handle.upgrade() {
                        let text = result.unwrap_or_else(|e| tr!("Reading the file failed: {}", e));
                        ui.global::<HashGeneratorState>().set_output(text.into());
                    }
                },
            );
        });

    let ui_handle = app.as_weak();
    app.global::<HashGeneratorState>().on_paste_input(move || {
        let ui = ui_handle.unwrap();
        let state = ui.global::<HashGeneratorState>();
        let mut clipboard = arboard::Clipboard::new().unwrap();
        state.set_file_path("".into());
        state.set_input(clipboard.get_text().unwrap_or_default().to_shared_string());
    });

    let ui_handle = app.as_weak();
    app.global::<HashGeneratorState>().on_copy_output(move || {
        let ui = ui_handle.unwrap();
        let state = ui.global::<HashGeneratorState>();
        let mut clipboard = arboard::Clipboard::new().unwrap();
        if let Err(e) = clipboard.set_text(state.get_output().as_str()) {
            eprintln!("Clipboard error: {e}");
        }
    });

    let ui_handle = app.as_weak();
    app.global::<HashGeneratorState>()
        .on_open_from_file(move || {
            let ui_handle = ui_handle.clone();
            crate::background::pick_file(
                rfd::AsyncFileDialog::new().set_title(tr!("Select a file to hash")),
                move |path| {
                    let Some(ui) = ui_handle.upgrade() else {
                        return;
                    };
                    let state = ui.global::<HashGeneratorState>();
                    state.set_input("".into());
                    state.set_file_info(file_info(&path).into());
                    state.set_file_path(path.to_string_lossy().to_shared_string());
                    state.invoke_convert(state.get_selected_algorithm());
                },
            );
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reader that hands out one byte per call, so `feed` has to loop over many chunks.
    struct Trickle<'a>(&'a [u8]);

    impl Read for Trickle<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let Some((first, rest)) = self.0.split_first() else {
                return Ok(0);
            };
            buffer[0] = *first;
            self.0 = rest;
            Ok(1)
        }
    }

    #[test]
    fn streamed_hashes_match_the_known_values() {
        let expected = [
            "900150983cd24fb0d6963f7d28e17f72",
            "a9993e364706816aba3e25717850c26c9cd0d89d",
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        ];
        for (algorithm, expected) in expected.iter().enumerate() {
            assert_eq!(hash(algorithm as i32, Trickle(b"abc")).unwrap(), *expected);
        }
        assert_eq!(hash(7, Trickle(b"abc")).unwrap(), "352441c2");
        assert_eq!(hash(6, &b"abc"[..]).unwrap(), "024d0127");
    }
}
