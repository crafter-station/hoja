use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::doc::bounding_norm_rect;
use crate::layout::NormRect;
use crate::modes::HighlightColor;
use crate::term_text;

pub const STORE_VERSION: u32 = 1;
pub const MAX_STORE_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_CLIPBOARD_MD_BYTES: usize = 32 * 1024;

const MAX_QUOTE_CHARS: usize = 2000;
const MAX_NOTE_CHARS: usize = 4000;
const MAX_TITLE_CHARS: usize = 120;
const MAX_RECTS_PER_ANNOT: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnnotKind {
    Highlight,
    Note,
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
}

impl Annotation {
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
    let base = dirs::data_local_dir()
        .or_else(dirs::cache_dir)
        .context("could not determine local data directory")?;
    Ok(base.join("hoja").join("annotations"))
}

pub fn doc_hash(doc_key: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(doc_key.as_bytes());
    let hex = format!("{:x}", hasher.finalize());
    hex[..16].to_string()
}

pub fn store_path(dir: &Path, doc_key: &str) -> PathBuf {
    dir.join(format!("{}.json", doc_hash(doc_key)))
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

pub fn load(dir: &Path, doc_key: &str) -> (AnnotationStore, Option<String>) {
    let path = store_path(dir, doc_key);
    if !path.exists() {
        return (empty_store(), None);
    }
    let lock_path = dir.join(format!("{}.lock", doc_hash(doc_key)));
    let lock = FileLock::acquire(&lock_path).ok();
    if !path.exists() {
        return (empty_store(), None);
    }
    let meta = match fs::metadata(&path) {
        Ok(meta) => meta,
        Err(_) => {
            return (
                read_only_store(STORE_VERSION),
                Some("failed to inspect annotations file; opened read-only".to_string()),
            );
        }
    };
    if meta.len() > MAX_STORE_BYTES {
        if lock.is_none() {
            return (
                read_only_store(STORE_VERSION),
                Some(
                    "annotations file exceeded 8 MiB and could not be locked; opened read-only"
                        .to_string(),
                ),
            );
        }
        return match quarantine(&path) {
            Some(_) => (
                empty_store(),
                Some("annotations file exceeded 8 MiB and was quarantined".to_string()),
            ),
            None => (
                read_only_store(STORE_VERSION),
                Some(
                    "failed to quarantine oversized annotations file; opened read-only".to_string(),
                ),
            ),
        };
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
    normalize_store(&mut store);
    store.disk_fingerprint = Some(sha256_bytes(raw.as_bytes()));
    drop(lock);
    (store, None)
}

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

pub fn write_markdown_export(dir: &Path, doc_key: &str, s: &AnnotationStore) -> Result<PathBuf> {
    fs::create_dir_all(dir)
        .with_context(|| format!("could not create annotations directory {}", dir.display()))?;
    let path = markdown_export_path(dir, doc_key);
    write_atomic(&path, s.to_markdown().as_bytes())?;
    Ok(path)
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
            color: color.name().to_string(),
            rect: rect_to_array(canonical),
            rects: stored_rects,
            quote: clean_quote(quote),
            note: clean_note(note),
            created_ms: now_ms,
            updated_ms: now_ms,
        });
        id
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
            match item.kind {
                AnnotKind::Highlight => {
                    if item.note.is_empty() {
                        let quote = if item.quote.is_empty() {
                            "(region)"
                        } else {
                            item.quote.as_str()
                        };
                        out.push_str(&format!("- **HL {color}** > {quote}\n"));
                    } else {
                        out.push_str(&format!("- **HL {color}** {}\n", item.note));
                        if !item.quote.is_empty() {
                            out.push_str(&format!("  > {}\n", item.quote));
                        }
                    }
                }
                AnnotKind::Note => {
                    out.push_str(&format!("- **NOTE {color}** {}\n", item.note));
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
        assert_eq!(
            warning.as_deref(),
            Some("annotations version 99 is newer than supported (1); opened read-only")
        );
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
        }];
        normalize_store(&mut store);
        assert_eq!(store.items.len(), 1);
        let item = &store.items[0];
        assert_eq!(item.rects.len(), 2, "{:?}", item.rects);
        assert_eq!(item.rect, [0.1, 0.2, 0.7, 0.6]);
        assert_eq!(store.items[0].norm_rects().len(), 2);
    }
}
