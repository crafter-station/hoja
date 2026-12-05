use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};

use crate::cancel::CancelToken;
use crate::compile::{self, UntrustedDoc};
use crate::epub::{self, EpubLimits};
use crate::html_md::{self, HtmlDoc, HtmlLimits};
use crate::paths;
use crate::source;
use crate::term_text;

pub const DEFUDDLE_TIMEOUT: Duration = Duration::from_secs(30);

const MAX_DEFUDDLE_STDOUT: usize = 8 * 1024 * 1024;
const MAX_DEFUDDLE_STDERR: usize = 64 * 1024;
const MAX_META_BYTES: u64 = 64 * 1024;
const MIN_EPUB_TEXT_CHARS: usize = 20;
const CHAPTER_JOINER: &str = "\n\n---\n\n";
const NO_TEXT_ERROR: &str = "no readable article text (JS-only page or login wall?)";
const MAX_IMAGE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_TOTAL_IMAGE_BYTES: u64 = 24 * 1024 * 1024;
const IMAGE_TIMEOUT: Duration = Duration::from_secs(5);
const IMAGE_BUDGET: Duration = Duration::from_secs(15);
const IMAGE_WORKERS: usize = 6;

/// 1x1 black PNG used by tests that need a real raster image.
#[cfg(test)]
pub(crate) const TINY_PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x60, 0x60, 0x60, 0x00,
    0x00, 0x00, 0x04, 0x00, 0x01, 0xf6, 0x17, 0x38, 0x55, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e,
    0x44, 0xae, 0x42, 0x60, 0x82,
];

/// Detects PNG, JPEG, GIF, and WebP by magic bytes.
///
/// Anything else (HTML error pages, SVG, XML, ICO, unknown) returns `None`, so
/// untrusted bytes can never reach the image decoder as something else.
pub fn detect_raster_ext(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("jpg");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("gif");
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("webp");
    }
    None
}

pub struct ArticleOutcome {
    pub pdf_path: PathBuf,
    pub title: String,
}

fn be_u16(bytes: &[u8]) -> u16 {
    u16::from_be_bytes([bytes[0], bytes[1]])
}

fn le_u16(bytes: &[u8]) -> u16 {
    u16::from_le_bytes([bytes[0], bytes[1]])
}

fn le_u24(bytes: &[u8]) -> u32 {
    u32::from(bytes[0]) | u32::from(bytes[1]) << 8 | u32::from(bytes[2]) << 16
}

fn webp_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let chunk = bytes.get(12..16)?;
    if chunk == b"VP8X" {
        let width = le_u24(bytes.get(24..27)?) + 1;
        let height = le_u24(bytes.get(27..30)?) + 1;
        return Some((width, height));
    }
    if chunk == b"VP8L" {
        if *bytes.get(20)? != 0x2F {
            return None;
        }
        let packed = u32::from_le_bytes([
            *bytes.get(21)?,
            *bytes.get(22)?,
            *bytes.get(23)?,
            *bytes.get(24)?,
        ]);
        return Some(((packed & 0x3FFF) + 1, ((packed >> 14) & 0x3FFF) + 1));
    }
    if chunk == b"VP8 " {
        if bytes.get(23..26)? != b"\x9d\x01\x2a" {
            return None;
        }
        let width = u32::from(le_u16(bytes.get(26..28)?) & 0x3FFF);
        let height = u32::from(le_u16(bytes.get(28..30)?) & 0x3FFF);
        return Some((width, height));
    }
    None
}

fn jpeg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut i = 2usize;
    while i + 3 < bytes.len() {
        if bytes[i] != 0xFF {
            return None;
        }
        let marker = bytes[i + 1];
        if marker == 0xFF {
            i += 1;
            continue;
        }
        if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            i += 2;
            continue;
        }
        if marker == 0xD9 || marker == 0xDA {
            return None;
        }
        let length = usize::from(be_u16(bytes.get(i + 2..i + 4)?));
        if length < 2 {
            return None;
        }
        if (0xC0..=0xC2).contains(&marker) {
            let height = u32::from(be_u16(bytes.get(i + 5..i + 7)?));
            let width = u32::from(be_u16(bytes.get(i + 7..i + 9)?));
            return Some((width, height));
        }
        i += 2 + length;
    }
    None
}

/// Natural pixel size of a raster image, read straight from its header.
///
/// Bounds-checked on every field so truncated or hostile bytes on the image
/// path can only produce `None`, never a panic.
pub fn raster_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let dimensions = match detect_raster_ext(bytes)? {
        "png" => (
            u32::from_be_bytes([
                *bytes.get(16)?,
                *bytes.get(17)?,
                *bytes.get(18)?,
                *bytes.get(19)?,
            ]),
            u32::from_be_bytes([
                *bytes.get(20)?,
                *bytes.get(21)?,
                *bytes.get(22)?,
                *bytes.get(23)?,
            ]),
        ),
        "gif" => (
            u32::from(le_u16(bytes.get(6..8)?)),
            u32::from(le_u16(bytes.get(8..10)?)),
        ),
        "webp" => webp_dimensions(bytes)?,
        "jpg" => jpeg_dimensions(bytes)?,
        _ => return None,
    };
    if dimensions.0 == 0 || dimensions.1 == 0 {
        return None;
    }
    Some(dimensions)
}

/// Width of the text column inside the 460pt page minus its 28pt side margins.
const TEXT_WIDTH_PT: f32 = 404.0;
/// A single slice of a web article is 640pt tall; keep figures well under that
/// so a tall, narrow diagram can never take a whole screen on its own.
const MAX_IMAGE_HEIGHT_PT: f32 = 250.0;

/// Width in points for one figure, honouring the size the article asked for and
/// capping the rendered height so tall diagrams stay readable.
fn image_width_points(natural: (u32, u32), hint: Option<html_md::ImageWidthHint>) -> f32 {
    let (natural_w, natural_h) = natural;
    let mut width_pt = match hint {
        Some(html_md::ImageWidthHint::Percent(percent)) => {
            let fraction = (percent / 100.0).clamp(0.08, 1.0);
            if percent < 30.0 {
                // Colah-style `width:11.8%` is relative to a ~1000px desktop
                // column, so it has to grow a little to stay legible here.
                (fraction * 1.45).min(0.45) * TEXT_WIDTH_PT
            } else {
                fraction * TEXT_WIDTH_PT
            }
        }
        Some(html_md::ImageWidthHint::Px(px)) => (px * 0.55).clamp(24.0, TEXT_WIDTH_PT),
        None => (natural_w as f32 * 0.50).clamp(24.0, TEXT_WIDTH_PT),
    };
    if natural_w > 0 && natural_h > 0 {
        let rendered_h = width_pt * (natural_h as f32 / natural_w as f32);
        if rendered_h > MAX_IMAGE_HEIGHT_PT {
            width_pt *= MAX_IMAGE_HEIGHT_PT / rendered_h;
        }
    }
    (width_pt * 10.0).round() / 10.0
}

type ImageSizes = HashMap<String, f64>;

fn record_image_size(
    sizes: &mut ImageSizes,
    path: &str,
    bytes: &[u8],
    hint: Option<html_md::ImageWidthHint>,
) {
    if let Some(natural) = raster_dimensions(bytes) {
        let width = f64::from(image_width_points(natural, hint));
        // Round to a tenth of a point so `meta.json` stays readable.
        sizes.insert(path.to_string(), (width * 10.0).round() / 10.0);
    }
}

/// Writes `img/meta.json`, the width table the Typst wrapper reads so every
/// figure keeps the size the article intended.
fn write_image_meta(build_dir: &Path, sizes: &ImageSizes) -> Option<()> {
    let img_dir = write_image_dir(build_dir)?;
    let mut entries = serde_json::Map::new();
    for (path, width) in sizes {
        entries.insert(path.clone(), serde_json::json!({ "w": width }));
    }
    let body = serde_json::Value::Object(entries).to_string();
    paths::write_private_file(&img_dir.join("meta.json"), body.as_bytes(), true).ok()?;
    Some(())
}

struct BuildDir(PathBuf);

impl Drop for BuildDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn try_create_private_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(dir)
    }
    #[cfg(not(unix))]
    {
        fs::create_dir(dir)
    }
}

fn safe_stem(stem: &str) -> String {
    let cleaned: String = stem
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(40)
        .collect();
    if cleaned.is_empty() {
        "article".to_string()
    } else {
        cleaned
    }
}

fn private_build_dir(base: &Path, stem: &str) -> Result<BuildDir> {
    fs::create_dir_all(base).with_context(|| format!("failed to create {}", base.display()))?;
    let pid = std::process::id();
    let stem = safe_stem(stem);
    for attempt in 0..16u32 {
        let dir = base.join(format!("build-{stem}-{pid}-{attempt}"));
        match try_create_private_dir(&dir) {
            Ok(()) => return Ok(BuildDir(dir)),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(err).with_context(|| format!("failed to create {}", dir.display()));
            }
        }
    }
    bail!(
        "could not create a private build dir beside {}",
        base.display()
    )
}

fn is_executable(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn executable_in_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        let candidate = dir.join(name);
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn defuddle_enabled(value: Option<&str>) -> bool {
    !matches!(value, Some("0"))
}

pub(crate) fn run_defuddle_bin(
    bin: &Path,
    html_file: &Path,
    work_dir: &Path,
    timeout: Duration,
    cancel: Option<&CancelToken>,
) -> Option<String> {
    let mut cmd = Command::new(bin);
    cmd.arg("parse")
        .arg(html_file)
        .arg("--md")
        .current_dir(work_dir);
    let output = compile::run_with_timeout(
        cmd,
        timeout,
        MAX_DEFUDDLE_STDOUT,
        MAX_DEFUDDLE_STDERR,
        cancel,
    )
    .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if text.is_empty() { None } else { Some(text) }
}

fn defuddle_markdown(
    html: &[u8],
    build_dir: &Path,
    cancel: Option<&CancelToken>,
) -> Option<String> {
    let env = std::env::var("HOJA_DEFUDDLE").ok();
    if !defuddle_enabled(env.as_deref()) {
        return None;
    }
    let bin = executable_in_path("defuddle").or_else(|| compile::find_tool("defuddle"))?;
    let html_file = build_dir.join("article.html");
    paths::write_private_file(&html_file, html, true).ok()?;
    let stdout = run_defuddle_bin(&bin, &html_file, build_dir, DEFUDDLE_TIMEOUT, cancel)?;
    let limits = HtmlLimits::default();
    let markdown = html_md::sanitize_markdown_for_typst(&stdout, &limits);
    let probe = HtmlDoc {
        title: None,
        markdown: String::new(),
        text_chars: markdown.chars().filter(|c| !c.is_whitespace()).count(),
        words: markdown.split_whitespace().count(),
    };
    if !html_md::is_readable(&probe) {
        return None;
    }
    Some(markdown)
}

fn article_title(url: &str, html: &[u8]) -> String {
    if let Some(raw) = html_md::extract_title(html) {
        let clean = term_text::sanitize(&raw, 120);
        if !clean.is_empty() {
            return clean;
        }
    }
    let fallback = crate::source::url_display_title(url);
    if fallback.is_empty() {
        "article".to_string()
    } else {
        fallback
    }
}

fn meta_path(cache_pdf: &Path) -> PathBuf {
    cache_pdf.with_extension("meta.json")
}

fn write_sidecar(cache_pdf: &Path, title: &str, seamless: bool) -> Result<()> {
    let body = serde_json::json!({ "title": title, "seamless": seamless }).to_string();
    paths::write_private_file(&meta_path(cache_pdf), body.as_bytes(), true)?;
    Ok(())
}

pub fn cached_article_title(cache_pdf: &Path) -> Option<String> {
    let meta = meta_path(cache_pdf);
    let info = fs::symlink_metadata(&meta).ok()?;
    if !info.is_file() || info.len() > MAX_META_BYTES {
        return None;
    }
    let bytes = fs::read(&meta).ok()?;
    if bytes.len() as u64 > MAX_META_BYTES {
        return None;
    }
    let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let raw = value.get("title")?.as_str()?;
    let clean = term_text::sanitize(raw, 120);
    if clean.is_empty() { None } else { Some(clean) }
}

pub fn is_seamless_pdf(cache_pdf: &Path) -> bool {
    let meta = meta_path(cache_pdf);
    let Ok(info) = fs::symlink_metadata(&meta) else {
        return false;
    };
    if !info.is_file() || info.len() > MAX_META_BYTES {
        return false;
    }
    let Ok(bytes) = fs::read(&meta) else {
        return false;
    };
    serde_json::from_slice::<serde_json::Value>(&bytes)
        .ok()
        .and_then(|v| v.get("seamless")?.as_bool())
        .unwrap_or(false)
}

fn write_image_dir(build_dir: &Path) -> Option<PathBuf> {
    let dir = build_dir.join("img");
    if dir.is_dir() {
        return Some(dir);
    }
    try_create_private_dir(&dir).ok().map(|()| dir)
}

fn reserve_image_bytes(total: &AtomicU64, len: u64) -> bool {
    let mut current = total.load(Ordering::Relaxed);
    loop {
        let next = current.saturating_add(len);
        if next > MAX_TOTAL_IMAGE_BYTES {
            return false;
        }
        match total.compare_exchange_weak(current, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return true,
            Err(actual) => current = actual,
        }
    }
}

/// Downloads article images in parallel, verifies their magic bytes, and
/// writes the raster ones into `build_dir/img/`.
///
/// Returns a map from `ExtractedImage` index to the `img/iNNNN.ext` path used
/// in the Markdown. Every failure (timeout, HTTP error, non-raster payload,
/// budget exhausted) simply leaves that image as a text placeholder.
fn embed_article_images(
    images: &[html_md::ExtractedImage],
    build_dir: &Path,
    cancel: Option<&CancelToken>,
) -> (HashMap<usize, String>, ImageSizes) {
    if images.is_empty() {
        return (HashMap::new(), HashMap::new());
    }
    let mut jobs: Vec<(String, Vec<usize>)> = Vec::new();
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for (index, image) in images.iter().enumerate() {
        let src = image.src.trim();
        if !(src.starts_with("http://") || src.starts_with("https://")) {
            continue;
        }
        match seen.get(src) {
            Some(&job) => jobs[job].1.push(index),
            None => {
                seen.insert(src, jobs.len());
                jobs.push((src.to_string(), vec![index]));
            }
        }
    }
    if jobs.is_empty() {
        return (HashMap::new(), HashMap::new());
    }
    let Some(img_dir) = write_image_dir(build_dir) else {
        return (HashMap::new(), HashMap::new());
    };

    let deadline = Instant::now() + IMAGE_BUDGET;
    let next_job = AtomicUsize::new(0);
    let total_bytes = AtomicU64::new(0);
    let slots = AtomicUsize::new(0);
    let results: Mutex<HashMap<usize, String>> = Mutex::new(HashMap::new());
    let sizes: Mutex<ImageSizes> = Mutex::new(HashMap::new());
    let workers = IMAGE_WORKERS.min(jobs.len());

    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    if cancel.is_some_and(CancelToken::is_cancelled) || Instant::now() >= deadline {
                        break;
                    }
                    let job = next_job.fetch_add(1, Ordering::Relaxed);
                    let Some((src, indices)) = jobs.get(job) else {
                        break;
                    };
                    let used = total_bytes.load(Ordering::Relaxed);
                    if used >= MAX_TOTAL_IMAGE_BYTES {
                        break;
                    }
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        break;
                    }
                    let cap = MAX_IMAGE_BYTES.min(MAX_TOTAL_IMAGE_BYTES - used);
                    let Ok(bytes) =
                        source::fetch_remote_bytes(src, cap, IMAGE_TIMEOUT.min(remaining), cancel)
                    else {
                        continue;
                    };
                    let Some(ext) = detect_raster_ext(&bytes) else {
                        continue;
                    };
                    if !reserve_image_bytes(&total_bytes, bytes.len() as u64) {
                        continue;
                    }
                    let slot = slots.fetch_add(1, Ordering::Relaxed) + 1;
                    if slot > html_md::MAX_IMAGES {
                        break;
                    }
                    let name = format!("i{slot:04}.{ext}");
                    if paths::write_private_file(&img_dir.join(&name), &bytes, true).is_err() {
                        continue;
                    }
                    let relative = format!("img/{name}");
                    let hint = jobs
                        .get(job)
                        .and_then(|(_, indices)| indices.first())
                        .and_then(|&index| images.get(index))
                        .and_then(|image| image.width_hint);
                    let mut guard = results.lock().unwrap_or_else(|poison| poison.into_inner());
                    for &index in indices {
                        guard.insert(index, relative.clone());
                    }
                    drop(guard);
                    let mut size_guard = sizes.lock().unwrap_or_else(|poison| poison.into_inner());
                    record_image_size(&mut size_guard, &relative, &bytes, hint);
                    drop(size_guard);
                    if total_bytes.load(Ordering::Relaxed) >= MAX_TOTAL_IMAGE_BYTES {
                        break;
                    }
                }
            });
        }
    });
    (
        results
            .into_inner()
            .unwrap_or_else(|poison| poison.into_inner()),
        sizes
            .into_inner()
            .unwrap_or_else(|poison| poison.into_inner()),
    )
}

/// Pulls verified raster images out of the EPUB archive and writes them into
/// `build_dir/img/`, reusing the archive's decompression budget and zip-slip
/// guard.
fn embed_epub_images(
    images: &[html_md::ExtractedImage],
    epub_path: &Path,
    build_dir: &Path,
    cancel: Option<&CancelToken>,
) -> (HashMap<usize, String>, ImageSizes) {
    let mut resolved = HashMap::new();
    let mut sizes: ImageSizes = HashMap::new();
    if images.is_empty() || cancel.is_some_and(CancelToken::is_cancelled) {
        return (resolved, sizes);
    }
    let mut wanted: Vec<String> = Vec::new();
    let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, image) in images.iter().enumerate() {
        let src = image.src.trim();
        if src.is_empty() {
            continue;
        }
        if !groups.contains_key(src) {
            wanted.push(src.to_string());
        }
        groups.entry(src.to_string()).or_default().push(index);
    }
    if wanted.is_empty() {
        return (resolved, sizes);
    }
    let Ok(assets) = epub::read_epub_assets(
        epub_path,
        &EpubLimits::default(),
        &wanted,
        MAX_IMAGE_BYTES,
        MAX_TOTAL_IMAGE_BYTES,
    ) else {
        return (resolved, sizes);
    };
    let Some(img_dir) = write_image_dir(build_dir) else {
        return (resolved, sizes);
    };
    let mut slot = 0usize;
    let mut total = 0u64;
    for (path, bytes) in assets {
        let Some(ext) = detect_raster_ext(&bytes) else {
            continue;
        };
        let next = total.saturating_add(bytes.len() as u64);
        if next > MAX_TOTAL_IMAGE_BYTES {
            break;
        }
        slot += 1;
        if slot > html_md::MAX_IMAGES {
            break;
        }
        let name = format!("i{slot:04}.{ext}");
        if paths::write_private_file(&img_dir.join(&name), &bytes, true).is_err() {
            continue;
        }
        total = next;
        let relative = format!("img/{name}");
        let hint = groups
            .get(&path)
            .and_then(|indices| indices.first())
            .and_then(|&index| images.get(index))
            .and_then(|image| image.width_hint);
        record_image_size(&mut sizes, &relative, &bytes, hint);
        if let Some(indices) = groups.get(&path) {
            for &index in indices {
                resolved.insert(index, relative.clone());
            }
        }
    }
    (resolved, sizes)
}

/// Compiles the article PDF, retrying once without embedded images so a single
/// corrupt raster cannot sink the whole document.
fn compile_article(
    markdown: &str,
    fallback_markdown: &str,
    title: &str,
    seamless: bool,
    build_dir: &Path,
    cache_pdf: &Path,
    cancel: Option<&CancelToken>,
) -> Result<()> {
    let doc = UntrustedDoc {
        markdown,
        title,
        seamless,
    };
    let err = match compile::compile_untrusted_markdown(&doc, build_dir, cache_pdf, cancel) {
        Ok(()) => return Ok(()),
        Err(err) => err,
    };
    if fallback_markdown == markdown {
        return Err(err);
    }
    let fallback = UntrustedDoc {
        markdown: fallback_markdown,
        title,
        seamless,
    };
    compile::compile_untrusted_markdown(&fallback, build_dir, cache_pdf, cancel).map_err(|_| err)
}

fn escape_heading(title: &str) -> String {
    let mut escaped = String::with_capacity(title.len() + 8);
    for ch in title.chars() {
        if matches!(
            ch,
            '\\' | '<'
                | '>'
                | '#'
                | '@'
                | '$'
                | '`'
                | '*'
                | '_'
                | '['
                | ']'
                | '|'
                | '~'
                | '!'
                | '{'
        ) {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped
}

fn escape_html_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

fn mentions_date(markdown: &str, date: &str) -> bool {
    let head: String = markdown.chars().take(300).collect();
    head.to_lowercase().contains(&date.to_lowercase())
}

/// Adds the article title when the extractor did not already produce one and a
/// small date line under it, unless the body already prints that date itself.
fn prepend_article_heading(markdown: &str, title: &str, date: Option<&str>) -> String {
    let trimmed = markdown.trim_start();
    let date_line = date
        .map(str::trim)
        .filter(|date| !date.is_empty())
        .filter(|date| !mentions_date(trimmed, date))
        .map(|date| format!("<small>{}</small>", escape_html_text(date)));
    if trimmed.starts_with("# ") {
        let Some(date_line) = date_line else {
            return markdown.to_string();
        };
        let (heading, rest) = trimmed.split_once('\n').unwrap_or((trimmed, ""));
        return format!(
            "{heading}\n\n{date_line}\n\n{}",
            rest.trim_start_matches('\n')
        );
    }
    let clean = title.trim();
    let heading = if clean.is_empty() || clean.eq_ignore_ascii_case("article") {
        String::new()
    } else {
        format!("# {}\n\n", escape_heading(clean))
    };
    match (heading.is_empty(), date_line) {
        (false, Some(date_line)) => format!("{heading}{date_line}\n\n{markdown}"),
        (false, None) => format!("{heading}{markdown}"),
        (true, Some(date_line)) => format!("{date_line}\n\n{markdown}"),
        (true, None) => markdown.to_string(),
    }
}

pub fn article_from_html(
    url: &str,
    html: &[u8],
    content_type: Option<&str>,
    cache_pdf: &Path,
    cancel: Option<&CancelToken>,
) -> Result<ArticleOutcome> {
    if let Some(token) = cancel {
        token.check()?;
    }
    let title = article_title(url, html);
    let parent = cache_pdf
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let stem = cache_pdf
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("article");
    let build = private_build_dir(&parent, stem)?;

    let (markdown, fallback_markdown) = match defuddle_markdown(html, &build.0, cancel) {
        Some(markdown) => (markdown.clone(), markdown),
        None => {
            let (doc, images) = html_md::html_to_markdown_with_images(
                html,
                content_type,
                Some(url),
                &HtmlLimits::default(),
            )?;
            if !html_md::is_readable(&doc) {
                bail!("{NO_TEXT_ERROR}");
            }
            let (resolved, sizes) = embed_article_images(&images, &build.0, cancel);
            write_image_meta(&build.0, &sizes);
            let plain = html_md::resolve_image_tokens(&doc.markdown, &images, &HashMap::new());
            let with_images = html_md::resolve_image_tokens(&doc.markdown, &images, &resolved);
            (with_images, plain)
        }
    };
    if markdown.trim().is_empty() {
        bail!("{NO_TEXT_ERROR}");
    }
    let date = html_md::extract_published_date(html);
    let date = date.as_deref();
    let markdown = prepend_article_heading(&markdown, &title, date);
    let fallback_markdown = prepend_article_heading(&fallback_markdown, &title, date);

    compile_article(
        &markdown,
        &fallback_markdown,
        &title,
        true,
        &build.0,
        cache_pdf,
        cancel,
    )?;
    write_sidecar(cache_pdf, &title, true)?;
    Ok(ArticleOutcome {
        pdf_path: cache_pdf.to_path_buf(),
        title,
    })
}

fn epub_cache_dir() -> Result<PathBuf> {
    let base = dirs::cache_dir().context("could not determine cache directory")?;
    Ok(base.join("hoja").join("epub"))
}

fn epub_cache_key(canonical: &Path, mtime_ns: u128, len: u64) -> String {
    let mut hasher = Sha256::new();
    hasher.update(canonical.to_string_lossy().as_bytes());
    hasher.update(b"\0");
    hasher.update(mtime_ns.to_string().as_bytes());
    hasher.update(b"\0");
    hasher.update(len.to_string().as_bytes());
    let hex = format!("{:x}", hasher.finalize());
    hex[..16].to_string()
}

fn truncate_to_bytes(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn epub_markdown(
    book: &epub::EpubBook,
    epub_path: &Path,
    build_dir: &Path,
    cancel: Option<&CancelToken>,
) -> Result<(String, String)> {
    let limits = HtmlLimits::default();
    let mut combined = String::new();
    let mut images: Vec<html_md::ExtractedImage> = Vec::new();
    for chapter in &book.chapters {
        if let Some(token) = cancel {
            token.check()?;
        }
        let before = images.len();
        let doc = html_md::html_to_markdown_with_sink(
            &chapter.xhtml,
            Some("application/xhtml+xml"),
            None,
            &limits,
            &mut images,
        )?;
        for image in images[before..].iter_mut() {
            if let Some(asset) = epub::resolve_asset_path(&chapter.href, &image.src) {
                image.src = asset;
            }
        }
        let markdown = doc.markdown.trim();
        if markdown.is_empty() {
            continue;
        }
        let joiner = if combined.is_empty() {
            0
        } else {
            CHAPTER_JOINER.len()
        };
        let remaining = limits.max_output.saturating_sub(combined.len() + joiner);
        if remaining == 0 {
            break;
        }
        if !combined.is_empty() {
            combined.push_str(CHAPTER_JOINER);
        }
        if markdown.len() <= remaining {
            combined.push_str(markdown);
        } else {
            combined.push_str(truncate_to_bytes(markdown, remaining));
            break;
        }
    }
    if combined.chars().filter(|c| !c.is_whitespace()).count() < MIN_EPUB_TEXT_CHARS {
        bail!("EPUB contains no readable text");
    }
    let (resolved, sizes) = embed_epub_images(&images, epub_path, build_dir, cancel);
    write_image_meta(build_dir, &sizes);
    let plain = html_md::resolve_image_tokens(&combined, &images, &HashMap::new());
    let with_images = html_md::resolve_image_tokens(&combined, &images, &resolved);
    Ok((with_images, plain))
}

pub fn epub_to_pdf(path: &Path, cancel: Option<&CancelToken>) -> Result<ArticleOutcome> {
    if let Some(token) = cancel {
        token.check()?;
    }
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let info = fs::metadata(&canonical)
        .with_context(|| format!("failed to stat {}", canonical.display()))?;
    let mtime_ns = info
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    let key = epub_cache_key(&canonical, mtime_ns, info.len());
    let dir = epub_cache_dir()?;
    fs::create_dir_all(&dir).with_context(|| format!("failed to create {}", dir.display()))?;
    let cache_pdf = dir.join(format!("{key}.pdf"));

    let fallback_title = {
        let stem = canonical
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("epub");
        let clean = term_text::sanitize(stem, 120);
        if clean.is_empty() {
            "EPUB".to_string()
        } else {
            clean
        }
    };

    if cache_pdf.is_file() {
        let title = cached_article_title(&cache_pdf).unwrap_or(fallback_title);
        return Ok(ArticleOutcome {
            pdf_path: cache_pdf,
            title,
        });
    }

    let book = epub::read_epub(&canonical, &EpubLimits::default())?;
    if let Some(token) = cancel {
        token.check()?;
    }
    let title = book
        .title
        .as_deref()
        .map(|title| term_text::sanitize(title, 120))
        .filter(|title| !title.is_empty())
        .unwrap_or(fallback_title);

    let build = private_build_dir(&dir, &format!("epub-{key}"))?;
    let (markdown, fallback_markdown) = epub_markdown(&book, &canonical, &build.0, cancel)?;
    compile_article(
        &markdown,
        &fallback_markdown,
        &title,
        false,
        &build.0,
        &cache_pdf,
        cancel,
    )?;
    write_sidecar(&cache_pdf, &title, false)?;
    Ok(ArticleOutcome {
        pdf_path: cache_pdf,
        title,
    })
}

#[cfg(test)]
pub(crate) fn synthetic_epub_bytes(title: &str, chapters: &[&str]) -> Vec<u8> {
    synthetic_epub_bytes_with_entries(title, chapters, &[])
}

#[cfg(test)]
pub(crate) fn synthetic_epub_bytes_with_entries(
    title: &str,
    chapters: &[&str],
    extras: &[(&str, &[u8])],
) -> Vec<u8> {
    const LOCAL_SIG: u32 = 0x0403_4b50;
    const CENTRAL_SIG: u32 = 0x0201_4b50;
    const EOCD_SIG: u32 = 0x0605_4b50;

    struct RawEntry {
        name: String,
        data: Vec<u8>,
    }

    fn crc32(data: &[u8]) -> u32 {
        let mut crc = flate2::Crc::new();
        crc.update(data);
        crc.sum()
    }

    let container = r#"<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles>
    <rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>
  </rootfiles>
</container>"#;
    let mut manifest = String::new();
    let mut spine = String::new();
    for index in 0..chapters.len() {
        manifest.push_str(&format!(
            "<item id=\"c{index}\" href=\"ch{index}.xhtml\" media-type=\"application/xhtml+xml\"/>"
        ));
        spine.push_str(&format!("<itemref idref=\"c{index}\"/>"));
    }
    for (index, (name, _)) in extras.iter().enumerate() {
        let media = if name.to_ascii_lowercase().ends_with(".png") {
            "image/png"
        } else {
            "application/octet-stream"
        };
        manifest.push_str(&format!(
            "<item id=\"x{index}\" href=\"{name}\" media-type=\"{media}\"/>"
        ));
    }
    let opf = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:title>{title}</dc:title>
  </metadata>
  <manifest>{manifest}</manifest>
  <spine>{spine}</spine>
</package>"#
    );

    let mut entries = vec![
        RawEntry {
            name: "mimetype".to_string(),
            data: b"application/epub+zip".to_vec(),
        },
        RawEntry {
            name: "META-INF/container.xml".to_string(),
            data: container.as_bytes().to_vec(),
        },
        RawEntry {
            name: "OEBPS/content.opf".to_string(),
            data: opf.into_bytes(),
        },
    ];
    for (index, chapter) in chapters.iter().enumerate() {
        entries.push(RawEntry {
            name: format!("OEBPS/ch{index}.xhtml"),
            data: chapter.as_bytes().to_vec(),
        });
    }
    for (name, data) in extras {
        entries.push(RawEntry {
            name: format!("OEBPS/{name}"),
            data: data.to_vec(),
        });
    }

    let mut out: Vec<u8> = Vec::new();
    let mut placed: Vec<(usize, &RawEntry)> = Vec::new();
    for entry in &entries {
        let offset = out.len();
        let name = entry.name.as_bytes();
        out.extend_from_slice(&LOCAL_SIG.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc32(&entry.data).to_le_bytes());
        out.extend_from_slice(&(entry.data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(entry.data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name);
        out.extend_from_slice(&entry.data);
        placed.push((offset, entry));
    }

    let cd_offset = out.len();
    for (offset, entry) in &placed {
        let name = entry.name.as_bytes();
        out.extend_from_slice(&CENTRAL_SIG.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc32(&entry.data).to_le_bytes());
        out.extend_from_slice(&(entry.data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(entry.data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(*offset as u32).to_le_bytes());
        out.extend_from_slice(name);
    }
    let cd_size = out.len() - cd_offset;

    out.extend_from_slice(&EOCD_SIG.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(placed.len() as u16).to_le_bytes());
    out.extend_from_slice(&(placed.len() as u16).to_le_bytes());
    out.extend_from_slice(&(cd_size as u32).to_le_bytes());
    out.extend_from_slice(&(cd_offset as u32).to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::process::Stdio;
    use std::thread;
    use std::time::Instant;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hoja-article-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn typst_available() -> bool {
        Command::new("typst")
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok()
    }

    #[cfg(unix)]
    fn write_script(dir: &Path, name: &str, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(name);
        fs::write(&path, body).expect("write script");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod script");
        path
    }

    fn serve_responses(
        responses: Vec<(&'static str, Vec<u8>)>,
    ) -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let handle = thread::spawn(move || {
            for (content_type, body) in responses {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf);
                let head = format!(
                    "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\nContent-Type: {content_type}\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
                let _ = stream.flush();
            }
        });
        (format!("http://{addr}"), handle)
    }

    fn pdf_images(pdf: &[u8]) -> usize {
        let compact = pdf
            .windows(14)
            .filter(|chunk| *chunk == b"/Subtype/Image")
            .count();
        let spaced = pdf
            .windows(15)
            .filter(|chunk| *chunk == b"/Subtype /Image")
            .count();
        compact + spaced
    }

    fn defuddle_available() -> bool {
        executable_in_path("defuddle").is_some()
    }

    #[test]
    fn detect_raster_ext_accepts_only_raster_magic_bytes() {
        assert_eq!(detect_raster_ext(TINY_PNG), Some("png"));
        assert_eq!(detect_raster_ext(b"\xFF\xD8\xFF\xE0rest"), Some("jpg"));
        assert_eq!(detect_raster_ext(b"GIF89a...."), Some("gif"));
        assert_eq!(detect_raster_ext(b"GIF87a...."), Some("gif"));
        assert_eq!(detect_raster_ext(b"RIFF\0\0\0\0WEBPxx"), Some("webp"));
        for bad in [
            b"<!doctype html><html>not found</html>".as_slice(),
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"><rect/></svg>",
            b"<?xml version=\"1.0\"?><svg/>",
            b"RIFF\0\0\0\0WAVEfmt ",
            b"\x00\x00\x01\x00",
            b"",
        ] {
            assert_eq!(
                detect_raster_ext(bad),
                None,
                "{:?}",
                String::from_utf8_lossy(bad)
            );
        }
    }

    #[test]
    fn defuddle_gate_accepts_unset_and_rejects_zero() {
        assert!(defuddle_enabled(None));
        assert!(defuddle_enabled(Some("1")));
        assert!(!defuddle_enabled(Some("0")));
    }

    #[cfg(unix)]
    #[test]
    fn run_defuddle_bin_times_out_on_slow_script() {
        let dir = temp_dir("defuddle-slow");
        let bin = write_script(&dir, "sleeper.sh", "#!/bin/sh\nsleep 5\n");
        let html = dir.join("article.html");
        fs::write(&html, b"<html><body>hi</body></html>").expect("html");
        let started = Instant::now();
        let out = run_defuddle_bin(&bin, &html, &dir, Duration::from_millis(200), None);
        assert!(out.is_none(), "slow defuddle must be dropped");
        assert!(started.elapsed() < Duration::from_millis(1500));
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn run_defuddle_bin_drops_oversized_output() {
        let dir = temp_dir("defuddle-flood");
        let bin = write_script(
            &dir,
            "flood.sh",
            "#!/bin/sh\ndd if=/dev/zero bs=1024 count=20480 2>/dev/null | tr '\\0' 'a'\n",
        );
        let html = dir.join("article.html");
        fs::write(&html, b"<html><body>hi</body></html>").expect("html");
        let out = run_defuddle_bin(&bin, &html, &dir, Duration::from_secs(30), None);
        assert!(out.is_none(), "oversized defuddle output must be dropped");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn run_defuddle_bin_returns_none_on_failure_and_text_on_success() {
        let dir = temp_dir("defuddle-exit");
        let html = dir.join("article.html");
        fs::write(&html, b"<html><body>hi</body></html>").expect("html");

        let failing = write_script(&dir, "fail.sh", "#!/bin/sh\nexit 1\n");
        assert!(run_defuddle_bin(&failing, &html, &dir, Duration::from_secs(5), None).is_none());

        let silent = write_script(&dir, "silent.sh", "#!/bin/sh\nexit 0\n");
        assert!(run_defuddle_bin(&silent, &html, &dir, Duration::from_secs(5), None).is_none());

        let working = write_script(
            &dir,
            "ok.sh",
            "#!/bin/sh\nprintf '# Title\\n\\nBody text from defuddle.\\n'\n",
        );
        let out = run_defuddle_bin(&working, &html, &dir, Duration::from_secs(5), None)
            .expect("defuddle output");
        assert!(out.contains("Body text from defuddle."), "{out}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn article_from_html_rejects_js_only_page() {
        let dir = temp_dir("js-only");
        let cache = dir.join("article.pdf");
        let html = br#"<html><head><title>App</title></head><body><div id="root"></div><script>console.log('boot')</script></body></html>"#;
        let err = article_from_html(
            "https://example.com/app",
            html,
            Some("text/html"),
            &cache,
            None,
        )
        .err()
        .expect("js only page has no text");
        assert!(
            format!("{err:#}").contains("no readable article text"),
            "{err:#}"
        );
        assert!(!cache.exists());
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .expect("read dir")
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .collect();
        assert!(leftovers.is_empty(), "build dir left behind: {leftovers:?}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn article_from_html_embeds_only_verified_raster_images() {
        if !typst_available() || defuddle_available() {
            return;
        }
        let (base, handle) = serve_responses(vec![
            ("image/png", TINY_PNG.to_vec()),
            (
                "text/html",
                b"<html><body>404 not found</body></html>".to_vec(),
            ),
            (
                "image/svg+xml",
                b"<svg xmlns=\"http://www.w3.org/2000/svg\"><rect width=\"1\"/></svg>".to_vec(),
            ),
        ]);
        let dir = temp_dir("article-images");
        let cache = dir.join("article.pdf");
        let html = format!(
            r#"<html><body><article><h1>Diagrams</h1><p>{}</p><p>A second paragraph keeps the readable text above the minimum for articles.</p><img src="{base}/figure.png" alt="RNN diagram"><img src="{base}/missing.png" alt="error page"><img src="{base}/drawing.svg" alt="vector art"></article></body></html>"#,
            "Deep work is the ability to focus without distraction on a cognitively demanding task. "
                .repeat(3),
        );
        let outcome = article_from_html(
            &format!("{base}/post"),
            html.as_bytes(),
            Some("text/html; charset=utf-8"),
            &cache,
            None,
        )
        .expect("article with images");
        let _ = handle.join();

        let bytes = fs::read(&outcome.pdf_path).expect("pdf");
        assert!(bytes.starts_with(b"%PDF-"), "not a pdf");
        assert_eq!(pdf_images(&bytes), 1, "only the verified PNG may embed");
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .expect("read dir")
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .collect();
        assert!(
            leftovers.iter().all(|name| !name.starts_with("build-")),
            "build dir left behind: {leftovers:?}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn article_from_html_survives_a_corrupt_raster_image() {
        if !typst_available() || defuddle_available() {
            return;
        }
        let (base, handle) = serve_responses(vec![(
            "image/png",
            b"\x89PNG\r\n\x1a\nnot really a png".to_vec(),
        )]);
        let dir = temp_dir("article-corrupt-image");
        let cache = dir.join("article.pdf");
        let html = format!(
            r#"<html><body><article><h1>Broken figure</h1><p>{}</p><img src="{base}/broken.png" alt="broken"></article></body></html>"#,
            "Deep work is the ability to focus without distraction on a cognitively demanding task. "
                .repeat(3),
        );
        let outcome = article_from_html(
            &format!("{base}/post"),
            html.as_bytes(),
            Some("text/html"),
            &cache,
            None,
        )
        .expect("article without images");
        let _ = handle.join();

        let bytes = fs::read(&outcome.pdf_path).expect("pdf");
        assert!(bytes.starts_with(b"%PDF-"), "not a pdf");
        assert_eq!(
            pdf_images(&bytes),
            0,
            "corrupt raster must fall back to placeholders"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cached_article_title_sanitizes_sidecar_and_rejects_oversized() {
        let dir = temp_dir("meta");
        let cache = dir.join("abc.pdf");
        fs::write(&cache, b"%PDF-1.7\n").expect("cache pdf");
        let meta = cache.with_extension("meta.json");

        fs::write(&meta, br#"{"title":"Evil \u001b[31mRed\u202e Title"}"#).expect("meta");
        assert_eq!(
            cached_article_title(&cache).as_deref(),
            Some("Evil Red Title")
        );

        fs::write(
            &meta,
            format!("{{\"title\":\"{}\"}}", "a".repeat(70 * 1024)),
        )
        .expect("big meta");
        assert_eq!(cached_article_title(&cache), None);

        fs::write(&meta, b"not json").expect("bad meta");
        assert_eq!(cached_article_title(&cache), None);

        fs::remove_file(&meta).expect("remove meta");
        assert_eq!(cached_article_title(&cache), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn synthetic_epub_is_readable_by_the_epub_reader() {
        let dir = temp_dir("epub-build");
        let path = dir.join("book.epub");
        let chapter = "<html><body><h1>One</h1><p>Chapter text.</p></body></html>";
        fs::write(&path, synthetic_epub_bytes("Synthetic Book", &[chapter])).expect("epub");
        let book = epub::read_epub(&path, &EpubLimits::default()).expect("read epub");
        assert_eq!(book.title.as_deref(), Some("Synthetic Book"));
        assert_eq!(book.chapters.len(), 1);
        assert_eq!(book.chapters[0].xhtml, chapter.as_bytes());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn epub_to_pdf_compiles_sanitizes_title_and_hits_cache() {
        if !typst_available() {
            return;
        }
        let dir = temp_dir("epub-compile");
        let path = dir.join("book.epub");
        let chapter = "<html><body><h1>Chapter One</h1><p>Hoja reads books in the terminal with a quiet, calm layout that keeps long paragraphs readable.</p></body></html>";
        let title = "Evil \u{1b}[31mRed\u{202e} Book";
        fs::write(&path, synthetic_epub_bytes(title, &[chapter])).expect("epub");

        let first = epub_to_pdf(&path, None).expect("epub to pdf");
        let bytes = fs::read(&first.pdf_path).expect("read pdf");
        assert!(bytes.starts_with(b"%PDF-"), "not a pdf");
        assert!(first.title.contains("Evil"), "{:?}", first.title);
        assert!(!first.title.contains('\u{1b}'), "{:?}", first.title);
        assert!(!first.title.contains('\u{202e}'), "{:?}", first.title);

        let parent = first.pdf_path.parent().expect("cache parent").to_path_buf();
        let key = first
            .pdf_path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .expect("cache key")
            .to_string();
        let prefix = format!("build-epub-{key}-");
        let leftovers: Vec<_> = fs::read_dir(&parent)
            .expect("read cache dir")
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .filter(|name| name.starts_with(&prefix))
            .collect();
        assert!(leftovers.is_empty(), "build dirs left: {leftovers:?}");

        let second = epub_to_pdf(&path, None).expect("cached epub");
        assert_eq!(second.pdf_path, first.pdf_path);
        assert_eq!(second.title, first.title);

        let _ = fs::remove_file(first.pdf_path.with_extension("meta.json"));
        let _ = fs::remove_file(&first.pdf_path);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn epub_to_pdf_embeds_raster_images_from_the_archive() {
        if !typst_available() {
            return;
        }
        let dir = temp_dir("epub-images");
        let path = dir.join("book.epub");
        let chapter = "<html><body><h1>Chapter One</h1><p>Hoja reads books in the terminal with a quiet, calm layout that keeps long paragraphs readable.</p><p><img src=\"Images/fig1.png\" alt=\"Figure one\"/></p><p><img src=\"Images/missing.png\" alt=\"Missing\"/></p></body></html>";
        fs::write(
            &path,
            synthetic_epub_bytes_with_entries(
                "Book With Figures",
                &[chapter],
                &[("Images/fig1.png", TINY_PNG)],
            ),
        )
        .expect("epub");
        let outcome = epub_to_pdf(&path, None).expect("epub to pdf");

        let bytes = fs::read(&outcome.pdf_path).expect("pdf");
        assert!(bytes.starts_with(b"%PDF-"), "not a pdf");
        assert_eq!(pdf_images(&bytes), 1, "one embedded raster image expected");

        let _ = fs::remove_file(outcome.pdf_path.with_extension("meta.json"));
        let _ = fs::remove_file(&outcome.pdf_path);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn epub_cache_key_changes_with_mtime_and_ignores_nothing_else() {
        let path = Path::new("/tmp/book.epub");
        let a = epub_cache_key(path, 1, 10);
        let b = epub_cache_key(path, 2, 10);
        let c = epub_cache_key(path, 1, 11);
        assert_eq!(a.len(), 16);
        assert_ne!(a, b);
        assert_ne!(a, c);
        assert_ne!(a, epub_cache_key(Path::new("/tmp/other.epub"), 1, 10));
    }

    #[test]
    fn prepend_article_heading_adds_h1_only_when_missing() {
        assert_eq!(
            prepend_article_heading("Body paragraph.", "The Unreasonable Effectiveness", None),
            "# The Unreasonable Effectiveness\n\nBody paragraph."
        );
        assert_eq!(
            prepend_article_heading("# Existing Title\n\nBody.", "Other", None),
            "# Existing Title\n\nBody."
        );
        assert_eq!(
            prepend_article_heading("Body.", "Evil #panic() $x$", None),
            "# Evil \\#panic() \\$x\\$\n\nBody."
        );
    }

    #[test]
    fn prepend_article_heading_adds_the_date_below_the_title_once() {
        assert_eq!(
            prepend_article_heading(
                "Body.",
                "The Unreasonable Effectiveness",
                Some("May 21, 2015")
            ),
            "# The Unreasonable Effectiveness\n\n<small>May 21, 2015</small>\n\nBody."
        );
        assert_eq!(
            prepend_article_heading("# Existing Title\n\nBody.", "Other", Some("May 21, 2015")),
            "# Existing Title\n\n<small>May 21, 2015</small>\n\nBody."
        );
        assert_eq!(
            prepend_article_heading(
                "# Deep Learning\n\nPosted on August 27, 2015 by Chris.",
                "Deep Learning",
                Some("August 27, 2015")
            ),
            "# Deep Learning\n\nPosted on August 27, 2015 by Chris."
        );
        assert_eq!(
            prepend_article_heading("Body.", "T", Some("May <21> & 2015")),
            "# T\n\n<small>May &lt;21&gt; &amp; 2015</small>\n\nBody."
        );
        assert_eq!(
            prepend_article_heading("Body.", "T", Some("   ")),
            "# T\n\nBody."
        );
    }

    #[test]
    fn raster_dimensions_reads_every_supported_header() {
        assert_eq!(raster_dimensions(TINY_PNG), Some((1, 1)));

        let mut gif = b"GIF89a".to_vec();
        gif.extend_from_slice(&320u16.to_le_bytes());
        gif.extend_from_slice(&200u16.to_le_bytes());
        gif.extend_from_slice(&[0u8; 8]);
        assert_eq!(raster_dimensions(&gif), Some((320, 200)));

        let mut jpeg = vec![0xFF, 0xD8];
        jpeg.extend_from_slice(&[0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00]);
        jpeg.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x11, 0x08]);
        jpeg.extend_from_slice(&240u16.to_be_bytes());
        jpeg.extend_from_slice(&640u16.to_be_bytes());
        jpeg.extend_from_slice(&[0u8; 9]);
        assert_eq!(raster_dimensions(&jpeg), Some((640, 240)));

        let mut vp8x = b"RIFF\x00\x00\x00\x00WEBPVP8X".to_vec();
        vp8x.extend_from_slice(&[0u8; 8]);
        let width = 1199u32;
        let height = 599u32;
        vp8x.extend_from_slice(&[
            (width & 0xFF) as u8,
            ((width >> 8) & 0xFF) as u8,
            ((width >> 16) & 0xFF) as u8,
            (height & 0xFF) as u8,
            ((height >> 8) & 0xFF) as u8,
            ((height >> 16) & 0xFF) as u8,
        ]);
        assert_eq!(raster_dimensions(&vp8x), Some((1200, 600)));

        let mut vp8l = b"RIFF\x00\x00\x00\x00WEBPVP8L".to_vec();
        vp8l.extend_from_slice(&[0u8; 4]);
        vp8l.push(0x2F);
        let packed: u32 = (77u32 - 1) | ((33u32 - 1) << 14);
        vp8l.extend_from_slice(&packed.to_le_bytes());
        assert_eq!(raster_dimensions(&vp8l), Some((77, 33)));

        for bad in [
            b"".as_slice(),
            b"\x89PNG\r\n\x1a\n",
            b"GIF89a",
            b"RIFF\0\0\0\0WEBPxx",
            b"\xFF\xD8\xFF",
            b"not an image at all",
        ] {
            assert_eq!(raster_dimensions(bad), None, "{:?}", bad.len());
        }
    }

    #[test]
    fn image_width_points_keeps_small_figures_readable() {
        assert_eq!(
            image_width_points((337, 121), Some(html_md::ImageWidthHint::Percent(11.8))),
            69.1
        );
        assert_eq!(
            image_width_points((900, 400), Some(html_md::ImageWidthHint::Percent(70.0))),
            282.8
        );
        assert_eq!(
            image_width_points((400, 300), Some(html_md::ImageWidthHint::Px(180.0))),
            99.0
        );
        assert_eq!(image_width_points((2000, 400), None), 404.0);
        assert_eq!(image_width_points((12, 12), None), 24.0);

        let tall = image_width_points((200, 2000), None);
        assert_eq!(tall, 25.0);
    }

    #[test]
    fn image_meta_json_maps_sandbox_paths_to_widths() {
        let dir = temp_dir("img-meta");
        let mut sizes = ImageSizes::new();
        sizes.insert("img/i0001.png".to_string(), 69.1);
        assert!(write_image_meta(&dir, &sizes).is_some());
        let body = fs::read(dir.join("img/meta.json")).expect("meta json");
        let value: serde_json::Value = serde_json::from_slice(&body).expect("valid json");
        assert_eq!(
            value
                .get("img/i0001.png")
                .and_then(|entry| entry.get("w"))
                .and_then(|w| w.as_f64()),
            Some(69.1)
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn truncate_to_bytes_respects_char_boundaries() {
        assert_eq!(truncate_to_bytes("hello", 10), "hello");
        assert_eq!(truncate_to_bytes("héllo", 2), "h");
        assert_eq!(truncate_to_bytes("日本語", 4), "日");
        assert_eq!(truncate_to_bytes("日本語", 0), "");
    }
}
