use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    Pdf,
    Tex,
    Markdown,
}

pub fn compiled_cache_dir(source_path: &Path) -> Result<PathBuf> {
    let base = dirs::cache_dir().context("could not determine cache directory")?;
    let mut hasher = Sha256::new();
    hasher.update(source_path.to_string_lossy().as_bytes());
    let hex = format!("{:x}", hasher.finalize());
    let dir = base.join("hoja").join("compiled").join(&hex[..16]);
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn compile_tex(tex_path: &Path) -> Result<PathBuf> {
    let out_dir = compiled_cache_dir(tex_path)?;
    let output = Command::new("tectonic")
        .arg("-o")
        .arg(&out_dir)
        .arg(tex_path)
        .output()
        .context("failed to run `tectonic` (is tectonic installed?)")?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let first_err = crate::term_text::sanitize(
            stderr
                .lines()
                .find(|l| l.contains("error:") || !l.trim().is_empty())
                .unwrap_or("tectonic compilation failed")
                .trim(),
            200,
        );
        bail!("tectonic: {first_err}");
    }

    let stem = tex_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("document");
    let pdf = out_dir.join(format!("{stem}.pdf"));
    if !pdf.is_file() {
        bail!("tectonic finished but {} was not created", pdf.display());
    }
    Ok(pdf)
}

pub fn compile_markdown(md_path: &Path) -> Result<PathBuf> {
    let out_dir = compiled_cache_dir(md_path)?;
    let input_copy = out_dir.join("input.md");
    fs::copy(md_path, &input_copy)
        .with_context(|| format!("failed to copy {}", md_path.display()))?;

    let wrapper_path = out_dir.join("wrapper.typ");
    let wrapper = r#"#import "@preview/cmarker:0.1.10"
#import "@preview/mitex:0.2.7": mitex, mi

#set page(width: 440pt, height: auto, margin: 20pt)
#set text(font: "New Computer Modern", size: 11pt)
#set par(justify: false, leading: 0.65em)
#set table(stroke: 0.5pt + luma(140))

#cmarker.render(
  read("input.md"),
  math: (src, block: false) => if block { mitex(src) } else { mi(src) },
)
"#;
    fs::write(&wrapper_path, wrapper)?;

    let out_pdf = out_dir.join("document.pdf");
    let output = Command::new("typst")
        .arg("compile")
        .arg(&wrapper_path)
        .arg(&out_pdf)
        .output()
        .context("failed to run `typst` (is typst installed?)")?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let first_err = crate::term_text::sanitize(
            stderr
                .lines()
                .find(|l| l.contains("error:") || !l.trim().is_empty())
                .unwrap_or("typst compilation failed")
                .trim(),
            200,
        );
        bail!("typst: {first_err}");
    }

    if !out_pdf.is_file() {
        bail!("typst finished but {} was not created", out_pdf.display());
    }
    Ok(out_pdf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiles_markdown_with_latex_when_typst_available() {
        if Command::new("typst").arg("--version").output().is_err() {
            return;
        }
        let tmp = std::env::temp_dir().join(format!("hoja-md-test-{}.md", std::process::id()));
        let md = "# Attention\n\nInline math $d_k = 64$ and display:\n\n$$\\text{Attention}(Q, K, V) = \\text{softmax}\\left(\\frac{Q K^T}{\\sqrt{d_k}}\\right) V$$\n";
        fs::write(&tmp, md).unwrap();
        let pdf = compile_markdown(&tmp).expect("compile markdown");
        assert!(pdf.is_file());
        assert!(fs::metadata(&pdf).unwrap().len() > 1000);
        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn compiles_tex_when_tectonic_available() {
        if Command::new("tectonic").arg("--version").output().is_err() {
            return;
        }
        let tmp = std::env::temp_dir().join(format!("hoja-tex-test-{}.tex", std::process::id()));
        let tex = r#"\documentclass{article}
\begin{document}
Hello from hoja: $E = mc^2$.
\end{document}
"#;
        fs::write(&tmp, tex).unwrap();
        let pdf = compile_tex(&tmp).expect("compile tex");
        assert!(pdf.is_file());
        assert!(fs::metadata(&pdf).unwrap().len() > 1000);
        let _ = fs::remove_file(&tmp);
    }
}
