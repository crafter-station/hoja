use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use image::RgbaImage;

use crate::recolor::PixelRect;

#[allow(dead_code)]
pub struct HandoffBundle {
    pub dir: PathBuf,
    pub png_path: PathBuf,
    pub md_path: PathBuf,
    pub meta_path: PathBuf,
}

pub fn handoff_root_dir() -> Result<PathBuf> {
    let base = dirs::cache_dir().context("could not determine cache directory")?;
    Ok(base.join("hoja").join("handoff"))
}

pub fn write_handoff_bundle(
    root: &Path,
    source_path: &Path,
    page_1based: i32,
    bbox: PixelRect,
    region_img: &RgbaImage,
    extracted_text: &str,
) -> Result<HandoffBundle> {
    fs::create_dir_all(root)?;
    let ts_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let dir = root.join(format!("{ts_ms}-p{page_1based}"));
    fs::create_dir_all(&dir)?;

    let png_path = dir.join("region.png");
    let md_path = dir.join("selection.md");
    let meta_path = dir.join("meta.json");

    region_img
        .save(&png_path)
        .with_context(|| format!("failed to save {}", png_path.display()))?;

    let source_str = source_path.display().to_string();
    let trimmed = extracted_text.trim();
    let md_content = format!(
        "# Selection from `{}` (page {})\n\nImage: `{}`\n\n{}\n",
        source_str,
        page_1based,
        png_path.display(),
        if trimmed.is_empty() {
            "(no text layer in selected region)"
        } else {
            trimmed
        }
    );
    fs::write(&md_path, md_content)?;

    let escaped_source = source_str.replace('\\', "\\\\").replace('"', "\\\"");
    let meta_json = format!(
        "{{\n  \"source\": \"{escaped_source}\",\n  \"page\": {page_1based},\n  \"bbox_px\": {{\"x\": {}, \"y\": {}, \"w\": {}, \"h\": {}}},\n  \"timestamp_ms\": {ts_ms}\n}}\n",
        bbox.x, bbox.y, bbox.w, bbox.h
    );
    fs::write(&meta_path, meta_json)?;

    prune_old_bundles(root, 50);

    Ok(HandoffBundle {
        dir,
        png_path,
        md_path,
        meta_path,
    })
}

fn prune_old_bundles(root: &Path, keep: usize) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    let mut dirs: Vec<PathBuf> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    if dirs.len() <= keep {
        return;
    }
    dirs.sort();
    let to_remove = dirs.len().saturating_sub(keep);
    for old in dirs.into_iter().take(to_remove) {
        let _ = fs::remove_dir_all(old);
    }
}

pub fn osc52_sequence(text: &str) -> String {
    let encoded = STANDARD.encode(text.as_bytes());
    format!("\x1b]52;c;{encoded}\x07")
}

pub fn copy_to_clipboard(out: &mut impl Write, text: &str) -> Result<()> {
    out.write_all(osc52_sequence(text).as_bytes())?;
    out.flush()?;

    #[cfg(target_os = "macos")]
    {
        if let Ok(mut child) = Command::new("pbcopy").stdin(Stdio::piped()).spawn() {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            let _ = child.wait();
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_osc52_clipboard_sequence() {
        let seq = osc52_sequence("/tmp/region.png");
        assert!(seq.starts_with("\x1b]52;c;"));
        assert!(seq.ends_with('\x07'));
        let b64 = &seq[7..seq.len() - 1];
        let decoded = STANDARD.decode(b64).expect("valid base64");
        assert_eq!(decoded, b"/tmp/region.png");
    }

    #[test]
    fn writes_bundle_and_prunes_oldest() {
        let tmp = std::env::temp_dir().join(format!("hoja-handoff-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let img = RgbaImage::from_pixel(16, 16, image::Rgba([255, 255, 255, 255]));
        let bundle = write_handoff_bundle(
            &tmp,
            Path::new("/tmp/paper.pdf"),
            3,
            PixelRect {
                x: 10,
                y: 20,
                w: 100,
                h: 50,
            },
            &img,
            "Attention(Q, K, V)",
        )
        .expect("write bundle");

        assert!(bundle.png_path.is_file());
        assert!(bundle.md_path.is_file());
        assert!(bundle.meta_path.is_file());
        let md = fs::read_to_string(&bundle.md_path).unwrap();
        assert!(md.contains("Attention(Q, K, V)"));
        let meta = fs::read_to_string(&bundle.meta_path).unwrap();
        assert!(meta.contains("\"page\": 3"));
        let _ = fs::remove_dir_all(&tmp);
    }
}
