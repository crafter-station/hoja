use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::term_text;

pub const STACK_VERSION: u32 = 1;
pub const RECENT_CAP: usize = 30;
pub const MAX_STACK_NAME_CHARS: usize = 32;

const MAX_TITLE_CHARS: usize = 120;
const MAX_KEY_CHARS: usize = 64;
const MAX_TMP_ATTEMPTS: u32 = 16;
const LOCAL_EXTS: [&str; 3] = ["pdf", "md", "tex"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StackEntry {
    pub target: String,
    pub display_title: String,
    pub page_1: i32,
    pub total_pages: i32,
    pub last_opened_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StackStore {
    pub version: u32,
    pub name: String,
    pub open_targets: Vec<String>,
    pub active_index: usize,
    pub recent: Vec<StackEntry>,
}

impl StackStore {
    #[allow(dead_code)]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            version: STACK_VERSION,
            name: name.into(),
            open_targets: Vec::new(),
            active_index: 0,
            recent: Vec::new(),
        }
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn detect_repo_root(cwd: &Path) -> PathBuf {
    for ancestor in cwd.ancestors() {
        if ancestor.join(".git").exists() {
            return canonical_or_absolute(ancestor);
        }
    }
    canonical_or_absolute(cwd)
}

pub fn stack_key_for_dir(cwd: &Path) -> String {
    let root = detect_repo_root(cwd);
    let mut hasher = Sha256::new();
    hasher.update(root.to_string_lossy().as_bytes());
    let hex = format!("{:x}", hasher.finalize());
    hex[..16].to_string()
}

pub fn stack_name_for_dir(cwd: &Path) -> String {
    let root = detect_repo_root(cwd);
    let raw = root.file_name().and_then(|n| n.to_str()).unwrap_or("stack");
    let name = term_text::sanitize(raw, MAX_STACK_NAME_CHARS);
    if name.is_empty() {
        "stack".to_string()
    } else {
        name
    }
}

pub fn stacks_dir() -> Result<PathBuf> {
    let base = dirs::cache_dir().context("could not determine cache directory")?;
    Ok(base.join("hoja").join("stacks"))
}

pub fn stack_path(dir: &Path, key: &str) -> PathBuf {
    dir.join(format!("{}.json", safe_key(key)))
}

pub fn recent_path(dir: &Path) -> PathBuf {
    dir.join("recent.json")
}

pub fn load_stack(dir: &Path, key: &str) -> StackStore {
    let path = stack_path(dir, key);
    let mut store = fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str::<StackStore>(&raw).ok())
        .unwrap_or_default();
    if store.name.is_empty() {
        store.name = safe_key(key);
    }
    normalize_store(&mut store);
    store
}

pub fn save_stack(dir: &Path, key: &str, store: &StackStore) -> Result<()> {
    create_private_dir(dir)?;
    let mut store = store.clone();
    if store.name.is_empty() {
        store.name = safe_key(key);
    }
    normalize_store(&mut store);
    let bytes = serde_json::to_vec_pretty(&store).context("could not encode stack store")?;
    write_private_atomic(&stack_path(dir, key), &bytes)
}

pub fn load_recents(dir: &Path) -> Vec<StackEntry> {
    let Ok(raw) = fs::read_to_string(recent_path(dir)) else {
        return Vec::new();
    };
    let mut store = serde_json::from_str::<StackStore>(&raw).unwrap_or_default();
    normalize_store(&mut store);
    store.recent
}

pub fn record_recent(dir: &Path, entry: StackEntry) -> Result<Vec<StackEntry>> {
    let mut recent = load_recents(dir);
    recent.retain(|existing| existing.target != entry.target);
    recent.insert(
        0,
        StackEntry {
            display_title: sanitize_title(&entry.display_title),
            ..entry
        },
    );
    recent.truncate(RECENT_CAP);
    save_recents(dir, &recent)?;
    Ok(recent)
}

#[allow(dead_code)]
pub fn remove_open(store: &mut StackStore, target: &str) -> bool {
    let before = store.open_targets.len();
    store.open_targets.retain(|open| open != target);
    if store.open_targets.is_empty() {
        store.active_index = 0;
    } else if store.active_index >= store.open_targets.len() {
        store.active_index = store.open_targets.len() - 1;
    }
    store.open_targets.len() != before
}

pub fn list_local_candidates(cwd: &Path) -> Vec<(String, String)> {
    let arxiv_dir = dirs::cache_dir().map(|base| base.join("hoja").join("arxiv"));
    list_candidates_in(cwd, arxiv_dir.as_deref())
}

fn list_candidates_in(cwd: &Path, arxiv_dir: Option<&Path>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut local = Vec::new();
    if let Ok(entries) = fs::read_dir(cwd) {
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                continue;
            };
            let ext = ext.to_ascii_lowercase();
            if !LOCAL_EXTS.contains(&ext.as_str()) {
                continue;
            }
            if !path.is_file() {
                continue;
            }
            let display_title = path
                .file_name()
                .and_then(|n| n.to_str())
                .map(sanitize_title)
                .unwrap_or_else(|| "untitled".to_string());
            let target = canonical_or_absolute(&path).to_string_lossy().to_string();
            local.push((target, display_title));
        }
    }
    local.sort_by_key(|entry| entry.1.to_lowercase());
    out.extend(local);

    if let Some(arxiv_dir) = arxiv_dir {
        let mut cached = Vec::new();
        if let Ok(entries) = fs::read_dir(arxiv_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                let is_pdf = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("pdf"))
                    .unwrap_or(false);
                if !is_pdf {
                    continue;
                }
                let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                cached.push((
                    format!("arxiv:{id}"),
                    sanitize_title(&format!("arXiv:{id}")),
                ));
            }
        }
        cached.sort_by_key(|entry| entry.1.to_lowercase());
        out.extend(cached);
    }

    out.dedup_by(|a, b| a.0 == b.0);
    out
}

fn save_recents(dir: &Path, recent: &[StackEntry]) -> Result<()> {
    create_private_dir(dir)?;
    let store = StackStore {
        version: STACK_VERSION,
        name: "recent".to_string(),
        open_targets: Vec::new(),
        active_index: 0,
        recent: recent.to_vec(),
    };
    let bytes = serde_json::to_vec_pretty(&store).context("could not encode recent list")?;
    write_private_atomic(&recent_path(dir), &bytes)
}

fn normalize_store(store: &mut StackStore) {
    if store.version == 0 {
        store.version = STACK_VERSION;
    }
    let mut seen: Vec<String> = Vec::with_capacity(store.recent.len());
    store.recent.retain(|entry| {
        if entry.target.is_empty() || seen.contains(&entry.target) {
            return false;
        }
        seen.push(entry.target.clone());
        true
    });
    store.recent.truncate(RECENT_CAP);
    if store.open_targets.is_empty() {
        store.active_index = 0;
    } else if store.active_index >= store.open_targets.len() {
        store.active_index = store.open_targets.len() - 1;
    }
}

fn safe_key(key: &str) -> String {
    let mut out = String::with_capacity(key.len().min(MAX_KEY_CHARS));
    for ch in key.chars().take(MAX_KEY_CHARS) {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch);
        }
    }
    if out.is_empty() {
        "stack".to_string()
    } else {
        out
    }
}

fn sanitize_title(raw: &str) -> String {
    let clean = term_text::sanitize(raw, MAX_TITLE_CHARS);
    if clean.is_empty() {
        "untitled".to_string()
    } else {
        clean
    }
}

fn canonical_or_absolute(path: &Path) -> PathBuf {
    if let Ok(canonical) = fs::canonicalize(path) {
        return canonical;
    }
    if path.is_absolute() {
        return path.to_path_buf();
    }
    match std::env::current_dir() {
        Ok(dir) => dir.join(path),
        Err(_) => path.to_path_buf(),
    }
}

fn create_private_dir(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir).with_context(|| format!("could not create {}", dir.display()))?;
    set_private_mode(dir, 0o700)
}

fn set_private_mode(path: &Path, mode: u32) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode))
            .with_context(|| format!("could not set permissions on {}", path.display()))?;
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
    }
    Ok(())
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
    let _ = set_private_mode(path, 0o600);
    Ok(file)
}

fn write_private_atomic(dest: &Path, bytes: &[u8]) -> Result<()> {
    let name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("stack.json");
    let pid = std::process::id();
    for attempt in 0..MAX_TMP_ATTEMPTS {
        let tmp = dest.with_file_name(format!("{name}.tmp.{pid}.{attempt}"));
        let mut file = match open_private_exclusive(&tmp) {
            Ok(file) => file,
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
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
            set_private_mode(dest, 0o600)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        return result;
    }
    bail!(
        "could not write {} after {MAX_TMP_ATTEMPTS} attempts",
        dest.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hoja-shelf-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn entry(target: &str, opened_ms: u64) -> StackEntry {
        StackEntry {
            target: target.to_string(),
            display_title: format!("title {target}"),
            page_1: 1,
            total_pages: 10,
            last_opened_ms: opened_ms,
        }
    }

    #[test]
    fn detect_repo_root_walks_up_to_git() {
        let tmp = temp_dir("repo-root");
        let root = tmp.join("project");
        let deep = root.join("crates").join("inner");
        fs::create_dir_all(&deep).expect("mkdir");

        let root_canon = fs::canonicalize(&root).expect("canonical root");
        let deep_canon = fs::canonicalize(&deep).expect("canonical deep");

        assert_eq!(detect_repo_root(&deep), deep_canon);
        assert_eq!(stack_name_for_dir(&deep), "inner");

        fs::create_dir_all(root.join(".git")).expect("git dir");
        assert_eq!(detect_repo_root(&deep), root_canon);
        assert_eq!(detect_repo_root(&root), root_canon);
        assert_eq!(stack_name_for_dir(&deep), "project");
        assert_ne!(stack_key_for_dir(&deep), stack_key_for_dir(&tmp));

        fs::remove_dir_all(root.join(".git")).expect("rm git dir");
        fs::write(root.join(".git"), "gitdir: /elsewhere/.git/worktrees/x\n").expect("git file");
        assert_eq!(detect_repo_root(&deep), root_canon);

        fs::create_dir_all(deep.join(".git")).expect("nested git");
        assert_eq!(detect_repo_root(&deep), deep_canon);
        assert_eq!(stack_name_for_dir(&deep), "inner");
        assert_ne!(stack_key_for_dir(&deep), stack_key_for_dir(&root));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn stack_roundtrip_and_recent_dedup_cap() {
        let tmp = temp_dir("stack");
        let dir = tmp.join("stacks");

        let store = StackStore {
            version: STACK_VERSION,
            name: "kai".to_string(),
            open_targets: vec![
                "/work/paper.pdf".to_string(),
                "arxiv:1706.03762".to_string(),
            ],
            active_index: 1,
            recent: vec![entry("arxiv:1706.03762", 5)],
        };
        assert!(load_stack(&dir, "abcdef0123456789").open_targets.is_empty());
        save_stack(&dir, "abcdef0123456789", &store).expect("save stack");
        let loaded = load_stack(&dir, "abcdef0123456789");
        assert_eq!(loaded.version, STACK_VERSION);
        assert_eq!(loaded.name, "kai");
        assert_eq!(loaded.open_targets, store.open_targets);
        assert_eq!(loaded.active_index, 1);
        assert_eq!(loaded.recent, store.recent);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let file_mode = fs::metadata(stack_path(&dir, "abcdef0123456789"))
                .expect("stack meta")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(file_mode, 0o600);
            let dir_mode = fs::metadata(&dir).expect("dir meta").permissions().mode() & 0o777;
            assert_eq!(dir_mode, 0o700);
        }

        for i in 0..35 {
            record_recent(&dir, entry(&format!("t{i}"), i as u64)).expect("record recent");
        }
        let recent = load_recents(&dir);
        assert_eq!(recent.len(), RECENT_CAP);
        assert_eq!(recent[0].target, "t34");
        assert_eq!(recent[RECENT_CAP - 1].target, "t5");

        record_recent(
            &dir,
            StackEntry {
                target: "t20".to_string(),
                display_title: "again".to_string(),
                page_1: 7,
                total_pages: 9,
                last_opened_ms: 9_999,
            },
        )
        .expect("dedup");
        let recent = load_recents(&dir);
        assert_eq!(recent.len(), RECENT_CAP);
        assert_eq!(recent[0].target, "t20");
        assert_eq!(recent[0].page_1, 7);
        assert_eq!(recent[0].display_title, "again");
        assert_eq!(recent.iter().filter(|e| e.target == "t20").count(), 1);

        let mut loaded = load_stack(&dir, "abcdef0123456789");
        assert!(!remove_open(&mut loaded, "missing.pdf"));
        assert_eq!(loaded.active_index, 1);
        assert!(remove_open(&mut loaded, "arxiv:1706.03762"));
        assert_eq!(loaded.open_targets, vec!["/work/paper.pdf".to_string()]);
        assert_eq!(loaded.active_index, 0);
        assert!(remove_open(&mut loaded, "/work/paper.pdf"));
        assert_eq!(loaded.active_index, 0);
        assert!(loaded.open_targets.is_empty());

        let _ = fs::remove_dir_all(&tmp);
    }
}
