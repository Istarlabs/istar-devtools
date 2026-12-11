// SPDX-FileCopyrightText: 2026 Pascal Klose
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Hex Viewer. A file is memory-mapped rather than read, and the list asks for one formatted
//! row at a time (`HexRows`), so only the rows in view are ever touched: the size of the file costs
//! nothing until something has to look at every byte (the details, a search), and that runs in the
//! background.

use std::cell::{Cell, RefCell};
use std::ops::Deref;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use slint::{ComponentHandle, Model, ModelRc, ModelTracker, ToSharedString, VecModel, Weak};

use crate::units::hex_viewer::{self, BYTES_PER_ROW};
use crate::{AppWindow, HexRow, HexViewerState, ResultRow, background};

const MAX_MATCHES: usize = 100;

/// How many bytes "Copy" puts on the clipboard, from the top row in view.
const COPY_BYTES: usize = 4096;

/// The bytes being shown: a mapped file, or what came from the clipboard.
enum Bytes {
    // ponytail: a file that another program truncates while it is mapped makes the next read of the
    // cut-off part fault (SIGBUS). A hex viewer that copies the file first could not open large ones.
    Mapped(memmap2::Mmap),
    Owned(Vec<u8>),
}

impl Deref for Bytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match self {
            Bytes::Mapped(map) => map,
            Bytes::Owned(bytes) => bytes,
        }
    }
}

/// The list's model: row `i` is formatted when the list asks for it, never before.
struct HexRows {
    bytes: Arc<Bytes>,
    line_width: usize,
    offset_width: usize,
}

impl HexRows {
    fn new(bytes: Arc<Bytes>) -> Self {
        let rows = bytes.len().div_ceil(BYTES_PER_ROW);
        Self {
            line_width: rows.max(1).to_string().len(),
            // Eight digits as in every hex dump, more once a file passes 4 GiB.
            offset_width: format!("{:x}", bytes.len()).len().max(8),
            bytes,
        }
    }
}

impl Model for HexRows {
    type Data = HexRow;

    fn row_count(&self) -> usize {
        self.bytes.len().div_ceil(BYTES_PER_ROW)
    }

    fn row_data(&self, row: usize) -> Option<HexRow> {
        let start = row.checked_mul(BYTES_PER_ROW)?;
        let bytes = self
            .bytes
            .get(start..(start + BYTES_PER_ROW).min(self.bytes.len()))?;
        Some(HexRow {
            line: format!("{:>width$}", row + 1, width = self.line_width).to_shared_string(),
            offset: format!("{start:0width$x}", width = self.offset_width).to_shared_string(),
            hex: hex_viewer::row_hex(bytes).to_shared_string(),
            ascii: hex_viewer::row_ascii(bytes).to_shared_string(),
        })
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        // The bytes never change; new ones come with a new model.
        &()
    }
}

#[derive(Default)]
struct Loaded {
    bytes: RefCell<Option<Arc<Bytes>>>,
    matches: RefCell<Vec<usize>>,
    /// Bumped with every load, so the details of a file that was replaced meanwhile are dropped.
    generation: Cell<u64>,
}

impl Loaded {
    fn bytes(&self) -> Option<Arc<Bytes>> {
        self.bytes.borrow().clone()
    }
}

pub fn register(app: &AppWindow) {
    let loaded = Rc::new(Loaded::default());
    let state = app.global::<HexViewerState>();

    let handle = app.as_weak();
    let data = loaded.clone();
    state.on_open_file(move || {
        let handle = handle.clone();
        let data = data.clone();
        let _ = slint::spawn_local(async move {
            let Some(file) = rfd::AsyncFileDialog::new().pick_file().await else {
                return;
            };
            let path = file.path().to_path_buf();
            set_busy(&handle, true);
            let mapped = blocking::unblock({
                let path = path.clone();
                move || map(&path)
            })
            .await;
            let Some(ui) = handle.upgrade() else {
                return;
            };
            let state = ui.global::<HexViewerState>();
            match mapped {
                Ok(bytes) => load(&handle, &data, bytes, path.display().to_string()),
                Err(e) => {
                    state.set_busy(false);
                    state.set_error(format!("{}: {e}", path.display()).to_shared_string());
                }
            }
        });
    });

    let handle = app.as_weak();
    let data = loaded.clone();
    state.on_paste_text(move || {
        if let Ok(mut clipboard) = arboard::Clipboard::new()
            && let Ok(text) = clipboard.get_text()
        {
            load(
                &handle,
                &data,
                Bytes::Owned(text.into_bytes()),
                "clipboard (text)".into(),
            );
        }
    });

    let handle = app.as_weak();
    let data = loaded.clone();
    state.on_paste_hex(move || {
        let Some(ui) = handle.upgrade() else {
            return;
        };
        if let Ok(mut clipboard) = arboard::Clipboard::new()
            && let Ok(text) = clipboard.get_text()
        {
            match hex_viewer::parse_hex(&text) {
                Ok(bytes) => load(
                    &handle,
                    &data,
                    Bytes::Owned(bytes),
                    "clipboard (hex)".into(),
                ),
                Err(e) => ui
                    .global::<HexViewerState>()
                    .set_error(e.to_shared_string()),
            }
        }
    });

    let handle = app.as_weak();
    let data = loaded.clone();
    state.on_go_to(move || {
        let Some(ui) = handle.upgrade() else {
            return;
        };
        let state = ui.global::<HexViewerState>();
        let length = data.bytes().map_or(0, |bytes| bytes.len());
        match hex_viewer::parse_offset(state.get_offset_text().as_str()) {
            Ok(offset) if offset < length => {
                state.set_error("".to_shared_string());
                scroll_to(&state, offset / BYTES_PER_ROW);
            }
            Ok(offset) => state.set_error(
                format!("0x{offset:x} is past the end (0x{length:x} bytes)").to_shared_string(),
            ),
            Err(e) => state.set_error(e.to_shared_string()),
        }
    });

    let handle = app.as_weak();
    let data = loaded.clone();
    state.on_find(move || {
        let Some(ui) = handle.upgrade() else {
            return;
        };
        let state = ui.global::<HexViewerState>();
        let Some(bytes) = data.bytes() else {
            return;
        };
        state.set_matches(ModelRc::default());
        state.set_error("".to_shared_string());

        let query = state.get_search_text();
        if query.is_empty() {
            return;
        }
        let pattern = if state.get_search_is_hex() {
            match hex_viewer::parse_hex(query.as_str()) {
                Ok(pattern) => pattern,
                Err(e) => return state.set_error(e.to_shared_string()),
            }
        } else {
            query.as_bytes().to_vec()
        };

        state.set_busy(true);
        let handle = handle.clone();
        let data = data.clone();
        let generation = data.generation.get();
        background::run(
            move || hex_viewer::find_all(&bytes, &pattern, MAX_MATCHES),
            move |found| {
                let Some(ui) = handle.upgrade() else {
                    return;
                };
                let state = ui.global::<HexViewerState>();
                if data.generation.get() != generation {
                    return;
                }
                state.set_busy(false);
                if found.is_empty() {
                    return state.set_error("No match".to_shared_string());
                }
                let rows: Vec<ResultRow> = found
                    .iter()
                    .enumerate()
                    .map(|(index, offset)| ResultRow {
                        label: format!("#{}", index + 1).to_shared_string(),
                        value: format!("0x{offset:x} ({offset})").to_shared_string(),
                    })
                    .collect();
                state.set_matches(ModelRc::new(VecModel::from(rows)));
                scroll_to(&state, found[0] / BYTES_PER_ROW);
                *data.matches.borrow_mut() = found;
            },
        );
    });

    let handle = app.as_weak();
    let data = loaded.clone();
    state.on_show_match(move |index| {
        let Some(ui) = handle.upgrade() else {
            return;
        };
        if let Some(&offset) = data.matches.borrow().get(index as usize) {
            scroll_to(&ui.global::<HexViewerState>(), offset / BYTES_PER_ROW);
        }
    });

    let handle = app.as_weak();
    let data = loaded.clone();
    state.on_copy_dump(move || {
        let (Some(ui), Some(bytes)) = (handle.upgrade(), data.bytes()) else {
            return;
        };
        let state = ui.global::<HexViewerState>();
        let top_row = (-state.get_scroll_y() / state.get_row_height()).max(0.0) as usize;
        let text = hex_viewer::dump(&bytes, top_row * BYTES_PER_ROW, COPY_BYTES);
        if let Ok(mut clipboard) = arboard::Clipboard::new() {
            let _ = clipboard.set_text(text);
        }
    });

    state.on_copy(|text| {
        if let Ok(mut clipboard) = arboard::Clipboard::new() {
            let _ = clipboard.set_text(text.as_str());
        }
    });
}

fn map(path: &Path) -> std::io::Result<Bytes> {
    let file = std::fs::File::open(path)?;
    // Mapping an empty file fails on some platforms, and there is nothing to map anyway.
    if file.metadata()?.len() == 0 {
        return Ok(Bytes::Owned(Vec::new()));
    }
    // SAFETY: see `Bytes::Mapped` - the file is only read, the risk is it shrinking underneath.
    Ok(Bytes::Mapped(unsafe { memmap2::Mmap::map(&file)? }))
}

fn set_busy(handle: &Weak<AppWindow>, busy: bool) {
    if let Some(ui) = handle.upgrade() {
        ui.global::<HexViewerState>().set_busy(busy);
    }
}

/// Show `bytes` right away; the details, which read all of it, follow from the background.
fn load(handle: &Weak<AppWindow>, data: &Rc<Loaded>, bytes: Bytes, source: String) {
    let Some(ui) = handle.upgrade() else {
        return;
    };
    let state = ui.global::<HexViewerState>();
    let bytes = Arc::new(bytes);
    let model = HexRows::new(bytes.clone());
    let length = bytes.len();

    state.set_line_header(format!("{:>width$}", "#", width = model.line_width).to_shared_string());
    state.set_offset_header(
        format!("{:<width$}", "offset", width = model.offset_width).to_shared_string(),
    );
    state.set_info(
        format!("{length} bytes (0x{length:x}), {} rows", model.row_count()).to_shared_string(),
    );
    state.set_rows(ModelRc::new(model));
    state.set_facts(ModelRc::default());
    state.set_matches(ModelRc::default());
    state.set_error("".to_shared_string());
    state.set_selected_row(-1);
    state.set_scroll_y(0.0);
    state.set_has_data(true);
    state.set_busy(true);

    let generation = data.generation.get() + 1;
    data.generation.set(generation);
    *data.bytes.borrow_mut() = Some(bytes.clone());
    data.matches.borrow_mut().clear();

    let handle = handle.clone();
    let data = data.clone();
    background::run(
        move || hex_viewer::facts(&bytes, &source),
        move |facts| {
            if data.generation.get() != generation {
                return;
            }
            let Some(ui) = handle.upgrade() else {
                return;
            };
            let state = ui.global::<HexViewerState>();
            let rows: Vec<ResultRow> = facts
                .into_iter()
                .map(|(label, value)| ResultRow {
                    label: label.to_shared_string(),
                    value: value.to_shared_string(),
                })
                .collect();
            state.set_facts(ModelRc::new(VecModel::from(rows)));
            state.set_busy(false);
        },
    );
}

/// Select `row` and ask the page to scroll it into view.
fn scroll_to(state: &HexViewerState, row: usize) {
    let row = row.min(i32::MAX as usize) as i32;
    state.set_selected_row(row);
    state.set_target_row(row);
    state.set_scroll_request(state.get_scroll_request().wrapping_add(1));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_formatted_on_demand_and_line_up() {
        let model = HexRows::new(Arc::new(Bytes::Owned(
            (0..=255u8).cycle().take(1000).collect(),
        )));
        assert_eq!(model.row_count(), 63); // 1000 bytes, the last row holds 8
        let first = model.row_data(0).unwrap();
        assert_eq!(first.line, " 1");
        assert_eq!(first.offset, "00000000");
        let last = model.row_data(62).unwrap();
        assert_eq!(last.line, "63");
        assert_eq!(last.offset, "000003e0");
        assert_eq!(last.hex.len(), first.hex.len());
        assert!(model.row_data(63).is_none());
        assert_eq!(
            HexRows::new(Arc::new(Bytes::Owned(Vec::new()))).row_count(),
            0
        );
    }
}
