use std::fs::{self, File};
use std::io::{self, Write};
use std::path::PathBuf;

use anyhow::{Context, Result, bail};

use crate::compile::{SourceKind, compile_markdown, compile_tex};

#[derive(Debug, Clone)]
pub struct ResolvedSource {
    pub pdf_path: PathBuf,
    pub watch_path: Option<PathBuf>,
    pub kind: SourceKind,
    pub display_title: String,
    pub state_key: String,
}

pub fn extract_arxiv_id(input: &str) -> Option<String> {
    let trimmed = input.trim();

    if let Some(rest) = trimmed.strip_prefix("arxiv:") {
        return validate_arxiv_id(rest);
    }

    for prefix in [
        "https://arxiv.org/abs/",
        "http://arxiv.org/abs/",
        "https://arxiv.org/pdf/",
        "http://arxiv.org/pdf/",
        "https://arxiv.org/html/",
        "http://arxiv.org/html/",
    ] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            let clean = rest
                .split(['?', '#'])
                .next()
                .unwrap_or(rest)
                .trim_end_matches(".pdf")
                .trim_end_matches('/');
            return validate_arxiv_id(clean);
        }
    }

    validate_arxiv_id(trimmed)
}

fn validate_arxiv_id(candidate: &str) -> Option<String> {
    let s = candidate.trim().trim_end_matches(".pdf");
    let (base, ver) = match s.split_once('v') {
        Some((b, v)) if !v.is_empty() && v.chars().all(|c| c.is_ascii_digit()) => (b, Some(v)),
        Some(_) => return None,
        None => (s, None),
    };
    let (yymm, num) = base.split_once('.')?;
    if yymm.len() == 4
        && yymm.chars().all(|c| c.is_ascii_digit())
        && (4..=5).contains(&num.len())
        && num.chars().all(|c| c.is_ascii_digit())
    {
        return Some(match ver {
            Some(v) => format!("{yymm}.{num}v{v}"),
            None => format!("{yymm}.{num}"),
        });
    }
    None
}

pub fn arxiv_cache_dir() -> Result<PathBuf> {
    let base = dirs::cache_dir().context("could not determine cache directory")?;
    Ok(base.join("hoja").join("arxiv"))
}

pub fn resolve_source(input: &str) -> Result<ResolvedSource> {
    let path = PathBuf::from(input);
    if path.is_file() {
        let canonical = fs::canonicalize(&path).unwrap_or(path);
        let display_title = canonical
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("document.pdf")
            .to_string();
        let state_key = canonical.to_string_lossy().to_string();
        let ext = canonical
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        return match ext.as_str() {
            "tex" => {
                eprint!("compiling {} with tectonic ... ", display_title);
                let _ = io::stderr().flush();
                let pdf = compile_tex(&canonical)?;
                eprintln!("ok");
                Ok(ResolvedSource {
                    pdf_path: pdf,
                    watch_path: Some(canonical),
                    kind: SourceKind::Tex,
                    display_title,
                    state_key,
                })
            }
            "md" | "markdown" => {
                eprint!("compiling {} with typst ... ", display_title);
                let _ = io::stderr().flush();
                let pdf = compile_markdown(&canonical)?;
                eprintln!("ok");
                Ok(ResolvedSource {
                    pdf_path: pdf,
                    watch_path: Some(canonical),
                    kind: SourceKind::Markdown,
                    display_title,
                    state_key,
                })
            }
            _ => Ok(ResolvedSource {
                pdf_path: canonical.clone(),
                watch_path: Some(canonical),
                kind: SourceKind::Pdf,
                display_title,
                state_key,
            }),
        };
    }

    if let Some(id) = extract_arxiv_id(input) {
        let dir = arxiv_cache_dir()?;
        fs::create_dir_all(&dir)?;
        let cached = dir.join(format!("{id}.pdf"));
        if !cached.is_file() {
            let url = format!("https://arxiv.org/pdf/{id}.pdf");
            eprint!("fetching {url} ... ");
            let _ = io::stderr().flush();
            let mut resp = ureq::get(&url)
                .call()
                .with_context(|| format!("failed to fetch {url}"))?;
            let tmp = dir.join(format!("{id}.pdf.tmp"));
            let mut out = File::create(&tmp)?;
            io::copy(&mut resp.body_mut().as_reader(), &mut out)?;
            fs::rename(&tmp, &cached)?;
            eprintln!("ok");
        }
        return Ok(ResolvedSource {
            pdf_path: cached,
            watch_path: None,
            kind: SourceKind::Pdf,
            display_title: format!("arXiv:{id}"),
            state_key: format!("arxiv:{id}"),
        });
    }

    bail!("file not found and not a valid arXiv ID or URL: {input}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bare_prefixed_and_url_arxiv_ids() {
        assert_eq!(extract_arxiv_id("1706.03762"), Some("1706.03762".into()));
        assert_eq!(
            extract_arxiv_id("arxiv:1706.03762v7"),
            Some("1706.03762v7".into())
        );
        assert_eq!(
            extract_arxiv_id("https://arxiv.org/abs/1706.03762v7"),
            Some("1706.03762v7".into())
        );
        assert_eq!(
            extract_arxiv_id("https://arxiv.org/pdf/2401.12345.pdf"),
            Some("2401.12345".into())
        );
        assert_eq!(extract_arxiv_id("paper.pdf"), None);
    }
}
