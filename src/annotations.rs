use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::doc::bounding_norm_rect;
use crate::layout::NormRect;
use crate::modes::HighlightColor;
use crate::term_text;

pub const STORE_VERSION: u32 = 2;
pub const HUMAN_LAYER: &str = "human";
pub const MAX_STORE_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_CLIPBOARD_MD_BYTES: usize = 32 * 1024;

const MAX_QUOTE_CHARS: usize = 2000;
const MAX_NOTE_CHARS: usize = 4000;
const MAX_TITLE_CHARS: usize = 120;
const MAX_RECTS_PER_ANNOT: usize = 512;
const MAX_AGENT_CHARS: usize = 32;
const MAX_BATCH_CHARS: usize = 64;
const DEDUPE_TOL: f32 = 0.005;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnnotKind {
    Highlight,
    Note,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnnotStyle {
    #[default]
    Highlight,
    Underline,
}

#[allow(dead_code)]
impl AnnotStyle {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Highlight => "highlight",
            Self::Underline => "underline",
        }
    }

    pub fn parse_strict(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "highlight" | "hl" => Ok(Self::Highlight),
            "underline" | "ul" => Ok(Self::Underline),
            other => bail!("invalid style '{other}'; expected highlight or underline"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Annotation {
    pub id: u64,
    pub page: i32,
    pub kind: AnnotKind,
    pub color: String,
    pub rect: [f32; 4],
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rects: Vec<[f32; 4]>,
    pub quote: String,
    pub note: String,
    pub created_ms: u64,
    pub updated_ms: u64,
    #[serde(default)]
    pub style: AnnotStyle,
    #[serde(default = "default_author")]
    pub author: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch: Option<String>,
}

fn default_author() -> String {
    HUMAN_LAYER.to_string()
}

impl Annotation {
    pub fn is_agent(&self) -> bool {
        self.author != HUMAN_LAYER
    }

    pub fn norm_rect(&self) -> Option<NormRect> {
        NormRect::new_clamped(self.rect[0], self.rect[1], self.rect[2], self.rect[3])
    }

    pub fn norm_rects(&self) -> Vec<NormRect> {
        let rects = sanitize_rect_arrays(&self.rects);
        if rects.is_empty() {
            return self.norm_rect().into_iter().collect();
        }
        rects
    }

    pub fn highlight_color(&self) -> HighlightColor {
        HighlightColor::parse(&self.color)
    }
}

fn rect_to_array(rect: NormRect) -> [f32; 4] {
    [rect.x0, rect.y0, rect.x1, rect.y1]
}

fn sanitize_rect_arrays(raw: &[[f32; 4]]) -> Vec<NormRect> {
    raw.iter()
        .filter_map(|r| NormRect::new_clamped(r[0], r[1], r[2], r[3]))
        .filter(|r| !r.is_point())
        .take(MAX_RECTS_PER_ANNOT)
        .collect()
}

fn sanitize_norm_rects(raw: Vec<NormRect>) -> Vec<NormRect> {
    raw.into_iter()
        .filter_map(|r| NormRect::new_clamped(r.x0, r.y0, r.x1, r.y1))
        .filter(|r| !r.is_point())
        .take(MAX_RECTS_PER_ANNOT)
        .collect()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AnnotationStore {
    pub version: u32,
    #[serde(default)]
    pub next_id: u64,
    pub title: String,
    pub page_count: i32,
    pub items: Vec<Annotation>,
    #[serde(skip)]
    pub read_only: bool,
    #[serde(skip)]
    pub disk_fingerprint: Option<[u8; 32]>,
}

#[derive(Deserialize)]
struct VersionEnvelope {
    version: u32,
}

pub fn annotations_dir() -> Result<PathBuf> {
    crate::paths::annotations_root()
}

pub fn doc_hash(doc_key: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(doc_key.as_bytes());
    let hex = format!("{:x}", hasher.finalize());
    hex[..16].to_string()
}

#[allow(dead_code)]
pub fn store_path(dir: &Path, doc_key: &str) -> PathBuf {
    dir.join(format!("{}.json", doc_hash(doc_key)))
}

#[allow(dead_code)]
pub fn parse_color_strict(s: &str) -> Result<HighlightColor> {
    match s.trim().to_ascii_lowercase().as_str() {
        "amber" => Ok(HighlightColor::Amber),
        "mint" => Ok(HighlightColor::Mint),
        "sky" => Ok(HighlightColor::Sky),
        "rose" => Ok(HighlightColor::Rose),
        other => bail!("invalid color '{other}'; expected amber, mint, sky, or rose"),
    }
}

pub fn validate_agent_author(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    let slug = trimmed.strip_prefix("agent:").unwrap_or(trimmed).trim();
    if slug.is_empty() {
        bail!("agent name is empty; specify an agent name such as --by fx");
    }
    if slug == HUMAN_LAYER {
        bail!("CLI cannot write as 'human'; specify an agent name such as --by fx");
    }
    let valid = slug.len() <= MAX_AGENT_CHARS
        && slug.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
    if !valid {
        bail!(
            "invalid agent name '{raw}'; expected up to {MAX_AGENT_CHARS} lowercase letters, digits, '-' or '_', starting with a letter"
        );
    }
    Ok(slug.to_string())
}

pub fn layer_store_path(dir: &Path, doc_key: &str, layer: &str) -> Result<PathBuf> {
    let hash = doc_hash(doc_key);
    if layer == HUMAN_LAYER {
        return Ok(dir.join(format!("{hash}.json")));
    }
    let slug = validate_agent_author(layer)?;
    Ok(dir.join(format!("{hash}.{slug}.json")))
}

fn layer_lock_path(dir: &Path, doc_key: &str, layer: &str) -> PathBuf {
    let hash = doc_hash(doc_key);
    if layer == HUMAN_LAYER {
        return dir.join(format!("{hash}.lock"));
    }
    dir.join(format!("{hash}.{layer}.lock"))
}

#[allow(dead_code)]
pub fn list_agent_layers(dir: &Path, doc_key: &str) -> Vec<String> {
    let prefix = format!("{}.", doc_hash(doc_key));
    let mut layers = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return layers;
    };
    for entry in entries.filter_map(|e| e.ok()) {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some(rest) = name.strip_prefix(&prefix) else {
            continue;
        };
        let Some(slug) = rest.strip_suffix(".json") else {
            continue;
        };
        if slug.contains('.') {
            continue;
        }
        if let Ok(slug) = validate_agent_author(slug) {
            layers.push(slug);
        }
    }
    layers.sort();
    layers.dedup();
    layers
}

#[allow(dead_code)]
pub fn layer_mtime_fingerprint(dir: &Path, doc_key: &str) -> Vec<(String, u64, u64)> {
    let mut out = Vec::new();
    for layer in std::iter::once(HUMAN_LAYER.to_string()).chain(list_agent_layers(dir, doc_key)) {
        let Ok(path) = layer_store_path(dir, doc_key, &layer) else {
            continue;
        };
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        out.push((layer, mtime, meta.len()));
    }
    out.sort();
    out
}

fn sha256_bytes(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

pub fn markdown_export_path(dir: &Path, doc_key: &str) -> PathBuf {
    dir.join(format!("{}.md", doc_hash(doc_key)))
}

pub fn clean_quote(raw: &str) -> String {
    term_text::sanitize(raw, MAX_QUOTE_CHARS)
}

pub fn clean_note(raw: &str) -> String {
    term_text::sanitize(raw, MAX_NOTE_CHARS)
}

const HEAD_BYTES: usize = 4096;

fn head_version(path: &Path) -> Option<u32> {
    let file = fs::File::open(path).ok()?;
    let mut buf = Vec::with_capacity(HEAD_BYTES);
    file.take(HEAD_BYTES as u64).read_to_end(&mut buf).ok()?;
    let head = String::from_utf8_lossy(&buf);
    let idx = head.find("\"version\"")?;
    let rest = head[idx + "\"version\"".len()..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

fn ensure_writable_dest(dest: &Path) -> Result<()> {
    let meta = match fs::symlink_metadata(dest) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => {
            return Err(err).with_context(|| format!("could not inspect {}", dest.display()));
        }
    };
    let file_type = meta.file_type();
    if file_type.is_symlink() || !file_type.is_file() {
        bail!(
            "refusing to overwrite non-regular annotations file: {}",
            dest.display()
        );
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o200 == 0 {
            bail!("annotations file is read-only: {}", dest.display());
        }
    }
    Ok(())
}

pub fn load(dir: &Path, doc_key: &str) -> (AnnotationStore, Option<String>) {
    load_layer(dir, doc_key, HUMAN_LAYER)
}

pub fn load_layer(dir: &Path, doc_key: &str, layer: &str) -> (AnnotationStore, Option<String>) {
    let path = match layer_store_path(dir, doc_key, layer) {
        Ok(path) => path,
        Err(err) => return (read_only_store(STORE_VERSION), Some(err.to_string())),
    };
    if !path.exists() {
        return (empty_store(), None);
    }
    let lock_path = layer_lock_path(dir, doc_key, layer);
    let lock = FileLock::acquire(&lock_path).ok();
    if !path.exists() {
        return (empty_store(), None);
    }
    let meta = match fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(_) => {
            return (
                read_only_store(STORE_VERSION),
                Some("failed to inspect annotations file; opened read-only".to_string()),
            );
        }
    };
    let file_type = meta.file_type();
    if file_type.is_symlink() || !file_type.is_file() {
        return (
            read_only_store(STORE_VERSION),
            Some("refusing to read non-regular annotations file; opened read-only".to_string()),
        );
    }
    if let Some(version) = head_version(&path).filter(|version| *version > STORE_VERSION) {
        return (
            AnnotationStore {
                version,
                next_id: 1,
                read_only: true,
                ..Default::default()
            },
            Some(format!(
                "annotations version {version} is newer than supported ({STORE_VERSION}); opened read-only"
            )),
        );
    }
    if meta.len() > MAX_STORE_BYTES {
        return (
            read_only_store(STORE_VERSION),
            Some("annotations file exceeded 8 MiB; opened read-only".to_string()),
        );
    }
    let raw = match fs::read_to_string(&path) {
        Ok(raw) => raw,
        Err(_) => {
            return (
                read_only_store(STORE_VERSION),
                Some("failed to read annotations file; opened read-only".to_string()),
            );
        }
    };
    let future_version = serde_json::from_str::<VersionEnvelope>(&raw)
        .ok()
        .map(|env| env.version)
        .filter(|version| *version > STORE_VERSION);
    if let Some(version) = future_version {
        return (
            AnnotationStore {
                version,
                next_id: 1,
                read_only: true,
                ..Default::default()
            },
            Some(format!(
                "annotations version {version} is newer than supported ({STORE_VERSION}); opened read-only"
            )),
        );
    }
    let mut store = match serde_json::from_str::<AnnotationStore>(&raw) {
        Ok(store) => store,
        Err(_) => {
            if lock.is_none() {
                return (
                    read_only_store(STORE_VERSION),
                    Some(
                        "corrupt annotations file could not be locked; opened read-only"
                            .to_string(),
                    ),
                );
            }
            return match quarantine(&path) {
                Some(_) => (
                    empty_store(),
                    Some("corrupt annotations quarantined".to_string()),
                ),
                None => (
                    read_only_store(STORE_VERSION),
                    Some(
                        "failed to quarantine corrupt annotations file; opened read-only"
                            .to_string(),
                    ),
                ),
            };
        }
    };
    normalize_layer(&mut store, layer);
    store.disk_fingerprint = Some(sha256_bytes(raw.as_bytes()));
    drop(lock);
    (store, None)
}

#[allow(dead_code)]
pub fn save(dir: &Path, doc_key: &str, s: &mut AnnotationStore) -> Result<()> {
    if s.read_only {
        bail!("annotations store is read-only (newer schema version)");
    }
    let mut payload = s.clone();
    payload.version = STORE_VERSION;
    payload.title = term_text::sanitize(&payload.title, MAX_TITLE_CHARS);
    payload.read_only = false;
    let json = serde_json::to_string_pretty(&payload).context("could not serialize annotations")?;
    if json.len() as u64 > MAX_STORE_BYTES {
        bail!("annotations exceed 8 MiB limit");
    }
    fs::create_dir_all(dir)
        .with_context(|| format!("could not create annotations directory {}", dir.display()))?;
    let dest = store_path(dir, doc_key);
    let lock_path = dir.join(format!("{}.lock", doc_hash(doc_key)));
    let _lock = FileLock::acquire(&lock_path)?;
    let current_fp = match fs::read(&dest) {
        Ok(bytes) => Some(sha256_bytes(&bytes)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => {
            return Err(err).with_context(|| format!("could not read {}", dest.display()));
        }
    };
    if current_fp != s.disk_fingerprint {
        bail!("annotations changed in another window; reopen to avoid overwriting");
    }
    write_atomic(&dest, json.as_bytes())?;
    s.disk_fingerprint = Some(sha256_bytes(json.as_bytes()));
    Ok(())
}

fn read_locked_store(path: &Path, layer: &str) -> Result<AnnotationStore> {
    let raw = match fs::symlink_metadata(path) {
        Ok(meta) => {
            let file_type = meta.file_type();
            if file_type.is_symlink() || !file_type.is_file() {
                bail!(
                    "refusing to read non-regular annotations file: {}",
                    path.display()
                );
            }
            let file = fs::File::open(path)
                .with_context(|| format!("could not read {}", path.display()))?;
            let mut bytes = Vec::new();
            file.take(MAX_STORE_BYTES + 1)
                .read_to_end(&mut bytes)
                .with_context(|| format!("could not read {}", path.display()))?;
            if bytes.len() as u64 > MAX_STORE_BYTES {
                bail!(
                    "annotations for layer '{layer}' exceed 8 MiB; refusing to overwrite {}",
                    path.display()
                );
            }
            String::from_utf8(bytes)
                .with_context(|| format!("annotations for layer '{layer}' are not valid UTF-8"))?
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(empty_store()),
        Err(err) => {
            return Err(err).with_context(|| format!("could not read {}", path.display()));
        }
    };
    let future_version = serde_json::from_str::<VersionEnvelope>(&raw)
        .ok()
        .map(|env| env.version)
        .filter(|version| *version > STORE_VERSION);
    if let Some(version) = future_version {
        bail!(
            "annotations version {version} for layer '{layer}' is newer than supported ({STORE_VERSION}); refusing to write"
        );
    }
    let mut store = serde_json::from_str::<AnnotationStore>(&raw).with_context(|| {
        format!(
            "corrupt annotations file for layer '{layer}' at {}; refusing to overwrite",
            path.display()
        )
    })?;
    normalize_layer(&mut store, layer);
    store.disk_fingerprint = Some(sha256_bytes(raw.as_bytes()));
    Ok(store)
}

fn write_layer_store(dest: &Path, store: &AnnotationStore) -> Result<[u8; 32]> {
    let mut payload = store.clone();
    payload.version = STORE_VERSION;
    payload.title = term_text::sanitize(&payload.title, MAX_TITLE_CHARS);
    payload.read_only = false;
    payload.disk_fingerprint = None;
    let json = serde_json::to_string_pretty(&payload).context("could not serialize annotations")?;
    if json.len() as u64 > MAX_STORE_BYTES {
        bail!("annotations exceed 8 MiB limit");
    }
    write_atomic(dest, json.as_bytes())?;
    Ok(sha256_bytes(json.as_bytes()))
}

#[allow(dead_code)]
pub fn transact_layer<R>(
    dir: &Path,
    doc_key: &str,
    layer: &str,
    f: impl FnOnce(&mut AnnotationStore) -> Result<R>,
) -> Result<(R, AnnotationStore)> {
    let layer = if layer == HUMAN_LAYER {
        HUMAN_LAYER.to_string()
    } else {
        validate_agent_author(layer)?
    };
    fs::create_dir_all(dir)
        .with_context(|| format!("could not create annotations directory {}", dir.display()))?;
    let dest = layer_store_path(dir, doc_key, &layer)?;
    let lock = FileLock::acquire(&layer_lock_path(dir, doc_key, &layer))?;
    ensure_writable_dest(&dest)?;
    let mut store = read_locked_store(&dest, &layer)?;
    let result = f(&mut store)?;
    normalize_layer(&mut store, &layer);
    store.disk_fingerprint = Some(write_layer_store(&dest, &store)?);
    drop(lock);
    Ok((result, store))
}

#[allow(dead_code)]
pub fn clear_agent_layer(
    dir: &Path,
    doc_key: &str,
    layer: &str,
    batch: Option<&str>,
) -> Result<usize> {
    let slug = validate_agent_author(layer)?;
    let dest = layer_store_path(dir, doc_key, &slug)?;
    if !dest.exists() {
        return Ok(0);
    }
    fs::create_dir_all(dir)
        .with_context(|| format!("could not create annotations directory {}", dir.display()))?;
    let lock = FileLock::acquire(&layer_lock_path(dir, doc_key, &slug))?;
    ensure_writable_dest(&dest)?;
    if !dest.exists() {
        return Ok(0);
    }
    let mut store = read_locked_store(&dest, &slug)?;
    let Some(batch) = batch else {
        let removed = store.items.len();
        fs::remove_file(&dest).with_context(|| format!("could not remove {}", dest.display()))?;
        drop(lock);
        return Ok(removed);
    };
    let before = store.items.len();
    store
        .items
        .retain(|item| item.batch.as_deref() != Some(batch));
    let removed = before - store.items.len();
    normalize_layer(&mut store, &slug);
    if store.items.is_empty() {
        fs::remove_file(&dest).with_context(|| format!("could not remove {}", dest.display()))?;
    } else {
        write_layer_store(&dest, &store)?;
    }
    drop(lock);
    Ok(removed)
}

#[allow(dead_code)]
pub fn promote_to_human(
    dir: &Path,
    doc_key: &str,
    agent_layer: &str,
    agent_item_id: u64,
    now_ms: u64,
) -> Result<Option<u64>> {
    let slug = validate_agent_author(agent_layer)?;
    fs::create_dir_all(dir)
        .with_context(|| format!("could not create annotations directory {}", dir.display()))?;
    let human_dest = layer_store_path(dir, doc_key, HUMAN_LAYER)?;
    let agent_dest = layer_store_path(dir, doc_key, &slug)?;
    let _human_lock = FileLock::acquire(&layer_lock_path(dir, doc_key, HUMAN_LAYER))?;
    let _agent_lock = FileLock::acquire(&layer_lock_path(dir, doc_key, &slug))?;

    ensure_writable_dest(&human_dest)?;
    ensure_writable_dest(&agent_dest)?;

    let mut agent_store = read_locked_store(&agent_dest, &slug)?;
    let Some(item) = agent_store.get(agent_item_id).cloned() else {
        return Ok(None);
    };

    let mut human_store = read_locked_store(&human_dest, HUMAN_LAYER)?;
    let new_id = human_store.import(&item, HUMAN_LAYER, now_ms);
    normalize_layer(&mut human_store, HUMAN_LAYER);
    write_layer_store(&human_dest, &human_store)?;

    agent_store.remove(agent_item_id);
    normalize_layer(&mut agent_store, &slug);
    write_layer_store(&agent_dest, &agent_store)?;
    Ok(Some(new_id))
}

#[allow(dead_code)]
pub fn load_all_layers(
    dir: &Path,
    doc_key: &str,
) -> (AnnotationStore, Vec<(String, AnnotationStore)>, Vec<String>) {
    let (human, human_warning) = load(dir, doc_key);
    let mut warnings: Vec<String> = human_warning.into_iter().collect();
    let mut layers = Vec::new();
    for layer in list_agent_layers(dir, doc_key) {
        let (store, warning) = load_layer(dir, doc_key, &layer);
        if let Some(warning) = warning {
            warnings.push(format!("{layer}: {warning}"));
        }
        layers.push((layer, store));
    }
    (human, layers, warnings)
}

#[allow(dead_code)]
pub fn write_markdown_export(dir: &Path, doc_key: &str, s: &AnnotationStore) -> Result<PathBuf> {
    fs::create_dir_all(dir)
        .with_context(|| format!("could not create annotations directory {}", dir.display()))?;
    let path = markdown_export_path(dir, doc_key);
    write_atomic(&path, s.to_markdown().as_bytes())?;
    Ok(path)
}

#[allow(dead_code)]
pub struct ExportMeta<'a> {
    pub title: &'a str,
    pub state_key: &'a str,
    pub created_ymd: &'a str,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, Default)]
pub struct ExportOptions {
    pub obsidian: bool,
    pub include_agent: bool,
}

#[allow(dead_code)]
pub fn source_link_for_key(state_key: &str) -> String {
    if let Some(id) = state_key.strip_prefix("arxiv:") {
        return format!("https://arxiv.org/abs/{id}");
    }
    if let Some(url) = state_key.strip_prefix("url:") {
        return crate::source::redact_url(url);
    }
    state_key.to_string()
}

fn export_state_key(state_key: &str) -> String {
    match state_key.strip_prefix("url:") {
        Some(url) => format!("url:{}", crate::source::redact_url(url)),
        None => state_key.to_string(),
    }
}

fn plain_date(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|ch| {
            if ch.is_ascii_digit() || ch == '-' {
                ch
            } else {
                ' '
            }
        })
        .collect();
    let trimmed = cleaned.trim().to_string();
    if trimmed.is_empty() {
        "unknown".to_string()
    } else {
        trimmed
    }
}

#[allow(dead_code)]
pub fn yaml_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\u{2014}' => out.push_str(" - "),
            ch if ch.is_control() => out.push(' '),
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

#[allow(dead_code)]
pub fn obsidian_escape(s: &str) -> String {
    let cleaned = term_text::sanitize_multiline(s);
    let mut out = String::with_capacity(cleaned.len() + 16);
    for (index, line) in cleaned.split('\n').enumerate() {
        if index > 0 {
            out.push('\n');
        }
        let escaped = escape_inline(line);
        out.push_str(&escape_line_start(&escaped));
    }
    out
}

fn escape_inline(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len() + 8);
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\\' => {
                out.push_str("\\\\");
                i += 1;
            }
            '!' if chars[i + 1..].starts_with(&['[']) => {
                out.push_str("\\![");
                i += 2;
            }
            '[' if chars[i + 1..].starts_with(&['[']) => {
                out.push_str("\\[[");
                i += 2;
            }
            ']' if chars[i + 1..].starts_with(&[']']) => {
                out.push_str("\\]]");
                i += 2;
            }
            '%' if chars[i + 1..].starts_with(&['%']) => {
                out.push_str("\\%\\%");
                i += 2;
            }
            '`' => {
                out.push_str("\\`");
                i += 1;
            }
            '~' => {
                out.push_str("\\~");
                i += 1;
            }
            '\u{2014}' => {
                out.push_str(" - ");
                i += 1;
            }
            '<' => {
                out.push_str("&lt;");
                i += 1;
            }
            ch => {
                out.push(ch);
                i += 1;
            }
        }
    }
    out
}

fn escape_line_start(line: &str) -> String {
    let content = line.trim_start_matches([' ', '\t']);
    if !(content.starts_with('#') || content.starts_with("---")) {
        return line.to_string();
    }
    let indent = &line[..line.len() - content.len()];
    format!("{indent}\\{content}")
}

#[allow(dead_code)]
pub fn utc_ymd(ms: u64) -> String {
    let (year, month, day) = civil_from_days((ms / 86_400_000) as i64);
    format!("{year:04}-{month:02}-{day:02}")
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

#[allow(dead_code)]
pub fn to_obsidian_markdown(
    meta: &ExportMeta<'_>,
    human: &AnnotationStore,
    agents: &[(String, AnnotationStore)],
    opts: &ExportOptions,
) -> String {
    let mut entries: Vec<ExportEntry<'_>> = human
        .sorted()
        .into_iter()
        .map(|item| ExportEntry { item, by: None })
        .collect();
    if opts.include_agent {
        for (slug, store) in agents {
            entries.extend(store.sorted().into_iter().map(|item| ExportEntry {
                item,
                by: Some(slug.as_str()),
            }));
        }
    }
    entries.sort_by_key(|entry| entry.item.page);

    let title = if meta.title.trim().is_empty() {
        "document"
    } else {
        meta.title.trim()
    };
    let mut out = String::new();
    if opts.obsidian {
        out.push_str("---\n");
        out.push_str("type: literature-note\n");
        out.push_str(&format!("title: {}\n", yaml_quote(title)));
        out.push_str(&format!(
            "source: {}\n",
            yaml_quote(&source_link_for_key(meta.state_key))
        ));
        out.push_str(&format!("created: {}\n", plain_date(meta.created_ymd)));
        out.push_str("tags: [hoja, reading]\n");
        out.push_str(&format!(
            "hoja_key: {}\n",
            yaml_quote(&export_state_key(meta.state_key))
        ));
        out.push_str(&format!("annotations: {}\n", entries.len()));
        out.push_str("---\n\n");
    }
    out.push_str(&format!("# {}\n", obsidian_escape(title)));
    if entries.is_empty() {
        out.push_str("\nNo annotations yet.\n");
        return out;
    }
    let mut current_page = None;
    for entry in &entries {
        if current_page != Some(entry.item.page) {
            out.push_str(&format!(
                "\n## Page {}\n",
                entry.item.page.saturating_add(1)
            ));
            current_page = Some(entry.item.page);
        }
        out.push('\n');
        out.push_str(&render_export_entry(entry));
        out.push('\n');
    }
    out
}

struct ExportEntry<'a> {
    item: &'a Annotation,
    by: Option<&'a str>,
}

fn render_export_entry(entry: &ExportEntry<'_>) -> String {
    let by = entry
        .by
        .map(|slug| format!(" (by {})", obsidian_escape(slug)))
        .unwrap_or_default();
    let quote = obsidian_escape(&entry.item.quote);
    let note = obsidian_escape(&entry.item.note);
    let note = note.trim();
    match entry.item.kind {
        AnnotKind::Highlight => {
            let mut lines: Vec<String> = quote
                .split('\n')
                .map(|line| {
                    if line.is_empty() {
                        ">".to_string()
                    } else {
                        format!("> {line}")
                    }
                })
                .collect();
            while lines.last().is_some_and(|line| line == ">") {
                lines.pop();
            }
            if note.is_empty() {
                if let Some(last) = lines.last_mut() {
                    last.push_str(&by);
                } else {
                    return format!("(region){by}");
                }
                return lines.join("\n");
            }
            let mut block = lines.join("\n");
            if !block.is_empty() {
                block.push_str("\n\n");
            }
            block.push_str(note);
            block.push_str(&by);
            block
        }
        AnnotKind::Note => {
            let text = if note.is_empty() {
                "(empty note)"
            } else {
                note
            };
            format!("- {text}{by}")
        }
    }
}

impl AnnotationStore {
    pub fn new(title: &str, page_count: i32) -> Self {
        Self {
            version: STORE_VERSION,
            next_id: 1,
            title: term_text::sanitize(title, MAX_TITLE_CHARS),
            page_count,
            items: Vec::new(),
            read_only: false,
            disk_fingerprint: None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add(
        &mut self,
        page: i32,
        kind: AnnotKind,
        color: HighlightColor,
        rect: NormRect,
        quote: &str,
        note: &str,
        now_ms: u64,
    ) -> u64 {
        self.add_with_rects(page, kind, color, rect, Vec::new(), quote, note, now_ms)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_with_rects(
        &mut self,
        page: i32,
        kind: AnnotKind,
        color: HighlightColor,
        rect: NormRect,
        rects: Vec<NormRect>,
        quote: &str,
        note: &str,
        now_ms: u64,
    ) -> u64 {
        self.add_styled(
            page,
            kind,
            AnnotStyle::Highlight,
            color,
            rect,
            rects,
            quote,
            note,
            HUMAN_LAYER,
            None,
            now_ms,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_styled(
        &mut self,
        page: i32,
        kind: AnnotKind,
        style: AnnotStyle,
        color: HighlightColor,
        rect: NormRect,
        rects: Vec<NormRect>,
        quote: &str,
        note: &str,
        author: &str,
        batch: Option<&str>,
        now_ms: u64,
    ) -> u64 {
        self.push_item(
            page,
            kind,
            style,
            color.name().to_string(),
            rect,
            rects,
            quote,
            note,
            author,
            batch,
            now_ms,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn push_item(
        &mut self,
        page: i32,
        kind: AnnotKind,
        style: AnnotStyle,
        color: String,
        rect: NormRect,
        rects: Vec<NormRect>,
        quote: &str,
        note: &str,
        author: &str,
        batch: Option<&str>,
        now_ms: u64,
    ) -> u64 {
        let id = self
            .next_id
            .max(self.items.iter().map(|i| i.id).max().unwrap_or(0) + 1)
            .max(1);
        self.next_id = id + 1;
        let norm = NormRect::new_clamped(rect.x0, rect.y0, rect.x1, rect.y1).unwrap_or(rect);
        let lines = sanitize_norm_rects(rects);
        let (canonical, stored_rects) = match bounding_norm_rect(&lines) {
            Some(union) => (union, lines.iter().copied().map(rect_to_array).collect()),
            None => (norm, Vec::new()),
        };
        self.items.push(Annotation {
            id,
            page,
            kind,
            color,
            rect: rect_to_array(canonical),
            rects: stored_rects,
            quote: clean_quote(quote),
            note: clean_note(note),
            created_ms: now_ms,
            updated_ms: now_ms,
            style,
            author: author.to_string(),
            batch: batch.map(|b| b.to_string()),
        });
        id
    }

    #[allow(dead_code)]
    fn import(&mut self, src: &Annotation, author: &str, now_ms: u64) -> u64 {
        self.push_item(
            src.page,
            src.kind,
            src.style,
            src.highlight_color().name().to_string(),
            src.norm_rect().unwrap_or(ZERO_RECT),
            sanitize_rect_arrays(&src.rects),
            &src.quote,
            &src.note,
            author,
            None,
            now_ms,
        )
    }

    #[allow(dead_code)]
    pub fn contains_equivalent(&self, page: i32, style: AnnotStyle, rects: &[NormRect]) -> bool {
        let want = sanitize_norm_rects(rects.to_vec());
        if want.is_empty() {
            return false;
        }
        self.items.iter().any(|item| {
            if item.page != page || item.style != style {
                return false;
            }
            let have = item.norm_rects();
            have.len() == want.len()
                && have.iter().zip(&want).all(|(a, b)| {
                    (a.x0 - b.x0).abs() <= DEDUPE_TOL
                        && (a.y0 - b.y0).abs() <= DEDUPE_TOL
                        && (a.x1 - b.x1).abs() <= DEDUPE_TOL
                        && (a.y1 - b.y1).abs() <= DEDUPE_TOL
                })
        })
    }

    pub fn update_note(&mut self, id: u64, note: &str, now_ms: u64) -> bool {
        let Some(item) = self.items.iter_mut().find(|i| i.id == id) else {
            return false;
        };
        item.note = clean_note(note);
        item.updated_ms = now_ms;
        true
    }

    pub fn update_color(&mut self, id: u64, color: HighlightColor, now_ms: u64) -> bool {
        let Some(item) = self.items.iter_mut().find(|i| i.id == id) else {
            return false;
        };
        item.color = color.name().to_string();
        item.updated_ms = now_ms;
        true
    }

    pub fn remove(&mut self, id: u64) -> Option<Annotation> {
        let idx = self.items.iter().position(|i| i.id == id)?;
        Some(self.items.remove(idx))
    }

    pub fn restore(&mut self, a: Annotation) {
        if self.items.iter().any(|i| i.id == a.id) {
            return;
        }
        self.next_id = self.next_id.max(a.id + 1);
        self.items.push(a);
    }

    pub fn get(&self, id: u64) -> Option<&Annotation> {
        self.items.iter().find(|i| i.id == id)
    }

    pub fn on_page(&self, page: i32) -> impl Iterator<Item = &Annotation> {
        self.items.iter().filter(move |i| i.page == page)
    }

    pub fn hit_test(&self, page: i32, nx: f32, ny: f32, tol_x: f32, tol_y: f32) -> Option<u64> {
        let mut candidates: Vec<&Annotation> =
            self.items.iter().filter(|i| i.page == page).collect();
        candidates.sort_by(|a, b| {
            kind_rank(a.kind)
                .cmp(&kind_rank(b.kind))
                .then_with(|| b.id.cmp(&a.id))
        });
        candidates.into_iter().find_map(|item| {
            let rects = item.norm_rects();
            if rects.iter().any(|r| r.contains(nx, ny, tol_x, tol_y)) {
                return Some(item.id);
            }
            let badge = matches!(item.kind, AnnotKind::Note)
                && bounding_norm_rect(&rects).is_some_and(|norm| {
                    (nx - norm.x1).abs() <= tol_x && (ny - norm.y0).abs() <= tol_y
                });
            badge.then_some(item.id)
        })
    }

    pub fn sorted(&self) -> Vec<&Annotation> {
        let mut items: Vec<&Annotation> = self.items.iter().collect();
        items.sort_by(|a, b| {
            a.page.cmp(&b.page).then_with(|| {
                let a_norm = a.norm_rect().unwrap_or(ZERO_RECT);
                let b_norm = b.norm_rect().unwrap_or(ZERO_RECT);
                a_norm
                    .y0
                    .total_cmp(&b_norm.y0)
                    .then_with(|| a_norm.x0.total_cmp(&b_norm.x0))
                    .then_with(|| a.id.cmp(&b.id))
            })
        });
        items
    }

    pub fn filtered(&self, q: &str) -> Vec<&Annotation> {
        let needle = q.trim().to_lowercase();
        if needle.is_empty() {
            return self.sorted();
        }
        self.sorted()
            .into_iter()
            .filter(|a| {
                a.quote.to_lowercase().contains(&needle)
                    || a.note.to_lowercase().contains(&needle)
                    || a.color.to_lowercase().contains(&needle)
                    || format!("p{}", a.page + 1).contains(&needle)
            })
            .collect()
    }

    pub fn to_markdown(&self) -> String {
        let title = if self.title.trim().is_empty() {
            "document"
        } else {
            self.title.trim()
        };
        let mut out = format!("# Annotations: {title}\n");
        let mut last_page = None;
        for item in self.sorted() {
            if last_page != Some(item.page) {
                out.push_str(&format!("\n## Page {}\n", item.page + 1));
                last_page = Some(item.page);
            }
            let color = item.highlight_color().name();
            let tag = match (item.kind, item.style) {
                (AnnotKind::Note, _) => "NOTE",
                (AnnotKind::Highlight, AnnotStyle::Highlight) => "HL",
                (AnnotKind::Highlight, AnnotStyle::Underline) => "UL",
            };
            let by = if item.is_agent() {
                format!(" (by {})", item.author)
            } else {
                String::new()
            };
            match item.kind {
                AnnotKind::Highlight => {
                    if item.note.is_empty() {
                        let quote = if item.quote.is_empty() {
                            "(region)"
                        } else {
                            item.quote.as_str()
                        };
                        out.push_str(&format!("- **{tag} {color}**{by} > {quote}\n"));
                    } else {
                        out.push_str(&format!("- **{tag} {color}**{by} {}\n", item.note));
                        if !item.quote.is_empty() {
                            out.push_str(&format!("  > {}\n", item.quote));
                        }
                    }
                }
                AnnotKind::Note => {
                    out.push_str(&format!("- **{tag} {color}**{by} {}\n", item.note));
                    if !item.quote.is_empty() {
                        out.push_str(&format!("  > {}\n", item.quote));
                    }
                }
            }
        }
        out
    }
}

const ZERO_RECT: NormRect = NormRect {
    x0: 0.0,
    y0: 0.0,
    x1: 0.0,
    y1: 0.0,
};

fn kind_rank(kind: AnnotKind) -> u8 {
    match kind {
        AnnotKind::Note => 0,
        AnnotKind::Highlight => 1,
    }
}

fn empty_store() -> AnnotationStore {
    AnnotationStore {
        version: STORE_VERSION,
        next_id: 1,
        ..Default::default()
    }
}

fn read_only_store(version: u32) -> AnnotationStore {
    AnnotationStore {
        version,
        next_id: 1,
        read_only: true,
        ..Default::default()
    }
}

fn normalize_store(store: &mut AnnotationStore) {
    store.version = STORE_VERSION;
    store.title = term_text::sanitize(&store.title, MAX_TITLE_CHARS);
    let items = std::mem::take(&mut store.items);
    for mut item in items {
        if item.page < 0 {
            continue;
        }
        let lines = sanitize_rect_arrays(&item.rects);
        match bounding_norm_rect(&lines) {
            Some(union) => {
                item.rects = lines.iter().copied().map(rect_to_array).collect();
                item.rect = rect_to_array(union);
            }
            None => {
                item.rects.clear();
                let Some(norm) = item.norm_rect() else {
                    continue;
                };
                if matches!(item.kind, AnnotKind::Highlight) && norm.is_point() {
                    continue;
                }
                item.rect = rect_to_array(norm);
            }
        }
        item.color = item.highlight_color().name().to_string();
        item.quote = clean_quote(&item.quote);
        item.note = clean_note(&item.note);
        store.items.push(item);
    }
    store.next_id = store
        .next_id
        .max(store.items.iter().map(|i| i.id).max().unwrap_or(0) + 1)
        .max(1);
}

fn normalize_layer(store: &mut AnnotationStore, layer: &str) {
    normalize_store(store);
    let agent = layer != HUMAN_LAYER;
    let author = if agent {
        layer.to_string()
    } else {
        HUMAN_LAYER.to_string()
    };
    for item in &mut store.items {
        item.author = author.clone();
        item.batch = if agent {
            item.batch
                .take()
                .map(|batch| term_text::sanitize(&batch, MAX_BATCH_CHARS))
                .filter(|batch| !batch.is_empty())
        } else {
            None
        };
    }
}

fn quarantine(path: &Path) -> Option<PathBuf> {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("annotations");
    let mut dest = path.with_file_name(format!("{stem}.corrupt-{}.json", now_ms()));
    let mut n = 1;
    while dest.exists() {
        dest = path.with_file_name(format!("{stem}.corrupt-{}-{n}.json", now_ms()));
        n += 1;
    }
    fs::rename(path, &dest).ok().map(|_| dest)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

const MAX_TMP_ATTEMPTS: u32 = 16;

#[cfg(unix)]
struct FileLock {
    file: fs::File,
}

#[cfg(unix)]
impl FileLock {
    fn acquire(path: &Path) -> Result<Self> {
        let file = open_lock_file(path)?;
        let fd = std::os::unix::io::AsRawFd::as_raw_fd(&file);
        loop {
            let rc = unsafe { libc::flock(fd, libc::LOCK_EX) };
            if rc == 0 {
                break;
            }
            let err = std::io::Error::last_os_error();
            if err.kind() != std::io::ErrorKind::Interrupted {
                return Err(err).with_context(|| format!("could not lock {}", path.display()));
            }
        }
        Ok(Self { file })
    }
}

#[cfg(unix)]
impl Drop for FileLock {
    fn drop(&mut self) {
        let fd = std::os::unix::io::AsRawFd::as_raw_fd(&self.file);
        unsafe {
            libc::flock(fd, libc::LOCK_UN);
        }
    }
}

#[cfg(unix)]
fn open_lock_file(path: &Path) -> Result<fs::File> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("could not open lock file {}", path.display()))?;
    file.set_permissions(fs::Permissions::from_mode(0o600))?;
    Ok(file)
}

#[cfg(not(unix))]
struct FileLock;

#[cfg(not(unix))]
impl FileLock {
    fn acquire(_path: &Path) -> Result<Self> {
        Ok(Self)
    }
}

fn write_atomic(dest: &Path, bytes: &[u8]) -> Result<()> {
    let name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("annotations.json");
    let pid = std::process::id();
    let mut last_err = None;
    for attempt in 0..MAX_TMP_ATTEMPTS {
        let tmp = dest.with_file_name(format!("{name}.tmp.{pid}.{attempt}"));
        let mut file = match open_private_exclusive(&tmp) {
            Ok(file) => file,
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                last_err = Some(err);
                continue;
            }
            Err(err) => {
                return Err(err)
                    .with_context(|| format!("could not create temporary file {}", tmp.display()));
            }
        };
        let result = (|| -> Result<()> {
            file.write_all(bytes)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&tmp, dest)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        return result;
    }
    bail!(
        "could not create a temporary annotations file in {} after {MAX_TMP_ATTEMPTS} attempts: {}",
        dest.display(),
        last_err
            .map(|e| e.to_string())
            .unwrap_or_else(|| "unknown error".to_string())
    )
}

fn open_private_exclusive(path: &Path) -> std::io::Result<fs::File> {
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let file = opts.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hoja-annot-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> NormRect {
        NormRect::new_clamped(x0, y0, x1, y1).expect("valid rect")
    }

    fn point(x: f32, y: f32) -> NormRect {
        rect(x, y, x, y)
    }

    #[test]
    fn add_ids_monotonic() {
        let mut store = AnnotationStore::new("Doc", 3);
        let first = store.add(
            0,
            AnnotKind::Highlight,
            HighlightColor::Amber,
            rect(0.1, 0.1, 0.5, 0.2),
            "quote one",
            "",
            1,
        );
        let second = store.add(
            1,
            AnnotKind::Note,
            HighlightColor::Sky,
            point(0.4, 0.5),
            "",
            "note one",
            2,
        );
        let third = store.add(
            2,
            AnnotKind::Highlight,
            HighlightColor::Mint,
            rect(0.2, 0.2, 0.6, 0.3),
            "quote two",
            "",
            3,
        );
        assert_eq!((first, second, third), (1, 2, 3));
        assert_eq!(store.items[0].id, 1);
        assert_eq!(store.items[0].created_ms, 1);
        assert_eq!(store.items[0].updated_ms, 1);
        store.remove(second);
        let fourth = store.add(
            0,
            AnnotKind::Highlight,
            HighlightColor::Rose,
            rect(0.3, 0.3, 0.7, 0.4),
            "",
            "",
            4,
        );
        assert_eq!(fourth, 4);
    }

    #[test]
    fn roundtrip_json() {
        let dir = temp_dir("roundtrip");
        let mut store = AnnotationStore::new("Round Trip", 2);
        store.add(
            0,
            AnnotKind::Highlight,
            HighlightColor::Mint,
            rect(0.1, 0.2, 0.3, 0.4),
            "hello world",
            "",
            10,
        );
        store.add(
            1,
            AnnotKind::Note,
            HighlightColor::Rose,
            point(0.5, 0.6),
            "anchor",
            "careful here",
            20,
        );
        save(&dir, "doc-key", &mut store).expect("save");
        let (loaded, warning) = load(&dir, "doc-key");
        assert!(warning.is_none());
        assert_eq!(loaded.version, STORE_VERSION);
        assert_eq!(loaded.title, "Round Trip");
        assert_eq!(loaded.page_count, 2);
        assert_eq!(loaded.items.len(), 2);
        assert_eq!(loaded.items, store.items);
        assert_eq!(loaded.get(2).map(|a| a.note.as_str()), Some("careful here"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_file_quarantined_not_overwritten() {
        let dir = temp_dir("corrupt");
        let path = store_path(&dir, "doc-key");
        fs::create_dir_all(&dir).expect("dir");
        fs::write(&path, b"{not json").expect("write corrupt");
        let (store, warning) = load(&dir, "doc-key");
        assert_eq!(warning.as_deref(), Some("corrupt annotations quarantined"));
        assert!(store.items.is_empty());
        assert_eq!(store.version, STORE_VERSION);
        assert!(!path.exists());
        let quarantined: Vec<PathBuf> = fs::read_dir(&dir)
            .expect("read dir")
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.contains(".corrupt-"))
                    .unwrap_or(false)
            })
            .collect();
        assert_eq!(quarantined.len(), 1);
        assert_eq!(
            fs::read_to_string(&quarantined[0]).expect("quarantine content"),
            "{not json"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn newer_version_read_only_refuses_save() {
        let dir = temp_dir("newer");
        let path = store_path(&dir, "doc-key");
        fs::create_dir_all(&dir).expect("dir");
        let raw = format!(
            "{{\"version\":{},\"title\":\"future\",\"page_count\":1,\"items\":[]}}",
            STORE_VERSION + 5
        );
        fs::write(&path, &raw).expect("write future");
        let (mut store, warning) = load(&dir, "doc-key");
        assert!(store.read_only);
        assert_eq!(store.version, STORE_VERSION + 5);
        let warning = warning.expect("warning");
        assert!(warning.contains("newer than supported"));
        assert!(warning.contains("read-only"));
        let err = save(&dir, "doc-key", &mut store).expect_err("save must fail");
        assert!(err.to_string().contains("read-only"));
        assert_eq!(fs::read_to_string(&path).expect("untouched"), raw);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rect_validation_drops_nan_and_zero_area_highlight_keeps_point_note() {
        let mut store = empty_store();
        store.items = vec![
            Annotation {
                id: 1,
                page: 0,
                kind: AnnotKind::Highlight,
                color: "amber".into(),
                rect: [f32::NAN, 0.1, 0.4, 0.5],
                rects: Vec::new(),
                quote: "nan".into(),
                note: String::new(),
                created_ms: 1,
                updated_ms: 1,
                style: AnnotStyle::Highlight,
                author: HUMAN_LAYER.to_string(),
                batch: None,
            },
            Annotation {
                id: 2,
                page: 0,
                kind: AnnotKind::Highlight,
                color: "mint".into(),
                rect: [0.3, 0.3, 0.3, 0.3],
                rects: Vec::new(),
                quote: "zero area".into(),
                note: String::new(),
                created_ms: 1,
                updated_ms: 1,
                style: AnnotStyle::Highlight,
                author: HUMAN_LAYER.to_string(),
                batch: None,
            },
            Annotation {
                id: 3,
                page: 0,
                kind: AnnotKind::Note,
                color: "SKY".into(),
                rect: [0.6, 0.4, 0.6, 0.4],
                rects: Vec::new(),
                quote: String::new(),
                note: "point note".into(),
                created_ms: 1,
                updated_ms: 1,
                style: AnnotStyle::Highlight,
                author: HUMAN_LAYER.to_string(),
                batch: None,
            },
            Annotation {
                id: 4,
                page: -1,
                kind: AnnotKind::Highlight,
                color: "rose".into(),
                rect: [0.1, 0.1, 0.5, 0.5],
                rects: Vec::new(),
                quote: "negative page".into(),
                note: String::new(),
                created_ms: 1,
                updated_ms: 1,
                style: AnnotStyle::Highlight,
                author: HUMAN_LAYER.to_string(),
                batch: None,
            },
            Annotation {
                id: 5,
                page: 0,
                kind: AnnotKind::Highlight,
                color: "rose".into(),
                rect: [0.8, 0.7, 0.2, 0.1],
                rects: Vec::new(),
                quote: "reversed".into(),
                note: String::new(),
                created_ms: 1,
                updated_ms: 1,
                style: AnnotStyle::Highlight,
                author: HUMAN_LAYER.to_string(),
                batch: None,
            },
        ];
        normalize_store(&mut store);
        let ids: Vec<u64> = store.items.iter().map(|i| i.id).collect();
        assert_eq!(ids, vec![3, 5]);
        assert_eq!(store.items[0].color, "sky");
        assert_eq!(store.items[1].color, "rose");
        assert_eq!(store.items[1].rect, [0.2, 0.1, 0.8, 0.7]);
        assert!(store.items[0].norm_rect().expect("note rect").is_point());

        let dir = temp_dir("rectjson");
        let raw = r#"{"version":1,"title":"t","page_count":2,"items":[
{"id":1,"page":0,"kind":"highlight","color":"amber","rect":[0.5,0.5,0.5,0.5],"quote":"zoom","note":"","created_ms":1,"updated_ms":1},
{"id":2,"page":0,"kind":"note","color":"sky","rect":[0.5,0.5,0.5,0.5],"quote":"","note":"pin","created_ms":1,"updated_ms":1},
{"id":3,"page":5,"kind":"highlight","color":"mint","rect":[0.1,0.1,0.2,0.2],"quote":"past page count","note":"","created_ms":1,"updated_ms":1}
]}"#;
        fs::write(store_path(&dir, "doc-key"), raw).expect("write json");
        let (loaded, warning) = load(&dir, "doc-key");
        assert!(warning.is_none());
        let ids: Vec<u64> = loaded.items.iter().map(|i| i.id).collect();
        assert_eq!(ids, vec![2, 3]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn hit_test_prefers_notes_then_newest() {
        let mut store = AnnotationStore::new("Doc", 2);
        let highlight = store.add(
            0,
            AnnotKind::Highlight,
            HighlightColor::Amber,
            rect(0.0, 0.0, 1.0, 1.0),
            "wide",
            "",
            1,
        );
        let older = store.add(
            0,
            AnnotKind::Note,
            HighlightColor::Mint,
            point(0.5, 0.5),
            "",
            "older",
            2,
        );
        let newer = store.add(
            0,
            AnnotKind::Note,
            HighlightColor::Sky,
            point(0.5, 0.5),
            "",
            "newer",
            3,
        );
        assert_eq!(store.hit_test(0, 0.5, 0.5, 0.02, 0.02), Some(newer));
        assert_eq!(store.hit_test(0, 0.9, 0.9, 0.02, 0.02), Some(highlight));
        assert_eq!(store.hit_test(0, 0.5, 0.5, 0.0, 0.0), Some(newer));
        assert_eq!(store.hit_test(1, 0.5, 0.5, 0.02, 0.02), None);
        assert_ne!(older, newer);
    }

    #[test]
    fn filter_and_sort() {
        let mut store = AnnotationStore::new("Doc", 3);
        store.add(
            2,
            AnnotKind::Highlight,
            HighlightColor::Rose,
            rect(0.1, 0.1, 0.2, 0.2),
            "third page",
            "",
            1,
        );
        store.add(
            0,
            AnnotKind::Highlight,
            HighlightColor::Mint,
            rect(0.5, 0.6, 0.7, 0.8),
            "second on page",
            "",
            2,
        );
        store.add(
            0,
            AnnotKind::Highlight,
            HighlightColor::Amber,
            rect(0.2, 0.3, 0.4, 0.4),
            "first on page",
            "",
            3,
        );
        store.add(
            1,
            AnnotKind::Note,
            HighlightColor::Sky,
            point(0.9, 0.9),
            "",
            "REMEMBER the appendix",
            4,
        );
        let sorted = store.sorted();
        let labels: Vec<&str> = sorted
            .iter()
            .map(|a| {
                if a.quote.is_empty() {
                    a.note.as_str()
                } else {
                    a.quote.as_str()
                }
            })
            .collect();
        assert_eq!(
            labels,
            vec![
                "first on page",
                "second on page",
                "REMEMBER the appendix",
                "third page"
            ]
        );
        let by_text: Vec<&str> = store
            .filtered("appendix")
            .iter()
            .map(|a| a.note.as_str())
            .collect();
        assert_eq!(by_text, vec!["REMEMBER the appendix"]);
        assert_eq!(store.filtered("p1").len(), 2);
        assert_eq!(store.filtered("p3").len(), 1);
        assert_eq!(store.filtered("SKY").len(), 1);
        assert_eq!(store.filtered("").len(), 4);
    }

    #[test]
    fn markdown_export_shape_no_em_dash() {
        let dir = temp_dir("markdown");
        let mut store = AnnotationStore::new("Shape Test", 2);
        store.add(
            0,
            AnnotKind::Highlight,
            HighlightColor::Amber,
            rect(0.1, 0.1, 0.3, 0.2),
            "first quote",
            "",
            1,
        );
        store.add(
            0,
            AnnotKind::Note,
            HighlightColor::Sky,
            point(0.4, 0.4),
            "note quote",
            "note body",
            2,
        );
        store.add(
            1,
            AnnotKind::Highlight,
            HighlightColor::Rose,
            rect(0.5, 0.5, 0.6, 0.6),
            "",
            "",
            3,
        );
        let md = store.to_markdown();
        assert!(md.starts_with("# Annotations: Shape Test\n"));
        assert!(md.contains("## Page 1\n"));
        assert!(md.contains("## Page 2\n"));
        assert!(md.contains("- **HL amber** > first quote\n"));
        assert!(md.contains("- **NOTE sky** note body\n  > note quote\n"));
        assert!(md.contains("- **HL rose** > (region)\n"));
        assert!(!md.contains('\u{2014}'));
        assert!(!md.contains('\u{2013}'));
        let path = write_markdown_export(&dir, "doc-key", &store).expect("export");
        assert_eq!(path, markdown_export_path(&dir, "doc-key"));
        assert_eq!(fs::read_to_string(&path).expect("read md"), md);
        assert!(md.len() < MAX_CLIPBOARD_MD_BYTES);
        let empty = AnnotationStore::default().to_markdown();
        assert!(empty.starts_with("# Annotations: document\n"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn quote_note_sanitized_and_capped() {
        let dirty_quote = format!("\x1b[31mred\x1b[0m {}\u{202e}evil", "q".repeat(3000));
        let dirty_note = format!("line one\nline two\u{200f} {}", "n".repeat(5000));
        let quote = clean_quote(&dirty_quote);
        let note = clean_note(&dirty_note);
        assert!(!quote.contains('\u{1b}'));
        assert!(!quote.contains('\u{202e}'));
        assert!(quote.chars().count() <= MAX_QUOTE_CHARS);
        assert!(quote.starts_with("red "));
        assert!(!note.contains('\u{200f}'));
        assert!(!note.contains('\n'));
        assert!(note.chars().count() <= MAX_NOTE_CHARS);
        assert!(note.starts_with("line one line two"));

        let mut store = AnnotationStore::new("Doc", 1);
        let id = store.add(
            0,
            AnnotKind::Highlight,
            HighlightColor::Mint,
            rect(0.1, 0.1, 0.2, 0.2),
            &dirty_quote,
            &dirty_note,
            1,
        );
        let item = store.get(id).expect("item");
        assert_eq!(item.quote, quote);
        assert_eq!(item.note, note);
    }

    #[test]
    fn title_stored_not_doc_key() {
        let dir = temp_dir("title");
        let doc_key = "/private/secret/papers/attention-is-all-you-need.pdf";
        let mut store = AnnotationStore::new("Attention", 1);
        save(&dir, doc_key, &mut store).expect("save");
        let path = store_path(&dir, doc_key);
        let raw = fs::read_to_string(&path).expect("read store");
        assert!(!raw.contains(doc_key));
        assert!(!raw.contains("attention-is-all-you-need"));
        assert!(raw.contains("\"title\": \"Attention\""));
        assert_eq!(doc_hash(doc_key), doc_hash(doc_key));
        assert_eq!(doc_hash(doc_key).len(), 16);
        assert_ne!(doc_hash(doc_key), doc_hash("other"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn future_incompatible_schema_preserved_read_only_not_quarantined() {
        let dir = temp_dir("future");
        let path = store_path(&dir, "doc-key");
        fs::create_dir_all(&dir).expect("dir");
        let raw = "{\"version\": 99, \"future_field\": [1,2,3]}";
        fs::write(&path, raw).expect("write future");
        let (mut store, warning) = load(&dir, "doc-key");
        assert!(store.read_only);
        assert_eq!(store.version, 99);
        assert!(store.items.is_empty());
        let expected = format!(
            "annotations version 99 is newer than supported ({STORE_VERSION}); opened read-only"
        );
        assert_eq!(warning.as_deref(), Some(expected.as_str()));
        assert_eq!(fs::read_to_string(&path).expect("untouched"), raw);
        let quarantined = fs::read_dir(&dir)
            .expect("read dir")
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".corrupt-"))
            .count();
        assert_eq!(quarantined, 0);
        let err = save(&dir, "doc-key", &mut store).expect_err("save must fail");
        assert!(err.to_string().contains("read-only"));
        assert_eq!(fs::read_to_string(&path).expect("still untouched"), raw);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn delete_add_undo_does_not_clobber_new_item() {
        let mut store = AnnotationStore::new("Doc", 1);
        let a_id = store.add(
            0,
            AnnotKind::Highlight,
            HighlightColor::Amber,
            rect(0.1, 0.1, 0.2, 0.2),
            "A quote",
            "",
            1,
        );
        let a = store.remove(a_id).expect("removed A");
        let b_id = store.add(
            0,
            AnnotKind::Note,
            HighlightColor::Sky,
            point(0.5, 0.5),
            "",
            "B note",
            2,
        );
        assert_ne!(a_id, b_id);
        assert!(b_id > a_id);
        store.restore(a.clone());
        assert_eq!(store.items.len(), 2);
        assert_eq!(store.get(a_id).map(|i| i.quote.as_str()), Some("A quote"));
        assert_eq!(store.get(b_id).map(|i| i.note.as_str()), Some("B note"));
        store.restore(Annotation {
            id: b_id,
            quote: "clobber".to_string(),
            ..a.clone()
        });
        assert_eq!(store.items.len(), 2);
        assert_eq!(store.get(b_id).map(|i| i.note.as_str()), Some("B note"));
        assert_eq!(store.next_id, b_id + 1);

        let dir = temp_dir("undo-persist");
        save(&dir, "doc-key", &mut store).expect("save");
        let (mut loaded, warning) = load(&dir, "doc-key");
        assert!(warning.is_none());
        assert_eq!(loaded.items.len(), 2);
        let c_id = loaded.add(
            0,
            AnnotKind::Highlight,
            HighlightColor::Mint,
            rect(0.6, 0.6, 0.7, 0.7),
            "C quote",
            "",
            3,
        );
        assert!(c_id > b_id);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_rejects_payload_over_max_store_bytes() {
        let dir = temp_dir("oversize");
        let mut store = AnnotationStore::new("Big", 1);
        store.items.push(Annotation {
            id: 1,
            page: 0,
            kind: AnnotKind::Note,
            color: "amber".to_string(),
            rect: [0.1, 0.1, 0.1, 0.1],
            rects: Vec::new(),
            quote: String::new(),
            note: "x".repeat(MAX_STORE_BYTES as usize + 1024),
            created_ms: 1,
            updated_ms: 1,
            style: AnnotStyle::Highlight,
            author: HUMAN_LAYER.to_string(),
            batch: None,
        });
        let err = save(&dir, "doc-key", &mut store).expect_err("over cap must fail");
        assert!(err.to_string().contains("8 MiB"));
        assert!(!store_path(&dir, "doc-key").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn highlight_with_note_exports_both_quote_and_note() {
        let mut store = AnnotationStore::new("Doc", 1);
        store.add(
            0,
            AnnotKind::Highlight,
            HighlightColor::Mint,
            rect(0.1, 0.1, 0.3, 0.2),
            "quoted text",
            "my note",
            1,
        );
        store.add(
            0,
            AnnotKind::Highlight,
            HighlightColor::Rose,
            rect(0.4, 0.4, 0.5, 0.5),
            "",
            "only note",
            2,
        );
        let md = store.to_markdown();
        assert!(
            md.contains("- **HL mint** my note\n  > quoted text\n"),
            "{md:?}"
        );
        assert!(md.contains("- **HL rose** only note\n"), "{md:?}");
        assert!(!md.contains('\u{2014}'));
        assert!(!md.contains('\u{2013}'));
    }

    #[test]
    fn concurrent_external_save_rejected_without_overwriting() {
        let dir = temp_dir("concurrent");
        let mut first = AnnotationStore::new("Doc", 1);
        save(&dir, "doc-key", &mut first).expect("initial save");

        let (mut reader_a, warn_a) = load(&dir, "doc-key");
        let (mut reader_b, warn_b) = load(&dir, "doc-key");
        assert!(warn_a.is_none());
        assert!(warn_b.is_none());
        assert!(reader_a.disk_fingerprint.is_some());
        assert_eq!(reader_a.disk_fingerprint, reader_b.disk_fingerprint);
        let fingerprint_before = reader_a.disk_fingerprint;

        reader_b.add(
            0,
            AnnotKind::Note,
            HighlightColor::Sky,
            point(0.5, 0.5),
            "",
            "from B",
            5,
        );
        save(&dir, "doc-key", &mut reader_b).expect("B saves");
        let fingerprint_after_b = reader_b.disk_fingerprint;

        reader_a.add(
            0,
            AnnotKind::Highlight,
            HighlightColor::Amber,
            rect(0.1, 0.1, 0.2, 0.2),
            "from A",
            "",
            6,
        );
        let err = save(&dir, "doc-key", &mut reader_a).expect_err("stale save must fail");
        assert!(err.to_string().contains("another window"), "{err}");
        assert_eq!(reader_a.disk_fingerprint, fingerprint_before);
        assert_ne!(reader_a.disk_fingerprint, fingerprint_after_b);
        assert_ne!(fingerprint_before, fingerprint_after_b);

        let (disk, warning) = load(&dir, "doc-key");
        assert!(warning.is_none());
        assert_eq!(disk.items.len(), 1);
        assert_eq!(disk.items[0].note, "from B");
        assert!(
            disk.items.iter().all(|i| i.quote != "from A"),
            "reader A must not overwrite reader B"
        );
        assert_eq!(disk.disk_fingerprint, fingerprint_after_b);

        let lock_path = dir.join(format!("{}.lock", doc_hash("doc-key")));
        assert!(lock_path.exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&lock_path)
                .expect("lock meta")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
        let leftovers: Vec<String> = fs::read_dir(&dir)
            .expect("read dir")
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.contains(".tmp."))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");

        let (mut reloaded, warning) = load(&dir, "doc-key");
        assert!(warning.is_none());
        save(&dir, "doc-key", &mut reloaded).expect("reloaded save");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn file_mode_0600() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("mode");
        let mut store = AnnotationStore::new("Perms", 1);
        save(&dir, "doc-key", &mut store).expect("save");
        let json_mode = fs::metadata(store_path(&dir, "doc-key"))
            .expect("json meta")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(json_mode, 0o600);
        let md = write_markdown_export(&dir, "doc-key", &store).expect("export");
        let md_mode = fs::metadata(&md).expect("md meta").permissions().mode() & 0o777;
        assert_eq!(md_mode, 0o600);
        let leftovers: Vec<String> = fs::read_dir(&dir)
            .expect("read dir")
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.contains(".tmp."))
            .collect();
        assert!(leftovers.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn multiline_rects_roundtrip_and_hit_test() {
        let dir = temp_dir("multiline");
        let mut store = AnnotationStore::new("Multi", 1);
        let first = rect(0.10, 0.30, 0.75, 0.32);
        let second = rect(0.12, 0.36, 0.80, 0.38);
        let lines = vec![first, second];
        let id = store.add_with_rects(
            0,
            AnnotKind::Highlight,
            HighlightColor::Amber,
            rect(0.10, 0.30, 0.80, 0.38),
            lines.clone(),
            "line one line two",
            "",
            5,
        );
        let item = store.get(id).expect("item");
        assert_eq!(item.norm_rects(), lines);
        assert_eq!(item.rect, [0.10, 0.30, 0.80, 0.38]);
        assert_eq!(store.hit_test(0, 0.40, 0.31, 0.005, 0.005), Some(id));
        assert_eq!(store.hit_test(0, 0.40, 0.37, 0.005, 0.005), Some(id));
        assert_eq!(store.hit_test(0, 0.40, 0.34, 0.005, 0.005), None);
        assert_eq!(store.hit_test(0, 0.95, 0.31, 0.005, 0.005), None);

        save(&dir, "doc-key", &mut store).expect("save");
        let (loaded, warning) = load(&dir, "doc-key");
        assert!(warning.is_none());
        let loaded_item = loaded.get(id).expect("loaded item");
        assert_eq!(loaded_item.norm_rects(), lines);
        assert_eq!(loaded_item.rect, [0.10, 0.30, 0.80, 0.38]);
        assert_eq!(loaded.hit_test(0, 0.40, 0.37, 0.005, 0.005), Some(id));
        let raw = fs::read_to_string(store_path(&dir, "doc-key")).expect("read json");
        assert!(raw.contains("\"rects\""));

        let legacy = r#"{"version":1,"title":"legacy","page_count":1,"items":[
{"id":1,"page":0,"kind":"highlight","color":"mint","rect":[0.2,0.2,0.3,0.3],"quote":"legacy","note":"","created_ms":1,"updated_ms":1}
]}"#;
        fs::write(store_path(&dir, "legacy"), legacy).expect("write legacy");
        let (legacy_store, warning) = load(&dir, "legacy");
        assert!(warning.is_none());
        let legacy_item = legacy_store.get(1).expect("legacy item");
        assert!(legacy_item.rects.is_empty());
        assert_eq!(legacy_item.norm_rects(), vec![rect(0.2, 0.2, 0.3, 0.3)]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_color_persists() {
        let dir = temp_dir("update-color");
        let mut store = AnnotationStore::new("Doc", 1);
        let id = store.add(
            0,
            AnnotKind::Highlight,
            HighlightColor::Amber,
            rect(0.1, 0.1, 0.3, 0.2),
            "quote",
            "",
            10,
        );
        assert!(store.update_color(id, HighlightColor::Rose, 20));
        let item = store.get(id).expect("item");
        assert_eq!(item.color, "rose");
        assert_eq!(item.created_ms, 10);
        assert_eq!(item.updated_ms, 20);
        assert!(!store.update_color(id + 99, HighlightColor::Sky, 30));

        save(&dir, "doc-key", &mut store).expect("save");
        let (loaded, warning) = load(&dir, "doc-key");
        assert!(warning.is_none());
        assert_eq!(loaded.get(id).map(|a| a.color.as_str()), Some("rose"));
        assert_eq!(loaded.get(id).map(|a| a.updated_ms), Some(20));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn normalize_store_sanitizes_multiline_rects() {
        let mut store = empty_store();
        store.items = vec![Annotation {
            id: 1,
            page: 0,
            kind: AnnotKind::Highlight,
            color: "amber".into(),
            rect: [f32::NAN, 0.0, 0.0, 0.0],
            rects: vec![
                [0.1, 0.2, 0.4, 0.24],
                [f32::NAN, 0.3, 0.5, 0.4],
                [0.6, 0.5, 0.6, 0.5],
                [0.7, 0.6, 0.2, 0.5],
            ],
            quote: "multi".into(),
            note: String::new(),
            created_ms: 1,
            updated_ms: 1,
            style: AnnotStyle::Highlight,
            author: HUMAN_LAYER.to_string(),
            batch: None,
        }];
        normalize_store(&mut store);
        assert_eq!(store.items.len(), 1);
        let item = &store.items[0];
        assert_eq!(item.rects.len(), 2, "{:?}", item.rects);
        assert_eq!(item.rect, [0.1, 0.2, 0.7, 0.6]);
        assert_eq!(store.items[0].norm_rects().len(), 2);
    }

    #[test]
    fn v1_file_loads_into_v2_with_defaults() {
        let dir = temp_dir("v1-defaults");
        fs::create_dir_all(&dir).expect("dir");
        let path = store_path(&dir, "doc-key");
        let raw = r#"{"version":1,"title":"old","page_count":1,"items":[
{"id":1,"page":0,"kind":"highlight","color":"amber","rect":[0.1,0.1,0.2,0.2],"quote":"q","note":"","created_ms":1,"updated_ms":1}
]}"#;
        fs::write(&path, raw).expect("write v1");
        let (mut store, warning) = load(&dir, "doc-key");
        assert!(warning.is_none());
        assert_eq!(store.version, STORE_VERSION);
        assert_eq!(store.version, 2);
        let item = store.get(1).expect("item");
        assert_eq!(item.style, AnnotStyle::Highlight);
        assert_eq!(item.author, HUMAN_LAYER);
        assert!(item.batch.is_none());
        assert!(!item.is_agent());
        save(&dir, "doc-key", &mut store).expect("save as v2");
        let upgraded = fs::read_to_string(&path).expect("read upgraded");
        assert!(upgraded.contains("\"version\": 2"), "{upgraded}");
        let (reloaded, warning) = load(&dir, "doc-key");
        assert!(warning.is_none());
        assert_eq!(reloaded.items, store.items);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn v2_rejects_v3_future_schema_read_only() {
        let dir = temp_dir("v3-future");
        fs::create_dir_all(&dir).expect("dir");
        let path = store_path(&dir, "doc-key");
        let raw = r#"{"version":3,"title":"future","page_count":1,"items":[]}"#;
        fs::write(&path, raw).expect("write v3");
        let (mut store, warning) = load(&dir, "doc-key");
        assert!(store.read_only);
        assert_eq!(store.version, 3);
        let warning = warning.expect("warning");
        assert!(warning.contains("newer than supported (2)"), "{warning}");
        let err = save(&dir, "doc-key", &mut store).expect_err("save refused");
        assert!(err.to_string().contains("read-only"), "{err}");
        let err = transact_layer(&dir, "doc-key", HUMAN_LAYER, |s| Ok(s.items.len()))
            .expect_err("transact refused");
        assert!(err.to_string().contains("newer than supported"), "{err}");
        assert_eq!(fs::read_to_string(&path).expect("untouched"), raw);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn validate_agent_author_rejects_human_and_bad_chars() {
        assert_eq!(validate_agent_author(" fx ").expect("trimmed"), "fx");
        assert_eq!(
            validate_agent_author("agent:codex").expect("prefix stripped"),
            "codex"
        );
        assert_eq!(validate_agent_author("a").expect("single"), "a");
        assert_eq!(
            validate_agent_author("agent_1").expect("underscore digit"),
            "agent_1"
        );
        let err = validate_agent_author("human").expect_err("human rejected");
        assert!(err.to_string().contains("cannot write as 'human'"), "{err}");
        let err = validate_agent_author("agent:human").expect_err("prefixed human");
        assert!(err.to_string().contains("cannot write as 'human'"), "{err}");
        assert!(validate_agent_author("").is_err());
        assert!(validate_agent_author("   ").is_err());
        let long = "x".repeat(MAX_AGENT_CHARS + 1);
        for bad in [
            "9lives",
            "-fx",
            "fx bot",
            "fx.bot",
            "fx/bot",
            "fx;rm",
            long.as_str(),
        ] {
            assert!(validate_agent_author(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn sidecar_agent_layers_isolated_from_human_store() {
        let dir = temp_dir("sidecar");
        let (human_id, human) = transact_layer(&dir, "doc-key", HUMAN_LAYER, |store| {
            store.title = "Doc".to_string();
            store.page_count = 2;
            Ok(store.add(
                0,
                AnnotKind::Highlight,
                HighlightColor::Amber,
                rect(0.1, 0.1, 0.2, 0.2),
                "human quote",
                "",
                1,
            ))
        })
        .expect("human transact");
        assert_eq!(human.items.len(), 1);
        assert_eq!(
            human.get(human_id).map(|i| i.author.as_str()),
            Some(HUMAN_LAYER)
        );

        let (agent_id, agent) = transact_layer(&dir, "doc-key", "fx", |store| {
            store.title = "Doc".to_string();
            store.page_count = 2;
            Ok(store.add_styled(
                1,
                AnnotKind::Highlight,
                AnnotStyle::Underline,
                HighlightColor::Sky,
                rect(0.3, 0.3, 0.4, 0.4),
                Vec::new(),
                "agent quote",
                "agent note",
                "fx",
                Some("b1"),
                2,
            ))
        })
        .expect("agent transact");
        let item = agent.get(agent_id).expect("agent item");
        assert_eq!(item.author, "fx");
        assert!(item.is_agent());
        assert_eq!(item.style, AnnotStyle::Underline);
        assert_eq!(item.batch.as_deref(), Some("b1"));

        let human_file = layer_store_path(&dir, "doc-key", HUMAN_LAYER).expect("human path");
        assert_eq!(human_file, store_path(&dir, "doc-key"));
        let agent_file = layer_store_path(&dir, "doc-key", "fx").expect("agent path");
        assert!(agent_file.exists());
        assert_ne!(human_file, agent_file);
        let human_raw = fs::read_to_string(&human_file).expect("human raw");
        assert!(!human_raw.contains("agent quote"));
        let agent_raw = fs::read_to_string(&agent_file).expect("agent raw");
        assert!(!agent_raw.contains("human quote"));

        assert_eq!(list_agent_layers(&dir, "doc-key"), vec!["fx".to_string()]);
        let (human_loaded, warning) = load(&dir, "doc-key");
        assert!(warning.is_none());
        assert_eq!(human_loaded.items.len(), 1);
        assert_eq!(human_loaded.items[0].author, HUMAN_LAYER);
        let (agent_loaded, warning) = load_layer(&dir, "doc-key", "fx");
        assert!(warning.is_none());
        assert_eq!(agent_loaded.items.len(), 1);
        assert!(
            agent_loaded
                .to_markdown()
                .contains("- **UL sky** (by fx) agent note")
        );

        let (human_all, layers, warnings) = load_all_layers(&dir, "doc-key");
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(human_all.items.len(), 1);
        assert_eq!(layers.len(), 1);
        assert_eq!(layers[0].0, "fx");
        assert_eq!(layers[0].1.items.len(), 1);

        let fingerprint = layer_mtime_fingerprint(&dir, "doc-key");
        let names: Vec<&str> = fingerprint.iter().map(|(n, _, _)| n.as_str()).collect();
        assert_eq!(names, vec!["fx", HUMAN_LAYER]);
        assert!(
            fingerprint
                .iter()
                .all(|(_, mtime, len)| *mtime > 0 && *len > 0)
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn transact_layer_concurrent_writes_produce_unique_ids() {
        let dir = temp_dir("transact-concurrent");
        fs::create_dir_all(&dir).expect("dir");
        let mut handles = Vec::new();
        for _worker in 0..2 {
            let dir = dir.clone();
            handles.push(std::thread::spawn(move || {
                for i in 0..25u64 {
                    let x = 0.05 + 0.02 * i as f32;
                    transact_layer(&dir, "doc-key", "fx", move |store| {
                        store.title = "Doc".to_string();
                        store.page_count = 2;
                        Ok(store.add_styled(
                            0,
                            AnnotKind::Highlight,
                            AnnotStyle::Highlight,
                            HighlightColor::Mint,
                            rect(x, 0.1, x + 0.01, 0.12),
                            Vec::new(),
                            "quote",
                            "",
                            "fx",
                            Some("batch"),
                            100 + i,
                        ))
                    })
                    .expect("transact");
                }
            }));
        }
        for handle in handles {
            handle.join().expect("worker joined");
        }
        let (store, warning) = load_layer(&dir, "doc-key", "fx");
        assert!(warning.is_none());
        assert_eq!(store.items.len(), 50);
        let mut ids: Vec<u64> = store.items.iter().map(|i| i.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 50);
        assert!(store.items.iter().all(|i| i.author == "fx"));
        assert!(
            store
                .items
                .iter()
                .all(|i| i.batch.as_deref() == Some("batch"))
        );
        let leftovers: Vec<String> = fs::read_dir(&dir)
            .expect("read dir")
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.contains(".tmp."))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn clear_agent_layer_never_touches_human_and_supports_batch_filter() {
        let dir = temp_dir("clear-layer");
        transact_layer(&dir, "doc-key", HUMAN_LAYER, |store| {
            store.title = "Doc".to_string();
            store.page_count = 1;
            store.add(
                0,
                AnnotKind::Highlight,
                HighlightColor::Amber,
                rect(0.1, 0.1, 0.2, 0.2),
                "human quote",
                "",
                1,
            );
            Ok(())
        })
        .expect("human transact");
        for (batch, quote) in [
            (Some("b1"), "one"),
            (Some("b1"), "two"),
            (Some("b2"), "three"),
        ] {
            transact_layer(&dir, "doc-key", "fx", |store| {
                store.add_styled(
                    0,
                    AnnotKind::Highlight,
                    AnnotStyle::Underline,
                    HighlightColor::Mint,
                    rect(0.3, 0.3, 0.4, 0.4),
                    Vec::new(),
                    quote,
                    "",
                    "fx",
                    batch,
                    2,
                );
                Ok(())
            })
            .expect("agent transact");
        }
        let removed = clear_agent_layer(&dir, "doc-key", "fx", Some("b1")).expect("clear batch");
        assert_eq!(removed, 2);
        let (agent, warning) = load_layer(&dir, "doc-key", "fx");
        assert!(warning.is_none());
        assert_eq!(agent.items.len(), 1);
        assert_eq!(agent.items[0].batch.as_deref(), Some("b2"));
        assert_eq!(agent.items[0].quote, "three");
        let (human, warning) = load(&dir, "doc-key");
        assert!(warning.is_none());
        assert_eq!(human.items.len(), 1);
        assert_eq!(human.items[0].quote, "human quote");
        let err = clear_agent_layer(&dir, "doc-key", HUMAN_LAYER, None).expect_err("human layer");
        assert!(err.to_string().contains("cannot write as 'human'"), "{err}");
        assert_eq!(load(&dir, "doc-key").0.items.len(), 1);
        let removed = clear_agent_layer(&dir, "doc-key", "fx", None).expect("clear all");
        assert_eq!(removed, 1);
        assert!(
            !layer_store_path(&dir, "doc-key", "fx")
                .expect("agent path")
                .exists()
        );
        assert_eq!(
            clear_agent_layer(&dir, "doc-key", "fx", None).expect("idempotent"),
            0
        );
        assert_eq!(load(&dir, "doc-key").0.items.len(), 1);
        assert!(list_agent_layers(&dir, "doc-key").is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn promote_to_human_moves_item_and_turns_author_human() {
        let dir = temp_dir("promote");
        transact_layer(&dir, "doc-key", HUMAN_LAYER, |store| {
            store.title = "Doc".to_string();
            store.page_count = 1;
            Ok(())
        })
        .expect("human init");
        let (agent_id, _) = transact_layer(&dir, "doc-key", "codex", |store| {
            Ok(store.add_styled(
                0,
                AnnotKind::Highlight,
                AnnotStyle::Underline,
                HighlightColor::Rose,
                rect(0.2, 0.2, 0.4, 0.3),
                vec![rect(0.2, 0.2, 0.4, 0.25)],
                "agent quote",
                "agent note",
                "codex",
                Some("b7"),
                50,
            ))
        })
        .expect("agent transact");
        let promoted = promote_to_human(&dir, "doc-key", "codex", agent_id, 999)
            .expect("promote")
            .expect("new human id");
        assert!(promoted >= 1);

        let (human, warning) = load(&dir, "doc-key");
        assert!(warning.is_none());
        assert_eq!(human.items.len(), 1);
        let item = human.get(promoted).expect("promoted item");
        assert_eq!(item.author, HUMAN_LAYER);
        assert!(!item.is_agent());
        assert!(item.batch.is_none());
        assert_eq!(item.style, AnnotStyle::Underline);
        assert_eq!(item.color, "rose");
        assert_eq!(item.quote, "agent quote");
        assert_eq!(item.note, "agent note");
        assert_eq!(item.updated_ms, 999);
        assert_eq!(item.norm_rects(), vec![rect(0.2, 0.2, 0.4, 0.25)]);
        assert!(
            human
                .to_markdown()
                .contains("- **UL rose** agent note\n  > agent quote")
        );

        let (agent, warning) = load_layer(&dir, "doc-key", "codex");
        assert!(warning.is_none());
        assert!(agent.items.is_empty());
        assert!(
            promote_to_human(&dir, "doc-key", "codex", agent_id, 1000)
                .expect("second promote")
                .is_none()
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_color_and_style_strict_reject_invalid() {
        assert_eq!(
            parse_color_strict(" Amber ").expect("amber"),
            HighlightColor::Amber
        );
        assert_eq!(
            parse_color_strict("MINT").expect("mint"),
            HighlightColor::Mint
        );
        assert_eq!(parse_color_strict("sky").expect("sky"), HighlightColor::Sky);
        assert_eq!(
            parse_color_strict("rose").expect("rose"),
            HighlightColor::Rose
        );
        for bad in ["", "teal", "amberr", "1", "hl"] {
            assert!(parse_color_strict(bad).is_err(), "{bad:?}");
        }
        assert_eq!(
            AnnotStyle::parse_strict("HL").expect("hl"),
            AnnotStyle::Highlight
        );
        assert_eq!(
            AnnotStyle::parse_strict(" underline ").expect("ul"),
            AnnotStyle::Underline
        );
        for bad in ["", "bold", "highlight-", "both"] {
            assert!(AnnotStyle::parse_strict(bad).is_err(), "{bad:?}");
        }
        assert_eq!(AnnotStyle::default(), AnnotStyle::Highlight);
        assert_eq!(AnnotStyle::Highlight.as_str(), "highlight");
        assert_eq!(AnnotStyle::Underline.as_str(), "underline");
    }

    #[test]
    fn validate_agent_author_rejects_uppercase() {
        for raw in ["FX", "Fx", "agent:Codex", "AGENT:fx", "FX-1", "Fx_2"] {
            let err = validate_agent_author(raw).expect_err(raw);
            assert!(
                err.to_string().contains("invalid agent name"),
                "{raw}: {err}"
            );
        }
        assert!(validate_agent_author("HUMAN").is_err());
        assert_eq!(
            validate_agent_author(" fx ").expect("trimmed lowercase"),
            "fx"
        );
        assert_eq!(validate_agent_author("agent:fx").expect("prefix"), "fx");
        assert_eq!(validate_agent_author("fx_2-x").expect("slug"), "fx_2-x");
        assert_eq!(
            validate_agent_author("a".repeat(32).as_str()).expect("max"),
            "a".repeat(32)
        );
        assert!(validate_agent_author("a".repeat(33).as_str()).is_err());
    }

    #[test]
    fn oversized_future_version_not_quarantined_opened_read_only() {
        let dir = temp_dir("oversized-future");
        fs::create_dir_all(&dir).expect("dir");

        let future = store_path(&dir, "future-doc");
        let mut raw = String::from(
            "{\"version\": 99, \"title\": \"future\", \"page_count\": 1, \"items\": [",
        );
        raw.push_str(&"0".repeat(MAX_STORE_BYTES as usize + 32));
        raw.push_str("]}");
        fs::write(&future, &raw).expect("write oversized future");
        assert!(
            fs::metadata(&future).expect("meta").len() > MAX_STORE_BYTES,
            "fixture must exceed the cap"
        );

        let (store, warning) = load(&dir, "future-doc");
        assert!(store.read_only);
        assert_eq!(store.version, 99);
        assert!(store.items.is_empty());
        let warning = warning.expect("warning");
        assert!(warning.contains("newer than supported (2)"), "{warning}");
        assert_eq!(
            fs::read_to_string(&future).expect("untouched"),
            raw,
            "future-version file must never be quarantined or rewritten"
        );

        let oversized = store_path(&dir, "oversized-doc");
        let mut big =
            String::from("{\"version\": 2, \"title\": \"big\", \"page_count\": 1, \"items\": [");
        big.push_str(&"0".repeat(MAX_STORE_BYTES as usize + 32));
        big.push_str("]}");
        fs::write(&oversized, &big).expect("write oversized v2");
        let (store, warning) = load(&dir, "oversized-doc");
        assert!(store.read_only);
        assert!(store.items.is_empty());
        let warning = warning.expect("warning");
        assert!(warning.contains("exceeded 8 MiB"), "{warning}");
        assert!(warning.contains("read-only"), "{warning}");
        assert_eq!(
            fs::read_to_string(&oversized).expect("untouched"),
            big,
            "oversized file must stay in place on read"
        );

        let quarantined = fs::read_dir(&dir)
            .expect("read dir")
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_name().to_string_lossy().contains(".corrupt-"))
            .count();
        assert_eq!(quarantined, 0, "nothing should be quarantined");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn read_only_file_refuses_transact_and_clear() {
        use std::os::unix::fs::PermissionsExt;

        let dir = temp_dir("read-only-file");
        fs::create_dir_all(&dir).expect("dir");
        transact_layer(&dir, "doc-key", "fx", |store| {
            Ok(store.add_styled(
                0,
                AnnotKind::Highlight,
                AnnotStyle::Underline,
                HighlightColor::Mint,
                rect(0.1, 0.1, 0.2, 0.2),
                Vec::new(),
                "agent quote",
                "",
                "fx",
                Some("b1"),
                1,
            ))
        })
        .expect("seed agent layer");

        let path = layer_store_path(&dir, "doc-key", "fx").expect("agent path");
        let before = fs::read_to_string(&path).expect("raw");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).expect("chmod");
        let err = transact_layer(&dir, "doc-key", "fx", |store| {
            store.items.clear();
            Ok(())
        })
        .expect_err("transact must refuse read-only file");
        assert!(err.to_string().contains("read-only"), "{err}");
        let err = clear_agent_layer(&dir, "doc-key", "fx", None)
            .expect_err("clear must refuse read-only file");
        assert!(err.to_string().contains("read-only"), "{err}");
        assert_eq!(
            fs::read_to_string(&path).expect("still intact"),
            before,
            "read-only annotations must not be replaced"
        );
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).expect("chmod back");

        let outside = dir.join("outside.json");
        fs::write(
            &outside,
            "{\"version\":2,\"title\":\"x\",\"page_count\":1,\"items\":[]}",
        )
        .expect("outside file");
        std::os::unix::fs::symlink(
            &outside,
            layer_store_path(&dir, "linked", "fx").expect("path"),
        )
        .expect("symlink");
        let err = transact_layer(&dir, "linked", "fx", |_| Ok(()))
            .expect_err("transact must refuse symlink");
        assert!(err.to_string().contains("non-regular"), "{err}");
        let err =
            clear_agent_layer(&dir, "linked", "fx", None).expect_err("clear must refuse symlink");
        assert!(err.to_string().contains("non-regular"), "{err}");
        let (store, warning) = load_layer(&dir, "linked", "fx");
        assert!(store.read_only);
        assert!(
            warning.expect("warning").contains("non-regular"),
            "symlinked layer must open read-only"
        );
        assert_eq!(
            fs::read_to_string(&outside).expect("outside intact"),
            "{\"version\":2,\"title\":\"x\",\"page_count\":1,\"items\":[]}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn promote_to_human_concurrent_safe_no_duplicate() {
        let dir = temp_dir("promote-concurrent");
        fs::create_dir_all(&dir).expect("dir");
        transact_layer(&dir, "doc-key", HUMAN_LAYER, |store| {
            store.title = "Doc".to_string();
            store.page_count = 1;
            Ok(())
        })
        .expect("human init");
        let (agent_id, _) = transact_layer(&dir, "doc-key", "fx", |store| {
            Ok(store.add_styled(
                0,
                AnnotKind::Highlight,
                AnnotStyle::Underline,
                HighlightColor::Mint,
                rect(0.1, 0.1, 0.2, 0.2),
                Vec::new(),
                "agent quote",
                "",
                "fx",
                Some("b1"),
                7,
            ))
        })
        .expect("agent init");

        let mut handles = Vec::new();
        for _ in 0..4 {
            let dir = dir.clone();
            handles.push(std::thread::spawn(move || {
                promote_to_human(&dir, "doc-key", "fx", agent_id, 100).expect("promote")
            }));
        }
        let results: Vec<Option<u64>> = handles
            .into_iter()
            .map(|handle| handle.join().expect("join"))
            .collect();
        let promoted: Vec<u64> = results.iter().flatten().copied().collect();
        assert_eq!(promoted.len(), 1, "exactly one promotion wins: {results:?}");

        let (human, warning) = load(&dir, "doc-key");
        assert!(warning.is_none());
        assert_eq!(human.items.len(), 1);
        let item = human.get(promoted[0]).expect("promoted item");
        assert_eq!(item.author, HUMAN_LAYER);
        assert_eq!(item.quote, "agent quote");
        assert_eq!(item.style, AnnotStyle::Underline);
        let (agent, warning) = load_layer(&dir, "doc-key", "fx");
        assert!(warning.is_none());
        assert!(agent.items.is_empty());
        assert!(
            promote_to_human(&dir, "doc-key", "fx", agent_id, 101)
                .expect("late promote")
                .is_none()
        );
        assert_eq!(load(&dir, "doc-key").0.items.len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn transact_rejects_oversized_store() {
        let dir = temp_dir("transact-oversized");
        fs::create_dir_all(&dir).expect("dir");
        let path = layer_store_path(&dir, "doc-key", "fx").expect("path");
        let mut raw =
            String::from("{\"version\": 2, \"title\": \"big\", \"page_count\": 1, \"items\": [");
        raw.push_str(&"0".repeat(MAX_STORE_BYTES as usize + 32));
        raw.push_str("]}");
        fs::write(&path, &raw).expect("write oversized");
        let err = transact_layer(&dir, "doc-key", "fx", |_| Ok(())).expect_err("must refuse");
        assert!(err.to_string().contains("exceed 8 MiB"), "{err}");
        assert_eq!(fs::read_to_string(&path).expect("intact"), raw);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn contains_equivalent_dedupes_same_rects() {
        let mut store = AnnotationStore::new("Doc", 1);
        let lines = vec![rect(0.10, 0.30, 0.75, 0.32), rect(0.12, 0.36, 0.80, 0.38)];
        let id = store.add_styled(
            0,
            AnnotKind::Highlight,
            AnnotStyle::Underline,
            HighlightColor::Mint,
            rect(0.10, 0.30, 0.80, 0.38),
            lines.clone(),
            "quote",
            "",
            "fx",
            Some("b1"),
            1,
        );
        assert_eq!(store.get(id).expect("item").style, AnnotStyle::Underline);
        assert!(store.contains_equivalent(0, AnnotStyle::Underline, &lines));
        let near = vec![
            rect(0.104, 0.301, 0.752, 0.319),
            rect(0.121, 0.359, 0.803, 0.381),
        ];
        assert!(store.contains_equivalent(0, AnnotStyle::Underline, &near));
        assert!(!store.contains_equivalent(0, AnnotStyle::Highlight, &lines));
        assert!(!store.contains_equivalent(1, AnnotStyle::Underline, &lines));
        assert!(!store.contains_equivalent(0, AnnotStyle::Underline, &lines[..1]));
        assert!(!store.contains_equivalent(0, AnnotStyle::Underline, &[]));
        let shifted = vec![rect(0.10, 0.30, 0.75, 0.33), rect(0.12, 0.36, 0.80, 0.38)];
        assert!(!store.contains_equivalent(0, AnnotStyle::Underline, &shifted));
    }

    fn export_store() -> AnnotationStore {
        let mut store = AnnotationStore::new("Attention Is All You Need", 2);
        store.add(
            0,
            AnnotKind::Highlight,
            HighlightColor::Amber,
            rect(0.1, 0.1, 0.5, 0.2),
            "hello world",
            "important",
            1,
        );
        store
    }

    #[test]
    fn obsidian_frontmatter_golden() {
        let meta = ExportMeta {
            title: "Attention Is All You Need",
            state_key: "arxiv:1706.03762",
            created_ymd: "2024-02-29",
        };
        let out = to_obsidian_markdown(
            &meta,
            &export_store(),
            &[],
            &ExportOptions {
                obsidian: true,
                include_agent: false,
            },
        );
        let expected = "---\n\
type: literature-note\n\
title: \"Attention Is All You Need\"\n\
source: \"https://arxiv.org/abs/1706.03762\"\n\
created: 2024-02-29\n\
tags: [hoja, reading]\n\
hoja_key: \"arxiv:1706.03762\"\n\
annotations: 1\n\
---\n\
\n\
# Attention Is All You Need\n\
\n\
## Page 1\n\
\n\
> hello world\n\
\n\
important\n";
        assert_eq!(out, expected);
        assert!(!out.contains('\u{2014}'));
    }

    #[test]
    fn obsidian_export_empty_and_plain() {
        let meta = ExportMeta {
            title: "Doc",
            state_key: "doc:abc",
            created_ymd: "1970-01-01",
        };
        let plain = to_obsidian_markdown(
            &meta,
            &AnnotationStore::new("Doc", 1),
            &[],
            &ExportOptions::default(),
        );
        assert_eq!(plain, "# Doc\n\nNo annotations yet.\n");
        assert!(!plain.contains("---"));
    }

    #[test]
    fn obsidian_escape_neutralizes_injection() {
        let raw = "```dataviewjs\n![[secret]]\n[[wikilink]]\n%%comment%%\n---\n# heading\n<tag> and \u{2014} dash";
        let out = obsidian_escape(raw);
        assert!(!out.contains("```"), "{out}");
        assert!(out.contains("\\`\\`\\`dataviewjs"), "{out}");
        assert!(!out.contains("![[secret]]"), "{out}");
        assert!(out.contains("\\![[secret"), "{out}");
        assert!(!out.contains("[[wikilink]]"), "{out}");
        assert!(out.contains("\\[[wikilink"), "{out}");
        assert!(!out.contains("%%comment%%"), "{out}");
        assert!(out.contains("\\%\\%comment"), "{out}");
        assert!(!out.contains("<tag>"), "{out}");
        assert!(out.contains("&lt;tag>"), "{out}");
        assert!(out.contains("\\---"), "{out}");
        assert!(out.contains("\\# heading"), "{out}");
        assert!(!out.contains('\u{2014}'), "{out}");
        assert!(out.contains('\n'), "{out}");
        assert_eq!(obsidian_escape("\x1b[31mred\x1b[0m"), "red");
        assert_eq!(obsidian_escape("a\u{202e}b"), "ab");
    }

    fn unescaped_count(text: &str, marker: char) -> usize {
        let mut count = 0;
        for (index, ch) in text.char_indices() {
            if ch == marker && !text[..index].ends_with('\\') {
                count += 1;
            }
        }
        count
    }

    #[test]
    fn obsidian_escape_neutralizes_images_and_dataview() {
        let image = obsidian_escape("![tracker](https://evil/p.png)");
        assert_eq!(image, "\\![tracker](https://evil/p.png)");

        let embed = obsidian_escape("![[secret]]");
        assert!(!embed.contains("![[secret]]"), "{embed}");
        assert!(embed.starts_with("\\![["), "{embed}");

        let inline = obsidian_escape("`= dv.current()`");
        assert_eq!(inline, "\\`= dv.current()\\`");
        assert_eq!(unescaped_count(&inline, '`'), 0);

        let fence = obsidian_escape("~~~dataviewjs\nalert(1)\n~~~");
        assert_eq!(fence, "\\~\\~\\~dataviewjs\nalert(1)\n\\~\\~\\~");
        assert_eq!(unescaped_count(&fence, '~'), 0);
        assert!(!fence.contains("```"), "{fence}");

        let ticks = obsidian_escape("``inline``");
        assert_eq!(ticks, "\\`\\`inline\\`\\`");
        assert_eq!(unescaped_count(&ticks, '`'), 0);
    }

    #[test]
    fn obsidian_export_escapes_body_injection() {
        let meta = ExportMeta {
            title: "Doc",
            state_key: "doc:abc",
            created_ymd: "1970-01-01",
        };
        let mut store = AnnotationStore::new("Doc", 1);
        store.add(
            0,
            AnnotKind::Highlight,
            HighlightColor::Amber,
            rect(0.1, 0.1, 0.5, 0.2),
            "see [[wikilink]] and ![[secret]] in %%comment%% <script>",
            "note \u{2014} line\n---\n# nope",
            1,
        );
        let out = to_obsidian_markdown(
            &meta,
            &store,
            &[],
            &ExportOptions {
                obsidian: true,
                include_agent: false,
            },
        );
        assert!(!out.contains("[[wikilink]]"), "{out}");
        assert!(!out.contains("![[secret]]"), "{out}");
        assert!(!out.contains("%%comment%%"), "{out}");
        assert!(!out.contains("<script>"), "{out}");
        assert!(!out.contains('\u{2014}'), "{out}");
        let body = out
            .split_once("\n---\n")
            .map(|(_, body)| body)
            .unwrap_or(&out);
        assert!(!body.contains("<script>"), "{body}");
        assert!(!body.contains("[[wikilink]]"), "{body}");
        assert!(!body.contains('\u{2014}'), "{body}");
    }

    #[test]
    fn obsidian_export_gates_agent_marks() {
        let meta = ExportMeta {
            title: "Paper \u{2014} Draft",
            state_key: "url:https://example.com/a.pdf?token=secret",
            created_ymd: "1970-01-01",
        };
        let mut human = AnnotationStore::new("Paper", 1);
        human.add(
            0,
            AnnotKind::Note,
            HighlightColor::Sky,
            point(0.2, 0.2),
            "",
            "human note",
            1,
        );
        let mut agent = AnnotationStore::new("Paper", 1);
        agent.add_styled(
            0,
            AnnotKind::Note,
            AnnotStyle::Highlight,
            HighlightColor::Mint,
            point(0.3, 0.3),
            Vec::new(),
            "",
            "agent note",
            "fx",
            None,
            2,
        );
        let agents = vec![("fx".to_string(), agent)];

        let human_only = to_obsidian_markdown(
            &meta,
            &human,
            &agents,
            &ExportOptions {
                obsidian: true,
                include_agent: false,
            },
        );
        assert!(human_only.contains("- human note"), "{human_only}");
        assert!(!human_only.contains("agent note"), "{human_only}");
        assert!(
            human_only.contains("source: \"https://example.com/a.pdf\""),
            "{human_only}"
        );
        assert!(
            human_only.contains("hoja_key: \"url:https://example.com/a.pdf\""),
            "{human_only}"
        );
        assert!(!human_only.contains("token"), "{human_only}");
        assert!(!human_only.contains('\u{2014}'), "{human_only}");
        assert!(human_only.contains("annotations: 1"), "{human_only}");

        let with_agents = to_obsidian_markdown(
            &meta,
            &human,
            &agents,
            &ExportOptions {
                obsidian: true,
                include_agent: true,
            },
        );
        assert!(
            with_agents.contains("- agent note (by fx)"),
            "{with_agents}"
        );
        assert!(with_agents.contains("annotations: 2"), "{with_agents}");
        assert!(!with_agents.contains('\u{2014}'), "{with_agents}");
    }

    #[test]
    fn utc_ymd_epoch_and_leap_day() {
        assert_eq!(utc_ymd(0), "1970-01-01");
        assert_eq!(utc_ymd(1_709_164_800_000), "2024-02-29");
        assert_eq!(utc_ymd(1_700_000_000_000), "2023-11-14");
    }

    #[test]
    fn yaml_quote_escapes_and_flattens() {
        assert_eq!(yaml_quote("plain"), "\"plain\"");
        assert_eq!(yaml_quote("a\"b\\c"), "\"a\\\"b\\\\c\"");
        assert_eq!(yaml_quote("line\nbreak\tend"), "\"line break end\"");
        assert_eq!(yaml_quote("dash \u{2014} here"), "\"dash  -  here\"");
    }

    #[test]
    fn source_link_for_key_maps_arxiv_and_url() {
        assert_eq!(
            source_link_for_key("arxiv:1706.03762"),
            "https://arxiv.org/abs/1706.03762"
        );
        assert_eq!(
            source_link_for_key("url:https://example.com/a.pdf?t=1#p2"),
            "https://example.com/a.pdf"
        );
        assert_eq!(source_link_for_key("doc:abc"), "doc:abc");
    }

    #[test]
    fn obsidian_escape_prevents_backslash_image_reactivation() {
        let escaped = obsidian_escape(r"\![tracker](https://evil.test/x.png) \`=dv\`");
        assert!(escaped.starts_with(r"\\\!["), "{escaped}");
        assert!(escaped.contains(r"\\\`=dv\\\`"), "{escaped}");
    }
}
