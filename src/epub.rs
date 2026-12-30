use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::Path;

use anyhow::{Result, anyhow, bail};
use flate2::Crc;
use flate2::read::DeflateDecoder;

use crate::term_text;

const LOCAL_SIG: u32 = 0x0403_4b50;
const CENTRAL_SIG: u32 = 0x0201_4b50;
const EOCD_SIG: u32 = 0x0605_4b50;
const ZIP64_LOCATOR_SIG: u32 = 0x0706_4b50;
const MAX_SPINE_ITEMS: usize = 4096;
const MAX_ENTITY_LOOKAHEAD: usize = 16;

const CONTAINER_PATH: &str = "META-INF/container.xml";
const ENCRYPTION_PATH: &str = "META-INF/encryption.xml";

#[derive(Debug, Clone, Copy)]
pub struct EpubLimits {
    pub max_file: u64,
    pub max_total_uncompressed: u64,
    pub max_entry_uncompressed: u64,
    pub max_entries: usize,
    pub max_chapters: usize,
}

impl Default for EpubLimits {
    fn default() -> Self {
        Self {
            max_file: 64 * 1024 * 1024,
            max_total_uncompressed: 64 * 1024 * 1024,
            max_entry_uncompressed: 16 * 1024 * 1024,
            max_entries: 2048,
            max_chapters: 300,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpubChapter {
    pub href: String,
    pub xhtml: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpubBook {
    pub title: Option<String>,
    pub chapters: Vec<EpubChapter>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ZipEntry {
    pub name: String,
    pub method: u16,
    pub flags: u16,
    pub crc32: u32,
    pub compressed: u64,
    pub uncompressed: u64,
    pub local_offset: u64,
    pub data_end: u64,
}

pub fn read_epub(path: &Path, limits: &EpubLimits) -> Result<EpubBook> {
    let bytes = read_bounded_file(path, limits.max_file)?;
    read_epub_bytes(&bytes, limits)
}

fn read_bounded_file(path: &Path, max_file: u64) -> Result<Vec<u8>> {
    let size = fs::metadata(path)
        .map_err(|e| anyhow!("failed to stat {}: {e}", path.display()))?
        .len();
    if size > max_file {
        bail!("EPUB exceeds the {max_file} byte file limit");
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .map_err(|e| anyhow!("failed to open {}: {e}", path.display()))?
        .take(max_file + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max_file {
        bail!("EPUB exceeds the {max_file} byte file limit");
    }
    Ok(bytes)
}

/// Resolves an in-archive asset reference (`chapter.href` + `<img src>`) to a
/// normalized zip entry name, with the same zip-slip guard chapters use.
pub(crate) fn resolve_asset_path(chapter_href: &str, src: &str) -> Option<String> {
    normalize_zip_path(parent_dir(chapter_href), src).ok()
}

/// Reads optional binary assets (chapter images) from a validated archive.
///
/// Every name passes through `normalize_zip_path`, entries share a single
/// decompression budget, and each decompressed entry is capped. Missing or
/// malformed entries are skipped so a bad image never breaks the book.
pub fn read_epub_assets(
    path: &Path,
    limits: &EpubLimits,
    wanted: &[String],
    max_asset_bytes: u64,
    max_total_bytes: u64,
) -> Result<Vec<(String, Vec<u8>)>> {
    let bytes = read_bounded_file(path, limits.max_file)?;
    let entries = parse_central_directory(&bytes, limits)?;
    let asset_limits = EpubLimits {
        max_entry_uncompressed: limits.max_entry_uncompressed.min(max_asset_bytes),
        ..*limits
    };
    let mut budget = limits.max_total_uncompressed.min(max_total_bytes);
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    for name in wanted {
        let Ok(normalized) = normalize_zip_path("", name) else {
            continue;
        };
        if out.iter().any(|(seen, _)| seen == &normalized) {
            continue;
        }
        if budget == 0 {
            break;
        }
        let Some(entry) = find_entry(&entries, &normalized) else {
            continue;
        };
        if let Ok(data) = read_entry(&bytes, entry, &mut budget, &asset_limits) {
            out.push((normalized, data));
        }
    }
    Ok(out)
}

fn read_epub_bytes(bytes: &[u8], limits: &EpubLimits) -> Result<EpubBook> {
    let entries = parse_central_directory(bytes, limits)?;
    let mut budget = limits.max_total_uncompressed;

    let container =
        find_entry(&entries, CONTAINER_PATH).ok_or_else(|| anyhow!("missing {CONTAINER_PATH}"))?;
    let container_xml = read_entry(bytes, container, &mut budget, limits)?;
    let opf_path = parse_container(&container_xml)?;

    let opf = find_entry(&entries, &opf_path)
        .ok_or_else(|| anyhow!("missing package document {opf_path}"))?;
    let opf_xml = read_entry(bytes, opf, &mut budget, limits)?;
    let (title, hrefs) = parse_opf(&opf_xml)?;

    let base_dir = parent_dir(&opf_path);
    let mut chapters: Vec<(String, &ZipEntry)> = Vec::new();
    for href in hrefs {
        if chapters.len() >= limits.max_chapters {
            break;
        }
        let resolved = normalize_zip_path(base_dir, &href)?;
        if let Some(entry) = find_entry(&entries, &resolved) {
            chapters.push((resolved, entry));
        }
    }

    if let Some(encrypted) = find_entry(&entries, ENCRYPTION_PATH) {
        let enc_xml = read_entry(bytes, encrypted, &mut budget, limits)?;
        for uri in parse_encryption(&enc_xml)? {
            let at_root = normalize_zip_path("", &uri).ok();
            let at_opf = normalize_zip_path(base_dir, &uri).ok();
            let protected = chapters.iter().any(|(path, _)| {
                at_root.as_deref() == Some(path.as_str())
                    || at_opf.as_deref() == Some(path.as_str())
            });
            if protected {
                bail!("DRM-protected EPUB");
            }
        }
    }

    if chapters.is_empty() {
        bail!("EPUB contains no readable chapters");
    }

    let mut book = Vec::with_capacity(chapters.len());
    for (href, entry) in chapters {
        let xhtml = read_entry(bytes, entry, &mut budget, limits)?;
        book.push(EpubChapter { href, xhtml });
    }
    Ok(EpubBook {
        title,
        chapters: book,
    })
}

fn find_entry<'a>(entries: &'a [ZipEntry], name: &str) -> Option<&'a ZipEntry> {
    entries.iter().find(|e| e.name == name)
}

fn parent_dir(path: &str) -> &str {
    match path.rfind('/') {
        Some(idx) => &path[..idx],
        None => "",
    }
}

pub(crate) fn parse_central_directory(bytes: &[u8], limits: &EpubLimits) -> Result<Vec<ZipEntry>> {
    let eocd = find_eocd(bytes)?;
    let disk_no = u16_at(bytes, eocd + 4);
    let cd_disk = u16_at(bytes, eocd + 6);
    let entries_on_disk = u16_at(bytes, eocd + 8);
    let total_entries = u16_at(bytes, eocd + 10);
    let cd_size = u32_at(bytes, eocd + 12);
    let cd_offset = u32_at(bytes, eocd + 16);

    if disk_no != 0 || cd_disk != 0 || entries_on_disk != total_entries {
        bail!("multi-disk zip archives are not supported");
    }
    if total_entries == u16::MAX || cd_size == u32::MAX || cd_offset == u32::MAX {
        bail!("zip64 archives are not supported");
    }
    if eocd >= 20 && u32_at(bytes, eocd - 20) == ZIP64_LOCATOR_SIG {
        bail!("zip64 archives are not supported");
    }

    let entry_count = total_entries as usize;
    if entry_count > limits.max_entries {
        bail!("zip archive has too many entries");
    }

    let cd_start = cd_offset as usize;
    let cd_end = cd_start
        .checked_add(cd_size as usize)
        .ok_or_else(|| anyhow!("zip central directory out of bounds"))?;
    if cd_end > eocd || cd_end > bytes.len() {
        bail!("zip central directory out of bounds");
    }

    let mut entries = Vec::new();
    let mut spans: Vec<(u64, u64)> = Vec::new();
    let mut names: HashSet<String> = HashSet::new();
    let mut cursor = cd_start;
    for _ in 0..entry_count {
        if u32_at(bytes, cursor) != CENTRAL_SIG {
            bail!("bad zip central directory record");
        }
        let flags = u16_at(bytes, cursor + 8);
        let method = u16_at(bytes, cursor + 10);
        let crc32 = u32_at(bytes, cursor + 16);
        let compressed = u32_at(bytes, cursor + 20) as u64;
        let uncompressed = u32_at(bytes, cursor + 24) as u64;
        let name_len = u16_at(bytes, cursor + 28) as usize;
        let extra_len = u16_at(bytes, cursor + 30) as usize;
        let comment_len = u16_at(bytes, cursor + 32) as usize;
        let local_offset = u32_at(bytes, cursor + 42) as u64;

        if flags & 0x0001 != 0 || flags & 0x0040 != 0 || flags & 0x2000 != 0 {
            bail!("encrypted zip entries are not supported");
        }
        if method != 0 && method != 8 {
            bail!("unsupported zip compression method {method}");
        }
        if compressed == u32::MAX as u64
            || uncompressed == u32::MAX as u64
            || local_offset == u32::MAX as u64
        {
            bail!("zip64 archives are not supported");
        }

        let name_start = cursor + 46;
        let name_end = name_start + name_len;
        let record_end = name_end + extra_len + comment_len;
        if record_end > cd_end {
            bail!("truncated zip central directory record");
        }
        let raw_name = std::str::from_utf8(&bytes[name_start..name_end])
            .map_err(|_| anyhow!("zip entry name is not valid UTF-8"))?;
        let name = normalize_zip_path("", raw_name)?;
        let is_dir = raw_name.ends_with('/');

        if !names.insert(name.clone()) {
            bail!("zip archive has duplicate entry names");
        }

        let mut entry = ZipEntry {
            name,
            method,
            flags,
            crc32,
            compressed,
            uncompressed,
            local_offset,
            data_end: 0,
        };
        let (_, data_end) = entry_data_range(bytes, &entry)?;
        entry.data_end = data_end as u64;
        if data_end > cd_start {
            bail!("zip entry data extends into the central directory");
        }
        spans.push((entry.local_offset, entry.data_end));
        if !is_dir {
            entries.push(entry);
        }

        cursor = record_end;
    }

    spans.sort_unstable();
    for pair in spans.windows(2) {
        if pair[0].1 > pair[1].0 {
            bail!("zip entries have overlapping data ranges");
        }
    }

    Ok(entries)
}

fn find_eocd(bytes: &[u8]) -> Result<usize> {
    if bytes.len() < 22 {
        bail!("not a zip archive");
    }
    let floor = bytes.len().saturating_sub(22 + 65535);
    let mut pos = bytes.len() - 22;
    loop {
        if u32_at(bytes, pos) == EOCD_SIG {
            let comment_len = u16_at(bytes, pos + 20) as usize;
            if pos + 22 + comment_len <= bytes.len() {
                return Ok(pos);
            }
        }
        if pos == floor {
            break;
        }
        pos -= 1;
    }
    bail!("zip end of central directory not found");
}

fn entry_data_range(bytes: &[u8], e: &ZipEntry) -> Result<(usize, usize)> {
    let local =
        usize::try_from(e.local_offset).map_err(|_| anyhow!("zip entry offset out of range"))?;
    if u32_at(bytes, local) != LOCAL_SIG {
        bail!("zip entry {} has no local header", e.name);
    }
    let header_end = local
        .checked_add(30)
        .ok_or_else(|| anyhow!("zip entry offset out of range"))?;
    if header_end > bytes.len() {
        bail!("zip entry {} has a truncated local header", e.name);
    }
    let name_len = u16_at(bytes, local + 26) as u64;
    let extra_len = u16_at(bytes, local + 28) as u64;
    let data_start = local as u64 + 30 + name_len + extra_len;
    let data_end = data_start + e.compressed;
    if data_end > bytes.len() as u64 {
        bail!("zip entry {} data is out of bounds", e.name);
    }
    Ok((data_start as usize, data_end as usize))
}

pub(crate) fn read_entry(
    bytes: &[u8],
    e: &ZipEntry,
    budget: &mut u64,
    limits: &EpubLimits,
) -> Result<Vec<u8>> {
    if e.uncompressed > limits.max_entry_uncompressed {
        bail!("zip entry {} exceeds the uncompressed size limit", e.name);
    }
    let (start, end) = entry_data_range(bytes, e)?;
    let data = &bytes[start..end];
    let cap = e
        .uncompressed
        .min(limits.max_entry_uncompressed)
        .min(*budget);
    let mut out = Vec::with_capacity(cap.min(1 << 20) as usize);
    match e.method {
        0 => {
            if e.compressed != e.uncompressed {
                bail!("zip entry {} has a stored size mismatch", e.name);
            }
            data.take(cap + 1).read_to_end(&mut out)?;
        }
        8 => {
            DeflateDecoder::new(data)
                .take(cap + 1)
                .read_to_end(&mut out)?;
        }
        other => bail!("unsupported zip compression method {other}"),
    }
    let actual = out.len() as u64;
    if actual > cap || actual != e.uncompressed {
        bail!("zip bomb detected in entry {}", e.name);
    }
    let mut crc = Crc::new();
    crc.update(&out);
    if crc.sum() != e.crc32 {
        bail!("zip entry {} has a bad CRC-32", e.name);
    }
    *budget -= actual;
    Ok(out)
}

pub(crate) fn normalize_zip_path(base_dir: &str, href: &str) -> Result<String> {
    let trimmed = href.trim();
    let without_fragment = match trimmed.find('#') {
        Some(idx) => &trimmed[..idx],
        None => trimmed,
    };
    let without_query = match without_fragment.find('?') {
        Some(idx) => &without_fragment[..idx],
        None => without_fragment,
    };
    let decoded = percent_decode(without_query)?;
    if decoded.is_empty() {
        bail!("empty zip path");
    }

    let mut out: Vec<String> = Vec::new();
    if !base_dir.is_empty() {
        for segment in base_dir.split('/') {
            if segment.is_empty() || segment == "." {
                continue;
            }
            validate_segment(segment)?;
            if segment == ".." {
                if out.pop().is_none() {
                    bail!("zip path escapes archive root");
                }
                continue;
            }
            out.push(segment.to_string());
        }
    }

    let body = decoded.trim_end_matches('/');
    if body.is_empty() {
        bail!("empty zip path");
    }
    if body.contains("//") {
        bail!("zip path contains an empty segment");
    }
    if body.starts_with('/') {
        bail!("absolute zip path is not allowed");
    }
    if body.contains('\\') {
        bail!("backslash in zip path is not allowed");
    }
    if has_drive_prefix(body) {
        bail!("drive-qualified zip path is not allowed");
    }

    for segment in body.split('/') {
        validate_segment(segment)?;
        match segment {
            "." => {}
            ".." => {
                if out.pop().is_none() {
                    bail!("zip path escapes archive root");
                }
            }
            other => out.push(other.to_string()),
        }
    }

    if out.is_empty() {
        bail!("empty zip path");
    }
    Ok(out.join("/"))
}

fn validate_segment(segment: &str) -> Result<()> {
    if segment.chars().any(|c| c.is_control()) {
        bail!("control character in zip path");
    }
    if segment.contains('\\') {
        bail!("backslash in zip path is not allowed");
    }
    Ok(())
}

fn has_drive_prefix(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn percent_decode(href: &str) -> Result<String> {
    let bytes = href.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                bail!("malformed percent-encoding in zip path");
            }
            let hi = hex_value(bytes[i + 1])?;
            let lo = hex_value(bytes[i + 2])?;
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    if out.contains(&0) {
        bail!("NUL byte in zip path");
    }
    String::from_utf8(out).map_err(|_| anyhow!("zip path is not valid UTF-8"))
}

fn hex_value(byte: u8) -> Result<u8> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => bail!("malformed percent-encoding in zip path"),
    }
}

pub(crate) fn parse_container(xml: &[u8]) -> Result<String> {
    reject_entities(xml)?;
    let text = String::from_utf8_lossy(xml);
    for tag in TagIter::new(&text) {
        if !tag.name.eq_ignore_ascii_case("rootfile") {
            continue;
        }
        let Some(full_path) = tag.attr("full-path") else {
            continue;
        };
        return normalize_zip_path("", &full_path);
    }
    bail!("{CONTAINER_PATH} has no rootfile")
}

pub(crate) fn parse_opf(xml: &[u8]) -> Result<(Option<String>, Vec<String>)> {
    reject_entities(xml)?;
    let text = String::from_utf8_lossy(xml);

    let title = element_text(&text, &["dc:title", "title"])
        .map(|raw| term_text::sanitize(&raw, 120))
        .filter(|t| !t.is_empty());

    let manifest = section_bounds(&text, "manifest");
    let spine = section_bounds(&text, "spine");

    let mut items: HashMap<String, (String, String)> = HashMap::new();
    for tag in TagIter::new(&text[manifest.0..manifest.1]) {
        if !tag.name.eq_ignore_ascii_case("item") {
            continue;
        }
        let (Some(id), Some(href)) = (tag.attr("id"), tag.attr("href")) else {
            continue;
        };
        let media_type = tag.attr("media-type").unwrap_or_default();
        items.insert(id, (href, media_type));
    }

    let mut hrefs: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for tag in TagIter::new(&text[spine.0..spine.1]) {
        if !tag.name.eq_ignore_ascii_case("itemref") {
            continue;
        }
        if hrefs.len() >= MAX_SPINE_ITEMS {
            break;
        }
        let Some(idref) = tag.attr("idref") else {
            continue;
        };
        let Some((href, media_type)) = items.get(&idref) else {
            continue;
        };
        if media_type != "application/xhtml+xml" && media_type != "text/html" {
            continue;
        }
        if seen.insert(href.clone()) {
            hrefs.push(href.clone());
        }
    }

    Ok((title, hrefs))
}

fn local_name(name: &str) -> &str {
    match name.rsplit_once(':') {
        Some((_, local)) => local,
        None => name,
    }
}

fn drm_error(detail: &str) -> anyhow::Error {
    anyhow!("DRM-protected EPUB ({detail})")
}

fn parse_encryption(xml: &[u8]) -> Result<Vec<String>> {
    if xml.starts_with(&[0xFF, 0xFE]) || xml.starts_with(&[0xFE, 0xFF]) {
        bail!("DRM-protected or unsupported encryption.xml encoding");
    }
    let text = std::str::from_utf8(xml)
        .map_err(|_| anyhow!("DRM-protected or unsupported encryption.xml encoding"))?;
    reject_entities(xml)?;

    let mut uris: Vec<String> = Vec::new();
    let mut root_seen = false;
    let mut in_encrypted_data = false;
    let mut encrypted_data_has_uri = false;
    let mut pos = 0usize;
    while let Some(rel) = text[pos..].find('<') {
        let start = pos + rel;
        let rest = &text[start..];
        if rest.starts_with("</") {
            let Some(end) = rest.find('>') else {
                return Err(drm_error("unterminated closing tag"));
            };
            let close_name = rest[2..end].trim();
            if local_name(close_name).eq_ignore_ascii_case("encrypteddata") {
                if in_encrypted_data && !encrypted_data_has_uri {
                    return Err(drm_error("EncryptedData without CipherReference URI"));
                }
                in_encrypted_data = false;
                encrypted_data_has_uri = false;
            }
            pos = start + end + 1;
            continue;
        }
        if rest.starts_with("<?") {
            let Some(end) = rest.find("?>") else {
                return Err(drm_error("unterminated processing instruction"));
            };
            pos = start + end + 2;
            continue;
        }
        if rest.starts_with("<!--") {
            let Some(end) = rest.find("-->") else {
                return Err(drm_error("unterminated comment"));
            };
            pos = start + end + 3;
            continue;
        }
        if rest.starts_with("<!") {
            return Err(drm_error("unsupported declaration"));
        }
        let Some(tag) = parse_tag(text, start) else {
            return Err(drm_error("malformed element"));
        };
        match local_name(&tag.name).to_ascii_lowercase().as_str() {
            "encryption" => root_seen = true,
            "encrypteddata" => {
                if tag.self_closing {
                    return Err(drm_error("EncryptedData without CipherReference URI"));
                }
                in_encrypted_data = true;
                encrypted_data_has_uri = false;
            }
            "cipherreference" => match tag.attr("URI") {
                Some(uri) if !uri.trim().is_empty() => {
                    encrypted_data_has_uri = true;
                    uris.push(uri);
                }
                _ => return Err(drm_error("CipherReference without URI")),
            },
            _ => {}
        }
        pos = tag.end;
    }

    if in_encrypted_data && !encrypted_data_has_uri {
        return Err(drm_error(
            "unterminated EncryptedData without CipherReference URI",
        ));
    }
    if !root_seen {
        return Err(drm_error("missing encryption root"));
    }
    Ok(uris)
}

fn section_bounds(text: &str, name: &str) -> (usize, usize) {
    for tag in TagIter::new(text) {
        if !tag.name.eq_ignore_ascii_case(name) {
            continue;
        }
        if tag.self_closing {
            return (tag.end, tag.end);
        }
        let end = find_close(text, &tag.name, tag.end).unwrap_or(text.len());
        return (tag.end, end);
    }
    (0, 0)
}

fn element_text(text: &str, names: &[&str]) -> Option<String> {
    let mut pos = 0usize;
    let mut open: Option<(String, usize)> = None;
    while let Some(rel) = text[pos..].find('<') {
        let start = pos + rel;
        let rest = &text[start..];
        if rest.starts_with("<!--") {
            let Some(end) = rest.find("-->") else {
                break;
            };
            pos = start + end + 3;
            continue;
        }
        if rest.starts_with("<![CDATA[") {
            let Some(end) = rest.find("]]>") else {
                break;
            };
            pos = start + end + 3;
            continue;
        }
        if rest.starts_with("<?") {
            let Some(end) = rest.find("?>") else {
                break;
            };
            pos = start + end + 2;
            continue;
        }
        if rest.starts_with("<!") {
            let Some(end) = rest.find('>') else {
                break;
            };
            pos = start + end + 1;
            continue;
        }
        if rest.starts_with("</") {
            let Some(end) = rest.find('>') else {
                break;
            };
            let close_name = rest[2..end].trim();
            if let Some((ref open_name, inner_start)) = open
                && close_name.eq_ignore_ascii_case(open_name)
            {
                return Some(text_content(&text[inner_start..start]));
            }
            pos = start + end + 1;
            continue;
        }
        let Some(tag) = parse_tag(text, start) else {
            pos = start + 1;
            continue;
        };
        if open.is_none()
            && !tag.self_closing
            && names.iter().any(|n| tag.name.eq_ignore_ascii_case(n))
        {
            open = Some((tag.name, tag.end));
        }
        pos = tag.end;
    }
    None
}

fn text_content(inner: &str) -> String {
    let mut out = String::with_capacity(inner.len());
    let mut pos = 0;
    for tag in TagIter::new(inner) {
        if tag.start >= pos {
            out.push_str(&inner[pos..tag.start]);
        }
        pos = tag.end.max(pos);
    }
    if pos < inner.len() {
        out.push_str(&inner[pos..]);
    }
    decode_xml_entities(&out)
}

fn find_close(text: &str, name: &str, from: usize) -> Option<usize> {
    let mut pos = from;
    while let Some(rel) = text[pos..].find("</") {
        let start = pos + rel;
        let rest = &text[start + 2..];
        let stop = rest
            .find(|c: char| c.is_ascii_whitespace() || c == '>')
            .unwrap_or(rest.len());
        if rest[..stop].eq_ignore_ascii_case(name) {
            return Some(start);
        }
        pos = start + 2;
    }
    None
}

fn reject_entities(xml: &[u8]) -> Result<()> {
    const NEEDLE: &[u8] = b"<!ENTITY";
    let bytes = xml;
    if bytes.len() < NEEDLE.len() {
        return Ok(());
    }
    for window in bytes.windows(NEEDLE.len()) {
        if window.eq_ignore_ascii_case(NEEDLE) {
            bail!("XML entity declarations are not allowed");
        }
    }
    Ok(())
}

fn decode_xml_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(idx) = rest.find('&') {
        out.push_str(&rest[..idx]);
        let after = &rest[idx + 1..];
        let mut terminator = None;
        for (offset, byte) in after.bytes().enumerate().take(MAX_ENTITY_LOOKAHEAD) {
            if byte == b';' {
                terminator = Some(offset);
                break;
            }
        }
        match terminator {
            Some(end) => {
                let decoded = match &after[..end] {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    other => decode_numeric_ref(other),
                };
                if let Some(ch) = decoded {
                    out.push(ch);
                }
                rest = &after[end + 1..];
            }
            None => rest = after,
        }
    }
    out.push_str(rest);
    out
}

fn decode_numeric_ref(entity: &str) -> Option<char> {
    let value = entity.strip_prefix('#')?;
    let code = match value.strip_prefix(['x', 'X']) {
        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
        None => value.parse::<u32>().ok()?,
    };
    let ch = char::from_u32(code)?;
    if ch.is_control() && ch != '\n' && ch != '\t' && ch != '\r' {
        return None;
    }
    Some(ch)
}

struct Tag {
    name: String,
    attrs: Vec<(String, String)>,
    self_closing: bool,
    start: usize,
    end: usize,
}

impl Tag {
    fn attr(&self, name: &str) -> Option<String> {
        self.attrs
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| decode_xml_entities(value))
    }
}

struct TagIter<'a> {
    text: &'a str,
    pos: usize,
}

impl<'a> TagIter<'a> {
    fn new(text: &'a str) -> Self {
        Self { text, pos: 0 }
    }
}

impl Iterator for TagIter<'_> {
    type Item = Tag;

    fn next(&mut self) -> Option<Tag> {
        let bytes = self.text.as_bytes();
        while self.pos < bytes.len() {
            let offset = self.text[self.pos..].find('<')? + self.pos;
            let rest = &self.text[offset..];
            if rest.starts_with("<!--") {
                self.pos = rest.find("-->").map(|i| offset + i + 3)?;
                continue;
            }
            if rest.starts_with("<![CDATA[") {
                self.pos = rest.find("]]>").map(|i| offset + i + 3)?;
                continue;
            }
            if rest.starts_with("<!") || rest.starts_with("<?") {
                self.pos = rest.find('>').map(|i| offset + i + 1)?;
                continue;
            }
            if let Some(tag) = parse_tag(self.text, offset) {
                self.pos = tag.end;
                return Some(tag);
            }
            self.pos = offset + 1;
        }
        None
    }
}

fn parse_tag(text: &str, start: usize) -> Option<Tag> {
    let bytes = text.as_bytes();
    let mut i = start + 1;
    if i >= bytes.len() {
        return None;
    }
    let name_start = i;
    while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' && bytes[i] != b'/'
    {
        i += 1;
    }
    if i == name_start {
        return None;
    }
    let name = text[name_start..i].to_string();
    let mut attrs = Vec::new();
    let mut self_closing = false;
    loop {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            return None;
        }
        if bytes[i] == b'>' {
            return Some(Tag {
                name,
                attrs,
                self_closing,
                start,
                end: i + 1,
            });
        }
        if bytes[i] == b'/' {
            self_closing = true;
            i += 1;
            if i < bytes.len() && bytes[i] == b'>' {
                return Some(Tag {
                    name,
                    attrs,
                    self_closing,
                    start,
                    end: i + 1,
                });
            }
            return None;
        }
        let key_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'>'
            && bytes[i] != b'/'
        {
            i += 1;
        }
        if i == key_start {
            return None;
        }
        let key = text[key_start..i].to_string();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            return None;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            return None;
        }
        let quote = bytes[i];
        if quote != b'"' && quote != b'\'' {
            return None;
        }
        i += 1;
        let value_start = i;
        while i < bytes.len() && bytes[i] != quote {
            i += 1;
        }
        if i >= bytes.len() {
            return None;
        }
        attrs.push((key, text[value_start..i].to_string()));
        i += 1;
    }
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    match bytes.get(at..at + 2) {
        Some(slice) => u16::from_le_bytes([slice[0], slice[1]]),
        None => 0,
    }
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    match bytes.get(at..at + 4) {
        Some(slice) => u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]),
        None => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::path::PathBuf;

    fn crc32(data: &[u8]) -> u32 {
        let mut crc = Crc::new();
        crc.update(data);
        crc.sum()
    }

    fn deflate_bytes(data: &[u8]) -> Vec<u8> {
        let mut encoder =
            flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    struct RawEntry {
        name: String,
        method: u16,
        flags: u16,
        crc: u32,
        compressed: u64,
        uncompressed: u64,
        stored: Vec<u8>,
        offset: Option<usize>,
    }

    impl RawEntry {
        fn stored(name: &str, data: &[u8]) -> Self {
            Self {
                name: name.to_string(),
                method: 0,
                flags: 0,
                crc: crc32(data),
                compressed: data.len() as u64,
                uncompressed: data.len() as u64,
                stored: data.to_vec(),
                offset: None,
            }
        }

        fn deflated(name: &str, data: &[u8]) -> Self {
            let stored = deflate_bytes(data);
            Self {
                name: name.to_string(),
                method: 8,
                flags: 0,
                crc: crc32(data),
                compressed: stored.len() as u64,
                uncompressed: data.len() as u64,
                stored,
                offset: None,
            }
        }
    }

    #[derive(Default, Clone, Copy)]
    struct ZipOpts {
        directory_count: Option<u16>,
        disk: u16,
        cd_disk: u16,
        entries_on_disk: Option<u16>,
        zip64_locator: bool,
        zip64_sizes: bool,
    }

    fn write_at(out: &mut Vec<u8>, at: usize, data: &[u8]) {
        if out.len() < at + data.len() {
            out.resize(at + data.len(), 0);
        }
        out[at..at + data.len()].copy_from_slice(data);
    }

    fn build_zip(entries: &[RawEntry], opts: ZipOpts) -> Vec<u8> {
        let mut out: Vec<u8> = Vec::new();
        let mut placed: Vec<(usize, &RawEntry)> = Vec::new();
        for entry in entries {
            let mut header = Vec::new();
            let name = entry.name.as_bytes();
            header.extend_from_slice(&LOCAL_SIG.to_le_bytes());
            header.extend_from_slice(&20u16.to_le_bytes());
            header.extend_from_slice(&entry.flags.to_le_bytes());
            header.extend_from_slice(&entry.method.to_le_bytes());
            header.extend_from_slice(&0u16.to_le_bytes());
            header.extend_from_slice(&0u16.to_le_bytes());
            header.extend_from_slice(&entry.crc.to_le_bytes());
            header.extend_from_slice(&(entry.compressed as u32).to_le_bytes());
            header.extend_from_slice(&(entry.uncompressed as u32).to_le_bytes());
            header.extend_from_slice(&(name.len() as u16).to_le_bytes());
            header.extend_from_slice(&0u16.to_le_bytes());
            header.extend_from_slice(name);
            header.extend_from_slice(&entry.stored);
            let at = entry.offset.unwrap_or(out.len());
            write_at(&mut out, at, &header);
            placed.push((at, entry));
        }

        let cd_offset = out.len();
        for (at, entry) in &placed {
            let mut record = Vec::new();
            let name = entry.name.as_bytes();
            record.extend_from_slice(&CENTRAL_SIG.to_le_bytes());
            record.extend_from_slice(&20u16.to_le_bytes());
            record.extend_from_slice(&20u16.to_le_bytes());
            record.extend_from_slice(&entry.flags.to_le_bytes());
            record.extend_from_slice(&entry.method.to_le_bytes());
            record.extend_from_slice(&0u16.to_le_bytes());
            record.extend_from_slice(&0u16.to_le_bytes());
            record.extend_from_slice(&entry.crc.to_le_bytes());
            let compressed = if opts.zip64_sizes {
                u32::MAX
            } else {
                entry.compressed as u32
            };
            let uncompressed = if opts.zip64_sizes {
                u32::MAX
            } else {
                entry.uncompressed as u32
            };
            record.extend_from_slice(&compressed.to_le_bytes());
            record.extend_from_slice(&uncompressed.to_le_bytes());
            record.extend_from_slice(&(name.len() as u16).to_le_bytes());
            record.extend_from_slice(&0u16.to_le_bytes());
            record.extend_from_slice(&0u16.to_le_bytes());
            record.extend_from_slice(&0u16.to_le_bytes());
            record.extend_from_slice(&0u16.to_le_bytes());
            record.extend_from_slice(&0u32.to_le_bytes());
            record.extend_from_slice(&(*at as u32).to_le_bytes());
            record.extend_from_slice(name);
            out.extend_from_slice(&record);
        }
        let cd_size = out.len() - cd_offset;

        if opts.zip64_locator {
            out.extend_from_slice(&ZIP64_LOCATOR_SIG.to_le_bytes());
            out.extend_from_slice(&[0u8; 16]);
        }

        let count = opts.directory_count.unwrap_or(placed.len() as u16);
        let on_disk = opts.entries_on_disk.unwrap_or(count);
        out.extend_from_slice(&EOCD_SIG.to_le_bytes());
        out.extend_from_slice(&opts.disk.to_le_bytes());
        out.extend_from_slice(&opts.cd_disk.to_le_bytes());
        out.extend_from_slice(&on_disk.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&(cd_size as u32).to_le_bytes());
        out.extend_from_slice(&(cd_offset as u32).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    const CONTAINER_XML: &str = r#"<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles>
    <rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>
  </rootfiles>
</container>"#;

    const PACKAGE_OPF: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:title id="t">  <![CDATA[ignored]]></dc:title>
  </metadata>
</package>"#;

    fn book_entries(title: &str) -> Vec<RawEntry> {
        let opf = format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:title>{title}</dc:title>
  </metadata>
  <manifest>
    <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml"/>
    <item id="c1" href="Text/ch1.xhtml" media-type="application/xhtml+xml"/>
    <item id="c2" href="Text/ch2.xhtml" media-type="text/html"/>
    <item id="c3" href="Text/ch3.xhtml" media-type="application/xhtml+xml"/>
    <item id="css" href="style.css" media-type="text/css"/>
  </manifest>
  <spine>
    <itemref idref="c2"/>
    <itemref idref="c1"/>
    <itemref idref="ghost"/>
    <itemref idref="c1"/>
    <itemref idref="c3" linear="no"/>
  </spine>
</package>"#
        );
        vec![
            RawEntry::stored("mimetype", b"application/epub+zip"),
            RawEntry::deflated(CONTAINER_PATH, CONTAINER_XML.as_bytes()),
            RawEntry::deflated("OEBPS/content.opf", opf.as_bytes()),
            RawEntry::stored("OEBPS/Text/ch1.xhtml", b"<html><body>one</body></html>"),
            RawEntry::deflated("OEBPS/Text/ch2.xhtml", b"<html><body>two</body></html>"),
            RawEntry::deflated("OEBPS/Text/ch3.xhtml", b"<html><body>three</body></html>"),
            RawEntry::stored("OEBPS/nav.xhtml", b"<html><body>nav</body></html>"),
            RawEntry::stored("OEBPS/style.css", b"body{}"),
        ]
    }

    fn temp_path(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("hoja-epub-{tag}-{}.epub", std::process::id()))
    }

    fn write_temp(tag: &str, bytes: &[u8]) -> PathBuf {
        let path = temp_path(tag);
        fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn reads_chapters_in_spine_order_with_sanitized_title() {
        let bytes = build_zip(
            &book_entries("\x1b[31m  My &amp; \u{202e}Book \x1b[0m"),
            ZipOpts::default(),
        );
        let path = write_temp("happy", &bytes);
        let book = read_epub(&path, &EpubLimits::default()).unwrap();
        let _ = fs::remove_file(&path);

        assert_eq!(book.title.as_deref(), Some("My & Book"));
        let hrefs: Vec<&str> = book.chapters.iter().map(|c| c.href.as_str()).collect();
        assert_eq!(
            hrefs,
            [
                "OEBPS/Text/ch2.xhtml",
                "OEBPS/Text/ch1.xhtml",
                "OEBPS/Text/ch3.xhtml"
            ]
        );
        assert_eq!(
            book.chapters[0].xhtml,
            b"<html><body>two</body></html>".to_vec()
        );
        assert_eq!(
            book.chapters[1].xhtml,
            b"<html><body>one</body></html>".to_vec()
        );
    }

    #[test]
    fn rejects_zip_bomb_entries() {
        let mut entries = book_entries("Bomb");
        let mut lying = RawEntry::deflated("OEBPS/Text/bomb.xhtml", &vec![0u8; 400_000]);
        lying.uncompressed = 16;
        lying.crc = 0;
        entries.push(lying);
        let bytes = build_zip(&entries, ZipOpts::default());

        let limits = EpubLimits {
            max_entry_uncompressed: 1024,
            ..EpubLimits::default()
        };
        let parsed = parse_central_directory(&bytes, &limits).unwrap();
        let bomb = parsed
            .iter()
            .find(|e| e.name == "OEBPS/Text/bomb.xhtml")
            .unwrap();
        let mut budget = 64 * 1024 * 1024;
        let err = read_entry(&bytes, bomb, &mut budget, &limits).unwrap_err();
        assert!(err.to_string().contains("zip bomb"), "{err}");

        let mut claimed = RawEntry::deflated("OEBPS/Text/claimed.xhtml", &vec![0u8; 400_000]);
        claimed.uncompressed = 400_000;
        let mut entries = book_entries("Bomb");
        entries.push(claimed);
        let bytes = build_zip(&entries, ZipOpts::default());
        let parsed = parse_central_directory(&bytes, &limits).unwrap();
        let entry = parsed
            .iter()
            .find(|e| e.name == "OEBPS/Text/claimed.xhtml")
            .unwrap();
        let mut budget = 64 * 1024 * 1024;
        let err = read_entry(&bytes, entry, &mut budget, &limits).unwrap_err();
        assert!(err.to_string().contains("uncompressed size limit"), "{err}");
    }

    #[test]
    fn rejects_overlapping_entry_ranges() {
        let secret = vec![b'A'; 200];
        let mut first = RawEntry::stored("a.txt", &secret);
        first.offset = None;
        let mut second = RawEntry::stored("b.txt", b"hi");
        second.offset = Some(30 + "a.txt".len() + 20);
        let bytes = build_zip(&[first, second], ZipOpts::default());
        let err = parse_central_directory(&bytes, &EpubLimits::default()).unwrap_err();
        assert!(err.to_string().contains("overlapping"), "{err}");
    }

    #[test]
    fn rejects_entry_data_past_central_directory() {
        let mut inflated = RawEntry::stored("a.txt", b"hi");
        inflated.compressed = 45;
        let bytes = build_zip(&[inflated], ZipOpts::default());
        let err = parse_central_directory(&bytes, &EpubLimits::default()).unwrap_err();
        assert!(err.to_string().contains("central directory"), "{err}");
    }

    #[test]
    fn rejects_zip64_markers() {
        let entries = book_entries("Z64");
        let count = build_zip(
            &entries,
            ZipOpts {
                directory_count: Some(u16::MAX),
                ..ZipOpts::default()
            },
        );
        let err = parse_central_directory(&count, &EpubLimits::default()).unwrap_err();
        assert!(err.to_string().contains("zip64"), "{err}");

        let locator = build_zip(
            &entries,
            ZipOpts {
                zip64_locator: true,
                ..ZipOpts::default()
            },
        );
        let err = parse_central_directory(&locator, &EpubLimits::default()).unwrap_err();
        assert!(err.to_string().contains("zip64"), "{err}");

        let sizes = build_zip(
            &entries,
            ZipOpts {
                zip64_sizes: true,
                ..ZipOpts::default()
            },
        );
        let err = parse_central_directory(&sizes, &EpubLimits::default()).unwrap_err();
        assert!(err.to_string().contains("zip64"), "{err}");
    }

    #[test]
    fn rejects_encrypted_unsupported_and_bad_crc() {
        let mut encrypted = RawEntry::stored("a.txt", b"secret");
        encrypted.flags = 0x0001;
        let bytes = build_zip(&[encrypted], ZipOpts::default());
        let err = parse_central_directory(&bytes, &EpubLimits::default()).unwrap_err();
        assert!(err.to_string().contains("encrypted"), "{err}");

        let mut bzip2 = RawEntry::stored("b.txt", b"data");
        bzip2.method = 12;
        let bytes = build_zip(&[bzip2], ZipOpts::default());
        let err = parse_central_directory(&bytes, &EpubLimits::default()).unwrap_err();
        assert!(err.to_string().contains("compression method"), "{err}");

        let mut bad_crc = RawEntry::stored("c.txt", b"data");
        bad_crc.crc = 0xdead_beef;
        let bytes = build_zip(&[bad_crc], ZipOpts::default());
        let parsed = parse_central_directory(&bytes, &EpubLimits::default()).unwrap();
        let mut budget = 1 << 20;
        let err = read_entry(&bytes, &parsed[0], &mut budget, &EpubLimits::default()).unwrap_err();
        assert!(err.to_string().contains("CRC"), "{err}");
    }

    #[test]
    fn rejects_too_many_entries_and_oversized_file() {
        let entries = book_entries("Limits");
        let bytes = build_zip(&entries, ZipOpts::default());
        let limits = EpubLimits {
            max_entries: 3,
            ..EpubLimits::default()
        };
        let err = parse_central_directory(&bytes, &limits).unwrap_err();
        assert!(err.to_string().contains("too many entries"), "{err}");

        let path = write_temp("oversized", &bytes);
        let limits = EpubLimits {
            max_file: 64,
            ..EpubLimits::default()
        };
        let err = read_epub(&path, &limits).unwrap_err();
        let _ = fs::remove_file(&path);
        assert!(err.to_string().contains("file limit"), "{err}");
    }

    #[test]
    fn normalize_zip_path_enforces_t7() {
        for bad in [
            "../x",
            "/etc/passwd",
            "C:foo",
            "a//b",
            "%2e%2e/x",
            "a\\b",
            "a\u{0}b",
            "a%00b",
            "OEBPS/../../etc/passwd",
            "",
        ] {
            assert!(
                normalize_zip_path("", bad).is_err(),
                "{bad:?} should be rejected"
            );
        }

        assert_eq!(
            normalize_zip_path("OEBPS", "../Text/ch1.xhtml").unwrap(),
            "Text/ch1.xhtml"
        );
        assert_eq!(
            normalize_zip_path("OEBPS", "./Text/../Text/ch2.xhtml#frag").unwrap(),
            "OEBPS/Text/ch2.xhtml"
        );
        assert_eq!(
            normalize_zip_path("", "OEBPS/Text/ch%201.xhtml").unwrap(),
            "OEBPS/Text/ch 1.xhtml"
        );
        assert!(normalize_zip_path("OEBPS", "../../etc/passwd").is_err());
    }

    #[test]
    fn rejects_entity_declarations() {
        let container = br#"<?xml version="1.0"?><!DOCTYPE c [<!ENTITY lol "lol">]><container/>"#;
        let err = parse_container(container).unwrap_err();
        assert!(err.to_string().contains("entity declarations"), "{err}");

        let opf = br#"<?xml version="1.0"?><!DOCTYPE p [<!entity LoL "x">]><package/>"#;
        let err = parse_opf(opf).unwrap_err();
        assert!(err.to_string().contains("entity declarations"), "{err}");
    }

    #[test]
    fn rejects_drm_epub() {
        let mut entries = book_entries("DRM");
        entries.push(RawEntry::stored(
            ENCRYPTION_PATH,
            br#"<?xml version="1.0"?>
<encryption xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <EncryptedData>
    <CipherData>
      <CipherReference URI="OEBPS/Text/ch1.xhtml"/>
    </CipherData>
  </EncryptedData>
</encryption>"#,
        ));
        let bytes = build_zip(&entries, ZipOpts::default());
        let path = write_temp("drm", &bytes);
        let err = read_epub(&path, &EpubLimits::default()).unwrap_err();
        let _ = fs::remove_file(&path);
        assert!(err.to_string().contains("DRM-protected EPUB"), "{err}");
    }

    #[test]
    fn rejects_local_header_inside_previous_payload() {
        let secret = vec![b'A'; 200];
        let mut first = RawEntry::stored("a.txt", &secret);
        first.offset = None;
        let mut nested = RawEntry::stored("b.txt", b"hi");
        nested.offset = Some(40);
        let bytes = build_zip(&[first, nested], ZipOpts::default());
        let err = parse_central_directory(&bytes, &EpubLimits::default()).unwrap_err();
        assert!(err.to_string().contains("overlapping"), "{err}");
    }

    #[test]
    fn rejects_duplicate_normalized_entry_names() {
        let bytes = build_zip(
            &[
                RawEntry::stored("a.txt", b"one"),
                RawEntry::stored("./a.txt", b"two"),
            ],
            ZipOpts::default(),
        );
        let err = parse_central_directory(&bytes, &EpubLimits::default()).unwrap_err();
        assert!(err.to_string().contains("duplicate"), "{err}");
    }

    #[test]
    fn rejects_namespace_qualified_cipher_reference() {
        let mut entries = book_entries("NS");
        entries.push(RawEntry::deflated(
            ENCRYPTION_PATH,
            br#"<?xml version="1.0"?>
<encryption xmlns:enc="http://www.w3.org/2001/04/xmlenc#">
  <enc:CipherReference URI="OEBPS/Text/ch1.xhtml"/>
</encryption>"#,
        ));
        let bytes = build_zip(&entries, ZipOpts::default());
        let path = write_temp("drm-ns", &bytes);
        let err = read_epub(&path, &EpubLimits::default()).unwrap_err();
        let _ = fs::remove_file(&path);
        assert!(err.to_string().contains("DRM-protected EPUB"), "{err}");
    }

    #[test]
    fn rejects_utf16_encryption_xml() {
        let mut utf16 = vec![0xFF, 0xFE];
        for unit in "<encryption/>".encode_utf16() {
            utf16.extend_from_slice(&unit.to_le_bytes());
        }
        let mut entries = book_entries("BOM");
        entries.push(RawEntry::stored(ENCRYPTION_PATH, &utf16));
        let bytes = build_zip(&entries, ZipOpts::default());
        let path = write_temp("drm-bom", &bytes);
        let err = read_epub(&path, &EpubLimits::default()).unwrap_err();
        let _ = fs::remove_file(&path);
        assert!(err.to_string().contains("encryption.xml encoding"), "{err}");
    }

    #[test]
    fn malformed_entity_noise_decodes_in_linear_time() {
        let noisy = "&".repeat(50_000);
        let start = std::time::Instant::now();
        let decoded = decode_xml_entities(&noisy);
        assert!(decoded.is_empty(), "bare ampersands must decode to nothing");
        assert!(
            start.elapsed() < std::time::Duration::from_millis(50),
            "entity decoding took {:?}",
            start.elapsed()
        );

        let mixed = "x&".repeat(25_000);
        let start = std::time::Instant::now();
        let decoded = decode_xml_entities(&mixed);
        assert_eq!(decoded.len(), 25_000);
        assert!(
            start.elapsed() < std::time::Duration::from_millis(50),
            "entity decoding took {:?}",
            start.elapsed()
        );
    }

    #[test]
    fn rejects_missing_container() {
        let bytes = build_zip(
            &[RawEntry::stored(
                "OEBPS/content.opf",
                PACKAGE_OPF.as_bytes(),
            )],
            ZipOpts::default(),
        );
        let path = write_temp("nocontent", &bytes);
        let err = read_epub(&path, &EpubLimits::default()).unwrap_err();
        let _ = fs::remove_file(&path);
        assert!(err.to_string().contains("container.xml"), "{err}");
    }

    #[test]
    fn cap_chapters_and_parse_opf_details() {
        let entries = book_entries("Cap");
        let bytes = build_zip(&entries, ZipOpts::default());
        let limits = EpubLimits {
            max_chapters: 2,
            ..EpubLimits::default()
        };
        let path = write_temp("cap", &bytes);
        let book = read_epub(&path, &limits).unwrap();
        let _ = fs::remove_file(&path);
        assert_eq!(book.chapters.len(), 2);

        let (title, hrefs) = parse_opf(
            br#"<package><metadata><dc:title>A&#32;&amp;&#x20;B</dc:title></metadata>
<manifest>
 <item id="a" href="a.xhtml" media-type="application/xhtml+xml"/>
 <item id="b" href="b.xhtml" media-type="text/html"/>
 <item id="img" href="i.png" media-type="image/png"/>
</manifest>
<spine><itemref idref="b"/><itemref idref="missing"/><itemref idref="a"/></spine></package>"#,
        )
        .unwrap();
        assert_eq!(title.as_deref(), Some("A & B"));
        assert_eq!(hrefs, ["b.xhtml", "a.xhtml"]);
    }

    #[test]
    fn allows_font_obfuscated_epub_when_chapters_unencrypted() {
        let mut entries = book_entries("Font Book");
        entries.push(RawEntry::deflated(
            ENCRYPTION_PATH,
            br#"<?xml version="1.0"?>
<encryption xmlns="urn:oasis:names:tc:opendocument:xmlns:container" xmlns:enc="http://www.w3.org/2001/04/xmlenc#">
  <enc:EncryptedData>
    <enc:CipherData>
      <enc:CipherReference URI="OEBPS/Fonts/custom.otf"/>
    </enc:CipherData>
  </enc:EncryptedData>
</encryption>"#,
        ));
        let bytes = build_zip(&entries, ZipOpts::default());
        let path = write_temp("font-obfusc", &bytes);
        let book = read_epub(&path, &EpubLimits::default()).expect("font obfuscation allowed");
        let _ = fs::remove_file(&path);
        assert_eq!(book.title.as_deref(), Some("Font Book"));
        assert_eq!(book.chapters.len(), 3);
    }

    #[test]
    fn unmatched_title_openers_scan_in_linear_time() {
        let evil = format!("<metadata>{}</metadata>", "<title>".repeat(15_000));
        let start = std::time::Instant::now();
        assert_eq!(element_text(&evil, &["dc:title", "title"]), None);
        assert!(
            start.elapsed() < std::time::Duration::from_millis(100),
            "element_text took {:?}",
            start.elapsed()
        );
    }
}
