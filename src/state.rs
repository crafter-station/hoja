use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use sha2::{Digest, Sha256};

use crate::layout::FitMode;
use crate::modes::ViewMode;
use crate::recolor::InkMode;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DocState {
    pub page_index: i32,
    pub scroll_y: u32,
    pub zoom: f32,
    pub fit_mode: FitMode,
    pub crop_enabled: bool,
    pub ink_mode: InkMode,
    pub view_mode: ViewMode,
    pub page_frac: Option<f32>,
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
            view_mode: ViewMode::Continuous,
            page_frac: None,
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

fn clamp_frac(value: f32) -> Option<f32> {
    if value.is_finite() {
        Some(value.clamp(0.0, 0.9999))
    } else {
        None
    }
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
            "view" => {
                state.view_mode = ViewMode::parse(v.trim());
            }
            "page_frac" => {
                state.page_frac = v.trim().parse::<f32>().ok().and_then(clamp_frac);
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
    let mut content = format!(
        "page={}\nscroll_y={}\nzoom={:.3}\nfit={fit}\ncrop={}\nink={ink}\nview={}\n",
        state.page_index,
        state.scroll_y,
        state.zoom,
        state.crop_enabled,
        state.view_mode.as_state()
    );
    if let Some(frac) = state.page_frac.and_then(clamp_frac) {
        content.push_str(&format!("page_frac={frac:.4}\n"));
    }
    fs::write(path, content)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hoja-state-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn round_trips_document_state() {
        let tmp = temp_dir("roundtrip");
        let original = DocState {
            page_index: 4,
            scroll_y: 320,
            zoom: 1.35,
            fit_mode: FitMode::Page,
            crop_enabled: false,
            ink_mode: InkMode::Paper,
            view_mode: ViewMode::Continuous,
            page_frac: None,
        };
        save_state(&tmp, "arxiv:1706.03762", original).expect("save");
        let loaded = load_state(&tmp, "arxiv:1706.03762").expect("load");
        assert_eq!(loaded.page_index, 4);
        assert_eq!(loaded.scroll_y, 320);
        assert!((loaded.zoom - 1.35).abs() < 0.01);
        assert_eq!(loaded.fit_mode, FitMode::Page);
        assert!(!loaded.crop_enabled);
        assert_eq!(loaded.ink_mode, InkMode::Paper);
        assert_eq!(loaded.view_mode, ViewMode::Continuous);
        assert_eq!(loaded.page_frac, None);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn state_old_file_loads_continuous() {
        let tmp = temp_dir("old");
        fs::create_dir_all(&tmp).expect("mkdir");
        let path = tmp.join(key_filename("legacy"));
        fs::write(
            &path,
            "page=12\nscroll_y=44\nzoom=1.250\nfit=page\ncrop=false\nink=paper\n",
        )
        .expect("write legacy");
        let loaded = load_state(&tmp, "legacy").expect("load legacy");
        assert_eq!(loaded.page_index, 12);
        assert_eq!(loaded.scroll_y, 44);
        assert!((loaded.zoom - 1.25).abs() < 1e-3);
        assert_eq!(loaded.fit_mode, FitMode::Page);
        assert!(!loaded.crop_enabled);
        assert_eq!(loaded.ink_mode, InkMode::Paper);
        assert_eq!(loaded.view_mode, ViewMode::Continuous);
        assert_eq!(loaded.page_frac, None);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn state_roundtrip_view_and_frac() {
        let tmp = temp_dir("view");
        let original = DocState {
            page_index: 3,
            scroll_y: 0,
            zoom: 2.0,
            fit_mode: FitMode::Width,
            crop_enabled: true,
            ink_mode: InkMode::Theme,
            view_mode: ViewMode::Single,
            page_frac: Some(0.4213),
        };
        save_state(&tmp, "url:https://example.com/a.pdf", original).expect("save");
        let raw = fs::read_to_string(tmp.join(key_filename("url:https://example.com/a.pdf")))
            .expect("read saved");
        assert!(raw.contains("view=page"), "{raw}");
        assert!(raw.contains("page_frac=0.4213"), "{raw}");
        assert!(raw.contains("page=3"), "{raw}");
        assert!(raw.contains("zoom=2.000"), "{raw}");

        let loaded = load_state(&tmp, "url:https://example.com/a.pdf").expect("load");
        assert_eq!(loaded.view_mode, ViewMode::Single);
        let frac = loaded.page_frac.expect("frac");
        assert!((frac - 0.4213).abs() < 1e-4, "{frac}");

        let clamped = DocState {
            page_frac: Some(7.5),
            ..original
        };
        save_state(&tmp, "clamp", clamped).expect("save clamps");
        let loaded = load_state(&tmp, "clamp").expect("load clamped");
        assert_eq!(loaded.page_frac, Some(0.9999));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn state_garbage_frac() {
        let tmp = temp_dir("garbage");
        fs::create_dir_all(&tmp).expect("mkdir");
        let path = tmp.join(key_filename("garbage"));

        for raw in [
            "page_frac=abc\n",
            "page_frac=NaN\n",
            "page_frac=inf\n",
            "page_frac=\n",
        ] {
            fs::write(&path, format!("view=page\n{raw}")).expect("write");
            let loaded = load_state(&tmp, "garbage").expect("load");
            assert_eq!(loaded.page_frac, None, "{raw}");
            assert_eq!(loaded.view_mode, ViewMode::Single);
        }

        fs::write(&path, "view=page\npage_frac=-2.0\n").expect("write");
        let loaded = load_state(&tmp, "garbage").expect("load");
        assert_eq!(loaded.page_frac, Some(0.0));

        fs::write(&path, "view=weird\npage_frac=0.5\n").expect("write");
        let loaded = load_state(&tmp, "garbage").expect("load");
        assert_eq!(loaded.view_mode, ViewMode::Continuous);
        assert_eq!(loaded.page_frac, Some(0.5));
        let _ = fs::remove_dir_all(&tmp);
    }
}
