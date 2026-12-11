// SPDX-FileCopyrightText: 2026 Pascal Klose
// SPDX-License-Identifier: GPL-3.0-or-later

//! Classic offset / hex / ASCII dumps and byte searches.

use std::fmt::Write;

pub const BYTES_PER_ROW: usize = 16;

/// Dump `length` bytes from `start` (rounded down to a row boundary).
pub fn dump(bytes: &[u8], start: usize, length: usize) -> String {
    let start = (start / BYTES_PER_ROW * BYTES_PER_ROW).min(bytes.len());
    let end = (start + length).min(bytes.len());
    let mut out = String::new();

    for row_start in (start..end).step_by(BYTES_PER_ROW) {
        let row = &bytes[row_start..(row_start + BYTES_PER_ROW).min(end)];
        let _ = writeln!(
            out,
            "{row_start:08x}  {} |{}|",
            row_hex(row),
            row_ascii(row)
        );
    }
    out
}

/// One row's bytes as `48 65 6c …`, with an extra gap after the eighth and padded to a full row,
/// so the columns after it line up in a monospace font.
pub fn row_hex(row: &[u8]) -> String {
    let mut out = String::with_capacity(BYTES_PER_ROW * 3 + 1);
    for index in 0..BYTES_PER_ROW {
        match row.get(index) {
            Some(byte) => {
                let _ = write!(out, "{byte:02x} ");
            }
            None => out.push_str("   "),
        }
        if index == 7 {
            out.push(' ');
        }
    }
    out
}

/// One row's bytes as text: printable ASCII as itself, everything else as `.`.
pub fn row_ascii(row: &[u8]) -> String {
    row.iter()
        .map(|&b| {
            if (0x20..0x7f).contains(&b) {
                b as char
            } else {
                '.'
            }
        })
        .collect()
}

/// Parse `de ad be ef`, `0xDE,0xAD` or `deadbeef` into bytes.
pub fn parse_hex(text: &str) -> Result<Vec<u8>, String> {
    let cleaned: String = text
        .split(|c: char| c.is_whitespace() || c == ',' || c == ':')
        .map(|part| part.trim_start_matches("0x").trim_start_matches("0X"))
        .collect();
    if cleaned.is_empty() {
        return Err(tr!("No hex digits given"));
    }
    hex::decode(&cleaned).map_err(|e| tr!("Not valid hex: {}", e))
}

/// A decimal number, or hexadecimal with a `0x` prefix.
pub fn parse_offset(text: &str) -> Result<usize, String> {
    let text = text.trim();
    let parsed = match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => usize::from_str_radix(hex, 16),
        None => text.parse::<usize>(),
    };
    parsed.map_err(|_| format!("\"{text}\" is not an offset (decimal or 0x…)"))
}

/// Start offsets of every (overlapping) occurrence of `pattern`, at most `limit`.
pub fn find_all(bytes: &[u8], pattern: &[u8], limit: usize) -> Vec<usize> {
    if pattern.is_empty() || pattern.len() > bytes.len() {
        return Vec::new();
    }
    bytes
        .windows(pattern.len())
        .enumerate()
        .filter(|(_, window)| *window == pattern)
        .map(|(offset, _)| offset)
        .take(limit)
        .collect()
}

pub fn detect_type(bytes: &[u8]) -> Option<&'static str> {
    const SIGNATURES: &[(&[u8], &str)] = &[
        (b"\x89PNG\r\n\x1a\n", tr_noop!("PNG image")),
        (b"\xff\xd8\xff", tr_noop!("JPEG image")),
        (b"GIF87a", tr_noop!("GIF image")),
        (b"GIF89a", tr_noop!("GIF image")),
        (b"%PDF-", tr_noop!("PDF document")),
        (
            b"PK\x03\x04",
            tr_noop!("ZIP archive (also docx, xlsx, jar, apk)"),
        ),
        (b"\x1f\x8b", tr_noop!("gzip data")),
        (b"\x7fELF", tr_noop!("ELF executable")),
        (b"MZ", tr_noop!("DOS/Windows executable")),
        (b"BM", tr_noop!("BMP image")),
        (b"RIFF", tr_noop!("RIFF container (WAV, WebP, AVI)")),
        (b"OggS", tr_noop!("Ogg media")),
        (b"ID3", tr_noop!("MP3 audio (ID3 tag)")),
        (b"fLaC", tr_noop!("FLAC audio")),
        (b"\xfd7zXZ\0", tr_noop!("xz data")),
        (b"BZh", tr_noop!("bzip2 data")),
        (b"7z\xbc\xaf\x27\x1c", tr_noop!("7-Zip archive")),
        (b"\x28\xb5\x2f\xfd", tr_noop!("Zstandard data")),
        (b"SQLite format 3\0", tr_noop!("SQLite database")),
        (b"-----BEGIN", tr_noop!("PEM text")),
        (b"{\\rtf", tr_noop!("RTF document")),
        (
            b"\xca\xfe\xba\xbe",
            tr_noop!("Java class / Mach-O universal binary"),
        ),
    ];
    SIGNATURES
        .iter()
        .find(|(magic, _)| bytes.starts_with(magic))
        .map(|(_, name)| *name)
}

/// Size, type and encoding facts as label / value pairs.
pub fn facts(bytes: &[u8], source: &str) -> Vec<(String, String)> {
    let mut rows = vec![(tr!("Source"), source.to_string())];
    let size = tr!("{} bytes ({})", bytes.len(), format!("0x{:x}", bytes.len()));
    rows.push((tr!("Size"), size));
    if let Some(kind) = detect_type(bytes) {
        rows.push((tr!("Type"), crate::i18n::gettext(kind)));
    }
    let utf8 = match std::str::from_utf8(bytes) {
        Ok(_) => tr!("valid UTF-8"),
        Err(e) => tr!("invalid at offset {}", e.valid_up_to()),
    };
    rows.push((tr!("Encoding"), utf8));
    if bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
        rows.push(("BOM".to_string(), tr!("UTF-8 byte order mark")));
    } else if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        rows.push(("BOM".to_string(), tr!("UTF-16 byte order mark")));
    }
    let crlf = bytes.windows(2).filter(|w| *w == b"\r\n").count();
    let lf = bytes.iter().filter(|&&b| b == b'\n').count();
    if lf > 0 {
        rows.push((
            tr!("Line endings"),
            if crlf == lf {
                "CRLF (Windows)".to_string()
            } else if crlf == 0 {
                "LF (Unix)".to_string()
            } else {
                tr!("mixed")
            },
        ));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dump_layout() {
        let bytes = b"Hello, hex viewer!\x00\xff";
        let text = dump(bytes, 0, 4096);
        let expected = "00000000  48 65 6c 6c 6f 2c 20 68  65 78 20 76 69 65 77 65  |Hello, hex viewe|\n\
00000010  72 21 00 ff                                       |r!..|\n";
        assert_eq!(text, expected);
    }

    #[test]
    fn dump_windows_are_row_aligned_and_bounded() {
        let bytes: Vec<u8> = (0..100).collect();
        let text = dump(&bytes, 37, 32);
        let rows: Vec<&str> = text.lines().collect();
        assert_eq!(rows.len(), 2);
        assert!(rows[0].starts_with("00000020  20 21"));
        assert!(rows[1].starts_with("00000030  30 31"));
        assert_eq!(dump(&bytes, 1000, 16), "");
        assert_eq!(dump(&[], 0, 16), "");
    }

    #[test]
    fn row_columns_line_up() {
        assert_eq!(row_hex(b"Hi"), format!("48 69 {}", " ".repeat(14 * 3 + 1)));
        assert_eq!(row_hex(&[0; 16]).len(), row_hex(b"").len());
        assert_eq!(row_ascii(b"a\x00~\x7f"), "a.~.");
    }

    #[test]
    fn parsing_hex_and_offsets() {
        assert_eq!(parse_hex("de ad BE:ef").unwrap(), [0xde, 0xad, 0xbe, 0xef]);
        assert_eq!(parse_hex("0xDE,0xAD").unwrap(), [0xde, 0xad]);
        assert_eq!(parse_hex("cafebabe").unwrap(), [0xca, 0xfe, 0xba, 0xbe]);
        assert!(parse_hex("abc").is_err());
        assert!(parse_hex("  ").is_err());
        assert_eq!(parse_offset("255").unwrap(), 255);
        assert_eq!(parse_offset("0xff").unwrap(), 255);
        assert!(parse_offset("ff").is_err());
    }

    #[test]
    fn searching_finds_overlapping_matches() {
        assert_eq!(find_all(b"aaaa", b"aa", 10), [0, 1, 2]);
        assert_eq!(find_all(b"abcabc", b"bc", 1), [1]);
        assert!(find_all(b"abc", b"", 10).is_empty());
        assert!(find_all(b"abc", b"abcd", 10).is_empty());
    }

    #[test]
    fn detects_types_and_facts() {
        assert_eq!(detect_type(b"\x89PNG\r\n\x1a\nrest"), Some("PNG image"));
        assert_eq!(detect_type(b"plain text"), None);

        let rows = facts(b"\xef\xbb\xbfa\r\nb\r\n", "test");
        let get = |label: &str| {
            rows.iter()
                .find(|(l, _)| l == label)
                .map(|(_, v)| v.clone())
        };
        assert_eq!(get("Encoding").unwrap(), "valid UTF-8");
        assert_eq!(get("BOM").unwrap(), "UTF-8 byte order mark");
        assert_eq!(get("Line endings").unwrap(), "CRLF (Windows)");
        assert_eq!(get("Size").unwrap(), "9 bytes (0x9)");

        let broken = facts(b"ab\xffcd", "test");
        assert!(
            broken
                .iter()
                .any(|(l, v)| l == "Encoding" && v == "invalid at offset 2")
        );
    }
}
