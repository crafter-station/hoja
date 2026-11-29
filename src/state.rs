use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use sha2::{Digest, Sha256};

use crate::layout::FitMode;
use crate::recolor::InkMode;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DocState {
    pub page_index: i32,
    pub scroll_y: u32,
    pub zoom: f32,
    pub fit_mode: FitMode,
    pub crop_enabled: bool,
    pub ink_mode: InkMode,
}

impl Default for DocState {
    fn default() -> Self {
        Self {
            page_index: 0,
            scroll_y: 0,
            zoom: 1.0,
            fit_mode: FitMode::Width,
            crop_enabled: true,
            ink_mode: InkMode::Theme,
        }
    }
}

pub fn state_dir() -> Result<PathBuf> {
    let base = dirs::cache_dir().context("could not determine cache directory")?;
    Ok(base.join("hoja").join("state"))
}

fn key_filename(key: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(key.as_bytes());
    let hex = format!("{:x}", hasher.finalize());
    format!("{}.txt", &hex[..16])
}

pub fn load_state(dir: &Path, key: &str) -> Option<DocState> {
    let path = dir.join(key_filename(key));
    let content = fs::read_to_string(path).ok()?;
    let mut state = DocState::default();
    for line in content.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        match k.trim() {
            "page" => {
                if let Ok(p) = v.trim().parse::<i32>() {
                    state.page_index = p.max(0);
                }
            }
            "scroll_y" => {
                if let Ok(y) = v.trim().parse::<u32>() {
                    state.scroll_y = y;
                }
            }
            "zoom" => {
                if let Ok(z) = v.trim().parse::<f32>() {
                    state.zoom = z.clamp(0.4, 3.0);
                }
            }
            "fit" => {
                state.fit_mode = match v.trim() {
                    "page" => FitMode::Page,
                    _ => FitMode::Width,
                };
            }
            "crop" => {
                state.crop_enabled = v.trim() != "false";
            }
            "ink" => {
                state.ink_mode = match v.trim() {
                    "paper" => InkMode::Paper,
                    _ => InkMode::Theme,
                };
            }
            _ => {}
        }
    }
    Some(state)
}

pub fn save_state(dir: &Path, key: &str, state: DocState) -> Result<()> {
    fs::create_dir_all(dir)?;
    let path = dir.join(key_filename(key));
    let fit = match state.fit_mode {
        FitMode::Width => "width",
        FitMode::Page => "page",
    };
    let ink = match state.ink_mode {
        InkMode::Theme => "theme",
        InkMode::Paper => "paper",
    };
    let content = format!(
        "page={}\nscroll_y={}\nzoom={:.3}\nfit={fit}\ncrop={}\nink={ink}\n",
        state.page_index, state.scroll_y, state.zoom, state.crop_enabled
    );
    fs::write(path, content)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_document_state() {
        let tmp = std::env::temp_dir().join(format!("hoja-state-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let original = DocState {
            page_index: 4,
            scroll_y: 320,
            zoom: 1.35,
            fit_mode: FitMode::Page,
            crop_enabled: false,
            ink_mode: InkMode::Paper,
        };
        save_state(&tmp, "arxiv:1706.03762", original).expect("save");
        let loaded = load_state(&tmp, "arxiv:1706.03762").expect("load");
        assert_eq!(loaded.page_index, 4);
        assert_eq!(loaded.scroll_y, 320);
        assert!((loaded.zoom - 1.35).abs() < 0.01);
        assert_eq!(loaded.fit_mode, FitMode::Page);
        assert!(!loaded.crop_enabled);
        assert_eq!(loaded.ink_mode, InkMode::Paper);
        let _ = fs::remove_dir_all(&tmp);
    }
}
