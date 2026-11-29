use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use sha2::{Digest, Sha256};

use crate::compile::{SourceKind, compile_markdown, compile_tex};

pub const MAX_PDF_BYTES: u64 = 512 * 1024 * 1024;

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

pub fn is_remote_url(input: &str) -> bool {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 {
        return false;
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    let rest = if let Some(rest) = lower.strip_prefix("https://") {
        rest
    } else if let Some(rest) = lower.strip_prefix("http://") {
        rest
    } else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    !authority.is_empty()
}

pub fn validate_remote_url(url: &str) -> Result<()> {
    let trimmed = url.trim();
    if !is_remote_url(trimmed) {
        bail!("not a valid http(s) URL (expected http:// or https:// followed by a host)");
    }
    let shown = redact_url(trimmed);
    let lower = trimmed.to_ascii_lowercase();
    let scheme_len = if lower.starts_with("https://") { 8 } else { 7 };
    let authority = trimmed[scheme_len..]
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("");
    if authority.contains('@') {
        bail!("refusing URL with credentials in the authority: {shown}");
    }
    if !authority
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'))
    {
        bail!("URL has invalid host characters: {shown}");
    }
    let host = if authority.starts_with('[') {
        let Some(end) = authority.find(']') else {
            bail!("URL has an unterminated IPv6 host: {shown}");
        };
        &authority[..=end]
    } else {
        authority.split(':').next().unwrap_or("")
    };
    if host.trim_matches(['[', ']']).is_empty() {
        bail!("URL has an empty host: {shown}");
    }
    Ok(())
}

fn strip_fragment(url: &str) -> &str {
    url.split('#').next().unwrap_or(url)
}

pub fn url_cache_key(url: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(strip_fragment(url.trim()).as_bytes());
    let hex = format!("{:x}", hasher.finalize());
    hex[..16].to_string()
}

pub fn url_cache_dir() -> Result<PathBuf> {
    let base = dirs::cache_dir().context("could not determine cache directory")?;
    Ok(base.join("hoja").join("url"))
}

pub fn url_display_title(url: &str) -> String {
    let trimmed = url.trim();
    let without_query = strip_fragment(trimmed).split('?').next().unwrap_or("");
    let after_scheme = without_query
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(without_query);
    let (authority, path) = match after_scheme.split_once('/') {
        Some((authority, path)) => (authority, path),
        None => (after_scheme, ""),
    };
    let segment = path.rsplit('/').find(|segment| !segment.is_empty());
    let raw = match segment {
        Some(segment) => segment.to_string(),
        None if !authority.is_empty() => authority.to_string(),
        None => "remote".to_string(),
    };
    crate::term_text::sanitize(&raw, 80)
}

pub fn check_pdf_magic(head: &[u8]) -> Result<()> {
    let window = &head[..head.len().min(1024)];
    if window.windows(5).any(|chunk| chunk == b"%PDF-") {
        return Ok(());
    }
    let prefix = String::from_utf8_lossy(window)
        .trim_start()
        .to_ascii_lowercase();
    for marker in ["<html", "<!doctype html", "<head", "<body"] {
        if prefix.starts_with(marker) {
            bail!("returned an HTML page, not a PDF (login wall or landing page?)");
        }
    }
    bail!("missing %PDF- header (not a PDF)")
}

pub fn redact_url(url: &str) -> String {
    let trimmed = url.trim();
    let without_fragment = trimmed.split('#').next().unwrap_or(trimmed);
    let without_query = without_fragment
        .split('?')
        .next()
        .unwrap_or(without_fragment);
    crate::term_text::sanitize(&strip_userinfo(without_query), 160)
}

fn strip_userinfo(url: &str) -> String {
    let Some(pos) = url.find("://") else {
        return url.to_string();
    };
    let scheme_len = pos + 3;
    let rest = &url[scheme_len..];
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let Some(at) = authority.rfind('@') else {
        return url.to_string();
    };
    format!("{}{}", &url[..scheme_len], &rest[at + 1..])
}

const MAX_REDIRECT_HOPS: usize = 5;

fn check_redirect(seen_https: bool, next: &str) -> Result<()> {
    if seen_https && next.to_ascii_lowercase().starts_with("http://") {
        bail!(
            "redirect attempted HTTPS-to-HTTP downgrade: {}",
            redact_url(next)
        );
    }
    Ok(())
}

fn resolve_location(base: &str, location: &str) -> Result<String> {
    let location = location.trim();
    if location.is_empty() {
        bail!("redirect had an empty Location header");
    }
    let lower = location.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Ok(location.to_string());
    }

    let base_lower = base.to_ascii_lowercase();
    let scheme_len = if base_lower.starts_with("https://") {
        8
    } else if base_lower.starts_with("http://") {
        7
    } else {
        bail!("cannot resolve redirect against {}", redact_url(base));
    };
    let scheme = &base[..scheme_len - 3];
    if let Some(rest) = location.strip_prefix("//") {
        return Ok(format!("{scheme}://{rest}"));
    }

    let rest = &base[scheme_len..];
    let origin_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let origin = &base[..scheme_len + origin_end];
    if location.starts_with('/') {
        return Ok(format!("{origin}{location}"));
    }
    if location.starts_with('#') {
        return Ok(base.to_string());
    }

    let path_start = scheme_len + origin_end;
    if location.starts_with('?') {
        let path_end = base[path_start..]
            .find('#')
            .map(|idx| path_start + idx)
            .unwrap_or(base.len());
        return Ok(format!("{}{}", &base[..path_end], location));
    }

    let path_end = base[path_start..]
        .find(['?', '#'])
        .map(|idx| path_start + idx)
        .unwrap_or(base.len());
    let dir_end = base[path_start..path_end]
        .rfind('/')
        .map(|idx| path_start + idx + 1)
        .unwrap_or(path_start + 1);
    Ok(format!("{}{}", &base[..dir_end], location))
}

fn error_detail(url: &str, err: &impl std::fmt::Display) -> String {
    let detail = err.to_string();
    let scrubbed = if url.trim().is_empty() {
        detail
    } else {
        detail.replace(url.trim(), &redact_url(url))
    };
    crate::term_text::sanitize(&scrubbed, 300)
}

fn create_private_tmp(dest: &Path) -> Result<(File, PathBuf)> {
    for attempt in 0..16 {
        let mut os = dest.as_os_str().to_os_string();
        os.push(format!(".tmp.{}.{attempt}", std::process::id()));
        let tmp = PathBuf::from(os);
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&tmp) {
            Ok(file) => return Ok((file, tmp)),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(err).with_context(|| format!("failed to create {}", tmp.display()));
            }
        }
    }
    bail!(
        "could not create a private temporary file next to {}",
        dest.display()
    )
}

pub fn download_pdf(url: &str, dest: &Path, max_bytes: u64) -> Result<()> {
    validate_remote_url(url)?;

    let mut current = url.trim().to_string();
    let mut seen_https = current.to_ascii_lowercase().starts_with("https://");
    let mut hops = 0usize;

    // Intentional local-CLI behavior, like curl: no private-IP blocking so
    // intranet PDFs work. Redirects are followed by hand so an HTTPS->HTTP
    // downgrade is always refused.
    let mut resp = loop {
        validate_remote_url(&current)?;
        let config = ureq::Agent::config_builder()
            .max_redirects(0)
            .https_only(false)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_global(Some(Duration::from_secs(300)))
            .user_agent(concat!("hoja/", env!("CARGO_PKG_VERSION")))
            .http_status_as_error(false)
            .build();
        let agent = ureq::Agent::new_with_config(config);

        let resp = agent.get(&current).call().map_err(|err| {
            anyhow!(
                "failed to fetch {}: {}",
                redact_url(&current),
                error_detail(&current, &err)
            )
        })?;
        let status = resp.status().as_u16();
        if !matches!(status, 301 | 302 | 303 | 307 | 308) {
            break resp;
        }

        hops += 1;
        if hops > MAX_REDIRECT_HOPS {
            bail!("too many redirects fetching {}", redact_url(url));
        }
        let Some(location) = resp
            .headers()
            .get("location")
            .and_then(|value| value.to_str().ok())
            .map(|value| value.trim().to_string())
        else {
            bail!(
                "redirect without a Location header from {}",
                redact_url(&current)
            );
        };
        let next = resolve_location(&current, &location)?;
        validate_remote_url(&next)?;
        check_redirect(seen_https, &next)?;
        seen_https |= next.to_ascii_lowercase().starts_with("https://");
        current = next;
    };

    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        bail!("failed to fetch {}: HTTP {status}", redact_url(&current));
    }

    if let Some(len) = resp
        .headers()
        .get("content-length")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok())
        && len > max_bytes
    {
        bail!(
            "{} is {len} bytes, which exceeds the {max_bytes}-byte limit",
            redact_url(&current)
        );
    }

    let mut reader = resp.body_mut().with_config().limit(max_bytes + 1).reader();
    let mut head = vec![0u8; 1024];
    let mut head_len = 0usize;
    while head_len < head.len() {
        let n = reader.read(&mut head[head_len..]).map_err(|err| {
            anyhow!(
                "failed to fetch {}: {}",
                redact_url(&current),
                error_detail(&current, &err)
            )
        })?;
        if n == 0 {
            break;
        }
        head_len += n;
    }
    check_pdf_magic(&head[..head_len])
        .with_context(|| format!("{} does not look like a PDF", redact_url(&current)))?;

    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }
    let (mut out, tmp) = create_private_tmp(dest)?;

    let result = (|| -> Result<()> {
        out.write_all(&head[..head_len])?;
        let mut total = head_len as u64;
        if total > max_bytes {
            bail!(
                "{} exceeds the {max_bytes}-byte limit",
                redact_url(&current)
            );
        }
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = reader.read(&mut buf).map_err(|err| {
                anyhow!(
                    "failed to fetch {}: {}",
                    redact_url(&current),
                    error_detail(&current, &err)
                )
            })?;
            if n == 0 {
                break;
            }
            total += n as u64;
            if total > max_bytes {
                bail!(
                    "{} exceeds the {max_bytes}-byte limit",
                    redact_url(&current)
                );
            }
            out.write_all(&buf[..n])?;
        }
        out.sync_all()?;
        fs::rename(&tmp, dest)
            .with_context(|| format!("failed to move download into {}", dest.display()))?;
        Ok(())
    })();

    if let Err(err) = result {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

pub fn arxiv_cache_dir() -> Result<PathBuf> {
    let base = dirs::cache_dir().context("could not determine cache directory")?;
    Ok(base.join("hoja").join("arxiv"))
}

fn cached_pdf_is_valid(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut head = [0u8; 1024];
    let n = file.read(&mut head).unwrap_or(0);
    check_pdf_magic(&head[..n]).is_ok()
}

fn fetch_if_needed(url: &str, cached: &Path) -> Result<()> {
    if cached_pdf_is_valid(cached) {
        return Ok(());
    }
    eprint!("fetching {} ... ", redact_url(url));
    let _ = io::stderr().flush();
    download_pdf(url, cached, MAX_PDF_BYTES)?;
    eprintln!("ok");
    Ok(())
}

pub fn resolve_source(input: &str) -> Result<ResolvedSource> {
    let path = PathBuf::from(input);
    if path.is_file() {
        let canonical = fs::canonicalize(&path).unwrap_or(path);
        let raw_title = canonical
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("document.pdf");
        let display_title = crate::term_text::sanitize(raw_title, 120);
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
        let url = format!("https://arxiv.org/pdf/{id}.pdf");
        fetch_if_needed(&url, &cached)?;
        return Ok(ResolvedSource {
            pdf_path: cached,
            watch_path: None,
            kind: SourceKind::Pdf,
            display_title: format!("arXiv:{id}"),
            state_key: format!("arxiv:{id}"),
        });
    }

    if is_remote_url(input) {
        let trimmed = input.trim();
        let without_fragment = strip_fragment(trimmed).to_string();
        let dir = url_cache_dir()?;
        fs::create_dir_all(&dir)?;
        let cached = dir.join(format!("{}.pdf", url_cache_key(trimmed)));
        fetch_if_needed(&without_fragment, &cached)?;
        return Ok(ResolvedSource {
            pdf_path: cached,
            watch_path: None,
            kind: SourceKind::Pdf,
            display_title: url_display_title(trimmed),
            state_key: format!("url:{without_fragment}"),
        });
    }

    bail!("file not found and not a valid arXiv ID or http(s) PDF URL")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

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

    #[test]
    fn remote_url_detection() {
        assert!(is_remote_url("https://example.com/paper.pdf"));
        assert!(is_remote_url("HTTP://Example.COM/a"));
        assert!(is_remote_url("http://127.0.0.1:8080/x.pdf"));
        assert!(!is_remote_url("example.com/paper.pdf"));
        assert!(!is_remote_url("https://"));
        assert!(!is_remote_url("ftp://example.com/a.pdf"));
        assert!(!is_remote_url("https://example.com/a b.pdf"));
        assert!(!is_remote_url(""));
        assert!(!is_remote_url(&format!(
            "https://example.com/{}",
            "a".repeat(2100)
        )));
    }

    #[test]
    fn rejects_userinfo_and_control_chars() {
        assert!(validate_remote_url("https://example.com/a.pdf").is_ok());
        assert!(validate_remote_url("http://localhost:8080/a.pdf").is_ok());
        assert!(validate_remote_url("https://user:pass@example.com/a.pdf").is_err());
        assert!(validate_remote_url("https://example.com/a\u{7}b.pdf").is_err());
        assert!(validate_remote_url("https://example.com/a\tb.pdf").is_err());
        assert!(validate_remote_url("https://:8080/a.pdf").is_err());
        assert!(validate_remote_url("https://exa mple.com/a.pdf").is_err());
    }

    #[test]
    fn cache_key_stable_and_ignores_fragment() {
        let a = url_cache_key("https://example.com/paper.pdf");
        let b = url_cache_key("https://example.com/paper.pdf");
        let c = url_cache_key("https://example.com/paper.pdf#page=3");
        assert_eq!(a, b);
        assert_eq!(a, c);
        assert_eq!(a.len(), 16);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, url_cache_key("https://example.com/other.pdf"));
    }

    #[test]
    fn display_title_drops_query() {
        assert_eq!(
            url_display_title("https://example.com/papers/notes.pdf?token=secret#page=4"),
            "notes.pdf"
        );
        assert_eq!(url_display_title("https://example.com/"), "example.com");
        assert_eq!(url_display_title("https://example.com"), "example.com");
        assert_eq!(url_display_title("https://example.com/a/b/"), "b");
        assert!(!url_display_title("https://example.com/x.pdf?q=1").contains('?'));
    }

    #[test]
    fn magic_accepts_leading_junk_le_1024() {
        let mut head = vec![b' '; 900];
        head.extend_from_slice(b"%PDF-1.7");
        assert!(check_pdf_magic(&head).is_ok());
    }

    #[test]
    fn magic_rejects_html_with_html_message() {
        let err = check_pdf_magic(b"<!DOCTYPE html><html><body>login</body></html>")
            .expect_err("html rejected");
        assert!(err.to_string().contains("HTML page"), "{err}");
        let err = check_pdf_magic(b"  <html><head></head>").expect_err("html rejected");
        assert!(err.to_string().contains("HTML page"), "{err}");
    }

    #[test]
    fn magic_rejects_empty() {
        let err = check_pdf_magic(b"").expect_err("empty rejected");
        assert!(err.to_string().contains("%PDF-"), "{err}");
        let err = check_pdf_magic(b"garbage").expect_err("garbage rejected");
        assert!(err.to_string().contains("%PDF-"), "{err}");
    }

    fn pdf_body(extra: usize) -> Vec<u8> {
        let mut body = Vec::from(&b"%PDF-1.7\n"[..]);
        body.extend(std::iter::repeat_n(b'x', extra));
        body
    }

    fn serve_once(
        status_line: &'static str,
        headers: Vec<String>,
        body: Vec<u8>,
    ) -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let handle = thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf);
                let mut resp = format!("HTTP/1.1 {status_line}\r\nConnection: close\r\n");
                for header in headers {
                    resp.push_str(&header);
                    resp.push_str("\r\n");
                }
                resp.push_str("\r\n");
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.write_all(&body);
                let _ = stream.flush();
            }
        });
        (format!("http://{addr}/paper.pdf"), handle)
    }

    #[test]
    fn download_writes_atomically_no_tmp_left() {
        let body = pdf_body(2000);
        let len = body.len();
        let (url, handle) = serve_once(
            "200 OK",
            vec![
                format!("Content-Length: {len}"),
                "Content-Type: application/pdf".into(),
            ],
            body.clone(),
        );
        let dir = std::env::temp_dir().join(format!("hoja-dl-atomic-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        let dest = dir.join("paper.pdf");
        download_pdf(&url, &dest, MAX_PDF_BYTES).expect("download ok");
        handle.join().expect("server");

        let downloaded = fs::read(&dest).expect("read dest");
        assert_eq!(downloaded, body);
        let entries: Vec<_> = fs::read_dir(&dir)
            .expect("read dir")
            .filter_map(|e| e.ok())
            .collect();
        assert_eq!(entries.len(), 1, "temp file left behind: {entries:?}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn download_rejects_html_200() {
        let body = b"<html><body>please log in</body></html>".to_vec();
        let len = body.len();
        let (url, handle) = serve_once(
            "200 OK",
            vec![
                format!("Content-Length: {len}"),
                "Content-Type: text/html".into(),
            ],
            body,
        );
        let dir = std::env::temp_dir().join(format!("hoja-dl-html-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let dest = dir.join("paper.pdf");
        let err = download_pdf(&url, &dest, MAX_PDF_BYTES).expect_err("html rejected");
        handle.join().expect("server");
        assert!(format!("{err:#}").contains("HTML page"), "{err:#}");
        assert!(!dest.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn download_enforces_cap() {
        let body = pdf_body(4096);
        let (url, handle) = serve_once("200 OK", Vec::new(), body);
        let dir = std::env::temp_dir().join(format!("hoja-dl-cap-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let dest = dir.join("paper.pdf");
        let err = download_pdf(&url, &dest, 1024).expect_err("cap enforced");
        handle.join().expect("server");
        assert!(err.to_string().contains("exceeds"), "{err}");
        assert!(!dest.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn download_404_errors() {
        let (url, handle) = serve_once(
            "404 Not Found",
            vec!["Content-Length: 0".into()],
            Vec::new(),
        );
        let dir = std::env::temp_dir().join(format!("hoja-dl-404-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let dest = dir.join("paper.pdf");
        let err = download_pdf(&url, &dest, MAX_PDF_BYTES).expect_err("404 rejected");
        handle.join().expect("server");
        assert!(err.to_string().contains("404"), "{err}");
        assert!(!dest.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn redact_url_strips_query_and_fragment() {
        assert_eq!(
            redact_url("https://example.com/a.pdf?token=secret#page=3"),
            "https://example.com/a.pdf"
        );
        assert_eq!(
            redact_url("https://example.com/a.pdf"),
            "https://example.com/a.pdf"
        );
        assert_eq!(
            redact_url("https://example.com/?q=1"),
            "https://example.com/"
        );
        assert!(!redact_url("https://example.com/a?t=\u{1b}[31mred").contains('\u{1b}'));
    }

    #[test]
    fn redact_url_strips_userinfo_query_fragment_and_escapes() {
        let redacted = redact_url("https://user:pass@example.com/a.pdf?tok=1\u{1b}[31m");
        assert_eq!(redacted, "https://example.com/a.pdf");
        for needle in ["user", "pass", "tok"] {
            assert!(!redacted.contains(needle), "{needle} leaked: {redacted}");
        }
        assert!(
            redacted.contains("example.com"),
            "host must survive: {redacted}"
        );
        assert!(!redacted.contains('\u{1b}'));
        assert_eq!(
            redact_url("http://alice:secret@host:8080/x?y#z"),
            "http://host:8080/x"
        );
    }

    #[test]
    fn rejected_source_errors_never_leak_credentials_or_escapes() {
        let err = validate_remote_url("https://user:pass@example.com/a.pdf?tok=1")
            .expect_err("userinfo must be rejected");
        let msg = err.to_string();
        for needle in ["pass", "tok", "\u{1b}"] {
            assert!(!msg.contains(needle), "{needle} leaked: {msg}");
        }

        let err = validate_remote_url("https://exa\u{1b}[31mmple.com/a.pdf")
            .expect_err("escaped host must be rejected");
        let msg = err.to_string();
        assert!(!msg.contains('\u{1b}'), "escape leaked: {msg}");

        let err = resolve_source("https://user:pass@example.com/a b.pdf?tok=1")
            .expect_err("invalid source must fail");
        let msg = format!("{err:#}");
        for needle in ["pass", "tok", "\u{1b}"] {
            assert!(!msg.contains(needle), "{needle} leaked: {msg}");
        }
    }

    #[test]
    fn download_accepts_exact_cap_and_rejects_cap_plus_one() {
        let cap = 1024u64;
        let mut body = Vec::from(&b"%PDF-1.7\n"[..]);
        body.resize(cap as usize, b'x');

        let (url, handle) = serve_once("200 OK", Vec::new(), body.clone());
        let dir = std::env::temp_dir().join(format!("hoja-dl-exact-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let dest = dir.join("paper.pdf");
        download_pdf(&url, &dest, cap).expect("exact cap accepted");
        handle.join().expect("server");
        assert_eq!(fs::metadata(&dest).expect("meta").len(), cap);

        let mut over = body;
        over.push(b'x');
        let (url2, handle2) = serve_once("200 OK", Vec::new(), over);
        let dest2 = dir.join("over.pdf");
        let err = download_pdf(&url2, &dest2, cap).expect_err("cap+1 rejected");
        handle2.join().expect("server");
        assert!(err.to_string().contains("exceeds"), "{err}");
        assert!(!dest2.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    fn serve_redirect_chain(redirects: usize) -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let handle = thread::spawn(move || {
            for _ in 0..=redirects {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf);
                let request = String::from_utf8_lossy(&buf);
                let path = request.split_whitespace().nth(1).unwrap_or("/0");
                let hop: usize = path.trim_start_matches('/').parse().unwrap_or(0);
                let response = if hop >= redirects {
                    "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 8\r\n\r\n%PDF-1.7"
                        .to_string()
                } else {
                    format!(
                        "HTTP/1.1 302 Found\r\nConnection: close\r\nLocation: /{}\r\nContent-Length: 0\r\n\r\n",
                        hop + 1
                    )
                };
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.flush();
            }
        });
        (format!("http://{addr}/0"), handle)
    }

    #[test]
    fn download_blocks_https_downgrade_or_5hop_limit() {
        assert!(check_redirect(true, "http://example.com/a.pdf").is_err());
        assert!(check_redirect(false, "http://example.com/a.pdf").is_ok());
        assert!(check_redirect(true, "https://example.com/a.pdf").is_ok());

        let (url, _handle) = serve_redirect_chain(6);
        let dir = std::env::temp_dir().join(format!("hoja-dl-redirect-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let dest = dir.join("paper.pdf");
        let err = download_pdf(&url, &dest, MAX_PDF_BYTES).expect_err("redirect chain capped");
        assert!(err.to_string().contains("too many redirects"), "{err}");
        assert!(!dest.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn download_rejects_content_length_over_cap() {
        let (url, handle) = serve_once(
            "200 OK",
            vec!["Content-Length: 999999999".into()],
            Vec::new(),
        );
        let dir = std::env::temp_dir().join(format!("hoja-dl-clen-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let dest = dir.join("paper.pdf");
        let err = download_pdf(&url, &dest, 4096).expect_err("content-length cap");
        drop(handle);
        assert!(err.to_string().contains("exceeds"), "{err}");
        assert!(!dest.exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
