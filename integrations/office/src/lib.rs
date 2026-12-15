//! Bounded ZIP/OOXML inventory. Does not extract, render, or resolve relationships.
#![forbid(unsafe_code)]

use quick_xml::{Reader, events::Event};
use std::{
    collections::HashSet,
    fmt,
    fs::File,
    io::{Read, Seek, SeekFrom},
};
use tokio_util::sync::CancellationToken;
use zip::{CompressionMethod, ZipArchive};

pub const MAX_INPUT: u64 = 8 * 1024 * 1024;
pub const MAX_ENTRIES: u64 = 256;
pub const MAX_EXPANDED: u64 = 16 * 1024 * 1024;
pub const MAX_ENTRY: u64 = 4 * 1024 * 1024;
const MAX_XML: usize = 256 * 1024;
const MAX_DEPTH: usize = 32;
const MAX_EVENTS: usize = 16_384;
const TYPES: &str = "[Content_Types].xml";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum OfficeKind {
    Docx = 1,
    Xlsx = 2,
    Pptx = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OoxmlProfile {
    pub input_bytes: u64,
    pub entries: u64,
    pub uncompressed_bytes: u64,
    pub kind: OfficeKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfficeError {
    Cancelled,
    Limit,
    Invalid,
    Unsupported,
    Io,
}

impl fmt::Display for OfficeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Cancelled => "office inspection cancelled",
            Self::Limit => "office inspection exceeds a resource limit",
            Self::Invalid => "invalid office package",
            Self::Unsupported => "unsupported office package",
            Self::Io => "office inspection I/O failure",
        })
    }
}
impl std::error::Error for OfficeError {}

fn check(token: &CancellationToken) -> Result<(), OfficeError> {
    if token.is_cancelled() {
        Err(OfficeError::Cancelled)
    } else {
        Ok(())
    }
}

pub fn profile_ooxml(file: File, token: &CancellationToken) -> Result<OoxmlProfile, OfficeError> {
    if !file.metadata().map_err(|_| OfficeError::Io)?.is_file() {
        return Err(OfficeError::Invalid);
    }
    inspect(file, token)
}

fn inspect(
    mut input: impl Read + Seek,
    token: &CancellationToken,
) -> Result<OoxmlProfile, OfficeError> {
    check(token)?;
    // Copy at most one byte beyond the ceiling, keeping even changing standalone inputs bounded.
    input
        .seek(SeekFrom::Start(0))
        .map_err(|_| OfficeError::Io)?;
    let mut input = input.take(MAX_INPUT + 1);
    let mut bytes = Vec::new();
    let mut chunk = [0; 8192];
    loop {
        check(token)?;
        let n = input.read(&mut chunk).map_err(|_| OfficeError::Io)?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..n]);
    }
    let input_bytes = bytes.len() as u64;
    if input_bytes > MAX_INPUT {
        return Err(OfficeError::Limit);
    }
    let declared_entries = eocd_entries(&bytes)?;
    let mut archive =
        ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|_| OfficeError::Invalid)?;
    let entries = archive.len() as u64;
    if entries != declared_entries
        || archive.offset() != 0
        || archive.has_duplicate_names()
        || archive
            .has_overlapping_entries()
            .map_err(|_| OfficeError::Invalid)?
    {
        return Err(OfficeError::Invalid);
    }
    let mut total = 0u64;
    let mut names = HashSet::new();
    let mut files = HashSet::new();
    let mut xml = Vec::new();
    for i in 0..archive.len() {
        check(token)?;
        let mut entry = archive.by_index(i).map_err(|_| OfficeError::Invalid)?;
        let name = entry
            .name()
            .map_err(|_| OfficeError::Invalid)?
            .trim_end_matches('/')
            .to_owned();
        if !valid_name(&name) || !names.insert(name.to_ascii_lowercase()) {
            return Err(OfficeError::Invalid);
        }
        if entry.is_symlink()
            || entry.encrypted()
            || !matches!(
                entry.compression(),
                CompressionMethod::Stored | CompressionMethod::Deflated
            )
        {
            return Err(OfficeError::Unsupported);
        }
        if entry.is_dir() {
            if entry.size() != 0 {
                return Err(OfficeError::Invalid);
            }
            continue;
        }
        files.insert(name.clone());
        let ceiling = if name == TYPES {
            MAX_XML as u64
        } else {
            MAX_ENTRY
        };
        if entry.size() > ceiling || entry.size() > MAX_EXPANDED - total {
            return Err(OfficeError::Limit);
        }
        let mut observed = 0;
        loop {
            check(token)?;
            let n = entry.read(&mut chunk).map_err(|_| OfficeError::Invalid)?;
            if n == 0 {
                break;
            }
            observed += n as u64;
            total += n as u64;
            if observed > ceiling || total > MAX_EXPANDED {
                return Err(OfficeError::Limit);
            }
            if name == TYPES {
                xml.extend_from_slice(&chunk[..n]);
            }
        }
        if observed != entry.size() {
            return Err(OfficeError::Invalid);
        }
    }
    let (kind, designated) = package_kind(&xml, token)?;
    if !files.contains(designated) {
        return Err(OfficeError::Invalid);
    }
    Ok(OoxmlProfile {
        input_bytes,
        entries,
        uncompressed_bytes: total,
        kind,
    })
}

// Admit only ordinary single-disk archives with a canonical, bounded directory
// before the ZIP library allocates per-entry metadata. It independently parses it.
fn eocd_entries(bytes: &[u8]) -> Result<u64, OfficeError> {
    let start = bytes.len().saturating_sub(65535 + 22);
    let end = bytes.len().checked_sub(22).ok_or(OfficeError::Invalid)?;
    for offset in (start..=end).rev() {
        let tail = &bytes[offset..offset + 22];
        if &tail[..4] != b"PK\x05\x06" {
            continue;
        }
        let u16_at = |i| u16::from_le_bytes([tail[i], tail[i + 1]]);
        if usize::from(u16_at(20)) != bytes.len() - offset - 22 {
            continue;
        }
        let count = u16_at(10);
        if u16_at(4) != 0 || u16_at(6) != 0 || u16_at(8) != count || count == u16::MAX {
            return Err(OfficeError::Unsupported);
        }
        if u64::from(count) > MAX_ENTRIES {
            return Err(OfficeError::Limit);
        }
        let u32_at = |i| u32::from_le_bytes([tail[i], tail[i + 1], tail[i + 2], tail[i + 3]]);
        let cd_offset = u64::from(u32_at(16));
        let cd_size = u64::from(u32_at(12));
        if cd_offset + cd_size != offset as u64 || cd_size < 46 * u64::from(count) {
            return Err(OfficeError::Invalid);
        }
        return Ok(u64::from(count));
    }
    Err(OfficeError::Invalid)
}

fn valid_name(name: &str) -> bool {
    // Narrow ASCII subset, no escapes or path normalization. We never extract a filename.
    !name.is_empty()
        && name.len() <= 256
        && name
            .split('/')
            .all(|s| !s.is_empty() && s != "." && s != "..")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"[]_.-/".contains(&b))
}

const MAIN: [(OfficeKind, &str, &str); 3] = [
    (
        OfficeKind::Docx,
        "word/document.xml",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml",
    ),
    (
        OfficeKind::Xlsx,
        "xl/workbook.xml",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml",
    ),
    (
        OfficeKind::Pptx,
        "ppt/presentation.xml",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml",
    ),
];

fn package_kind(
    xml: &[u8],
    token: &CancellationToken,
) -> Result<(OfficeKind, &'static str), OfficeError> {
    let mut reader = Reader::from_reader(xml);
    let mut depth = 0;
    let mut root = false;
    let mut kind = None;
    for _ in 0..MAX_EVENTS {
        check(token)?;
        let event = reader.read_event().map_err(|_| OfficeError::Invalid)?;
        match event {
            Event::Start(ref e) | Event::Empty(ref e) => {
                if depth == 0 {
                    if root || e.name().as_ref() != "Types" {
                        return Err(OfficeError::Invalid);
                    }
                    root = true;
                    let mut ns = false;
                    for a in e.attributes() {
                        let a = a.map_err(|_| OfficeError::Invalid)?;
                        if a.key.as_ref() == "xmlns" {
                            ns = a.value.as_ref()
                                == "http://schemas.openxmlformats.org/package/2006/content-types";
                        }
                    }
                    if !ns {
                        return Err(OfficeError::Invalid);
                    }
                } else if depth == 1 && e.name().as_ref() == "Override" {
                    let mut name = None;
                    let mut mime = None;
                    for a in e.attributes() {
                        let a = a.map_err(|_| OfficeError::Invalid)?;
                        match a.key.as_ref() {
                            "PartName" => name = Some(a.value),
                            "ContentType" => mime = Some(a.value),
                            _ => {}
                        }
                    }
                    for (format, path, content_type) in MAIN {
                        if mime.as_deref() != Some(content_type) {
                            continue;
                        }
                        if name.as_deref().and_then(|s| s.strip_prefix('/')) != Some(path)
                            || kind.is_some()
                        {
                            return Err(OfficeError::Invalid);
                        }
                        kind = Some((format, path));
                    }
                }
                if matches!(event, Event::Start(_)) {
                    depth += 1;
                    if depth > MAX_DEPTH {
                        return Err(OfficeError::Limit);
                    }
                }
            }
            Event::End(_) => depth = depth.checked_sub(1).ok_or(OfficeError::Invalid)?,
            Event::DocType(_) | Event::GeneralRef(_) => return Err(OfficeError::Unsupported),
            Event::Eof => {
                if !root || depth != 0 {
                    return Err(OfficeError::Invalid);
                }
                return kind.ok_or(OfficeError::Unsupported);
            }
            Event::Text(t)
                if depth == 0 && !t.as_ref().bytes().all(|b| b.is_ascii_whitespace()) =>
            {
                return Err(OfficeError::Invalid);
            }
            _ => {}
        }
    }
    Err(OfficeError::Limit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use zip::{ZipWriter, write::SimpleFileOptions};

    #[test]
    fn cancellation_stops_before_the_next_bounded_input_read() {
        struct CancelAfterRead {
            bytes: Cursor<Vec<u8>>,
            token: CancellationToken,
            calls: u32,
        }

        impl Read for CancelAfterRead {
            fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
                self.calls += 1;
                let len = self.bytes.read(out)?;
                self.token.cancel();
                Ok(len)
            }
        }

        impl Seek for CancelAfterRead {
            fn seek(&mut self, from: SeekFrom) -> std::io::Result<u64> {
                self.bytes.seek(from)
            }
        }

        let token = CancellationToken::new();
        let mut input = CancelAfterRead {
            bytes: Cursor::new(vec![0; 2 * 8192]),
            token: token.clone(),
            calls: 0,
        };
        assert_eq!(inspect(&mut input, &token), Err(OfficeError::Cancelled));
        assert_eq!(input.calls, 1);
        assert_eq!(input.bytes.position(), 8192);
    }

    fn archive(entries: &[(&str, &[u8])]) -> Cursor<Vec<u8>> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in entries {
            writer
                .start_file(
                    *name,
                    SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
                )
                .unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap()
    }

    fn types(path: &str, mime: &str) -> String {
        format!(
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Override PartName="/{path}" ContentType="{mime}"/></Types>"#
        )
    }

    #[test]
    fn recognizes_three_bounded_fixture_profiles() {
        let token = CancellationToken::new();
        for (kind, path, mime) in MAIN {
            let xml = types(path, mime);
            let fixture = archive(&[(TYPES, xml.as_bytes()), (path, b"<document/>")]);
            let size = fixture.get_ref().len() as u64;
            assert_eq!(
                inspect(fixture, &token),
                Ok(OoxmlProfile {
                    input_bytes: size,
                    entries: 2,
                    uncompressed_bytes: xml.len() as u64 + 11,
                    kind,
                })
            );
        }
    }

    #[test]
    fn rejects_malformed_and_missing_manifest_data() {
        let token = CancellationToken::new();
        assert_eq!(
            inspect(Cursor::new(b"not a ZIP"), &token),
            Err(OfficeError::Invalid)
        );
        let (_, path, mime) = MAIN[0];
        let xml = types(path, mime);
        assert_eq!(
            inspect(archive(&[(TYPES, xml.as_bytes())]), &token),
            Err(OfficeError::Invalid)
        );
        assert_eq!(
            inspect(archive(&[(TYPES, b"<Types>")]), &token),
            Err(OfficeError::Invalid)
        );
        assert_eq!(
            inspect(archive(&[(TYPES, b"<!DOCTYPE Types><Types/>")]), &token),
            Err(OfficeError::Unsupported)
        );
    }

    #[test]
    fn enforces_archive_and_xml_ceilings_and_checks_cancellation() {
        let token = CancellationToken::new();
        let (_, path, mime) = MAIN[0];
        let xml = types(path, mime);
        let data = vec![b'0'; (MAX_ENTRY + 1) as usize];
        assert_eq!(
            inspect(archive(&[(TYPES, xml.as_bytes()), (path, &data)]), &token),
            Err(OfficeError::Limit)
        );
        let oversized_xml = vec![b' '; MAX_XML + 1];
        assert_eq!(
            inspect(archive(&[(TYPES, &oversized_xml)]), &token),
            Err(OfficeError::Limit)
        );
        let small = vec![b' '; MAX_ENTRY as usize];
        assert_eq!(
            inspect(
                archive(&[
                    (TYPES, xml.as_bytes()),
                    (path, &small),
                    ("a", &small),
                    ("b", &small),
                    ("c", &small)
                ]),
                &token
            ),
            Err(OfficeError::Limit)
        );
        let names: Vec<_> = (0..=MAX_ENTRIES).map(|i| format!("part-{i}")).collect();
        let entries: Vec<_> = names
            .iter()
            .map(|s| (s.as_str(), b"x".as_slice()))
            .collect();
        assert_eq!(inspect(archive(&entries), &token), Err(OfficeError::Limit));
        let xml = format!(
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">{}{}{}"#,
            "<x>".repeat(MAX_DEPTH),
            "</x>".repeat(MAX_DEPTH),
            "</Types>"
        );
        assert_eq!(
            inspect(archive(&[(TYPES, xml.as_bytes())]), &token),
            Err(OfficeError::Limit)
        );
        assert_eq!(
            inspect(Cursor::new(vec![0; (MAX_INPUT + 1) as usize]), &token),
            Err(OfficeError::Limit)
        );
        token.cancel();
        assert_eq!(
            inspect(Cursor::new(b""), &token),
            Err(OfficeError::Cancelled)
        );
    }
}
